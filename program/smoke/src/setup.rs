//! `zxmr_smoke setup`: what the Logos core module cannot do itself, for a
//! run that drives the rest through it (`module/e2e/logosctl.sh`).
//!
//! It deploys the programs (or takes the token programs' addresses),
//! creates a collateral token and mints it to the payer, initializes the
//! attestation from the checkpoint the module read from a node
//! (`zxmr_module.checkpoint`, as borsh hex), initializes the bridge and
//! creates the zXMR tokens of markets 1 and 2. It prints one JSON line,
//! `setup: {...}`: the accounts in hex, as the module's config takes them,
//! and the two `OpenMarket`s, as the module's `submit` takes them:
//! `openMarket`, market 1, which lists the token (its stake's) and LEZ's
//! native token, and `openMarket2`, market 2, whose only collateral is LEZ's
//! native token. The module opens them in that order, first, so they get
//! ids 1 and 2.
//!
//! ```text
//! LEE_WALLET_HOME_DIR=<wallet> zxmr_smoke setup [--unchecked] [--challenge-window <ms>] [--response-window <ms>] \
//!     [--feed-bin <feed.bin>] <zxmr.bin> <attestation.bin> <token.bin> <ata.bin> <payer> <checkpoint hex> [<token> <ata>]
//! ```
//!
//! It deploys the manual price-feed program too (`--feed-bin`, by default
//! `feed.bin` beside `zxmr.bin`), but creates no feed: the run creates the
//! payer's feeds of XMR in the token and in the native token through the
//! module (`feed_create`) before it opens the markets, whose listings name
//! them (`feedToken`, `feedNative` in the output: each feed's account is
//! fixed by its poster and pair).
//!
//! The attestation verifies proofs of work optimistically, by fraud proofs
//! (`PowMode::FraudProof`), with a devnet's windows: a header claim is open
//! to challenges for `--challenge-window` (default 2 minutes) and each move
//! of a dispute has `--response-window` (default 1 minute); a relayer
//! stakes 10 and a challenger bonds 1 of LEZ's native token. The setup also
//! creates the watcher's account, funded with 10 native tokens for its
//! bonds and fees (`watcher` in the output). `--unchecked` initializes it
//! `Unchecked` instead, for runs that only need headers taken as relayed
//! (the bridge's guest accepts that only with its `devnet` feature).

use anyhow::{anyhow, bail, ensure, Context as _, Result};
use lee::AccountId;
use monero_lightclient::fraud::StepMachine as _;
use monero_lightclient::keys::Network;
use monero_randomx::fraud::RandomX;
use wallet::WalletCore;
use zxmr_core::{AttestationChoice, CollateralSpec, Instruction, MarketParams, NATIVE_TOKEN};
use zxmr_program_core::{
    attestation::{Checkpoint, FraudProofParams, PowMode},
    tokens::{zxmr_definition, TokenPlan, TokenPrograms},
    AttestationMessage, Message,
};

use crate::{deploy, feed_bin_beside, now_ms, Smoke, LAG, XMR};
use zxmr_program_core::feed::{feed_account, XMR_ASSET_ID};

/// The markets the setup prepares: market 1 in the token and the native
/// token, market 2 in the native token alone.
const MARKET: u64 = 1;
const NATIVE_MARKET: u64 = 2;
/// The least collateral the demo's markets ask a vault to register with, in the
/// base units of each collateral token.
const DEVNET_MIN_COLLATERAL: u128 = 1_000_000_000;
/// The native token's price in the markets: 100 native units (10^9 base
/// units each) per XMR.
const NATIVE_PRICE: u128 = 100_000_000_000;

/// The devnet attestation's relayer stake and challenger bond, in LEZ's
/// native token's base units (10^9 a token).
const RELAYER_STAKE: u128 = 10_000_000_000;
const CHALLENGER_BOND: u128 = 1_000_000_000;
/// What the watcher's account is funded with.
const WATCHER_FUNDS: u128 = 10_000_000_000;

