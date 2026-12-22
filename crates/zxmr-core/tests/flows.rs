//! End-to-end flows of the bridge against synthetic Monero transactions.

mod common;

use common::*;
use curve25519_dalek::constants::EIGHT_TORSION;
use monero_lightclient::{
    keys::decode_point,
    sim::{random_key_image, SimTxBuilder, SimWallet},
    Error as MoneroError,
};
use zxmr_core::{
    deposit_message, ChallengeStatus, Change, CheckRequest, Checked, CheckedKeyImage, CheckedPayment, DepositStatus,
    DepositTerms, Error, LiquidationReason, OutputClaim, OutputStatus, OutputUse, RedemptionStatus, VaultStatus,
};

#[test]
fn deposit_then_redeem() {
    let mut w = World::new();
    let (id, _, ki) = w.deposit(ALICE, 2 * XMR);
    assert_eq!(w.zxmr(ALICE), 2 * XMR);
    let v = w.bridge.vault(w.vault).unwrap();
    assert_eq!((v.issued, v.to_be_issued, v.held), (2 * XMR, 0, 2 * XMR));
    assert_eq!(w.bridge.registered_output(&ki).unwrap().status, OutputStatus::Live);
    assert!(matches!(w.bridge.deposit(id).unwrap().status, DepositStatus::Minted { credit, .. } if credit == 2 * XMR));

    // Alice redeems 1.5 XMR.
    let (alice_wallet, alice_addr) = w.user_address();
    let vault = w.vault;
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, 3 * XMR / 2, alice_addr)).unwrap();
    assert_eq!(w.zxmr(ALICE), XMR / 2);

    // The operator pays from the reserve: 1.5 XMR to Alice, change back to the reserve.
    let fee = 40_000_000;
    let change = 2 * XMR - 3 * XMR / 2 - fee;
    let spend = SimTxBuilder::new()
        .spend(ki)
        .pay(alice_addr, 3 * XMR / 2)
        .pay(w.reserve_wallet.address(), change)
        .fee(fee)
        .build(&mut w.rng);
    let proof = w.confirm(&spend);
    let (change_ki, change_proof) = w.reserve_wallet.key_image_proof(&spend, 1, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: w.spend_proof(&spend, 1, vault),
            used_for: OutputUse::Change { key_image: change_ki, proof: change_proof },
        },
    ];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)).unwrap();
    assert!(matches!(w.bridge.redemption(rid).unwrap().status, RedemptionStatus::Paid { index: 0, .. }));
    assert!(matches!(w.bridge.registered_output(&ki).unwrap().status, OutputStatus::Spent { .. }));
    assert_eq!(w.bridge.registered_output(&change_ki).unwrap().status, OutputStatus::Live);
    let v = w.bridge.vault(vault).unwrap();
    assert_eq!((v.issued, v.to_be_redeemed, v.held), (XMR / 2, 0, change));
    // Alice's wallet can spend what she received.
    let _ = alice_wallet.output_secret(&spend, 0);

    // The same transaction cannot be justified (or reported) again.
    assert_eq!(
        w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)),
        Err(Error::AlreadyJustified)
    );
    assert_eq!(
        w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &spend.evidence, &proof)),
        Err(Error::AlreadyJustified)
    );
    w.check_books();
}

/// Proof checks made away from the bridge (by a private actor, in the LEZ
/// program) stand in for the bridge's own only when they name exactly what
/// it would check: the transaction, output proof, address and message of a
/// payment; the one-time key and key image of a key image proof.
#[test]
fn checks_made_elsewhere_stand_in_only_for_what_they_name() {
    let mut w = World::new();
    let vault = w.vault;
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    let to = w.bridge.vault(vault).unwrap().reserve_address;
    let message = deposit_message(&w.vault_domain(vault), id);
    // Made elsewhere, the check gives what the bridge's would, and refuses
    // what it would.
    let request = CheckRequest::Payment { tx: tx.evidence.clone(), output: out, to, message };
    let checked = Checked::check(&[request]).unwrap();
    assert_eq!((checked.payments[0].paid.amount, checked.payments[0].tx), (XMR, tx.hash));
    let wrong = CheckRequest::Payment { tx: tx.evidence.clone(), output: out, to, message: [0; 32] };
    assert_eq!(Checked::check(&[wrong]), Err(Error::Monero(MoneroError::BadPaymentProof)));

    // A result for a forged proof stands in for the check only if it names
    // the vault's address and this deposit's message: the bridge trusts
    // whoever made it, which the program restricts to its own code.
    let forged = monero_lightclient::payment::OutputProof { s: [1; 32], ..out };
    let paid = checked.payments[0].paid;
    let result = |to, message| Checked {
        payments: vec![CheckedPayment { tx: tx.hash, output: forged, to, message, paid }],
        key_images: vec![],
    };
    let other = SimWallet::random(&mut w.rng).address();
    for c in [result(other, message), result(to, [0; 32])] {
        assert_eq!(
            w.run(ALICE, |b, ctx, chain| {
                b.set_checked(c.clone());
                let r = b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &forged);
                b.set_checked(Checked::default());
                r
            }),
            Err(Error::Monero(MoneroError::BadPaymentProof))
        );
    }
    let c = result(to, message);
    w.run(ALICE, |b, ctx, chain| {
        b.set_checked(c.clone());
        let r = b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &forged);
        b.set_checked(Checked::default());
        r
    })
    .unwrap();

    // The key image: a checked result stands in for its proof, for that
    // one-time key and key image only; the key image must still be free.
    let (ki, ki_proof) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    let otk = paid.one_time_key;
    let bad = monero_lightclient::key_image::KeyImageProof { c: [1; 32], ..ki_proof };
    let with = |checked: Checked| {
        move |b: &mut zxmr_core::Bridge, ctx: &zxmr_core::Context, _: &monero_lightclient::chain::HeaderChain| {
            b.set_checked(checked.clone());
            let r = b.register_deposit_key_image(ctx, id, &ki, &bad);
            b.set_checked(Checked::default());
            r
        }
    };
    let other_ki =
        Checked { payments: vec![], key_images: vec![CheckedKeyImage { one_time_key: otk, key_image: [9; 32] }] };
    assert!(w.run(OPERATOR, with(other_ki)).is_err());
    let right = Checked { payments: vec![], key_images: vec![CheckedKeyImage { one_time_key: otk, key_image: ki }] };
    w.run(OPERATOR, with(right)).unwrap();
    assert!(matches!(w.bridge.deposit(id).unwrap().status, DepositStatus::Minted { .. }));
}

