//! The bridge against a real Monero node and real wallets (regtest).
//!
//! These tests check what the synthetic ones cannot: that a stock
//! `monero-wallet-rpc` produces proofs the bridge accepts (`get_tx_key` for
//! payments, `export_key_images` for key images), in the transaction shapes
//! wallet2 actually builds, and that the light client hashes real blocks.
//!
//! They need `monerod` and `monero-wallet-rpc` on `PATH` and take about a
//! minute, so they are ignored by default:
//!
//! ```sh
//! cargo test -p zxmr-core --test regtest -- --ignored
//! ```

mod common;
mod node;

use common::{
    acct, clock, feed_data, reserve_message, source, spec, ALICE, CAP, CURATOR, FEED, FEED_PROGRAM, OPERATOR, PRICE,
    STAKE, TERMS, TOKEN, WATCHER, XMR,
};
use monero_lightclient::{
    block::InclusionProof,
    chain::HeaderChain,
    key_image::KeyImageProof,
    keys::{Address, Network},
    message::MessageSignature,
    payment::{message, verify_payment, OutputProof},
    tx::{Tx, TxEvidence},
    Error as MoneroError, Hash,
};
use node::{Regtest, Wallet};
use rand::{rngs::StdRng, SeedableRng};
use zxmr_core::{
    deposit_message, ledger::Ledger, spend_message, Bridge, ChallengeStatus, Change, Context, DepositStatus, Effect,
    Error, MarketParams, Outcome, OutputClaim, OutputStatus, OutputUse, RedemptionStatus,
};

fn address(s: &str) -> Address {
    // Regtest uses mainnet address prefixes.
    Address::parse(Network::Mainnet, s).unwrap()
}

/// The index of the output of `tx` that pays `to`, with its proof for `msg`,
/// built from the transaction key the way an operator's tooling would.
fn prove_payment(tx: &Tx, tx_key: &[u8], to: &Address, msg: &Hash, rng: &mut StdRng) -> Option<OutputProof> {
    (0..tx.outputs.len() as u32).find_map(|i| {
        let proof = OutputProof::prove_from_tx_key(tx, i, tx_key, to, msg, rng).ok()?;
        verify_payment(tx, &proof, to, msg).ok()?;
        Some(proof)
    })
}

/// The wallet's signed key image for the output with one-time key `key`.
fn key_image_of(wallet: &Wallet, key: &Hash) -> (Hash, KeyImageProof) {
    let (_, ki, _, _) = *wallet.outputs().iter().find(|o| o.0 == *key).expect("wallet owns the output");
    let (_, sig) = *wallet.signed_key_images().iter().find(|s| s.0 == ki).expect("exported");
    (ki, KeyImageProof::from_bytes(&sig))
}

struct Harness {
    bridge: Bridge,
    ledger: Ledger,
    chain: HeaderChain,
    now: u64,
}

impl Harness {
    fn run<T>(
        &mut self,
        who: u8,
        f: impl FnOnce(&mut Bridge, &Context, &HeaderChain) -> Result<Outcome<T>, Error>,
    ) -> Result<(T, Vec<Effect>), Error> {
        let ctx = Context { caller: acct(who), now: self.now };
        self.bridge.set_clock(Some(clock(&self.chain, self.now, &Default::default())));
        let before = borsh::to_vec(&self.bridge).unwrap();
        match f(&mut self.bridge, &ctx, &self.chain) {
            Ok(out) => {
                self.ledger.apply(&out.effects).expect("effects executable");
                Ok((out.value, out.effects))
            }
            Err(e) => {
                assert_eq!(borsh::to_vec(&self.bridge).unwrap(), before, "refused {e:?} but changed state");
                Err(e)
            }
        }
    }
}