pub async fn run(args: &[String]) -> Result<()> {
    let (pow, feed_bin, args) = pow_mode(args)?;
    let args = args.as_slice();
    let [zxmr_bin, att_bin, token_bin, ata_bin, payer, checkpoint, rest @ ..] = args else {
        bail!(
            "usage: zxmr_smoke setup <zxmr.bin> <attestation.bin> <token.bin> <ata.bin> <payer> <checkpoint hex> \
             [<token> <ata>]"
        );
    };
    let payer: AccountId = payer.trim_start_matches("Public/").parse().map_err(|e| anyhow!("payer: {e:?}"))?;
    let checkpoint = hex::decode(checkpoint.trim()).context("checkpoint hex")?;
    let cp: Checkpoint = borsh::from_slice(&checkpoint).context("checkpoint borsh")?;
    let mut w = WalletCore::from_env()?;
    let read = |name: &str, path: &String| std::fs::read(path).with_context(|| format!("{name} binary"));
    let zxmr = deploy(&mut w, "zxmr", read("zxmr", zxmr_bin)?, payer).await?;
    let att = deploy(&mut w, "attestation", read("attestation", att_bin)?, payer).await?;
    let feed_bin = feed_bin.unwrap_or_else(|| feed_bin_beside(zxmr_bin));
    let feed = deploy(&mut w, "feed", read("feed", &feed_bin)?, payer).await?;
    let (token, ata) = match rest {
        [t, a] => {
            let parse = |s: &String| -> Result<AccountId> { s.parse().map_err(|e| anyhow!("program: {e:?}")) };
            (parse(t)?, parse(a)?)
        }
        [] => (
            deploy(&mut w, "token", read("token", token_bin)?, payer).await?,
            deploy(&mut w, "ata", read("ata", ata_bin)?, payer).await?,
        ),
        _ => bail!("give both token program addresses or neither"),
    };
    let tokens = TokenPrograms { token: *token.value(), ata: *ata.value() };
    let mut s = Smoke { w, payer, zxmr, att, tokens, feed };
    // Both deployed immutable (`deploy`): the modules' program checks
    // require it.
    let (att_image, att_immutable) = s.program_header(att).await?;
    let (zxmr_image, zxmr_immutable) = s.program_header(zxmr).await?;
    let (feed_image, feed_immutable) = s.program_header(feed).await?;
    ensure!(att_immutable && zxmr_immutable && feed_immutable, "a program was deployed mutable");
    let collateral = s.collateral_token().await?;

    // The attestation, from the node's checkpoint.
    let now = now_ms()? - LAG;
    let records: Vec<Vec<u8>> = cp.start(pow, now)?.records().into_iter().map(|(k, _)| k).collect();
    let init = AttestationMessage::Initialize { checkpoint, now, pow };
    s.send_to("attestation: initialize", att, &init, &records, vec![], &TokenPlan::default(), true, &[]).await?;
    let head = s.att_root().await?;
    ensure!(head.config.pow == pow, "the attestation's proof-of-work mode");
    // The watcher: an account of its own, for its bonds.
    let watcher = s.w.create_new_account_public(None).0;
    s.w.store_persistent_data()?;
    s.fund(watcher, WATCHER_FUNDS).await?;

    // The bridge, and market 1's zXMR token.
    let init = Message::Initialize { admin: *payer.value(), tokens };
    s.send_to("zxmr: initialize", zxmr, &init, &[], vec![], &TokenPlan::default(), true, &[]).await?;
    let first_holding = s.w.create_new_account_public(None).0;
    s.w.store_persistent_data()?;
    let create = Message::CreateToken { market: MARKET, holding: *first_holding.value() };
    let plan = tokens.create_token(zxmr.value(), MARKET, *first_holding.value());
    s.send_to("create token", zxmr, &create, &[], vec![], &plan, false, &[first_holding]).await?;
    let first_holding = s.w.create_new_account_public(None).0;
    s.w.store_persistent_data()?;
    let create = Message::CreateToken { market: NATIVE_MARKET, holding: *first_holding.value() };
    let plan = tokens.create_token(zxmr.value(), NATIVE_MARKET, *first_holding.value());
    s.send_to("create token (market 2)", zxmr, &create, &[], vec![], &plan, false, &[first_holding]).await?;

    // Market 1, for the module to open: the payer is curator, poster of
    // the price feeds and operator. The parameters are docs/timing.md's regtest column, for an
    // attestation with a 5-minute challenge window (what `MarketParams::validate_for` checks
    // against the window set above): a change executes between one and two timelocks (45
    // minutes) after it is proposed.
    let me = *payer.value();
    let params = MarketParams::with_regtest_defaults(1000);
    let attestation = AttestationChoice {
        program: *att.value(),
        config: head.config.hash(),
        image_id: att_image,
        exposure_cap: Some(u128::from(100 * XMR)),
    };
    let feed_of = |quote: &[u8; 32]| feed_account(feed.value(), &me, &XMR_ASSET_ID, quote);
    let spec = |token: [u8; 32]| CollateralSpec {
        token,
        feed: feed_of(&token),
        feed_program: *feed.value(),
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
        // 1,000,000,000 base units of either token: a tenth of the devnet vault's
        // collateral in the token (10,000,000,000), a five-hundredth of its native one.
        min_collateral: DEVNET_MIN_COLLATERAL,
    };
    let open = Instruction::OpenMarket {
        attestation,
        network: Network::Mainnet,
        params: params.clone(),
        collaterals: vec![spec(*collateral.value()), spec(NATIVE_TOKEN)],
        stake_index: 0,
        stake: 1_000_000_000,
    };
    // The stake covers 10% of 5 XMR at the native price.
    let open2 = Instruction::OpenMarket {
        attestation,
        network: Network::Mainnet,
        params,
        collaterals: vec![spec(NATIVE_TOKEN)],
        stake_index: 0,
        stake: 50_000_000_000,
    };
    let hex = |a: &AccountId| hex::encode(a.value());
    let out = serde_json::json!({
        "payer": hex(&payer),
        "zxmr": hex(&zxmr),
        "attestation": hex(&att),
        "attestationImageId": hex::encode(att_image),
        "zxmrImageId": hex::encode(zxmr_image),
        "feed": hex(&feed),
        "feedImageId": hex::encode(feed_image),
        "feedToken": hex::encode(feed_of(collateral.value())),
        "feedNative": hex::encode(feed_of(&NATIVE_TOKEN)),
        "attestationConfig": hex::encode(head.config.hash()),
        "token": hex(&token),
        "ata": hex(&ata),
        "tokenBase58": token.to_string(),
        "ataBase58": ata.to_string(),
        "collateral": hex(&collateral),
        "collateralHolding": hex(&s.ata_holding(&payer, &collateral)),
        "zxmrToken": hex::encode(zxmr_definition(zxmr.value(), MARKET)),
        "zxmrHolding": hex(&s.ata_holding(&payer, &AccountId::new(zxmr_definition(zxmr.value(), MARKET)))),
        "nativeMarket": NATIVE_MARKET,
        "nativePrice": NATIVE_PRICE.to_string(),
        "zxmrToken2": hex::encode(zxmr_definition(zxmr.value(), NATIVE_MARKET)),
        "nativeEscrow2": hex::encode(zxmr_program_core::tokens::escrow(zxmr.value(), NATIVE_MARKET, &NATIVE_TOKEN)),
        "tip": head.chain.tip.height,
        "pow": if matches!(pow, PowMode::Unchecked) { "Unchecked" } else { "FraudProof" },
        "watcher": hex(&watcher),
        "watcherBase58": watcher.to_string(),
        "openMarket": open,
        "openMarket2": open2,
    });
    println!("setup: {out}");
    Ok(())
}

