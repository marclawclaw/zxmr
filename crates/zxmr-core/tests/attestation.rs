//! Markets on different sources of Monero chain state stay apart, headers
//! from the future are refused, a justified spend is undone only on proof of
//! orphaning, and messages are bound to their market, bridge and network.
//!
//! A second `SimChain` under another attestation id stands for a market whose
//! source is unsound or malicious: it attests whatever its curator wants.

mod common;

use common::*;
use monero_lightclient::{
    chain::{BlockStatus, ChainView, FUTURE_TIME_LIMIT, KEEP_HEADERS},
    keys::Network,
    merkle::root_from_branch,
    sim::{random_key_image, SimChain, SimTxBuilder, SimWallet, UncheckedPow},
    Hash,
};
use zxmr_core::{
    deposit_message, market_domain, AttestationChoice, Bridge, ChainSource, Change, Error, Instruction, MarketParams,
    OutputClaim, OutputUse, Program, RedemptionStatus, Returned,
};

const FEE: u64 = 40_000_000;
/// The attacker: curator and operator of its own market.
const EVIL: u8 = BOB;
const EVIL_SOURCE: Hash = [0xee; 32];

/// A market of `EVIL`'s on `chain`, with an approved vault of its own.
/// Returns the vault and its reserve address.
fn evil_market(w: &mut World, chain: &SimChain) -> (u64, monero_lightclient::keys::Address) {
    let (vault, wallet) = market_on(w, EVIL, source(&chain.chain));
    (vault, wallet.address())
}

/// A market of `who`'s trusting `source`, with an approved vault of its own.
/// Returns the vault and its reserve wallet.
fn market_on(w: &mut World, who: u8, source: ChainSource) -> (u64, SimWallet) {
    let params = MarketParams { timelock: 0, min_stake_bps: 0, ..MarketParams::with_defaults(1) };
    let market = w.run(who, |b, ctx, _| b.open_market(ctx, source, params, vec![spec(TOKEN, FEED)], 0, 1));
    let market = market.unwrap();
    let approve = Change::ApproveOperator { operator: acct(who) };
    let change = w.run(who, |b, ctx, _| b.propose(ctx, market, approve)).unwrap();
    w.run(who, |b, ctx, _| b.execute(ctx, market, change)).unwrap();
    w.post(FEED, TOKEN, PRICE);
    let wallet = SimWallet::random(&mut w.rng);
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(who)).as_bytes(), &mut w.rng);
    let address = wallet.address();
    let vault = w.run(who, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, TERMS)).unwrap();
    (vault, wallet)
}

/// The bridge counts the zXMR each attestation backs over all its markets,
/// and a market's exposure cap stops deposits that would take it further,
/// whichever market they are for. Markets on another attestation do not
/// count.
#[test]
fn an_exposure_cap_bounds_what_one_attestation_backs() {
    let mut w = World::new();
    let honest = source(&w.chain.chain);
    let program = honest.program;
    // A careful curator's market on the same attestation: at most 3 XMR on it.
    let capped = ChainSource { exposure_cap: Some(u128::from(3 * XMR)), ..honest };
    let (vault, _) = market_on(&mut w, CURATOR, capped);
    // A market on another attestation.
    let (evil_vault, _) = evil_market(&mut w, &SimChain::new().with_attestation(EVIL_SOURCE));

    w.deposit(ALICE, 2 * XMR);
    assert_eq!(w.bridge.exposure(&program), u128::from(2 * XMR));
    w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, evil_vault, 5 * XMR, TERMS, 0)).unwrap();
    assert_eq!(w.bridge.exposure(&program), u128::from(2 * XMR));
    assert_eq!(w.bridge.exposure(&EVIL_SOURCE), u128::from(5 * XMR));

    // 2 XMR backed by the first market, plus 2 here, is over the cap.
    assert_eq!(w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, 2 * XMR, TERMS, 0)), Err(Error::OverExposure));
    let d = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    assert_eq!(w.bridge.exposure(&program), u128::from(3 * XMR));
    // The uncapped market goes on taking deposits.
    let main = w.vault;
    w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, main, XMR, TERMS, 0)).unwrap();
    assert_eq!(w.bridge.exposure(&program), u128::from(4 * XMR));
    // Freed capacity counts back.
    w.advance(w.params().deposit_period + w.params().payment_grace + 1);
    w.run(ALICE, |b, ctx, _| b.cancel_deposit(ctx, d)).unwrap();
    assert_eq!(w.bridge.exposure(&program), u128::from(3 * XMR));
}

