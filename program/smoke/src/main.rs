//! Deploy the zxmr and attestation programs, with LEZ's token and ATA
//! programs, to a LEZ v0.4.1 sequencer and drive them with raw public
//! transactions:
//!
//! 1. create a collateral token with the token program and mint some to the
//!    payer's associated holding;
//! 2. initialize the attestation from a synthetic checkpoint and submit two
//!    headers; initialize zxmr and create market 1's zXMR token;
//! 3. open the market on the attestation (the stake goes into its escrow);
//!    register a vault before the curator approves its operator (it waits,
//!    takes no deposit, and closes at once with all its collateral back, a
//!    registration below the market's minimum refused), register it again,
//!    approve the operator through the timelock (the vault takes deposits
//!    from then on), set a price;
//! 4. a whole deposit: request it (bond in), pay the reserve in a synthetic
//!    block, submit it and one more header, prove the payment (read from the
//!    attestation, checked there), register the output's key image (zXMR
//!    minted);
//! 5. request a second deposit, cancel it once it lapses (a deadline: the
//!    attestation's clock is read; the bond out to the operator) and
//!    withdraw some collateral (out);
//! 6. steps 3 to 5 again in market 2 (approved first, then registered),
//!    whose only collateral is LEZ's native token: the stake, the vault's collateral and the bonds go from the
//!    payer's native balance into the market's native escrow and back out,
//!    through the native token program (no token or ATA call).
//!
//! With `ZXMR_PRIVATE`, a private account then deposits and redeems in market 2
//! (the `private` module).
//!
//! Each message is first run here on records fetched from the sequencer as
//! the run asks for them (a dry run); it is sent with the records it uses as
//! claims, their accounts declared, the attestation records a zxmr message
//! reads declared under the attestation program, and the token accounts its
//! effects reach declared too. Prints each transaction's gas, records and
//! token calls, the token balances that moved, and each program's image id
//! and immutability as the program loader holds them.
//!
//! ```text
//! LEE_WALLET_HOME_DIR=<wallet> zxmr_smoke <zxmr.bin> <attestation.bin> <token.bin> <ata.bin> <payer> \
//!     [<zxmr> <attestation> <token> <ata>]
//! LEE_WALLET_HOME_DIR=<wallet> zxmr_smoke setup <zxmr.bin> <attestation.bin> <token.bin> <ata.bin> <payer> \
//!     <checkpoint hex> [<token> <ata>]
//! ```
//!
//! `attestation.bin` is logos-monero-attestation's guest (its `program/`;
//! that repository's `attestation_smoke` drives an attestation in
//! `FraudProof` mode). `setup` only prepares the programs for the Logos core
//! module to drive (see the `setup` module).
//!
//! `payer` is a funded public account of the wallet (base58); it signs every
//! message and is the header submitter, curator, price feed, operator and
//! depositor. With program addresses the programs are not deployed again;
//! `-` for zxmr and the attestation deploys fresh ones (a program
//! initializes once).

mod forge;
mod private;
mod proven;
mod setup;

use std::{collections::BTreeMap, time::Duration};

use anyhow::{anyhow, bail, Context as _, Result};
use common::transaction::LeeTransaction;
use lee::{
    public_transaction::{Message as TxMessage, WitnessSet},
    signature::{initial_key, Signer},
    AccountId, Actor, Authority, FeeDeclaration, PublicAccountEvidence, PublicTransaction,
};
use lee_core::{
    program::{PdaSeed, PROGRAM_LOADER_ACCOUNT_ID},
    signing_key::KeyType,
};
use program_loader_core::{LoaderEntry, MAX_SEGMENT_DATA_LEN};
use rand::{rngs::StdRng, SeedableRng};
use sequencer_service_rpc::RpcClient as _;
use token_core::TokenState;
use wallet::{
    max_fee_for, program_facades::program_loader::ProgramLoader, AccountIdentity, AccountMention, WalletCore,
};

type Wallet = WalletCore<sequencer_service_rpc::SequencerClient>;
use std::borrow::Cow;

use lee::{privacy_preserving_transaction::circuit::ProgramCatalog, program::Program};
use monero_lightclient::{
    keys::Network,
    sim::{random_key_image, SimTxBuilder, SimWallet},
    store::{RunError, Table},
};
use zxmr_core::{
    deposit_message, market_domain, reserve_message, tags, AttestationChoice, ChainSource, Change, CheckRequest,
    Checked, CollateralSpec, DepositTerms, Instruction, Market, MarketParams, Outcome, Returned, Vault, NATIVE_TOKEN,
};
use zxmr_program_core::{
    attestation::{self, Attestation, AttestationHead, PowMode},
    devnet::{self, Header},
    dry_run, feed, is_chain_key, record_account, state_seed,
    tokens::{escrow, zxmr_definition, AtaMessage, TokenMessage, TokenPlan, TokenPrograms},
    AttestationClaims, AttestationMessage, Message, Root, State, CLOCK_UNITS_PER_SECOND,
};

/// How long a deposit request waits for payment, and the grace after (ms).
const DEPOSIT_PERIOD: u64 = 5_000;
/// How far behind the wall clock `now` is put, so the next block's stamp is in the window.
const LAG: u64 = 5_000;
/// Relay blocks ahead of the clock, enough (2 minutes each) to cover the next `wait` milliseconds:
/// the attestation's tip may trail LEZ time by the market's `max_chain_lag` only, and a wait of a
/// payment's grace (24 minutes on docs/timing.md's regtest column) is longer than that.
async fn relay_ahead(s: &mut Smoke, relay: &mut devnet::Relay, wait: u64) -> Result<()> {
    for n in 1..=wait.div_ceil(devnet::BLOCK_TIME * 1000) + 1 {
        let h = relay.next(&[]);
        s.submit_header(&format!("header {n} (ahead of the clock)"), &h).await?;
    }
    Ok(())
}

/// The least collateral the smoke's markets ask a vault to register with, in
/// each token's base units: a tenth of what the first vault posts.
const MIN_COLLATERAL: u128 = 1_000_000_000;
/// The collateral the payer starts with.
const MINTED: u128 = 1_000_000_000_000;
/// One XMR in piconero.
const XMR: u64 = 1_000_000_000_000;