#[test]
fn deposit_needs_confirmations_and_the_main_chain() {
    let mut w = World::new();
    let vault = w.vault;
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR);
    let block = w.chain.mine(&[tx.hash]);
    w.chain.mine_empty(5);
    let proof = w.chain.prove(&tx.hash);
    let out = w.deposit_proof(&tx, 0, id);
    assert_eq!(
        w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)),
        Err(Error::NotEnoughConfirmations)
    );
    // A heavier fork without the transaction replaces it.
    let parent = w.chain.chain.get(&block).unwrap().prev;
    let mut tip = parent;
    for _ in 0..40 {
        tip = w.chain.mine_on(tip, &[]);
    }
    assert_eq!(
        w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)),
        Err(Error::Monero(MoneroError::NotInMainChain))
    );
    // Mined again on the new chain, it counts.
    let proof = w.confirm(&tx);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)).unwrap();
}

#[test]
fn an_output_is_counted_once_and_proofs_cannot_be_replayed() {
    let mut w = World::new();
    let vault = w.vault;
    let (alice_deposit, tx, _) = w.deposit(ALICE, XMR);
    let id = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let proof = w.chain.prove(&tx.hash);
    // Alice's proof, seen on LEZ, is bound to her deposit.
    let alices = w.deposit_proof(&tx, 0, alice_deposit);
    assert_eq!(
        w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &alices)),
        Err(Error::Monero(MoneroError::BadPaymentProof))
    );
    // Even with the secret, the output is counted already.
    let out = w.deposit_proof(&tx, 0, id);
    assert_eq!(
        w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)),
        Err(Error::OutputAlreadyCounted)
    );
    // The decoy output does not pay the reserve.
    let decoy = w.deposit_proof(&tx, 1, id);
    assert_eq!(
        w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &decoy)),
        Err(Error::Monero(MoneroError::BadPaymentProof))
    );
}

#[test]
fn a_pending_proof_cannot_be_front_run() {
    // Mallory holds a small deposit request and sees Alice's proof before it lands.
    let mut w = World::new();
    let vault = w.vault;
    let mallory = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, XMR / 1000, TERMS, 0)).unwrap();
    let alice = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, 10 * XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(10 * XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, alice);
    assert_eq!(
        w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, mallory, chain, &tx.evidence, &proof, &out)),
        Err(Error::Monero(MoneroError::BadPaymentProof))
    );
    assert_eq!(
        w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, alice, chain, &tx.evidence, &proof, &out)),
        Ok(10 * XMR)
    );
}

#[test]
fn vault_change_is_not_a_deposit() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
    let spend = SimTxBuilder::new()
        .spend(ki)
        .pay(addr, XMR)
        .pay(w.reserve_wallet.address(), XMR - 30_000_000)
        .build(&mut w.rng);
    let proof = w.confirm(&spend);
    // Before the operator justifies the spend, someone tries to pass the change off as a deposit.
    let id = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let change = w.deposit_proof(&spend, 1, id);
    assert_eq!(
        w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &spend.evidence, &proof, &change)),
        Err(Error::SpendsRegisteredOutput)
    );
    let _ = rid;
}

#[test]
fn silent_operator_pays_the_depositor_from_collateral() {
    let mut w = World::new();
    let vault = w.vault;
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)).unwrap();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.claim_deposit_default(ctx, id)), Err(Error::DeadlineNotPassed));
    w.advance(DAY + 1);
    w.set_price(PRICE);
    let before = w.balance(ALICE);
    let paid = w.run(WATCHER, |b, ctx, _| b.claim_deposit_default(ctx, id)).unwrap();
    // 1 XMR at 300 units, plus the 10% penalty.
    assert_eq!(paid, 330_000_000);
    assert_eq!(w.balance(ALICE) - before, paid);
    let v = w.bridge.vault(vault).unwrap();
    assert_eq!((v.to_be_issued, v.collateral), (0, COLLATERAL - paid));
    // The key image can no longer be registered.
    let (ki, kp) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, id, &ki, &kp)), Err(Error::WrongStatus));
    w.check_books();
}

#[test]
fn wrong_key_image_is_refused() {
    let mut w = World::new();
    let vault = w.vault;
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)).unwrap();
    let (ki, kp) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    // A key image for another output.
    let other = w.pay_vault(XMR);
    let (other_ki, other_kp) = w.reserve_wallet.key_image_proof(&other, 0, &mut w.rng);
    assert_eq!(
        w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, id, &other_ki, &other_kp)),
        Err(Error::Monero(MoneroError::BadKeyImageProof))
    );
    // A torsioned version of the right one.
    let torsioned = (decode_point(&ki).unwrap() + EIGHT_TORSION[4]).compress().to_bytes();
    assert_eq!(
        w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, id, &torsioned, &kp)),
        Err(Error::Monero(MoneroError::InvalidKeyImage))
    );
    w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, id, &ki, &kp)).unwrap();
}

