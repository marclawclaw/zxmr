//! Payloads for driving the zxmr and attestation programs on a devnet with
//! `spel send`, and decoders for their state.
//!
//! ```text
//! zxmr_devnet checkpoint                      hex of the devnet checkpoint (attestation `Initialize`)
//! zxmr_devnet config                          the devnet attestation's config and its hash, as JSON
//! zxmr_devnet header <n>                      the n-th synthetic header (from 1), as JSON
//! zxmr_devnet ix '<json>'                     hex of any zxmr_core::Instruction given as JSON
//! zxmr_devnet open-market <curator> <token> <attestation> <feed program>
//!                                             OpenMarket on the devnet attestation program `attestation`:
//!                                             one collateral `token` priced by the curator's feed on `feed program`
//! zxmr_devnet register-vault <operator> <program> <attestation>
//!                                             RegisterVault in market 1 with a synthetic reserve wallet
//! zxmr_devnet state-account <program>         a program's root actor's account (base58)
//! zxmr_devnet hex <base58>                    an account id in hex
//! zxmr_devnet now                             the current time in LEZ milliseconds
//! zxmr_devnet decode <root-hex>               the zxmr root actor's state, as a summary
//! zxmr_devnet decode-attestation <root-hex>   an attestation root actor's state, as a summary
//! ```
//!
//! A message carries the records it uses, which only a dry run against the
//! deployed records can tell: the smoke client (`program/smoke`) or the
//! module's `Zxmr::submit` sends them.
//!
//! Accounts are base58 (optionally `Public/`) or 64 hex characters.

use monero_lightclient::sim::SimWallet;
use rand::{rngs::StdRng, SeedableRng};
use zxmr_core::{
    market_domain, monero::keys::Network, reserve_message, AttestationChoice, ChainSource, CollateralSpec,
    DepositTerms, Instruction, MarketParams,
};
use zxmr_program_core::{
    attestation::{AttestationHead, PowMode},
    devnet, state_account, Root, CLOCK_UNITS_PER_SECOND,
};