/// One instruction relies on one attestation program: a bridge that has
/// consulted one refuses evidence from a market on another until it settles,
/// so a program checks the state it was given against the one it names.
#[test]
fn a_run_consults_one_attestation() {
    let mut w = World::new();
    let vault = w.vault;
    let (evil_vault, _) = evil_market(&mut w, &SimChain::new().with_attestation(EVIL_SOURCE));
    let rid = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let eid = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, evil_vault, XMR, TERMS, 0)).unwrap();
    w.advance(w.params().deposit_period + w.params().payment_grace + 1);
    let honest = source(&w.chain.chain);
    let mut b = w.bridge.clone();
    let ctx = w.ctx(ALICE);
    b.set_clock(Some(clock(&w.chain.chain, w.now, &Default::default())));
    b.cancel_deposit(&ctx, rid).unwrap();
    assert_eq!(b.consulted(), Some(honest.program));
    assert_eq!(b.cancel_deposit(&ctx, eid).err(), Some(Error::WrongAttestation));
    b.fold();
    b.forget_changes();
    assert_eq!(b.consulted(), None);
}

/// A client learns which attestation an instruction may read from the
/// market it concerns, through its vault, request or handover.
#[test]
fn an_instruction_names_the_attestation_of_its_market() {
    let mut w = World::new();
    let honest = source(&w.chain.chain).program;
    let vault = w.vault;
    let (evil_vault, _) = evil_market(&mut w, &SimChain::new().with_attestation(EVIL_SOURCE));
    let rid = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let eid = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, evil_vault, XMR, TERMS, 0)).unwrap();
    let market = w.bridge.vault(vault).unwrap().market;
    let b = &w.bridge;
    assert_eq!(b.attestation_for(&Instruction::CancelDeposit { deposit: rid }), Some(honest));
    assert_eq!(b.attestation_for(&Instruction::CancelDeposit { deposit: eid }), Some(EVIL_SOURCE));
    assert_eq!(b.attestation_for(&Instruction::Leave { vault: evil_vault }), Some(EVIL_SOURCE));
    assert_eq!(b.attestation_for(&Instruction::Execute { market, change: 0 }), Some(honest));
    assert_eq!(b.attestation_for(&Instruction::Leave { vault: 999 }), None);
    assert_eq!(b.attestation_for(&Instruction::ReleaseOutput { key_image: [0; 32] }), None);
}

/// `EVIL` proves, on its own chain, a "deposit" whose transaction spends
/// `key_image`: input key images carry no signature check in a pruned
/// transaction, so a source that attests anything can show any of them spent.
fn fake_spend_of(w: &mut World, key_image: Hash) -> SimChain {
    let mut chain = SimChain::new().with_attestation(EVIL_SOURCE);
    let (vault, address) = evil_market(w, &chain);
    let dep = w.run(EVIL, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let fake =
        SimTxBuilder::new().spend(key_image).spend(random_key_image(&mut w.rng)).pay(address, XMR).build(&mut w.rng);
    chain.mine(&[fake.hash]);
    chain.mine_empty(29);
    let proof = chain.prove(&fake.hash);
    let out = fake.prove_output(0, &deposit_message(&w.vault_domain(vault), dep), &mut w.rng);
    w.run(EVIL, |b, ctx, _| b.prove_deposit(ctx, dep, &chain.chain, &fake.evidence, &proof, &out)).unwrap();
    assert!(w.bridge.is_spent(&EVIL_SOURCE, &key_image));
    chain
}

/// A redemption paid with change to the reserve, on the honest chain; a
/// market on another source "spends" the change key image first. The honest
/// operator still justifies its spend: what one source attests is never read
/// for a market on another.
#[test]
fn another_sources_spent_key_image_does_not_block_a_justification() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, alice) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, alice)).unwrap();
    let reserve = w.reserve_wallet.address();
    let pay = SimTxBuilder::new().spend(ki).pay(alice, XMR).pay(reserve, XMR - FEE).fee(FEE).build(&mut w.rng);
    let proof = w.confirm(&pay);
    let (kc, kc_proof) = w.reserve_wallet.key_image_proof(&pay, 1, &mut w.rng);

    let evil_chain = fake_spend_of(&mut w, kc);
    let honest = w.chain.chain.attestation();
    assert!(!w.bridge.is_spent(&honest, &kc));

    let claims = [
        OutputClaim { output: w.spend_proof(&pay, 0, vault), used_for: OutputUse::Redemption(rid) },
        OutputClaim {
            output: w.spend_proof(&pay, 1, vault),
            used_for: OutputUse::Change { key_image: kc, proof: kc_proof },
        },
    ];
    // The other source's evidence is refused for this market.
    assert_eq!(
        w.run(OPERATOR, |b, ctx, _| b.justify_spend(ctx, vault, &evil_chain.chain, &pay.evidence, &proof, &claims)),
        Err(Error::WrongAttestation)
    );
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &pay.evidence, &proof, &claims)).unwrap();
    assert!(matches!(w.bridge.redemption(rid).unwrap().status, RedemptionStatus::Paid { .. }));
    assert!(w.bridge.is_spent(&honest, &ki) && !w.bridge.is_spent(&honest, &kc));
    assert_eq!(w.bridge.registered_output(&kc).unwrap().vault, vault);
    w.check_books();
}