/// The programs and the payer.
struct Smoke {
    w: Wallet,
    payer: AccountId,
    zxmr: AccountId,
    att: AccountId,
    tokens: TokenPrograms,
    /// The manual price-feed program.
    feed: AccountId,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "setup") {
        return setup::run(&args[1..]).await;
    }
    if args.first().is_some_and(|a| a == "forge") {
        return forge::run(&args[1..]).await;
    }
    let [zxmr_bin, att_bin, token_bin, ata_bin, payer, rest @ ..] = args.as_slice() else {
        bail!(
            "usage: zxmr_smoke <zxmr.bin> <attestation.bin> <token.bin> <ata.bin> <payer> \
             [<zxmr> <attestation> <token> <ata>]"
        );
    };
    let payer: AccountId = payer.trim_start_matches("Public/").parse().map_err(|e| anyhow!("payer: {e:?}"))?;
    let mut w = WalletCore::from_env()?;
    let parse = |s: &String| -> Result<AccountId> { s.parse().map_err(|e| anyhow!("program: {e:?}")) };
    let (zxmr, att, token, ata) = match rest {
        // `-` deploys fresh zxmr and attestation programs against token programs already there.
        [z, a, t, ata] if z == "-" && a == "-" => {
            let z = deploy(&mut w, "zxmr", std::fs::read(zxmr_bin).context("zxmr binary")?, payer).await?;
            let a = deploy(&mut w, "attestation", std::fs::read(att_bin).context("attestation binary")?, payer).await?;
            (z, a, parse(t)?, parse(ata)?)
        }
        [z, a, t, ata] => (parse(z)?, parse(a)?, parse(t)?, parse(ata)?),
        [] => {
            let mut deployed = Vec::new();
            for (name, bin) in [("zxmr", zxmr_bin), ("attestation", att_bin), ("token", token_bin), ("ata", ata_bin)] {
                let bytes = std::fs::read(bin).with_context(|| format!("{name} binary"))?;
                deployed.push(deploy(&mut w, name, bytes, payer).await?);
            }
            (deployed[0], deployed[1], deployed[2], deployed[3])
        }
        _ => bail!("give all four program addresses or none"),
    };
    // The manual price feed, from feed.bin beside the bridge's binary.
    let feed_bin = feed_bin_beside(zxmr_bin);
    let feed = deploy(&mut w, "feed", std::fs::read(&feed_bin).with_context(|| feed_bin.clone())?, payer).await?;
    println!("programs: zxmr {zxmr} attestation {att} token {token} ata {ata} feed {feed}");
    // With `ZXMR_PRIVATE=<a private account of the wallet>`, the deposit's
    // payment and key image proofs are checked in privacy-preserving
    // transactions, which prove every program the simulation runs.
    let private: Option<AccountId> = match std::env::var("ZXMR_PRIVATE") {
        Ok(p) => Some(p.trim_start_matches("Private/").parse().map_err(|e| anyhow!("ZXMR_PRIVATE: {e:?}"))?),
        Err(_) => None,
    };
    let mut catalog = ProgramCatalog::default();
    if private.is_some() {
        let feed_bin = feed_bin.as_str();
        for (program, bin) in [(zxmr, zxmr_bin.as_str()), (att, att_bin), (token, token_bin), (ata, ata_bin), (feed, feed_bin)]
        {
            let elf = std::fs::read(bin).with_context(|| bin.to_string())?;
            let p = Program::new(Cow::Owned(elf)).map_err(|e| anyhow!("{bin}: {e}"))?;
            catalog = catalog_with(catalog, program, p);
        }
    }
    let mut proven: Vec<proven::Proven> = Vec::new();
    let tokens = TokenPrograms { token: *token.value(), ata: *ata.value() };
    let mut s = Smoke { w, payer, zxmr, att, tokens, feed };
    let (_, zxmr_immutable) = s.program_header(zxmr).await?;
    let (att_image, att_immutable) = s.program_header(att).await?;
    println!(
        "attestation image id {} immutable {att_immutable}; zxmr immutable {zxmr_immutable}",
        hex::encode(att_image)
    );

    let collateral = s.collateral_token().await?;
    let mine = s.ata_holding(&payer, &collateral);
    println!("collateral {collateral}: payer holds {} in {mine}", s.balance(mine).await?);

    // The attestation: a synthetic chain whose tip, after the two headers
    // below, is the wall clock.
    let now_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    let blocks = monero_lightclient::difficulty::DIFFICULTY_BLOCKS_COUNT as u64 + 2;
    let cp = devnet::checkpoint_from(now_s - blocks * devnet::BLOCK_TIME);
    let now = now_ms()? - LAG;
    let records: Vec<Vec<u8>> = cp.start(PowMode::Unchecked, now)?.records().into_iter().map(|(k, _)| k).collect();
    let init = AttestationMessage::Initialize { checkpoint: borsh::to_vec(&cp)?, now, pow: PowMode::Unchecked };
    s.send_to("attestation: initialize", att, &init, &records, vec![], &TokenPlan::default(), true, &[]).await?;
    let head = s.att_root().await?;
    println!("attestation config {} hash {}", serde_like(&head), hex::encode(head.config.hash()));
    let mut relay = devnet::Relay::at(&cp);
    for n in 1..=2 {
        let h = relay.next(&[]);
        s.submit_header(&format!("header {n}"), &h).await?;
    }

    // zxmr.
    let init = Message::Initialize { admin: *payer.value(), tokens };
    s.send_to("zxmr: initialize", zxmr, &init, &[], vec![], &TokenPlan::default(), true, &[]).await?;
    // A fresh bridge numbers markets, changes, vaults and requests from one
    // counter starting at 1.
    let (market, waiting, vault_id, change, deposit, lapsed) = (1, 2, 3, 4, 5, 6);
    let first_holding = s.w.create_new_account_public(None).0;
    s.w.store_persistent_data()?;
    let create = Message::CreateToken { market, holding: *first_holding.value() };
    let plan = tokens.create_token(zxmr.value(), market, *first_holding.value());
    s.send_to("create token", zxmr, &create, &[], vec![], &plan, false, &[first_holding]).await?;
    let zxmr_token = AccountId::new(zxmr_definition(zxmr.value(), market));
    println!("market {market}'s zXMR: {zxmr_token}");

    let me = *payer.value();
    // docs/timing.md's regtest column, with a deposit request that lapses after a few seconds and
    // the payment's two confirmations.
    let mut params = MarketParams::with_regtest_defaults(1000);
    params.deposit_period = DEPOSIT_PERIOD;
    params.min_confirmations = 2;
    let (timelock, lapse) = (params.timelock, params.deposit_period + params.payment_grace);
    // The token's price feed, created before the market that names it.
    let token_feed = s.create_feed(*collateral.value()).await?;
    let spec = CollateralSpec {
        token: *collateral.value(),
        feed: token_feed,
        feed_program: *s.feed.value(),
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        min_collateral: MIN_COLLATERAL,
    };
    let stake = 1_000_000_000;
    let choice = AttestationChoice {
        program: *att.value(),
        config: head.config.hash(),
        image_id: att_image,
        exposure_cap: Some(u128::from(100 * XMR)),
    };
    let open = Instruction::OpenMarket {
        attestation: choice,
        network: Network::Mainnet,
        params: params.clone(),
        collaterals: vec![spec],
        stake_index: 0,
        stake,
    };
    s.execute("open market", open).await?;
    let escrow = AccountId::new(escrow(zxmr.value(), market, collateral.value()));
    assert_eq!(s.balance(escrow).await?, stake);
    // The operator registers first: the vault waits for the curator's approval.
    let reserve = SimWallet::random(&mut StdRng::seed_from_u64(7));
    let source = ChainSource::of(&choice, &Attestation::partial(head), CLOCK_UNITS_PER_SECOND)?;
    let domain = market_domain(zxmr.value(), &source, market);
    let ownership = reserve.sign(reserve_message(&domain, &me).as_bytes(), &mut StdRng::seed_from_u64(8));
    let vault_collateral = 10_000_000_000;
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 0 };
    let register = |collateral| Instruction::RegisterVault {
        market,
        collateral_index: 0,
        reserve_address: reserve.address(),
        ownership,
        collateral,
        terms,
    };
    s.refused("register vault (below the minimum)", register(MIN_COLLATERAL - 1), "BelowMinimumCollateral").await?;
    s.execute("register vault (waiting for approval)", register(vault_collateral)).await?;
    assert_eq!(s.balance(escrow).await?, stake + vault_collateral);
    let request = Instruction::RequestDeposit { vault: waiting, amount: XMR, terms, curator_fee_bps: 0 };
    s.refused("request deposit (the vault is not approved)", request, "NotApproved").await?;
    // It closes at once, in one transaction, with all its collateral back; the operator registers again.
    s.execute("close the waiting vault", Instruction::CloseVault { vault: waiting }).await?;
    assert_eq!(s.balance(escrow).await?, stake, "the waiting vault's collateral came back");
    s.execute("register vault (again)", register(vault_collateral)).await?;
    assert_eq!(s.balance(escrow).await?, stake + vault_collateral);

    // The curator approves it, through the timelock: the vault takes deposits.
    let approve = Change::ApproveOperator { operator: me };
    let proposed = s.execute("propose approval", Instruction::Propose { market, change: approve }).await?;
    while now_ms()? < proposed + timelock + LAG + 1_000 {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    s.execute("execute approval", Instruction::Execute { market, change }).await?;
    s.post_price(token_feed, 300_000_000).await?;

    // A whole deposit: request, pay in a synthetic block, prove, register
    // the key image; the zXMR is minted.
    let request = Instruction::RequestDeposit { vault: vault_id, amount: XMR, terms, curator_fee_bps: 0 };
    s.execute("request deposit", request).await?;
    let mut rng = StdRng::seed_from_u64(9);
    let tx = SimTxBuilder::new().spend(random_key_image(&mut rng)).pay(reserve.address(), XMR).build(&mut rng);
    let h = relay.next(&[tx.hash]);
    let block = relay.last;
    s.submit_header("header with the payment", &h).await?;
    let h = relay.next(&[]);
    s.submit_header("header confirming it", &h).await?;
    let inclusion = relay.prove_in(&block, &tx.hash).ok_or(anyhow!("payment not in its block"))?;
    let output = tx.prove_output(0, &deposit_message(&domain, deposit), &mut rng);
    let prove = Instruction::ProveDeposit { deposit, tx: tx.evidence.clone(), inclusion, output };
    let payment = CheckRequest::Payment {
        tx: tx.evidence.clone(),
        output,
        to: reserve.address(),
        message: deposit_message(&domain, deposit),
    };
    let one_time_key = Checked::check(std::slice::from_ref(&payment))?.payments[0].paid.one_time_key;
    match private {
        Some(p) => proven.push(s.execute_private(p, payer, &catalog, "prove deposit (private)", prove, vec![payment]).await?),
        None => _ = s.execute("prove deposit", prove).await?,
    }
    let (key_image, proof) = reserve.key_image_proof(&tx, 0, &mut rng);
    let register = Instruction::RegisterDepositKeyImage { deposit, key_image, proof };
    match private {
        Some(p) => {
            let check = CheckRequest::KeyImage { one_time_key, key_image, proof };
            proven.push(s.execute_private(p, payer, &catalog, "register key image (private)", register, vec![check]).await?)
        }
        None => _ = s.execute("register key image", register).await?,
    }
    let my_zxmr = s.ata_holding(&payer, &zxmr_token);
    assert_eq!(s.balance(my_zxmr).await?, u128::from(XMR), "the deposit is minted");
    assert_eq!(s.supply(zxmr_token).await?, u128::from(XMR));
    assert_eq!(s.balance(escrow).await?, stake + vault_collateral, "the bond came back");

    // A deposit that lapses: its cancellation waits on a deadline, which
    // reads the attestation's clock.
    let request = Instruction::RequestDeposit { vault: vault_id, amount: XMR, terms, curator_fee_bps: 0 };
    let requested = s.execute("request deposit", request).await?;
    let bond = s.balance(escrow).await? - stake - vault_collateral;
    println!("bond {bond} in escrow");
    assert!(bond > 0);
    relay_ahead(&mut s, &mut relay, lapse).await?;
    while now_ms()? < requested + lapse + LAG + 1_000 {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let before = s.balance(mine).await?;
    s.execute("cancel deposit", Instruction::CancelDeposit { deposit: lapsed }).await?;
    assert_eq!(s.balance(mine).await?, before + bond, "the lapsed bond goes to the operator");
    let withdrawn = 1_000_000_000;
    s.execute("withdraw collateral", Instruction::WithdrawCollateral { vault: vault_id, amount: withdrawn }).await?;
    assert_eq!(s.balance(escrow).await?, stake + vault_collateral - withdrawn);
    assert_eq!(s.balance(mine).await?, MINTED - stake - vault_collateral + withdrawn);

    // Market 2, in LEZ's native token alone: the same steps, through the
    // native token program. The payer pays the fees from the same native
    // balance, so the escrow's balance is what is checked.
    let (market2, change2, vault2, deposit2, lapsed2) = (7, 8, 9, 10, 11);
    let first_holding = s.w.create_new_account_public(None).0;
    s.w.store_persistent_data()?;
    let create = Message::CreateToken { market: market2, holding: *first_holding.value() };
    let plan = tokens.create_token(zxmr.value(), market2, *first_holding.value());
    s.send_to("create token (market 2)", zxmr, &create, &[], vec![], &plan, false, &[first_holding]).await?;
    let native_escrow = AccountId::new(zxmr_program_core::tokens::escrow(zxmr.value(), market2, &NATIVE_TOKEN));
    println!("native: payer holds {}, market 2's escrow {native_escrow}", s.native_balance(payer).await?);
    let native_feed = s.create_feed(NATIVE_TOKEN).await?;
    let spec = CollateralSpec {
        token: NATIVE_TOKEN,
        feed: native_feed,
        feed_program: *s.feed.value(),
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        min_collateral: MIN_COLLATERAL,
    };
    // 100 native units (10^9 base units each) per XMR; the stake covers 10%
    // of 5 XMR.
    let (native_price, stake2, collateral2) = (100_000_000_000u128, 50_000_000_000u128, 500_000_000_000u128);
    let open = Instruction::OpenMarket {
        attestation: choice,
        network: Network::Mainnet,
        params,
        collaterals: vec![spec],
        stake_index: 0,
        stake: stake2,
    };
    s.execute("open market (native stake in)", open).await?;
    assert_eq!(s.native_balance(native_escrow).await?, stake2);
    let approve = Change::ApproveOperator { operator: me };
    let proposed =
        s.execute("propose approval (market 2)", Instruction::Propose { market: market2, change: approve }).await?;
    while now_ms()? < proposed + timelock + LAG + 1_000 {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    s.execute("execute approval (market 2)", Instruction::Execute { market: market2, change: change2 }).await?;
    s.post_price(native_feed, native_price).await?;
    let reserve2 = SimWallet::random(&mut StdRng::seed_from_u64(17));
    let domain2 = market_domain(zxmr.value(), &source, market2);
    let ownership = reserve2.sign(reserve_message(&domain2, &me).as_bytes(), &mut StdRng::seed_from_u64(18));
    let register = Instruction::RegisterVault {
        market: market2,
        collateral_index: 0,
        reserve_address: reserve2.address(),
        ownership,
        collateral: collateral2,
        terms,
    };
    s.execute("register vault (native collateral in)", register).await?;
    assert_eq!(s.native_balance(native_escrow).await?, stake2 + collateral2);
    let request = Instruction::RequestDeposit { vault: vault2, amount: XMR, terms, curator_fee_bps: 0 };
    s.execute("request deposit (native bond in)", request).await?;
    let bond2 = s.native_balance(native_escrow).await? - stake2 - collateral2;
    assert_eq!(bond2, native_price / 100, "1% of 1 XMR");
    let tx = SimTxBuilder::new().spend(random_key_image(&mut rng)).pay(reserve2.address(), XMR).build(&mut rng);
    let h = relay.next(&[tx.hash]);
    let block = relay.last;
    s.submit_header("header with the payment (market 2)", &h).await?;
    let h = relay.next(&[]);
    s.submit_header("header confirming it", &h).await?;
    let inclusion = relay.prove_in(&block, &tx.hash).ok_or(anyhow!("payment not in its block"))?;
    let output = tx.prove_output(0, &deposit_message(&domain2, deposit2), &mut rng);
    let prove = Instruction::ProveDeposit { deposit: deposit2, tx: tx.evidence.clone(), inclusion, output };
    s.execute("prove deposit (native bond back)", prove).await?;
    assert_eq!(s.native_balance(native_escrow).await?, stake2 + collateral2, "the native bond came back");
    let (key_image, proof) = reserve2.key_image_proof(&tx, 0, &mut rng);
    let register = Instruction::RegisterDepositKeyImage { deposit: deposit2, key_image, proof };
    s.execute("register key image (market 2, zXMR minted)", register).await?;
    let zxmr2 = AccountId::new(zxmr_definition(zxmr.value(), market2));
    assert_eq!(s.balance(s.ata_holding(&payer, &zxmr2)).await?, u128::from(XMR), "market 2's deposit is minted");
    let request = Instruction::RequestDeposit { vault: vault2, amount: XMR, terms, curator_fee_bps: 0 };
    let requested = s.execute("request deposit (native bond in)", request).await?;
    relay_ahead(&mut s, &mut relay, lapse).await?;
    while now_ms()? < requested + lapse + LAG + 1_000 {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    s.execute("cancel deposit (native bond out)", Instruction::CancelDeposit { deposit: lapsed2 }).await?;
    assert_eq!(s.native_balance(native_escrow).await?, stake2 + collateral2, "the lapsed bond went to the operator");
    let withdraw = Instruction::WithdrawCollateral { vault: vault2, amount: withdrawn };
    s.execute("withdraw collateral (native out)", withdraw).await?;
    assert_eq!(s.native_balance(native_escrow).await?, stake2 + collateral2 - withdrawn);
    if let Some(depositor) = private {
        let at = private::Setting {
            market: market2,
            vault: vault2,
            next: lapsed2 + 1,
            terms,
            reserve: &reserve2,
            domain: domain2,
            catalog: &catalog,
            depositor,
        };
        proven.extend(private::run(&mut s, &mut relay, &mut rng, at).await?);
    }
    println!(
        "ok: market 2's native escrow {} (stake + collateral), payer's native balance {}",
        s.native_balance(native_escrow).await?,
        s.native_balance(payer).await?
    );

    let head = s.att_root().await?;
    assert_eq!(head.chain.tip.height, devnet::BASE + 735 + 5 + if private.is_some() { 2 } else { 0 });
    let m: Market =
        s.record(zxmr, Table::<u64, Market>::stored_key(tags::MARKET, &market)).await?.ok_or(anyhow!("no market"))?;
    assert!(m.approvals.contains(&me));
    assert_eq!((m.source.program, m.source.config), (*att.value(), head.config.hash()));
    let vault: Vault =
        s.record(zxmr, Table::<u64, Vault>::stored_key(tags::VAULT, &vault_id)).await?.ok_or(anyhow!("no vault"))?;
    assert_eq!(vault.collateral, vault_collateral - withdrawn);
    assert_eq!(vault.issued, XMR);
    println!(
        "ok: escrow {} (stake + collateral), payer {} of {MINTED}, zXMR supply {}",
        s.balance(escrow).await?,
        s.balance(mine).await?,
        s.supply(zxmr_token).await?
    );
    if !proven.is_empty() {
        proven::print(&proven);
    }
    println!("done");
    Ok(())
}

fn catalog_with(catalog: ProgramCatalog, program: AccountId, p: Program) -> ProgramCatalog {
    let mut entries: Vec<(AccountId, Program)> = catalog.programs.into_iter().map(|(a, d)| (a, d.program)).collect();
    entries.push((program, p));
    entries.into_iter().collect()
}

/// The config, briefly.
fn serde_like(head: &AttestationHead) -> String {
    let c = head.config;
    format!(
        "{{network {:?}, checkpoint {} {}, fork depth {}, retention {}, pow {:?}}}",
        c.network,
        c.checkpoint.height,
        hex::encode(c.checkpoint.hash),
        c.max_fork_depth,
        c.retention,
        c.pow
    )
}

impl Smoke {
    fn ata_holding(&self, owner: &AccountId, definition: &AccountId) -> AccountId {
        AccountId::new(self.tokens.ata_holding(owner.value(), definition.value()))
    }

    fn token_actor(&self, account: AccountId) -> Actor {
        Actor::new(account, AccountId::new(self.tokens.token))
    }

    fn ata_actor(&self, owner: AccountId) -> Actor {
        Actor::new(owner, AccountId::new(self.tokens.ata))
    }

    /// The image id and immutability the program loader holds for `program`.
    async fn program_header(&self, program: AccountId) -> Result<([u8; 32], bool)> {
        let view = self
            .w
            .client_owned()
            .get_account_view(Actor::new(program, PROGRAM_LOADER_ACCOUNT_ID))
            .await
            .map_err(|e| anyhow!("{e}"))?
            .ok_or(anyhow!("{program}: not deployed"))?;
        let entry: LoaderEntry = borsh::from_slice(view.data.actor_state(PROGRAM_LOADER_ACCOUNT_ID))?;
        let LoaderEntry::Header(h) = entry else { bail!("{program}: not a program header") };
        let mut image = [0u8; 32];
        for (i, word) in h.image_id.iter().enumerate() {
            image[4 * i..4 * i + 4].copy_from_slice(&word.to_le_bytes());
        }
        Ok((image, h.immutable))
    }

    /// Create a collateral token minted by the payer, mint `MINTED` to the
    /// payer's associated holding, and time a plain transfer each way.
    async fn collateral_token(&mut self) -> Result<AccountId> {
        let definition = self.w.create_new_account_public(None).0;
        let first = self.w.create_new_account_public(None).0;
        self.w.store_persistent_data()?;
        let payer = self.payer;
        let new = TokenMessage::NewDefinition {
            name: "smoke collateral".into(),
            total_supply: 0,
            mint_authority: Some(*payer.value()),
            holding: *first.value(),
        };
        let actors =
            vec![(self.token_actor(definition), Authority::Signer), (self.token_actor(first), Authority::Signer)];
        self.submit(
            "token: new definition",
            self.token_actor(definition),
            &new,
            actors,
            &[definition, first],
            &[definition, first],
        )
        .await?;

        let holding = self.ata_holding(&payer, &definition);
        let create = AtaMessage::Create {
            token_program_id: self.tokens.token,
            owner: *payer.value(),
            definition: *definition.value(),
        };
        let actors = vec![
            (self.ata_actor(payer), Authority::None),
            (self.token_actor(holding), Authority::None),
            (self.token_actor(definition), Authority::None),
        ];
        self.submit("ata: create", self.ata_actor(payer), &create, actors, &[], &[]).await?;

        let mint = TokenMessage::Mint { definition: *definition.value(), to: *holding.value(), amount: MINTED + 1 };
        let actors = vec![
            (self.token_actor(payer), Authority::Signer),
            (self.token_actor(definition), Authority::None),
            (self.token_actor(holding), Authority::None),
        ];
        self.submit("token: mint", self.token_actor(payer), &mint, actors, &[], &[]).await?;

        // One unit there and back: what a transfer costs, through the ATA
        // and directly.
        let transfer = AtaMessage::Transfer {
            token_program_id: self.tokens.token,
            definition: *definition.value(),
            to: *first.value(),
            amount: 1,
        };
        let actors = vec![
            (self.ata_actor(payer), Authority::Signer),
            (self.token_actor(holding), Authority::None),
            (self.token_actor(first), Authority::None),
        ];
        self.submit("ata: transfer", self.ata_actor(payer), &transfer, actors, &[], &[]).await?;
        let back = TokenMessage::Transfer { to: *holding.value(), amount: 1 };
        let actors = vec![(self.token_actor(first), Authority::Signer), (self.token_actor(holding), Authority::None)];
        self.submit("token: transfer", self.token_actor(first), &back, actors, &[first], &[]).await?;
        let burn = AtaMessage::Burn { token_program_id: self.tokens.token, definition: *definition.value(), amount: 1 };
        let actors = vec![
            (self.ata_actor(payer), Authority::Signer),
            (self.token_actor(holding), Authority::None),
            (self.token_actor(definition), Authority::None),
        ];
        self.submit("ata: burn", self.ata_actor(payer), &burn, actors, &[], &[]).await?;
        Ok(definition)
    }

    /// Create the payer's feed of XMR in `quote` (a token definition, or
    /// the native token) on the feed program: its account.
    async fn create_feed(&mut self, quote: [u8; 32]) -> Result<[u8; 32]> {
        let (program, me) = (self.feed, *self.payer.value());
        let account = feed::feed_account(program.value(), &me, &feed::XMR_ASSET_ID, &quote);
        let root = AccountId::new(zxmr_program_core::state_account(program.value()));
        let create = feed::FeedMessage::Create { creator: me, base: feed::XMR_ASSET_ID, quote };
        let actors = vec![
            (Actor::new(self.payer, program), Authority::Signer),
            (Actor::new(root, program), Authority::None),
            (Actor::new(AccountId::new(account), program), Authority::None),
        ];
        self.submit("feed: create", Actor::new(self.payer, program), &create, actors, &[], &[]).await?;
        println!("feed of XMR in {}: {}", hex::encode(quote), hex::encode(account));
        Ok(account)
    }

    /// Check the bridge refuses `ix` with the error `why` (named as `zxmr_core::Error`'s
    /// Debug): the dry run, which the program repeats, says so, and nothing is sent.
    async fn refused(&self, what: &str, ix: Instruction, why: &str) -> Result<()> {
        let now = now_ms()? - LAG;
        let me = *self.payer.value();
        match self.dry_run(|s| s.execute(me, now, ix.clone())).await {
            Err(e) if e.to_string().contains(why) => {
                println!("{what}: refused, as it should be ({why})");
                Ok(())
            }
            Err(e) => bail!("{what}: refused for another reason than {why}: {e}"),
            Ok(_) => bail!("{what}: the bridge accepted it; it should have refused it ({why})"),
        }
    }

    /// Post `per_xmr` units per XMR to the payer's feed `account`.
    async fn post_price(&mut self, account: [u8; 32], per_xmr: u128) -> Result<()> {
        let program = self.feed;
        let price = feed::price_of(per_xmr).ok_or(anyhow!("price out of range"))?;
        let post = feed::FeedMessage::Post { poster: *self.payer.value(), now: now_ms()? - LAG, price, confidence: 0 };
        let to = Actor::new(AccountId::new(account), program);
        let actors = vec![(to, Authority::None), (Actor::new(self.payer, program), Authority::Signer)];
        self.submit("feed: post", to, &post, actors, &[], &[]).await?;
        Ok(())
    }

    /// Run `ix` as the payer, reading the attestation if the run needs it,
    /// returning the `now` it was sent with.
    async fn execute(&mut self, what: &str, ix: Instruction) -> Result<u64> {
        let now = now_ms()? - LAG;
        let me = *self.payer.value();
        let (out, claims, attestation) = self.dry_run(|s| s.execute(me, now, ix.clone())).await?;
        let plan = self.tokens.effects(self.zxmr.value(), &out.effects);
        let keys: Vec<Vec<u8>> = claims.iter().map(|c| c.key.clone()).collect();
        // The attestation's root and the records the run read, declared
        // under the attestation program.
        let mut extra = Vec::new();
        if let Some(a) = &attestation {
            let att = self.att;
            let root = AccountId::new(attestation::state_account(att.value()));
            extra.push((Actor::new(root, att), Authority::None));
            for c in &a.claims {
                extra.push((Actor::new(AccountId::new(record_account(att.value(), &c.key)), att), Authority::None));
            }
            println!("  reads the attestation: root and {} records", a.claims.len());
        }
        let m = Message::Execute { caller: me, now, ix: borsh::to_vec(&ix)?, claims, attestation };
        let zxmr = self.zxmr;
        self.send_to(what, zxmr, &m, &keys, extra, &plan, false, &[]).await?;
        Ok(now)
    }

    /// [`Smoke::execute`] with the proof checks `checks` made by the
    /// wallet's private account `private`'s actor under the bridge, in a
    /// privacy-preserving transaction (`ProveChecks`): the root runs the
    /// instruction on their results (`ExecuteChecked`). `caller` signs as
    /// the caller, or `private` itself is it; the fee is paid inside the proof.
    async fn execute_private(
        &mut self,
        private: AccountId,
        caller: AccountId,
        catalog: &ProgramCatalog,
        what: &str,
        ix: Instruction,
        checks: Vec<CheckRequest>,
    ) -> Result<proven::Proven> {
        let now = now_ms()? - LAG;
        let me = *caller.value();
        let checked = Checked::check(&checks).map_err(|e| anyhow!("{what}: {e:?}"))?;
        let (out, claims, attestation) =
            self.dry_run(|s| s.execute_checked(me, now, ix.clone(), checked.clone())).await?;
        let (zxmr, att) = (self.zxmr, self.att);
        let plan = self.tokens.effects(zxmr.value(), &out.effects);
        let root = AccountId::for_public_pda(&zxmr, &PdaSeed::new(state_seed()));
        let mut actors: Vec<(Actor, bool)> =
            vec![(Actor::new(caller, zxmr), true), (Actor::new(root, zxmr), false)];
        for c in &claims {
            actors.push((claim_actor(zxmr, &c.key), false));
        }
        if let Some(a) = &attestation {
            actors.push((Actor::new(AccountId::new(attestation::state_account(att.value())), att), false));
            for c in &a.claims {
                actors.push((Actor::new(AccountId::new(record_account(att.value(), &c.key)), att), false));
            }
        }
        for d in plan.actors() {
            let actor = Actor::new(AccountId::new(d.actor.account), AccountId::new(d.actor.program));
            actors.push((actor, d.signer));
        }
        let mut mentions: Vec<AccountMention> =
            vec![AccountIdentity::PrivateOwned(private).select_program_actor_state(zxmr)];
        let mut seen = std::collections::BTreeSet::from([Actor::new(private, zxmr)]);
        for (actor, signs) in actors {
            if seen.insert(actor) {
                let who = if actor.account_id == private {
                    AccountIdentity::PrivateOwned(private)
                } else if signs {
                    AccountIdentity::Public(actor.account_id)
                } else {
                    AccountIdentity::PublicNoSign(actor.account_id)
                };
                mentions.push(who.select_program_actor_state(actor.program_account_id));
            }
        }
        println!(
            "{what}: {} records, attestation read {}, {} token calls",
            claims.len(),
            attestation.as_ref().map_or(0, |a| a.claims.len() + 1),
            plan.calls.len()
        );
        let m = Message::ProveChecks { checks, caller: me, now, ix: borsh::to_vec(&ix)?, claims, attestation };
        self.send_private(what, mentions, borsh::to_vec(&m)?, catalog).await
    }

    /// Dry-run `f` on the deployed records, the attestation's included,
    /// fetching each as the run asks for it: what it returned (its effects),
    /// the bridge claims and the attestation claims a message running `f`
    /// carries.
    async fn dry_run(
        &self,
        mut f: impl FnMut(&mut State) -> Result<Outcome<Returned>, zxmr_core::Error>,
    ) -> Result<(Outcome<Returned>, Vec<zxmr_program_core::Claim>, Option<AttestationClaims>)> {
        let root = self.report_root().await?;
        let head = self.att_root().await?;
        let mut fetched: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
        loop {
            let fetch = |k: &[u8]| fetched.get(k).cloned().ok_or_else(|| k.to_vec());
            match dry_run(&root, Some(&head), fetch, &mut f) {
                Ok(run) => {
                    let out = run.out.map_err(|e| anyhow!("refused in the dry run: {e:?}"))?;
                    if let Some(p) = run.consulted {
                        assert_eq!(p, *self.att.value(), "the market's attestation is the one deployed");
                    }
                    return Ok((out, run.claims, run.attestation));
                }
                Err(RunError::Fetch(key)) => {
                    let value = match feed::parse_feed_key(&key) {
                        Some((program, account)) => {
                            self.actor_bytes(AccountId::new(account), AccountId::new(program)).await?
                        }
                        None => {
                            let program = if is_chain_key(&key) { self.att } else { self.zxmr };
                            self.record_bytes(program, &key).await?
                        }
                    };
                    fetched.insert(key, value);
                }
                Err(e) => bail!("dry run: {e:?}"),
            }
        }
    }

    /// Submit `header` to the attestation, on the records a dry run finds.
    async fn submit_header(&mut self, what: &str, header: &Header) -> Result<()> {
        let now = now_ms()? - LAG;
        let head = self.att_root().await?;
        let mut fetched: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
        let claims = loop {
            let fetch = |k: &[u8]| fetched.get(k).cloned().ok_or_else(|| k.to_vec());
            let run = |a: &mut Attestation| a.submit_header(&header.header, &header.tx_root, header.tx_count, now);
            match attestation::dry_run(&head, fetch, run) {
                Ok((out, _, claims)) => {
                    out.map_err(|e| anyhow!("{what}: refused in the dry run: {e:?}"))?;
                    break claims;
                }
                Err(RunError::Fetch(key)) => {
                    let value = self.record_bytes(self.att, &key).await?;
                    fetched.insert(key, value);
                }
                Err(e) => bail!("dry run: {e:?}"),
            }
        };
        let keys: Vec<Vec<u8>> = claims.iter().map(|c| c.key.clone()).collect();
        let att = self.att;
        self.send_to(what, att, &header.submit(now, claims), &keys, vec![], &TokenPlan::default(), false, &[]).await?;
        Ok(())
    }

    /// Send `message` to `program`'s root, declaring its records `records`,
    /// the actors `extra`, the token actors `plan` reaches and the payer's
    /// actor (signing), signed also by `new_signers`.
    #[allow(clippy::too_many_arguments)]
    async fn send_to(
        &mut self,
        what: &str,
        program: AccountId,
        message: &impl borsh::BorshSerialize,
        records: &[Vec<u8>],
        extra: Vec<(Actor, Authority)>,
        plan: &TokenPlan,
        initialize: bool,
        new_signers: &[AccountId],
    ) -> Result<u64> {
        let state = AccountId::for_public_pda(&program, &PdaSeed::new(state_seed()));
        let root = Actor::new(state, program);
        let mut actors = vec![(root, Authority::None), (Actor::new(self.payer, program), Authority::Signer)];
        for key in records {
            actors.push((claim_actor(program, key), Authority::None));
        }
        let extras = extra.len();
        actors.extend(extra);
        for d in plan.actors() {
            let actor = Actor::new(AccountId::new(d.actor.account), AccountId::new(d.actor.program));
            actors.push((actor, if d.signer { Authority::Signer } else { Authority::None }));
        }
        // Only a root PDA needs admission evidence, and only when
        // `Initialize` creates it: it is the root of that transaction, which
        // no seed grant can reach. A root admits each record it creates or
        // checks, and each token PDA it names, by granting the seed.
        let pda = initialize.then(|| PublicAccountEvidence::Pda { program, seed: PdaSeed::new(state_seed()) });
        let gas = self.submit_with(what, root, message, actors, new_signers, new_signers, pda).await?;
        println!(
            "  {} records, {} attestation actors, {} token calls ({} actors); exec gas {gas}",
            records.len(),
            extras,
            plan.calls.len(),
            plan.actors().len()
        );
        Ok(gas)
    }

    /// Send `message` to `root` signed by the payer and `signers`, with key
    /// evidence for the accounts `new` the transaction creates.
    async fn submit(
        &mut self,
        what: &str,
        root: Actor,
        message: &impl borsh::BorshSerialize,
        actors: Vec<(Actor, Authority)>,
        signers: &[AccountId],
        new: &[AccountId],
    ) -> Result<u64> {
        self.submit_with(what, root, message, actors, signers, new, None).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn submit_with(
        &mut self,
        what: &str,
        root: Actor,
        message: &impl borsh::BorshSerialize,
        actors: Vec<(Actor, Authority)>,
        signers: &[AccountId],
        new: &[AccountId],
        pda: Option<PublicAccountEvidence>,
    ) -> Result<u64> {
        let evidence: Vec<PublicAccountEvidence> = pda.into_iter().collect();
        let (success, gas) = self.submit_raw(what, root, message, actors, signers, new, evidence).await?;
        if !success {
            bail!("{what} reverted");
        }
        Ok(gas)
    }

    /// Send `message` to `root`, as [`Smoke::submit_with`] does, with the
    /// admission evidence `evidence`: whether it succeeded, and its
    /// execution gas.
    #[allow(clippy::too_many_arguments)]
    async fn submit_raw(
        &mut self,
        what: &str,
        root: Actor,
        message: &impl borsh::BorshSerialize,
        actors: Vec<(Actor, Authority)>,
        signers: &[AccountId],
        new: &[AccountId],
        mut evidence: Vec<PublicAccountEvidence>,
    ) -> Result<(bool, u64)> {
        let w = &self.w;
        let mut accounts = vec![self.payer];
        accounts.extend(signers.iter().filter(|a| **a != self.payer));
        let nonces = w.get_accounts_nonces(&accounts).await?;
        let mut keys = Vec::new();
        for (account, nonce) in accounts.iter().zip(&nonces) {
            let secret = w.storage().key_chain().pub_account_secret(*account).ok_or(anyhow!("{account}: no key"))?;
            if new.contains(account) {
                evidence.push(PublicAccountEvidence::Key(initial_key(secret)));
            }
            keys.push(Signer::new(secret, *nonce, KeyType::Schnorr, KeyType::Schnorr));
        }
        let gas_limit = w.config().gas_limit;
        let fee = FeeDeclaration::new(self.payer, gas_limit, 0, max_fee_for(gas_limit));
        let bytes = borsh::to_vec(message)?;
        let nonces = accounts.iter().copied().zip(nonces).collect();
        let tx_message = TxMessage::new(root, bytes.clone(), actors, nonces, Some(fee), evidence);
        let witness = WitnessSet::sign(&tx_message, &w.zone().await?, &keys);
        let tx = PublicTransaction::new(tx_message, witness);
        let client = w.client_owned();
        let hash = client.send_transaction(LeeTransaction::Public(tx)).await.map_err(|e| anyhow!("{what}: {e}"))?;
        for _ in 0..120 {
            if let Some(receipt) = client.get_transaction_receipt(hash).await.map_err(|e| anyhow!("{e}"))? {
                println!(
                    "{what}: {} message bytes, success {}, gas exec {} stor {}",
                    bytes.len(),
                    receipt.success,
                    receipt.fee.gas_exec,
                    receipt.fee.gas_stor
                );
                return Ok((receipt.success, receipt.fee.gas_exec));
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        bail!("{what}: not included")
    }

    /// A record of `program`'s, `None` if absent.
    async fn record_bytes(&self, program: AccountId, key: &[u8]) -> Result<Option<Vec<u8>>> {
        self.actor_bytes(AccountId::new(record_account(program.value(), key)), program).await
    }

    /// `program`'s state on `account`, `None` if absent.
    async fn actor_bytes(&self, account: AccountId, program: AccountId) -> Result<Option<Vec<u8>>> {
        let view =
            self.w.client_owned().get_account_view(Actor::new(account, program)).await.map_err(|e| anyhow!("{e}"))?;
        let bytes: Option<Vec<u8>> = view.map(|a| a.data.actor_state(program).to_vec());
        Ok(bytes.filter(|b| !b.is_empty()))
    }

    async fn record<T: borsh::BorshDeserialize>(&self, program: AccountId, key: Vec<u8>) -> Result<Option<T>> {
        Ok(match self.record_bytes(program, &key).await? {
            Some(b) => Some(borsh::from_slice(&b)?),
            None => None,
        })
    }

    async fn token_state(&self, account: AccountId) -> Result<Option<TokenState>> {
        let token = AccountId::new(self.tokens.token);
        let view =
            self.w.client_owned().get_account_view(Actor::new(account, token)).await.map_err(|e| anyhow!("{e}"))?;
        Ok(view.and_then(|a| TokenState::decode(a.data.actor_state(token))))
    }

    /// `account`'s balance of LEZ's native token.
    async fn native_balance(&self, account: AccountId) -> Result<u128> {
        let view =
            self.w.client_owned().get_account_view(Actor::native_balance(account)).await.map_err(|e| anyhow!("{e}"))?;
        Ok(match view {
            Some(a) => a.data.native_balance().map_err(|e| anyhow!("{account}: {e}"))?,
            None => 0,
        })
    }

    /// A holding's balance (0 if none).
    async fn balance(&self, holding: AccountId) -> Result<u128> {
        Ok(match self.token_state(holding).await? {
            Some(TokenState::Holding(h)) => h.balance,
            _ => 0,
        })
    }

    async fn supply(&self, definition: AccountId) -> Result<u128> {
        Ok(match self.token_state(definition).await? {
            Some(TokenState::Definition(d)) => d.total_supply,
            _ => bail!("{definition} is not a token definition"),
        })
    }

    async fn root_bytes(&self, program: AccountId) -> Result<Vec<u8>> {
        let state = AccountId::for_public_pda(&program, &PdaSeed::new(state_seed()));
        let account = self
            .w
            .client_owned()
            .get_account_view(Actor::new(state, program))
            .await
            .map_err(|e| anyhow!("{e}"))?
            .ok_or(anyhow!("no root account"))?;
        Ok(account.data.actor_state(program).to_vec())
    }

    async fn report_root(&self) -> Result<Root> {
        Ok(borsh::from_slice(&self.root_bytes(self.zxmr).await?)?)
    }

    async fn att_root(&self) -> Result<AttestationHead> {
        Ok(borsh::from_slice(&self.root_bytes(self.att).await?)?)
    }
}

/// The actor a claim of `program`'s message names: a price feed's account
/// under its oracle program, or `program`'s record.
fn claim_actor(program: AccountId, key: &[u8]) -> Actor {
    match feed::parse_feed_key(key) {
        Some((p, a)) => Actor::new(AccountId::new(a), AccountId::new(p)),
        None => Actor::new(AccountId::new(record_account(program.value(), key)), program),
    }
}

/// The feed program's binary: `feed.bin` beside the bridge's.
fn feed_bin_beside(zxmr_bin: &str) -> String {
    std::path::Path::new(zxmr_bin).with_file_name("feed.bin").to_string_lossy().into_owned()
}

fn now_ms() -> Result<u64> {
    Ok(u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis())?)
}

async fn deploy(w: &mut Wallet, name: &str, bytecode: Vec<u8>, payer: AccountId) -> Result<AccountId> {
    let segments = risc0_binfmt::ProgramBinary::decode(&bytecode)
        .map_err(|e| anyhow!("invalid program binary: {e}"))?
        .user_elf
        .len()
        .div_ceil(MAX_SEGMENT_DATA_LEN);
    let header = w.create_new_account_public(None).0;
    let segments: Vec<AccountId> =
        std::iter::repeat_with(|| w.create_new_account_public(None).0).take(segments).collect();
    w.store_persistent_data()?;
    let program = ProgramLoader(w).deploy(header, &segments, bytecode, true, Some(payer)).await?;
    println!("deployed {name} at {program} in {} segments", segments.len());
    Ok(program)
}