#[test]
fn overpayment_is_capped_and_underpayment_releases_capacity() {
    let mut w = World::new();
    let vault = w.vault;
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(2 * XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    assert_eq!(w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)), Ok(XMR));
    let (ki, kp) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, id, &ki, &kp)).unwrap();
    assert_eq!(w.zxmr(ALICE), XMR);
    assert_eq!(w.bridge.vault(vault).unwrap().held, 2 * XMR);

    let id = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR / 4);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    assert_eq!(w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)), Ok(XMR / 4));
    assert_eq!(w.bridge.vault(vault).unwrap().to_be_issued, XMR / 4);
}

#[test]
fn deposit_requests_need_collateral_and_a_fresh_price() {
    let mut w = World::new();
    let vault = w.vault;
    // 10,000 units at 150% backs 22.2 XMR at 300 units.
    assert_eq!(
        w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, 23 * XMR, TERMS, 0)),
        Err(Error::InsufficientCollateral)
    );
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, 22 * XMR, TERMS, 0)).unwrap();
    assert_eq!(
        w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)),
        Err(Error::InsufficientCollateral)
    );
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, 1, TERMS, 0)), Err(Error::AmountTooSmall));
    assert_eq!(w.run(ALICE, |b, ctx, _| b.cancel_deposit(ctx, id)), Err(Error::DeadlineNotPassed));
    w.advance(DAY + 1);
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)), Err(Error::StalePrice));
    // A payment made just before the deadline still has time to confirm.
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.cancel_deposit(ctx, id)), Err(Error::DeadlineNotPassed));
    w.advance(6 * 3600);
    let operator_before = w.balance(OPERATOR);
    w.run(WATCHER, |b, ctx, _| b.cancel_deposit(ctx, id)).unwrap();
    // The bond (1% of 22 XMR at 300) goes to the operator.
    assert_eq!(w.balance(OPERATOR) - operator_before, 66_000_000);
    w.set_price(PRICE);
    w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    w.run(OPERATOR, |b, ctx, _| b.set_accepting_deposits(ctx, vault, false)).unwrap();
    assert_eq!(
        w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)),
        Err(Error::NotAcceptingDeposits)
    );
}

#[test]
fn withdrawals_keep_the_secure_ratio() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 10 * XMR);
    // 10 XMR * 300 * 150% = 4,500 units must stay.
    let max = COLLATERAL - 4_500_000_000;
    assert_eq!(
        w.run(OPERATOR, |b, ctx, _| b.withdraw_collateral(ctx, vault, max + 1)),
        Err(Error::InsufficientCollateral)
    );
    assert_eq!(w.run(ALICE, |b, ctx, _| b.withdraw_collateral(ctx, vault, 1)), Err(Error::Unauthorized));
    w.run(OPERATOR, |b, ctx, _| b.withdraw_collateral(ctx, vault, max)).unwrap();
    w.run(OPERATOR, |b, ctx, _| b.add_collateral(ctx, vault, 1)).unwrap();
    w.check_books();
}

#[test]
fn unpaid_redemption_pays_collateral() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, 3 * XMR, addr)), Err(Error::ExceedsIssued));
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.claim_redemption_default(ctx, rid)), Err(Error::DeadlineNotPassed));
    w.advance(DAY + 1);
    w.set_price(PRICE);
    assert_eq!(w.run(ALICE, |b, ctx, _| b.claim_redemption_default(ctx, rid)), Ok(330_000_000));
    assert_eq!(w.bridge.vault(vault).unwrap().to_be_redeemed, 0);
    // The reserve now holds 1 XMR more than the vault owes; the operator may release it.
    let v = w.bridge.vault(vault).unwrap();
    assert_eq!((v.held, v.issued), (2 * XMR, XMR));
    w.check_books();
}

#[test]
fn torsioned_redemption_address_is_refused() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, XMR);
    let (_, mut addr) = w.user_address();
    addr.spend = (decode_point(&addr.spend).unwrap() + EIGHT_TORSION[2]).compress().to_bytes();
    assert_eq!(
        w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)),
        Err(Error::Monero(MoneroError::TorsionedPoint))
    );
}