/// The same "spend" of an honest deposit's output on another source does not
/// stop its key image from being registered.
#[test]
fn another_sources_spent_key_image_does_not_block_a_deposit() {
    let mut w = World::new();
    let vault = w.vault;
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR);
    let p = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &p, &out)).unwrap();
    let (ki, ki_proof) = w.reserve_wallet.key_image_proof(&tx, 0, &mut w.rng);

    fake_spend_of(&mut w, ki);
    w.run(OPERATOR, |b, ctx, _| b.register_deposit_key_image(ctx, id, &ki, &ki_proof)).unwrap();
    assert_eq!(w.bridge.vault(vault).unwrap().issued, XMR);
    w.check_books();
}

/// A market is on one network: a chain of another, even under the same
/// attestation id, is refused, and so is a program market declared on a
/// network its light client does not follow.
#[test]
fn a_market_uses_only_a_chain_of_its_network() {
    let mut w = World::new();
    let vault = w.vault;
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR);
    let p = w.confirm(&tx);
    let out = w.deposit_proof(&tx, 0, id);
    let mut stagenet = SimChain::on_network(Network::Stagenet).with_attestation(w.chain.chain.attestation());
    stagenet.mine(&[tx.hash]);
    stagenet.mine_empty(29);
    let sp = stagenet.prove(&tx.hash);
    assert_eq!(
        w.run(ALICE, |b, ctx, _| b.prove_deposit(ctx, id, &stagenet.chain, &tx.evidence, &sp, &out)),
        Err(Error::WrongNetwork)
    );
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &p, &out)).unwrap();

    let mut program = Program::new(1);
    let att = w.attestation();
    let ctx = zxmr_core::Context { caller: acct(CURATOR), now: w.now };
    let choice = AttestationChoice { program: [7; 32], ..choice(&att) };
    let open = |network, attestation| Instruction::OpenMarket {
        attestation,
        network,
        params: MarketParams::with_defaults(1),
        collaterals: vec![spec(TOKEN, FEED)],
        stake_index: 0,
        stake: 0,
    };
    let opened = |p: &mut Program, ix, att| p.execute(&ctx, ix, att).map(|o| o.value);
    assert_eq!(opened(&mut program, open(Network::Stagenet, choice), Some(&att)), Err(Error::WrongNetwork));
    // The config must be the one the curator checked, and the attestation's
    // state must be given.
    let other = AttestationChoice { config: [1; 32], ..choice };
    assert_eq!(opened(&mut program, open(Network::Mainnet, other), Some(&att)), Err(Error::WrongAttestation));
    assert_eq!(opened(&mut program, open(Network::Mainnet, choice), None), Err(Error::AttestationMissing));
    let Ok(Returned::Id(market)) = opened(&mut program, open(Network::Mainnet, choice), Some(&att)) else {
        panic!("a market id")
    };
    let source = program.bridge.market(market).unwrap().source;
    assert_eq!((source.network, source.program, source.config), (Network::Mainnet, [7; 32], att.config_hash()));
}

