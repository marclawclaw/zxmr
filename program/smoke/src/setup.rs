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
//! LEE_WALLET_HOME_DIR=<wallet> zxmr_smoke setup <zxmr.bin> <attestation.bin> <token.bin> <ata.bin> <payer> \
//!     <checkpoint hex> [<token> <ata>]
//! ```

use anyhow::{anyhow, bail, ensure, Context as _, Result};
use lee::AccountId;
use monero_lightclient::keys::Network;
use wallet::WalletCore;
use zxmr_core::{AttestationChoice, CollateralSpec, Instruction, MarketParams, NATIVE_TOKEN};
use zxmr_program_core::{
    attestation::{Checkpoint, PowMode},
    tokens::{zxmr_definition, TokenPlan, TokenPrograms},
    AttestationMessage, Message,
};

use crate::{deploy, now_ms, Smoke, LAG, XMR};

/// The markets the setup prepares: market 1 in the token and the native
/// token, market 2 in the native token alone.
const MARKET: u64 = 1;
const NATIVE_MARKET: u64 = 2;
/// The native token's price in the markets: 100 native units (10^9 base
/// units each) per XMR.
const NATIVE_PRICE: u128 = 100_000_000_000;

pub async fn run(args: &[String]) -> Result<()> {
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
    let mut s = Smoke { w, payer, zxmr, att, tokens };
    // Both deployed immutable (`deploy`): the modules' program checks
    // require it.
    let (att_image, att_immutable) = s.program_header(att).await?;
    let (zxmr_image, zxmr_immutable) = s.program_header(zxmr).await?;
    ensure!(att_immutable && zxmr_immutable, "a program was deployed mutable");
    let collateral = s.collateral_token().await?;

    // The attestation, from the node's checkpoint.
    let now = now_ms()? - LAG;
    let records: Vec<Vec<u8>> = cp.start(PowMode::Unchecked, now)?.records().into_iter().map(|(k, _)| k).collect();
    let init = AttestationMessage::Initialize { checkpoint, now, pow: PowMode::Unchecked };
    s.send_to("attestation: initialize", att, &init, &records, vec![], &TokenPlan::default(), true, &[]).await?;
    let head = s.att_root().await?;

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

    // Market 1, for the module to open: the payer is curator, price feed
    // and operator. A change executes between one and two timelocks after
    // it is proposed (a zero timelock leaves only the proposal's own
    // millisecond), so a short one.
    let me = *payer.value();
    let mut params = MarketParams::with_defaults(1000);
    params.timelock = 30_000;
    params.min_confirmations = 2;
    let attestation = AttestationChoice {
        program: *att.value(),
        config: head.config.hash(),
        image_id: att_image,
        exposure_cap: Some(u128::from(100 * XMR)),
    };
    let spec = |token| CollateralSpec { token, feed: me, secure_ratio_bps: 15_000, liquidation_ratio_bps: 12_000 };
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
        "openMarket": open,
        "openMarket2": open2,
    });
    println!("setup: {out}");
    Ok(())
}