#[test]
fn theft_is_slashed_and_holders_are_paid_pro_rata() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 4 * XMR);
    let (_, _, ki_bob) = w.deposit(BOB, 6 * XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();

    // The operator sweeps Bob's deposit to a wallet of its own.
    let thief = SimWallet::random(&mut w.rng);
    let theft = SimTxBuilder::new()
        .spend(ki_bob)
        .pay(thief.address(), 3 * XMR)
        .pay(thief.address(), 3 * XMR - 30_000_000)
        .build(&mut w.rng);
    let proof = w.confirm(&theft);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &proof)).unwrap();
    assert_eq!(
        w.run(BOB, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &proof)),
        Err(Error::AlreadyReported)
    );
    // The operator cannot pull collateral out while the report is open.
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.withdraw_collateral(ctx, vault, 1)), Err(Error::OpenChallenge));
    // Nor justify the spend: the outputs pay neither redemptions nor the reserve.
    let claims = [
        OutputClaim { output: w.spend_proof(&theft, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim { output: w.spend_proof(&theft, 1, vault), used_for: OutputUse::Redemption(rid) },
    ];
    assert_eq!(
        w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &theft.evidence, &proof, &claims[..1])),
        Err(Error::OutputsNotCovered)
    );
    assert_eq!(
        w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &theft.evidence, &proof, &claims)),
        Err(Error::Monero(MoneroError::BadPaymentProof))
    );
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &theft.hash)), Err(Error::DeadlineNotPassed));
    w.advance(DAY + 1);
    let watcher = w.balance(WATCHER);
    let reward = w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &theft.hash)).unwrap();
    assert_eq!(reward, COLLATERAL / 20);
    assert_eq!(w.balance(WATCHER) - watcher, reward);
    assert_eq!(w.bridge.challenge(vault, &theft.hash).unwrap().status, ChallengeStatus::Slashed);
    let v = w.bridge.vault(vault).unwrap().clone();
    let l = *v.liquidation().unwrap();
    assert_eq!(l.reason, LiquidationReason::Theft { tx_hash: theft.hash });
    assert_eq!(l.obligations, u128::from(10 * XMR));
    assert_eq!(l.collateral, COLLATERAL - reward);

    // No more deposits or redemptions; holders burn zXMR for collateral.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)), Err(Error::VaultNotActive));
    let share = l.collateral / 10;
    assert_eq!(w.run(BOB, |b, ctx, _| b.redeem_liquidated(ctx, vault, 6 * XMR)), Ok(6 * share));
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 3 * XMR)), Ok(3 * share));
    // Alice's pending redemption is settled at the same rate, without waiting.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.claim_redemption_default(ctx, rid)), Ok(share));
    assert_eq!(w.ledger.supply_of(w.market), 0);
    let left = w.run(BOB, |b, ctx, _| b.sweep_liquidated(ctx, vault)).unwrap();
    assert_eq!(left, l.collateral - 10 * share);
    // The rounding left goes to whoever proved the theft.
    assert_eq!(w.balance(WATCHER) - watcher, reward + left);
    w.check_books();
}

/// A thief is no longer approved, and approving it again is the curator's: a new vault of it takes no
/// deposit. An operator that closes its vault or leaves keeps its approval.
#[test]
fn a_slashed_operator_loses_its_approval_but_one_that_closes_keeps_it() {
    let mut w = World::new();
    let (vault, market) = (w.vault, w.market);
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    // An approval of it waiting on the timelock is dropped too.
    let again = w
        .run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::ApproveOperator { operator: acct(OPERATOR) }))
        .unwrap();
    let thief = SimWallet::random(&mut w.rng);
    let theft =
        SimTxBuilder::new().spend(ki).pay(thief.address(), 2 * XMR - 30_000_000).fee(30_000_000).build(&mut w.rng);
    let proof = w.confirm(&theft);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &proof)).unwrap();
    assert!(w.bridge.market(market).unwrap().approvals.contains(&acct(OPERATOR)));
    w.advance(DAY + 1);
    w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &theft.hash)).unwrap();
    let m = w.bridge.market(market).unwrap();
    assert!(!m.approvals.contains(&acct(OPERATOR)));
    assert!(!m.pending.contains_key(&again));
    // Another operator's approval is not touched.
    assert!(m.approvals.contains(&acct(OPERATOR2)));
    // After the sweep, a new vault of the thief waits for the curator and takes no deposit.
    w.set_price(PRICE);
    w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 2 * XMR)).unwrap();
    w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)).unwrap();
    let (wallet, address) = w.user_address();
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR)).as_bytes(), &mut w.rng);
    let fresh =
        w.run(OPERATOR, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, TERMS)).unwrap();
    assert!(w.bridge.waiting_for_approval(fresh));
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, fresh, XMR, TERMS, 0)), Err(Error::NotApproved));
    w.check_books();

    // Closing a vault keeps the approval.
    let mut w = World::new();
    let (vault, market) = (w.vault, w.market);
    w.run(OPERATOR, |b, ctx, _| b.close_vault(ctx, vault)).unwrap();
    assert!(w.bridge.market(market).unwrap().approvals.contains(&acct(OPERATOR)));
}

#[test]
fn a_reported_legitimate_spend_is_justified() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
    let spend = SimTxBuilder::new()
        .spend(ki)
        .pay(w.reserve_wallet.address(), XMR - 30_000_000)
        .pay(addr, XMR)
        .additional_keys()
        .build(&mut w.rng);
    let proof = w.confirm(&spend);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &spend.evidence, &proof)).unwrap();
    w.advance(DAY + 1);
    // Late, but before anyone slashes: the evidence still settles it.
    let (cki, ckp) = w.reserve_wallet.key_image_proof(&spend, 0, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&spend, 1, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: w.spend_proof(&spend, 0, vault),
            used_for: OutputUse::Change { key_image: cki, proof: ckp },
        },
    ];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)).unwrap();
    assert_eq!(w.bridge.challenge(vault, &spend.hash).unwrap().status, ChallengeStatus::Justified);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.slash(ctx, vault, &spend.hash)), Err(Error::WrongStatus));
    assert_eq!(w.bridge.vault(vault).unwrap().open_challenges, 0);
    assert!(matches!(w.bridge.vault(vault).unwrap().status, VaultStatus::Active));
}