/// Signed and proven messages are bound to the market, the bridge, the
/// network and the attestation: a payment proof made for the same deposit id
/// of a market on another bridge is refused, and an operator's reserve
/// signature names the attestation that will judge the reserve.
#[test]
fn messages_are_bound_to_market_bridge_network_and_attestation() {
    let (a, b) = ([1u8; 32], [2u8; 32]);
    let mainnet = source(&SimChain::new().chain);
    let stagenet = ChainSource { network: Network::Stagenet, ..mainnet };
    let d = market_domain(&a, &mainnet, 1);
    assert_ne!(d, market_domain(&b, &mainnet, 1));
    assert_ne!(d, market_domain(&a, &stagenet, 1));
    assert_ne!(d, market_domain(&a, &mainnet, 2));
    assert_ne!(d, market_domain(&a, &ChainSource { program: [3; 32], ..mainnet }, 1));
    assert_ne!(d, market_domain(&a, &ChainSource { config: [3; 32], ..mainnet }, 1));

    let mut w = World::new();
    let vault = w.vault;
    let mut other = Bridge::new();
    other.set_bridge_id([9; 32]);
    let elsewhere = market_domain(&[9; 32], &w.bridge.market(w.market).unwrap().source, w.market);
    assert_ne!(elsewhere, w.domain(w.market));
    let id = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0)).unwrap();
    let tx = w.pay_vault(XMR);
    let p = w.confirm(&tx);
    let replayed = tx.prove_output(0, &deposit_message(&elsewhere, id), &mut w.rng);
    assert!(w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &p, &replayed)).is_err());
    let out = w.deposit_proof(&tx, 0, id);
    w.run(ALICE, |b, ctx, chain| b.prove_deposit(ctx, id, chain, &tx.evidence, &p, &out)).unwrap();
}

/// The light client refuses a header more than two hours after the caller's
/// clock, as a Monero node does; one already known is accepted again.
#[test]
fn a_header_from_the_future_is_refused() {
    let mut miner = SimChain::new();
    let mut fresh = SimChain::new();
    let tip = miner.chain.tip().hash;
    let ten_years = 10 * 365 * 24 * 3600;
    let block = miner.mine_with(tip, ten_years, &[], &UncheckedPow).unwrap();
    let (header, root, count) = miner.submission(&block);
    let at = miner.chain.tip().timestamp;
    assert_eq!(
        fresh.chain.submit_header_at(&header, &root, count, &UncheckedPow, at - FUTURE_TIME_LIMIT - 1),
        Err(monero_lightclient::Error::TimestampTooLate)
    );
    assert_eq!(fresh.chain.submit_header_at(&header, &root, count, &UncheckedPow, at - FUTURE_TIME_LIMIT), Ok(block));
    // Known now: accepted again whatever the clock.
    assert_eq!(fresh.chain.submit_header_at(&header, &root, count, &UncheckedPow, 0), Ok(block));
}