/// The attestation's mode and the feed program's binary from the flags,
/// and the other arguments.
fn pow_mode(args: &[String]) -> Result<(PowMode, Option<String>, Vec<String>)> {
    let (mut unchecked, mut challenge_window, mut response_window) = (false, 300_000u64, 60_000u64);
    let mut feed_bin = None;
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--unchecked" => unchecked = true,
            "--feed-bin" => feed_bin = Some(it.next().ok_or(anyhow!("--feed-bin: a path"))?.clone()),
            "--challenge-window" | "--response-window" => {
                let v: u64 = it.next().ok_or(anyhow!("{a}: a value in ms"))?.parse().context("window")?;
                *(if a == "--challenge-window" { &mut challenge_window } else { &mut response_window }) = v;
            }
            _ => rest.push(a.clone()),
        }
    }
    if unchecked {
        return Ok((PowMode::Unchecked, feed_bin, rest));
    }
    let params = FraudProofParams {
        machine: RandomX.id(),
        challenge_window,
        response_window,
        stake: RELAYER_STAKE,
        burn_bps: 5_000,
        // At least a window and 13 response windows (docs/timing.md): 18 minutes.
        withdraw_delay: 1_200_000,
        challenger_bond: CHALLENGER_BOND,
        split: 16,
    };
    params.validate().map_err(|e| anyhow!("fraud-proof params: {e:?}"))?;
    Ok((PowMode::FraudProof(params), feed_bin, rest))
}