#[test]
fn spend_justification_rules() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
    let change_to = w.reserve_wallet.address();

    // Fee above the bound.
    let spend = SimTxBuilder::new().spend(ki).pay(addr, XMR).pay(change_to, XMR / 2).fee(XMR / 2).build(&mut w.rng);
    let proof = w.confirm(&spend);
    let (cki, ckp) = w.reserve_wallet.key_image_proof(&spend, 1, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: w.spend_proof(&spend, 1, vault),
            used_for: OutputUse::Change { key_image: cki, proof: ckp },
        },
    ];
    assert_eq!(
        w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)),
        Err(Error::FeeTooHigh)
    );

    // Underpaying the redemption.
    let spend = SimTxBuilder::new().spend(ki).pay(addr, XMR - 1).pay(change_to, XMR - 30_000_000).build(&mut w.rng);
    let proof = w.confirm(&spend);
    let (cki, ckp) = w.reserve_wallet.key_image_proof(&spend, 1, &mut w.rng);
    let mut claims = [
        OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: w.spend_proof(&spend, 1, vault),
            used_for: OutputUse::Change { key_image: cki, proof: ckp },
        },
    ];
    assert_eq!(
        w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)),
        Err(Error::WrongAmount)
    );
    // Claiming one output twice.
    let spend = SimTxBuilder::new().spend(ki).pay(addr, XMR).pay(change_to, XMR - 30_000_000).build(&mut w.rng);
    let proof = w.confirm(&spend);
    let (cki, ckp) = w.reserve_wallet.key_image_proof(&spend, 1, &mut w.rng);
    claims = [
        OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: w.spend_proof(&spend, 0, vault),
            used_for: OutputUse::Change { key_image: cki, proof: ckp },
        },
    ];
    assert_eq!(
        w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)),
        Err(Error::DuplicateClaim)
    );
}

#[test]
fn redemption_paid_from_outside_the_vault() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
    let other = SimWallet::random(&mut w.rng);
    let pay = SimTxBuilder::new()
        .spend(random_key_image(&mut w.rng))
        .pay(addr, XMR)
        .pay(other.address(), 5 * XMR)
        .build(&mut w.rng);
    let proof = w.confirm(&pay);
    let claims = [OutputClaim { output: w.spend_proof(&pay, 0, vault), used_for: OutputUse::Redemption(rid) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &pay.evidence, &proof, &claims)).unwrap();
    assert!(matches!(w.bridge.redemption(rid).unwrap().status, RedemptionStatus::Paid { .. }));
    // The reserve still holds its 2 XMR, against 1 XMR issued. Its only output
    // cannot be released, as that would leave nothing behind the 1 XMR.
    assert_eq!(w.bridge.vault(vault).unwrap().held, 2 * XMR);
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.release_output(ctx, &ki)), Err(Error::WouldUnderback));
}

#[test]
fn surplus_and_release() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, XMR);
    // The operator adds 1 XMR of its own to the reserve.
    let tx = w.pay_vault(XMR);
    let proof = w.confirm(&tx);
    let (ski, skp) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    let out = tx.prove_output(0, &zxmr_core::surplus_message(&w.vault_domain(vault), vault), &mut w.rng);
    assert_eq!(
        w.run(ALICE, |b, ctx, chain| b.register_surplus_output(
            ctx,
            vault,
            chain,
            &tx.evidence,
            &proof,
            &out,
            &ski,
            &skp
        )),
        Err(Error::Unauthorized)
    );
    w.run(OPERATOR, |b, ctx, chain| {
        b.register_surplus_output(ctx, vault, chain, &tx.evidence, &proof, &out, &ski, &skp)
    })
    .unwrap();
    assert_eq!(w.bridge.vault(vault).unwrap().held, 2 * XMR);
    // Either output may be released, but not both.
    w.run(OPERATOR, |b, ctx, _| b.release_output(ctx, &ki)).unwrap();
    assert_eq!(w.run(OPERATOR, |b, ctx, _| b.release_output(ctx, &ski)), Err(Error::WouldUnderback));
    assert_eq!(w.bridge.registered_output(&ki).unwrap().status, OutputStatus::Released);
    // A released output's spend cannot be reported.
    let spend = SimTxBuilder::new()
        .spend(ki)
        .pay(SimWallet::random(&mut w.rng).address(), XMR / 2)
        .pay(SimWallet::random(&mut w.rng).address(), XMR / 3)
        .build(&mut w.rng);
    let proof = w.confirm(&spend);
    assert_eq!(
        w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &spend.evidence, &proof)),
        Err(Error::NoRegisteredInputs)
    );
}

#[test]
fn price_drop_liquidates() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 20 * XMR);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.flag_undercollateralized(ctx, vault)), Ok(false));
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.liquidate_undercollateralized(ctx, vault)), Err(Error::NotFlagged));
    // 10,000 units / 20 XMR = 500 per XMR; at 120% the line is 416.67.
    w.set_price(417_000_000);
    assert!(w.bridge.is_undercollateralized(vault, w.now).unwrap());
    w.liquidate(vault, 417_000_000).unwrap();
    w.await_payouts();
    // Pro rata would be 500 per XMR; holders get at most the price plus 10%.
    let share = 458_700_000;
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, XMR)), Ok(share));
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)), Err(Error::ObligationsOutstanding));
    w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 19 * XMR)).unwrap();
    // The operator gets back what holders did not need.
    let before = w.balance(OPERATOR);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.sweep_liquidated(ctx, vault)), Ok(COLLATERAL - 20 * share));
    assert_eq!(w.balance(OPERATOR) - before, COLLATERAL - 20 * share);
    w.check_books();
}

#[test]
fn liquidation_settles_pending_deposits_at_the_same_rate() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 10 * XMR);
    let id = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, 10 * XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(10 * XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)).unwrap();
    w.set_price(450_000_000);
    w.liquidate(vault, 450_000_000).unwrap();
    w.await_payouts();
    // Bob need not wait for the key image deadline. Both are paid 450 + 10% per XMR.
    assert_eq!(w.run(BOB, |b, ctx, _| b.claim_deposit_default(ctx, id)), Ok(4_950_000_000));
    assert_eq!(w.run(ALICE, |b, ctx, _| b.redeem_liquidated(ctx, vault, 10 * XMR)), Ok(4_950_000_000));
    w.check_books();
}