/// An attestation takes its clock from the time it is given (LEZ time on
/// LEZ), and the bridge cannot be made to skip the stall guard: a deadline
/// needs the market's attestation, whose tip it always checks.
#[test]
fn the_attestation_refuses_future_headers_and_the_bridge_always_guards_stalls() {
    let mut w = World::new();
    let vault = w.vault;
    let mut att = w.attestation();
    let tip = *w.chain.chain.tip();
    let tx = w.pay_vault(XMR);
    let block = w.chain.mine_with(tip.hash, 3 * 3600, &[tx.hash], &UncheckedPow).unwrap();
    let proof = w.chain.prove(&tx.hash);
    let tx_root = root_from_branch(&tx.hash, proof.tx_index, proof.tx_count, &proof.branch).unwrap();
    assert_eq!(
        att.submit_header(&proof.header, &tx_root, proof.tx_count, tip.timestamp),
        Err(monero_lightclient::Error::TimestampTooLate)
    );
    assert_eq!(att.submit_header(&proof.header, &tx_root, proof.tx_count, tip.timestamp + 3600 + 1), Ok(block));

    // A stalled attestation holds deadlines; without it, none runs.
    w.deposit(ALICE, XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
    let mut program = Program::new(1);
    program.bridge = w.bridge.clone();
    let late = att.tip_time() + w.params().max_chain_lag + 1;
    assert!(late > w.now + w.params().redemption_period);
    let claim = Instruction::ClaimRedemptionDefault { redemption: rid };
    let ctx = zxmr_core::Context { caller: acct(ALICE), now: late };
    assert_eq!(program.execute(&ctx, claim.clone(), Some(&att)).map(|o| o.value), Err(Error::ChainBehind));
    assert_eq!(program.execute(&ctx, claim.clone(), None).map(|o| o.value), Err(Error::AttestationMissing));
    // Nor does another attestation's clock do.
    let other = monero_lightclient::attestation::Attestation::from_chain(
        SimChain::on_network(Network::Stagenet).chain,
        monero_lightclient::attestation::PowMode::Unchecked,
        1,
        late,
    );
    assert_eq!(program.execute(&ctx, claim, Some(&other)).map(|o| o.value), Err(Error::WrongAttestation));
}

/// A spend justified in a block that a reorganisation orphaned, and that was
/// then pruned, is still undone by a report of the spend that replaced it:
/// the pruned block leaves a marker that reads as orphaned.
#[test]
fn an_orphaned_then_pruned_justification_is_still_undone() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, 2 * XMR, addr)).unwrap();
    let pay = SimTxBuilder::new().spend(ki).pay(addr, 2 * XMR).fee(FEE).build(&mut w.rng);
    let block = w.chain.mine(&[pay.hash]);
    w.chain.mine_empty(29);
    let proof = w.chain.prove(&pay.hash);
    let claims = [OutputClaim { output: w.spend_proof(&pay, 0, vault), used_for: OutputUse::Redemption(rid) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &pay.evidence, &proof, &claims)).unwrap();

    let own = SimWallet::random(&mut w.rng);
    let steal = SimTxBuilder::new().spend(ki).pay(own.address(), 2 * XMR).fee(FEE).build(&mut w.rng);
    let parent = w.chain.chain.get(&block).unwrap().prev;
    let mut tip = w.chain.mine_on(parent, &[steal.hash]);
    for _ in 0..40 {
        tip = w.chain.mine_on(tip, &[]);
    }
    assert_eq!(w.chain.chain.block_status(&block), BlockStatus::Orphaned);
    // The fork falls past the fork bound; anyone prunes it.
    w.chain.mine_empty(60);
    assert_eq!(w.chain.chain.prune_fork(&[block]), Ok(1));
    assert!(w.chain.chain.get(&block).is_none());
    assert_eq!(w.chain.chain.block_status(&block), BlockStatus::Orphaned);

    let sp = w.chain.prove(&steal.hash);
    w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &steal.evidence, &sp)).unwrap();
    assert!(matches!(w.bridge.redemption(rid).unwrap().status, RedemptionStatus::Pending { .. }));
    w.check_books();
}

/// A justified spend's block that is simply forgotten (pruned from the main
/// chain's index, `KEEP_HEADERS` below the tip) proves no orphaning: a
/// report that would undo it is refused.
#[test]
fn a_forgotten_block_does_not_undo_a_justification() {
    let mut w = World::new();
    let vault = w.vault;
    let (_, _, ki) = w.deposit(ALICE, 2 * XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, 2 * XMR, addr)).unwrap();
    let pay = SimTxBuilder::new().spend(ki).pay(addr, 2 * XMR).fee(FEE).build(&mut w.rng);
    let proof = w.confirm(&pay);
    let block = proof.block(&pay.hash).unwrap().hash;
    let claims = [OutputClaim { output: w.spend_proof(&pay, 0, vault), used_for: OutputUse::Redemption(rid) }];
    w.run(OPERATOR, |b, ctx, chain| b.justify_spend(ctx, vault, chain, &pay.evidence, &proof, &claims)).unwrap();

    w.chain.mine_empty(KEEP_HEADERS);
    // A transaction "spending" the same output again (impossible on Monero;
    // the simulated chain does not check).
    let own = SimWallet::random(&mut w.rng);
    let again = SimTxBuilder::new().spend(ki).pay(own.address(), 2 * XMR).fee(FEE).build(&mut w.rng);
    let ap = w.confirm(&again);
    assert_eq!(w.chain.chain.block_status(&block), BlockStatus::Unknown);
    assert_eq!(
        w.run(WATCHER, |b, ctx, chain| b.report_spend(ctx, vault, chain, &again.evidence, &ap)),
        Err(Error::BlockUnknown)
    );
    assert!(matches!(w.bridge.redemption(rid).unwrap().status, RedemptionStatus::Paid { .. }));
}

