//! Markets on different sources of Monero chain state stay apart, headers
//! from the future are refused, a justified spend is undone only on proof of
//! orphaning, and messages are bound to their market, bridge and network.
//!
//! A second `SimChain` under another attestation id stands for a market whose
//! source is unsound or malicious: it attests whatever its curator wants.

mod common;

use common::*;
use zxmr_core::{
    deposit_message, market_domain, Bridge, ChainSource, Change, Error, Instruction, MarketParams, OutputClaim,
    OutputUse, Program, RedemptionStatus, Returned,
};
use zxmr_monero::{
    chain::{BlockStatus, ChainView, FUTURE_TIME_LIMIT, KEEP_HEADERS},
    keys::Network,
    merkle::root_from_branch,
    sim::{random_key_image, SimChain, SimTxBuilder, SimWallet, UncheckedPow},
    Hash,
};

const FEE: u64 = 40_000_000;
/// The attacker: curator and operator of its own market.
const EVIL: u8 = BOB;
const EVIL_SOURCE: Hash = [0xee; 32];

/// A market of `EVIL`'s on `chain`, with an approved vault of its own.
/// Returns the vault and its reserve address.
fn evil_market(w: &mut World, chain: &SimChain) -> (u64, zxmr_monero::keys::Address) {
    let params = MarketParams { timelock: 0, min_stake_bps: 0, ..MarketParams::with_defaults(1) };
    let market =
        w.run(EVIL, |b, ctx, _| b.open_market(ctx, source(&chain.chain), params, vec![spec(TOKEN, FEED)], 0, 1));
    let market = market.unwrap();
    let approve = Change::ApproveOperator { operator: acct(EVIL), cap: CAP };
    let change = w.run(EVIL, |b, ctx, _| b.propose(ctx, market, approve)).unwrap();
    w.run(EVIL, |b, ctx, _| b.execute(ctx, market, change)).unwrap();
    w.run(FEED, |b, ctx, _| b.set_price(ctx, market, 0, PRICE)).unwrap();
    let wallet = SimWallet::random(&mut w.rng);
    let sig = wallet.sign(reserve_message(&w.domain(market), &acct(EVIL)).as_bytes(), &mut w.rng);
    let address = wallet.address();
    let vault = w.run(EVIL, |b, ctx, _| b.register_vault(ctx, market, 0, address, &sig, COLLATERAL, TERMS)).unwrap();
    (vault, address)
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

    let mut program = Program::new(SimChain::new().chain, 1);
    let ctx = zxmr_core::Context { caller: acct(CURATOR), now: w.now, monero_tip: None };
    let open = |network| Instruction::OpenMarket {
        network,
        params: MarketParams::with_defaults(1),
        collaterals: vec![spec(TOKEN, FEED)],
        stake_index: 0,
        stake: 0,
    };
    assert_eq!(program.execute(&ctx, open(Network::Stagenet), &UncheckedPow), Err(Error::WrongNetwork));
    let Returned::Id(market) = program.execute(&ctx, open(Network::Mainnet), &UncheckedPow).unwrap().value else {
        panic!("a market id")
    };
    assert_eq!(program.bridge.market(market).unwrap().source.network, Network::Mainnet);
}

/// Signed and proven messages are bound to the market, the bridge and the
/// network: a payment proof made for the same deposit id of a market on
/// another bridge is refused.
#[test]
fn messages_are_bound_to_market_bridge_and_network() {
    let (a, b) = ([1u8; 32], [2u8; 32]);
    let d = market_domain(&a, Network::Mainnet, 1);
    assert_ne!(d, market_domain(&b, Network::Mainnet, 1));
    assert_ne!(d, market_domain(&a, Network::Stagenet, 1));
    assert_ne!(d, market_domain(&a, Network::Mainnet, 2));

    let mut w = World::new();
    let vault = w.vault;
    let mut other = Bridge::new();
    other.set_bridge_id([9; 32]);
    let elsewhere = market_domain(&[9; 32], Network::Mainnet, w.market);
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
        Err(zxmr_monero::Error::TimestampTooLate)
    );
    assert_eq!(fresh.chain.submit_header_at(&header, &root, count, &UncheckedPow, at - FUTURE_TIME_LIMIT), Ok(block));
    // Known now: accepted again whatever the clock.
    assert_eq!(fresh.chain.submit_header_at(&header, &root, count, &UncheckedPow, 0), Ok(block));
}

/// Through the program, LEZ time is the clock, and the caller cannot switch
/// off the stall guard: the program fills in the light client's tip.
#[test]
fn the_program_refuses_future_headers_and_always_guards_stalls() {
    let mut w = World::new();
    let vault = w.vault;
    let mut program = Program::new(w.chain.chain.clone(), 1);
    let tip = *w.chain.chain.tip();
    let tx = w.pay_vault(XMR);
    let block = w.chain.mine_with(tip.hash, 3 * 3600, &[tx.hash], &UncheckedPow).unwrap();
    let proof = w.chain.prove(&tx.hash);
    let tx_root = root_from_branch(&tx.hash, proof.tx_index, proof.tx_count, &proof.branch).unwrap();
    let submit = Instruction::SubmitHeader { header: proof.header.clone(), tx_root, tx_count: proof.tx_count };
    let ctx = |now| zxmr_core::Context { caller: acct(WATCHER), now, monero_tip: None };
    assert_eq!(
        program.execute(&ctx(tip.timestamp), submit.clone(), &UncheckedPow).map(|o| o.value),
        Err(Error::Monero(zxmr_monero::Error::TimestampTooLate))
    );
    assert_eq!(
        program.execute(&ctx(tip.timestamp + 3600 + 1), submit, &UncheckedPow).map(|o| o.value),
        Ok(Returned::Block(block))
    );

    // A stalled light client holds deadlines even though the caller passes
    // no tip.
    w.deposit(ALICE, XMR);
    let (_, addr) = w.user_address();
    let rid = w.run(ALICE, |b, ctx, _| b.request_redemption(ctx, vault, XMR, addr)).unwrap();
    program.bridge = w.bridge.clone();
    let late = program.tip_time() + w.params().max_chain_lag + 1;
    assert!(late > w.now + w.params().redemption_period);
    let claim = Instruction::ClaimRedemptionDefault { redemption: rid };
    let ctx = zxmr_core::Context { caller: acct(ALICE), now: late, monero_tip: None };
    assert_eq!(program.execute(&ctx, claim, &UncheckedPow).map(|o| o.value), Err(Error::ChainBehind));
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
    assert!(MarketParams::with_defaults(1000).validate_for(&ChainSource::of(&w.chain.chain, 1000)).is_ok());
}