#[test]
fn state_round_trips_through_borsh() {
    let mut w = World::new();
    w.deposit(ALICE, XMR);
    let bytes = borsh::to_vec(&w.bridge).unwrap();
    let back: zxmr_core::Bridge = borsh::from_slice(&bytes).unwrap();
    assert_eq!(borsh::to_vec(&back).unwrap(), bytes);
}

#[test]
fn overpaying_a_sybil_redemption_does_not_launder_a_theft() {
    // The operator opens a tiny redemption to itself and tries to pass the whole reserve through it.
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, sybil) = w.user_address();
    w.ledger.zxmr.insert((w.market, acct(OPERATOR)), 0);
    let (_, _, _) = w.deposit(OPERATOR, XMR / 1000);
    let rid = w.run(OPERATOR, |b, ctx, _| b.request_redemption(ctx, vault, XMR / 1000, sybil)).unwrap();
    let theft = SimTxBuilder::new()
        .spend(ki)
        .pay(sybil, 2 * XMR - 30_001_000)
        .pay(w.reserve_wallet.address(), 1_000)
        .build(&mut w.rng);
    let proof = w.confirm(&theft);
    let (cki, ckp) = w.reserve_wallet.key_image_proof(&theft, 1, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&theft, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: w.spend_proof(&theft, 1, vault),
            used_for: OutputUse::Change { key_image: cki, proof: ckp },
        },
    ];
    assert_eq!(
        w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &theft.evidence, &proof, &claims)),
        Err(Error::WrongAmount)
    );
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &theft.evidence, &proof)).unwrap();
}

#[test]
fn only_the_operator_justifies() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    let r1 = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR / 2, addr)).unwrap();
    let r2 = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR / 2, addr)).unwrap();
    // Paid from outside the reserve in one transaction.
    let pay =
        SimTxBuilder::new().spend(random_key_image(&mut w.rng)).pay(addr, XMR / 2).pay(addr, XMR / 2).build(&mut w.rng);
    let proof = w.confirm(&pay);
    let claims = [
        OutputClaim { output: w.spend_proof(&pay, 0, vault), used_for: OutputUse::Redemption(r1) },
        OutputClaim { output: w.spend_proof(&pay, 1, vault), used_for: OutputUse::Redemption(r2) },
    ];
    // A griefer submitting a partial justification first is refused.
    assert_eq!(
        w.run(ALICE, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &pay.evidence, &proof, &claims[..1])),
        Err(Error::Unauthorized)
    );
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &pay.evidence, &proof, &claims)).unwrap();
    assert!(matches!(w.bridge.redemption(r2).unwrap().status, RedemptionStatus::Paid { index: 1, .. }));
}

#[test]
fn a_late_payment_still_justifies_its_spend() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
    w.advance(DAY + 1);
    w.set_price(PRICE);
    w.run(ALICE, |b, ctx, _| b.claim_redemption_default(ctx, rid)).unwrap();
    // The operator's payment lands after the default; the spend is still legitimate.
    let spend = SimTxBuilder::new()
        .spend(ki)
        .pay(addr, XMR)
        .pay(w.reserve_wallet.address(), XMR - 30_000_000)
        .build(&mut w.rng);
    let proof = w.confirm(&spend);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &spend.evidence, &proof)).unwrap();
    let (cki, ckp) = w.reserve_wallet.key_image_proof(&spend, 1, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: w.spend_proof(&spend, 1, vault),
            used_for: OutputUse::Change { key_image: cki, proof: ckp },
        },
    ];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)).unwrap();
    assert!(matches!(w.bridge.redemption(rid).unwrap().status, RedemptionStatus::LateSettled { .. }));
    assert_eq!(w.bridge.challenge(vault, &spend.hash).unwrap().status, ChallengeStatus::Justified);
    w.check_books();
}

#[test]
fn a_released_input_does_not_block_justification() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, XMR);
    let tx = w.pay_vault(XMR);
    let proof = w.confirm(&tx);
    let (ski, skp) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    let out = tx.prove_output(0, &zxmr_core::surplus_message(&w.vault_domain(vault), vault), &mut w.rng);
    w.run(OPERATOR, |b, ctx, chain| {
        b.register_surplus_output(ctx, vault, chain, &tx.evidence, &proof, &out, &ski, &skp)
    })
    .unwrap();
    w.run(OPERATOR, |b, ctx, _| b.release_output(ctx, &ski)).unwrap();
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
    // The wallet picks both the live and the released output.
    let spend = SimTxBuilder::new()
        .spend(ki)
        .spend(ski)
        .pay(addr, XMR)
        .pay(w.reserve_wallet.address(), XMR - 30_000_000)
        .build(&mut w.rng);
    let proof = w.confirm(&spend);
    let (cki, ckp) = w.reserve_wallet.key_image_proof(&spend, 1, &mut w.rng);
    let claims = [
        OutputClaim { output: w.spend_proof(&spend, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: w.spend_proof(&spend, 1, vault),
            used_for: OutputUse::Change { key_image: cki, proof: ckp },
        },
    ];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &spend.evidence, &proof, &claims)).unwrap();
}