#[test]
#[ignore = "needs monerod and monero-wallet-rpc; run with --ignored"]
fn bridge_round_trip_with_real_wallets() {
    let mut rng = StdRng::seed_from_u64(7);
    let mut node = Regtest::start("bridge");
    let user = node.wallet("user");
    let reserve = node.wallet("reserve");
    let miner = node.wallet("miner");
    // Enough blocks for a light-client checkpoint; the user's coinbase unlocks after 60.
    node.mine(100, &user.address);
    node.mine(700, &miner.address);

    let mut params = MarketParams::with_defaults(1);
    params.min_confirmations = 10;
    let timelock = params.timelock;
    let mut ledger = Ledger::default();
    for who in [CURATOR, OPERATOR, ALICE] {
        ledger.collateral.insert((acct(TOKEN), acct(who)), 1_000_000 * 1_000_000);
    }
    let mut h = Harness { bridge: Bridge::new(), ledger, chain: node.light_client(), now: 1_000_000 };
    let (market, _) =
        h.run(CURATOR, |b, ctx, c| b.open_market(ctx, source(c), params, vec![spec(TOKEN, FEED)], 0, STAKE)).unwrap();
    let approve = Change::ApproveOperator { operator: acct(OPERATOR), cap: CAP };
    let (change, _) = h.run(CURATOR, |b, ctx, _| b.propose(ctx, market, approve)).unwrap();
    h.now += timelock;
    h.run(WATCHER, |b, ctx, _| b.execute(ctx, market, change)).unwrap();
    h.bridge.put_feed(acct(FEED_PROGRAM), acct(FEED), feed_data(acct(TOKEN), PRICE, h.now));
    let reserve_address = address(&reserve.address);
    // The reserve wallet proves it owns the address with the wallet RPC's `sign`.
    let domain = h.bridge.market(market).unwrap().domain;
    let message = reserve_message(&domain, &acct(OPERATOR));
    let ownership = MessageSignature::parse(&reserve.sign(&message)).unwrap();
    let stranger = MessageSignature::parse(&user.sign(&message)).unwrap();
    assert_eq!(
        h.run(OPERATOR, |b, ctx, _| {
            b.register_vault(ctx, market, 0, reserve_address, &stranger, 10_000 * 1_000_000, TERMS)
        })
        .err(),
        Some(Error::Monero(MoneroError::BadSignature))
    );
    let (vault_id, _) = h
        .run(OPERATOR, |b, ctx, _| {
            b.register_vault(ctx, market, 0, reserve_address, &ownership, 10_000 * 1_000_000, TERMS)
        })
        .unwrap();

    // Deposit: reserve, pay from a stock wallet, prove with its tx key.
    let amount = 3 * XMR / 2;
    let (deposit, _) = h.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault_id, amount, TERMS, 0)).unwrap();
    let (tx_hash, tx_key) = user.transfer(&[(&reserve.address, amount)]);
    // 10 confirmations for the bridge, and the wallet's 10-block spendable age.
    node.mine(12, &miner.address);
    node.sync(&mut h.chain);

    let (bytes, height) = node.tx(&tx_hash);
    let evidence = TxEvidence::from_full_tx(&bytes).unwrap();
    let tx = evidence.parse().unwrap();
    assert_eq!(hex::encode(tx.hash), tx_hash);
    let (block, _) = node.block(height);
    let inclusion = InclusionProof::from_block(&block, &tx.hash).unwrap();
    let out = prove_payment(&tx, &tx_key, &reserve_address, &deposit_message(&domain, deposit), &mut rng)
        .expect("pays the reserve");
    // A proof made for another deposit does not carry over.
    let stolen = OutputProof::prove_from_tx_key(
        &tx,
        out.index,
        &tx_key,
        &reserve_address,
        &deposit_message(&domain, deposit + 1),
        &mut rng,
    )
    .unwrap();
    assert_eq!(
        h.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, deposit, chain, &evidence, &inclusion, &stolen)).err(),
        Some(Error::Monero(MoneroError::BadPaymentProof))
    );
    let (credit, _) =
        h.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, deposit, chain, &evidence, &inclusion, &out)).unwrap();
    assert_eq!(credit, amount);

    // The operator registers the key image with the wallet's own export.
    let one_time_key = tx.outputs[out.index as usize].key;
    let (ki, ki_proof) = key_image_of(&reserve, &one_time_key);
    let (_, effects) = h.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, deposit, &ki, &ki_proof)).unwrap();
    assert_eq!(effects, vec![Effect::MintZxmr { market, to: acct(ALICE), amount }]);
    assert!(matches!(h.bridge.deposit(deposit).unwrap().status, DepositStatus::Minted { .. }));
    assert_eq!(h.ledger.zxmr_of(market, &acct(ALICE)), amount);

    // Redemption: the reserve wallet pays it, spending the registered output.
    let redeem = XMR / 2;
    let user_address = address(&user.address);
    let (rid, _) = h.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault_id, redeem, user_address)).unwrap();
    let (spend_hash, spend_key) = reserve.transfer(&[(&user.address, redeem)]);
    node.mine(10, &miner.address);
    node.sync(&mut h.chain);
    let (bytes, height) = node.tx(&spend_hash);
    let spend = TxEvidence::from_full_tx(&bytes).unwrap();
    let parsed = spend.parse().unwrap();
    assert!(parsed.key_images.contains(&ki), "the wallet spent the registered output");
    let (block, _) = node.block(height);
    let inclusion = InclusionProof::from_block(&block, &parsed.hash).unwrap();

    // A watcher sees the registered key image spent and reports it.
    h.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault_id, chain, &spend, &inclusion)).unwrap();

    // The operator accounts for every output: the redemption and the change.
    let msg = spend_message(&domain, vault_id, &parsed.hash);
    let mut claims = Vec::new();
    for i in 0..parsed.outputs.len() as u32 {
        if let Ok(p) = OutputProof::prove_from_tx_key(&parsed, i, &spend_key, &user_address, &msg, &mut rng) {
            if verify_payment(&parsed, &p, &user_address, &msg).is_ok() {
                claims.push(OutputClaim { output: p, used_for: OutputUse::Redemption(rid) });
                continue;
            }
        }
        let p = OutputProof::prove_from_tx_key(&parsed, i, &spend_key, &reserve_address, &msg, &mut rng)
            .expect("change to the reserve");
        let (key_image, proof) = key_image_of(&reserve, &parsed.outputs[i as usize].key);
        claims.push(OutputClaim { output: p, used_for: OutputUse::Change { key_image, proof } });
    }
    assert_eq!(claims.len(), parsed.outputs.len());
    assert_eq!(
        h.run(WATCHER, |b, ctx, chain| b.justify_spend(ctx, vault_id, chain, &spend, &inclusion, &claims)).err(),
        Some(Error::Unauthorized)
    );
    h.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault_id, chain, &spend, &inclusion, &claims)).unwrap();

    assert!(matches!(h.bridge.redemption(rid).unwrap().status, RedemptionStatus::Paid { .. }));
    assert_eq!(h.bridge.challenge(vault_id, &parsed.hash).unwrap().status, ChallengeStatus::Justified);
    assert!(matches!(h.bridge.registered_output(&ki).unwrap().status, OutputStatus::Spent { .. }));
    let change: Vec<_> = claims
        .iter()
        .filter_map(|c| match c.used_for {
            OutputUse::Change { key_image, .. } => Some(key_image),
            _ => None,
        })
        .collect();
    assert_eq!(change.len(), 1);
    assert_eq!(h.bridge.registered_output(&change[0]).unwrap().status, OutputStatus::Live);
    let v = h.bridge.vault(vault_id).unwrap();
    assert_eq!(v.held, amount - redeem - parsed.fee);
    assert_eq!(v.issued, amount - redeem);
}