/// Parameters must suit the market's source: confirmations below its fork
/// bound, and evidence periods within its header retention.
#[test]
fn parameters_must_suit_the_source() {
    let mut w = World::new();
    let chain_source: ChainSource = source(&w.chain.chain);
    let deep = MarketParams { min_confirmations: chain_source.max_fork_depth, ..MarketParams::with_defaults(1) };
    assert_eq!(deep.validate_for(&chain_source), Err(Error::ConfirmationsPastForkDepth));
    let long = MarketParams { removal_notice: 30 * DAY, ..MarketParams::with_defaults(1) };
    assert_eq!(long.validate_for(&chain_source), Err(Error::PeriodsOutlastEvidence));
    assert_eq!(
        w.run(CURATOR, |b, ctx, c| b.open_market(ctx, source(c), long.clone(), vec![spec(TOKEN, FEED)], 0, STAKE)),
        Err(Error::PeriodsOutlastEvidence)
    );
    let market = w.market;
    assert_eq!(
        w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(deep.clone()))),
        Err(Error::ConfirmationsPastForkDepth)
    );
    assert!(MarketParams::with_defaults(1).validate_for(&chain_source).is_ok());
    assert!(MarketParams::with_defaults(1000)
        .validate_for(&ChainSource::of(&choice(&w.chain.chain), &w.chain.chain, 1000).unwrap())
        .is_ok());
}

/// The market declares a cap per operator: required, and one a deposit can fit under.
#[test]
fn the_cap_per_operator_must_fit_a_deposit() {
    let mut w = World::new();
    let chain_source: ChainSource = source(&w.chain.chain);
    let defaults = MarketParams::with_defaults(1);
    let min = defaults.min_amount;
    let with = |max_per_operator| MarketParams { max_per_operator, ..defaults.clone() };
    assert!(with(min).validate_for(&chain_source).is_ok());
    assert!(with(u64::MAX).validate_for(&chain_source).is_ok());
    assert_eq!(with(0).validate_for(&chain_source), Err(Error::InvalidParams));
    assert_eq!(with(min - 1).validate_for(&chain_source), Err(Error::InvalidParams));
    // Refused when a market opens, and when a change would set it.
    assert_eq!(
        w.run(BOB, |b, ctx, c| b.open_market(ctx, source(c), with(0), vec![spec(TOKEN, FEED)], 0, 0)),
        Err(Error::InvalidParams)
    );
    let market = w.market;
    assert_eq!(
        w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(with(min - 1)))),
        Err(Error::InvalidParams)
    );
    // A minimum amount above the cap is refused too.
    let raised = MarketParams { min_amount: w.params().max_per_operator + 1, ..w.params() };
    assert_eq!(
        w.run(CURATOR, |b, ctx, _| b.propose(ctx, market, Change::SetParams(raised))),
        Err(Error::InvalidParams)
    );
}

/// A market may name an attestation that checks proofs of work by fraud
/// proofs. (One that does not check them is refused unless the bridge is
/// built with `devnet`, as these tests are, so they cannot show it.)
#[test]
fn a_fraud_proof_attestation_is_a_market_source() {
    use monero_lightclient::{
        attestation::PowMode,
        fraud::{FraudProofParams, MAX_SPLIT},
    };
    let mut w = World::new();
    let params = FraudProofParams {
        machine: [7; 32],
        challenge_window: 3600,
        response_window: 600,
        stake: 1_000,
        burn_bps: 5_000,
        withdraw_delay: 7200,
        challenger_bond: 10,
        split: MAX_SPLIT,
    };
    let fraud = ChainSource { pow: PowMode::FraudProof(params), ..source(&w.chain.chain) };
    let (vault, _) = market_on(&mut w, CURATOR, fraud);
    let d = w.run(ALICE, |b, ctx, _| b.request_deposit(ctx, vault, XMR, TERMS, 0));
    assert!(d.is_ok(), "{d:?}");
}