#[test]
fn one_theft_from_two_vaults_is_reported_against_both() {
    let mut w = World::new();
    let v1 = w.vault;
    let (v2, wallet2) = w.second_vault();
    let (_, _, ki1) = w.deposit(ALICE, XMR);
    let (_, _, ki2) = w.deposit_at(v2, &wallet2, BOB, XMR);
    let thief = SimWallet::random(&mut w.rng).address();
    let theft =
        SimTxBuilder::new().spend(ki1).spend(ki2).pay(thief, XMR).pay(thief, XMR - 30_000_000).build(&mut w.rng);
    let proof = w.confirm(&theft);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, v1, chain, &theft.evidence, &proof)).unwrap();
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, v2, chain, &theft.evidence, &proof)).unwrap();
    w.advance(DAY + 1);
    w.run(WATCHER, |b, ctx, _| b.slash(ctx, v1, &theft.hash)).unwrap();
    w.run(WATCHER, |b, ctx, _| b.slash(ctx, v2, &theft.hash)).unwrap();
    assert!(w.bridge.vault(v1).unwrap().liquidation().is_some());
    assert!(w.bridge.vault(v2).unwrap().liquidation().is_some());
    w.check_books();
}

#[test]
fn an_output_spent_by_a_deposit_cannot_be_registered_later() {
    // The operator spends a pending deposit output back to the reserve and has
    // the change proven as a second deposit, then tries to register the first.
    let mut w = World::new();
    let vault = w.vault;
    let d1 = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx1 = w.pay_vault(XMR);
    let proof1 = w.confirm(&tx1);
    let out1 = w.deposit_proof(&tx1, 0, d1);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, d1, chain, &tx1.evidence, &proof1, &out1)).unwrap();
    let (ki1, kp1) = w.reserve_wallet.key_image_proof(&tx1, 0, &mut w.rng);

    let d2 = w.run(BOB, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx2 = SimTxBuilder::new()
        .spend(ki1)
        .pay(w.reserve_wallet.address(), XMR - 30_000_000)
        .pay(SimWallet::random(&mut w.rng).address(), 1)
        .build(&mut w.rng);
    let proof2 = w.confirm(&tx2);
    let out2 = w.deposit_proof(&tx2, 0, d2);
    w.run(BOB, |b, ctx, chain| b.prove_deposit(ctx, d2, chain, &tx2.evidence, &proof2, &out2)).unwrap();
    assert_eq!(
        w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, d1, &ki1, &kp1)),
        Err(Error::KeyImageSpent)
    );
}

#[test]
fn redemptions_cannot_pay_a_vault() {
    let mut w = World::new();
    let vault = w.vault;
    w.deposit(ALICE, XMR);
    let addr = w.reserve_wallet.address();
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)), Err(Error::ReserveAddress));
}

#[test]
fn params_are_bounded() {
    let mut w = World::new();
    let market = w.market;
    let propose = |w: &mut World, who: u8, p: &zxmr_core::MarketParams| {
        let change = Change::SetParams(p.clone());
        w.run(who, |b, ctx, _| b.propose(ctx, market, change))
    };
    // Only bounds that keep the arithmetic sound.
    let mut p = w.params();
    p.reporter_reward_bps = 10_001;
    assert_eq!(propose(&mut w, CURATOR, &p), Err(Error::InvalidParams));
    p.reporter_reward_bps = 500;
    p.redemption_period = u64::MAX;
    assert_eq!(propose(&mut w, CURATOR, &p), Err(Error::InvalidParams));
    p.redemption_period = DAY;
    p.curator_fee_bps = p.max_bond_bps + 1;
    assert_eq!(propose(&mut w, CURATOR, &p), Err(Error::InvalidParams));
    p.curator_fee_bps = 0;
    p.min_amount = 0;
    assert_eq!(propose(&mut w, CURATOR, &p), Err(Error::InvalidParams));
    p.min_amount = 1;
    // No policy: one confirmation, the least timelock a holder can leave in
    // and a 50% penalty are the curator's to choose, and holders' to judge.
    p.min_confirmations = 1;
    p.timelock = p.redemption_period + p.justification_period;
    p.penalty_bps = 5_000;
    assert_eq!(propose(&mut w, ALICE, &p), Err(Error::Unauthorized));
    let id = propose(&mut w, CURATOR, &p).unwrap();
    // Not before the old timelock has passed.
    w.advance(3 * DAY - 1);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)), Err(Error::TimelockNotPassed));
    w.advance(1);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)).unwrap();
    assert_eq!(w.params(), p);
    // After the new timelock, the next change applies.
    let mut q = p.clone();
    q.min_confirmations = 2;
    let next = propose(&mut w, CURATOR, &q).unwrap();
    w.advance(p.timelock);
    w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, next)).unwrap();
    assert_eq!(w.params().min_confirmations, 2);
    assert_eq!(w.run(WATCHER, |b, ctx, _| b.execute(ctx, market, id)), Err(Error::UnknownChange));
    // Collateral ratios must be ordered.
    let mut bad = spec(30, FEED);
    bad.liquidation_ratio_bps = bad.secure_ratio_bps + 1;
    assert_eq!(
        w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::ListCollateral(bad))),
        Err(Error::InvalidParams)
    );
}

/// A 2% bond, of which 0.5% is the operator's fee.
const FEE_TERMS: DepositTerms = DepositTerms { bond_bps: 200, operator_fee_bps: 50 };