#[test]
#[ignore = "needs monerod and monero-wallet-rpc; run with --ignored"]
fn wallet_proofs_in_every_shape() {
    let mut rng = StdRng::seed_from_u64(8);
    let mut node = Regtest::start("shapes");
    let alice = node.wallet("alice");
    let bob = node.wallet("bob");
    node.mine(80, &alice.address);
    node.mine(20, &bob.address);
    let msg = message(b"test", b"shapes");
    let main = (bob.address.clone(), address(&bob.address));
    let sub = bob.subaddress();
    let sub = (sub.clone(), address(&sub));
    let sub2 = bob.subaddress();
    let sub2 = (sub2.clone(), address(&sub2));
    assert!(sub.1.subaddress && sub2.1.subaddress);
    let all = [&main.1, &sub.1, &sub2.1];
    let view_secret =
        hex::decode(alice.rpc("query_key", serde_json::json!({"key_type": "view_key"}))["key"].as_str().unwrap())
            .unwrap();
    let view_secret =
        curve25519_dalek::Scalar::from_canonical_bytes(view_secret.try_into().unwrap()).expect("canonical");

    // (destinations, whether wallet2 uses additional keys)
    let shapes: [(Vec<(&Dest, u64)>, bool); 3] = [
        // A standard address: one main key.
        (vec![(&main, 1_000_000_000)], false),
        // A single subaddress: main key R = rD, no additional keys.
        (vec![(&sub, 2_000_000_000)], false),
        // Two subaddresses: one additional key per output.
        (vec![(&sub, 3_000_000_000), (&sub2, 4_000_000_000)], true),
    ];
    for (dests, additional) in shapes {
        let to: Vec<(&str, u64)> = dests.iter().map(|((s, _), n)| (s.as_str(), *n)).collect();
        let (tx_hash, tx_key) = alice.transfer(&to);
        node.mine(1, &alice.address);
        let (bytes, _) = node.tx(&tx_hash);
        let tx = TxEvidence::from_full_tx(&bytes).unwrap().parse().unwrap();
        assert_eq!(tx.additional_public_keys.is_some(), additional, "{to:?}");
        assert_eq!(tx_key.len(), 32 * (1 + if additional { tx.outputs.len() } else { 0 }));
        for ((_, addr), amount) in &dests {
            let proof = prove_payment(&tx, &tx_key, addr, &msg, &mut rng).expect("proof for each destination");
            assert_eq!(verify_payment(&tx, &proof, addr, &msg).unwrap().amount, *amount);
            // Bound to its message.
            let other = message(b"test", b"other");
            assert_eq!(verify_payment(&tx, &proof, addr, &other), Err(MoneroError::BadPaymentProof));
        }
        // Alice's change is not Bob's.
        let bobs = (0..tx.outputs.len() as u32).filter(|&i| owns(&tx, &tx_key, i, &all)).count();
        assert_eq!(bobs, dests.len());
        // Alice proves her change with her view key, whatever form R takes:
        // with R = rD her transaction key cannot.
        let change: Vec<u32> = (0..tx.outputs.len() as u32).filter(|&i| !owns(&tx, &tx_key, i, &all)).collect();
        assert_eq!(change.len(), 1, "{to:?}");
        let alice_address = address(&alice.address);
        let proof = OutputProof::prove_received(&tx, change[0], &view_secret, &alice_address, &msg, &mut rng)
            .expect("the change is Alice's");
        verify_payment(&tx, &proof, &alice_address, &msg).unwrap();
        let by_tx_key = OutputProof::prove_from_tx_key(&tx, change[0], &tx_key, &alice_address, &msg, &mut rng);
        assert_eq!(by_tx_key.is_ok(), !dests[0].0 .1.subaddress || additional, "{to:?}");
    }

    // Every key image Bob's wallet exports verifies against its output, and
    // only against its own output.
    let outputs = bob.outputs();
    let signed = bob.signed_key_images();
    assert!(signed.len() >= 4);
    for (ki, sig) in &signed {
        let (key, ..) = outputs.iter().find(|o| o.1 == *ki).unwrap();
        let proof = KeyImageProof::from_bytes(sig);
        proof.verify(key, ki).unwrap();
        let (other, ..) = outputs.iter().find(|o| o.1 != *ki).unwrap();
        assert!(proof.verify(other, ki).is_err());
    }
}

/// An address as the wallet prints it, and parsed.
type Dest = (String, Address);

/// Whether output `i` pays one of `addrs`.
fn owns(tx: &Tx, tx_key: &[u8], i: u32, addrs: &[&Address]) -> bool {
    let mut rng = StdRng::seed_from_u64(i.into());
    let msg = [0; 32];
    addrs.iter().any(|a| OutputProof::prove_from_tx_key(tx, i, tx_key, a, &msg, &mut rng).is_ok())
}