/// The devnet attestation program `program`, as a market names it.
fn devnet_choice(program: [u8; 32]) -> AttestationChoice {
    let config = devnet::checkpoint().start(PowMode::Unchecked, 0).expect("valid checkpoint").config_hash();
    AttestationChoice { program, config, image_id: [0; 32], exposure_cap: None }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).unwrap_or_else(|| usage());
    match args.first().map(String::as_str) {
        Some("checkpoint") => println!("{}", hex::encode(borsh::to_vec(&devnet::checkpoint()).unwrap())),
        Some("config") => {
            let att = devnet::checkpoint().start(PowMode::Unchecked, 0).expect("valid checkpoint");
            let summary = serde_json::json!({
                "config": att.config(),
                "hash": hex::encode(att.config_hash()),
            });
            println!("{}", serde_json::to_string_pretty(&summary).unwrap());
        }
        Some("header") => {
            let n: usize = arg(1).parse().unwrap_or_else(|_| usage());
            let mut relay = devnet::Relay::new();
            let h = (0..n).map(|_| relay.next(&[])).last().unwrap_or_else(|| usage());
            let json = serde_json::json!({
                "header": hex::encode(&h.header),
                "tx_root": hex::encode(h.tx_root),
                "tx_count": h.tx_count,
            });
            println!("{json}");
        }
        Some("ix") => print_ix(&parse(arg(1))),
        Some("open-market") => {
            let (curator, token, attestation) = (account(arg(1)), account(arg(2)), account(arg(3)));
            // The curator's own feed of XMR in the token, on the feed program.
            let feed_program = account(arg(4));
            let feed = zxmr_program_core::feed::feed_account(
                &feed_program,
                &curator,
                &zxmr_program_core::feed::XMR_ASSET_ID,
                &token,
            );
            // docs/timing.md's regtest column (the devnet attestation's windows are 5 minutes and 1).
            let mut params = MarketParams::with_regtest_defaults(1000);
            params.min_stake_bps = 0;
            let spec = CollateralSpec {
                token,
                feed,
                feed_program,
                secure_ratio_bps: 15_000,
                liquidation_ratio_bps: 12_000,
                min_collateral: 1_000_000_000,
            };
            print_ix(&Instruction::OpenMarket {
                attestation: devnet_choice(attestation),
                network: Network::Mainnet,
                params,
                collaterals: vec![spec],
                stake_index: 0,
                stake: 1_000_000,
            });
        }
        Some("register-vault") => {
            let (operator, program, attestation) = (account(arg(1)), account(arg(2)), account(arg(3)));
            let wallet = SimWallet::random(&mut StdRng::seed_from_u64(7));
            let att = devnet::checkpoint().start(PowMode::Unchecked, 0).expect("valid checkpoint");
            let source = ChainSource::of(&devnet_choice(attestation), &att, CLOCK_UNITS_PER_SECOND).expect("config");
            let domain = market_domain(&program, &source, 1);
            let ownership = wallet.sign(reserve_message(&domain, &operator).as_bytes(), &mut StdRng::seed_from_u64(8));
            print_ix(&Instruction::RegisterVault {
                market: 1, // the first market a fresh bridge opens
                collateral_index: 0,
                reserve_address: wallet.address(),
                ownership,
                collateral: 10_000_000_000,
                terms: DepositTerms { bond_bps: 100, operator_fee_bps: 0 },
            });
        }
        Some("state-account") => println!("{}", bs58::encode(state_account(&account(arg(1)))).into_string()),
        Some("hex") => println!("{}", hex::encode(account(arg(1)))),
        Some("now") => {
            println!("{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis())
        }
        Some("decode") => {
            let bytes = hex::decode(arg(1).trim()).expect("hex");
            let r: Root = borsh::from_slice(&bytes).expect("a zxmr root");
            let summary = serde_json::json!({
                "bytes": bytes.len(),
                "next_id": r.head.bridge.next_id,
                "bridge_id": hex::encode(r.head.bridge.bridge_id),
                "admin": hex::encode(r.admin),
            });
            println!("{}", serde_json::to_string_pretty(&summary).unwrap());
        }
        Some("decode-attestation") => {
            let bytes = hex::decode(arg(1).trim()).expect("hex");
            let h: AttestationHead = borsh::from_slice(&bytes).expect("an attestation root");
            let tip = h.chain.tip;
            let summary = serde_json::json!({
                "bytes": bytes.len(),
                "tip": { "height": tip.height, "hash": hex::encode(tip.hash), "timestamp": tip.timestamp },
                "indexed_from": h.chain.base,
                "config": h.config,
                "config_hash": hex::encode(h.config.hash()),
                "stalls": h.stalls,
            });
            println!("{}", serde_json::to_string_pretty(&summary).unwrap());
        }
        _ => usage(),
    }
}

fn parse(json: &str) -> Instruction {
    serde_json::from_str(json).unwrap_or_else(|e| {
        eprintln!("instruction: {e}");
        std::process::exit(2)
    })
}

fn print_ix(ix: &Instruction) {
    println!("{}", hex::encode(borsh::to_vec(ix).unwrap()));
}

fn account(s: &str) -> [u8; 32] {
    let s = s.trim_start_matches("Public/");
    let bytes = if s.len() == 64 { hex::decode(s).ok() } else { bs58::decode(s).into_vec().ok() };
    bytes.and_then(|b| b.try_into().ok()).unwrap_or_else(|| usage())
}

fn usage() -> ! {
    let text = include_str!("zxmr_devnet.rs");
    for line in text.lines().take_while(|l| l.starts_with("//!")) {
        eprintln!("{}", line.trim_start_matches("//!").strip_prefix(' ').unwrap_or(""));
    }
    std::process::exit(2)
}