#[test]
fn the_operator_fee_is_kept_from_the_bond() {
    let mut w = World::new();
    let vault = w.vault;
    w.run(OPERATOR, |b, ctx, _| b.set_deposit_terms(ctx, vault, FEE_TERMS)).unwrap();
    // A depositor who saw the old terms is refused rather than charged.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)), Err(Error::TermsChanged));
    let alice = w.balance(ALICE);
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, FEE_TERMS, 0)).unwrap();
    // 1 XMR is worth 300 units: a 6-unit bond, of which 1.5 is the fee.
    assert_eq!(alice - w.balance(ALICE), 6_000_000);
    // New terms do not touch a deposit already requested.
    w.run(OPERATOR, |b, ctx, _| {
        b.set_deposit_terms(ctx, vault, DepositTerms { bond_bps: 1_000, operator_fee_bps: 1_000 })
    })
    .unwrap();
    let tx = w.pay_vault(XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)).unwrap();
    assert_eq!(alice - w.balance(ALICE), 1_500_000);
    w.check_books();
    let operator = w.balance(OPERATOR);
    let (ki, kp) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, id, &ki, &kp)).unwrap();
    assert_eq!(w.balance(OPERATOR) - operator, 1_500_000);
    assert_eq!(w.zxmr(ALICE), XMR);
    assert!(matches!(w.bridge.deposit(id).unwrap().status, DepositStatus::Minted { fee: 1_500_000, .. }));
    // The fee came out of the bond, not the vault's collateral.
    assert_eq!(w.bridge.vault(vault).unwrap().collateral, COLLATERAL);
    w.check_books();
}

#[test]
fn an_underpayment_pays_a_proportional_fee() {
    let mut w = World::new();
    let vault = w.vault;
    w.run(OPERATOR, |b, ctx, _| b.set_deposit_terms(ctx, vault, FEE_TERMS)).unwrap();
    let alice = w.balance(ALICE);
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, 2 * XMR, FEE_TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)).unwrap();
    // Half the request was paid, so half the 3-unit fee is due, and half
    // the 12-unit bond is kept for the capacity held and not used.
    assert_eq!(alice - w.balance(ALICE), 1_500_000 + 6_000_000);
    let operator = w.balance(OPERATOR);
    let (ki, kp) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);
    w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, id, &ki, &kp)).unwrap();
    assert_eq!(w.balance(OPERATOR) - operator, 1_500_000);
    w.check_books();
}

#[test]
fn a_silent_operator_earns_no_fee() {
    let mut w = World::new();
    let vault = w.vault;
    w.run(OPERATOR, |b, ctx, _| b.set_deposit_terms(ctx, vault, FEE_TERMS)).unwrap();
    let alice = w.balance(ALICE);
    let operator = w.balance(OPERATOR);
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, FEE_TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR);
    let proof = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &proof, &out)).unwrap();
    w.advance(DAY + 1);
    w.set_price(PRICE);
    let paid = w.run(WATCHER, |b, ctx, _| b.claim_deposit_default(ctx, id)).unwrap();
    // The whole bond is back, plus the default payout.
    assert_eq!(w.balance(ALICE) - alice, paid);
    assert_eq!(w.balance(OPERATOR), operator);
    w.check_books();
}

#[test]
fn an_unpaid_request_forfeits_the_whole_bond() {
    let mut w = World::new();
    let vault = w.vault;
    w.run(OPERATOR, |b, ctx, _| b.set_deposit_terms(ctx, vault, FEE_TERMS)).unwrap();
    let operator = w.balance(OPERATOR);
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, FEE_TERMS, 0)).unwrap();
    let p = w.params();
    w.advance(p.deposit_period + p.payment_grace + 1);
    w.run(WATCHER, |b, ctx, _| b.cancel_deposit(ctx, id)).unwrap();
    assert_eq!(w.balance(OPERATOR) - operator, 6_000_000);
    w.check_books();
}

#[test]
fn deposit_terms_are_bounded_and_set_by_the_operator() {
    let mut w = World::new();
    let vault = w.vault;
    let set = |w: &mut World, who: u8, bond_bps: u32, operator_fee_bps: u32| {
        w.run(who, |b, ctx, _| b.set_deposit_terms(ctx, vault, DepositTerms { bond_bps, operator_fee_bps }))
    };
    assert_eq!(set(&mut w, OPERATOR, 100, 101), Err(Error::InvalidTerms));
    assert_eq!(set(&mut w, OPERATOR, 1_001, 0), Err(Error::InvalidTerms));
    assert_eq!(set(&mut w, ALICE, 100, 50), Err(Error::Unauthorized));
    set(&mut w, OPERATOR, 1_000, 1_000).unwrap();
    set(&mut w, OPERATOR, 0, 0).unwrap();
    let (op2_wallet, address) = w.user_address();
    let market = w.market;
    let terms = DepositTerms { bond_bps: 10, operator_fee_bps: 20 };
    let sig = op2_wallet.sign(reserve_message(&w.domain(market), &acct(OPERATOR2)).as_bytes(), &mut w.rng);
    assert_eq!(
        w.run(OPERATOR2, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, terms)),
        Err(Error::InvalidTerms)
    );
    // If the curator lowers the most a bond may be, terms above it take no
    // deposits until changed.
    set(&mut w, OPERATOR, 500, 100).unwrap();
    let mut p = w.params();
    p.max_bond_bps = 200;
    w.timelocked(Change::SetParams(p));
    let terms = DepositTerms { bond_bps: 500, operator_fee_bps: 100 };
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, terms, 0)), Err(Error::InvalidTerms));
    set(&mut w, OPERATOR, 200, 100).unwrap();
    w.run(ALICE, |b, ctx, _| {
        b.request_deposit(ctx, vault, XMR, DepositTerms { bond_bps: 200, operator_fee_bps: 100 }, 0)
    })
    .unwrap();
}
