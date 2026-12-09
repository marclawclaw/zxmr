//! Payloads for driving the zxmr program on a devnet with `spel send`, and a
//! decoder for its state.
//!
//! zxmr_devnet checkpoint                      hex for `initialize --checkpoint`
//! zxmr_devnet header <n>                      hex for `execute --ix`: the n-th synthetic header (from 1)
//! zxmr_devnet ix '<json>'                     hex of any zxmr_core::Instruction given as JSON
//! zxmr_devnet open-market <curator> <token>   OpenMarket: one collateral `token` priced by the curator
//! zxmr_devnet register-vault <operator>       RegisterVault in market 0 with a synthetic reserve wallet
//! zxmr_devnet message '<json>' <caller> <now> the whole `execute` message bytes, hex
//! zxmr_devnet state-account <program>         the state actor's account (base58)
//! zxmr_devnet hex <base58>                    an account id in hex
//! zxmr_devnet now                             the current time in LEZ milliseconds
//! zxmr_devnet decode <state-hex>              the state, as a summary
//!
//! Accounts are base58 (optionally `Public/`) or 64 hex characters.

use rand::{rngs::StdRng, SeedableRng};
use zxmr_core::{reserve_message, CollateralSpec, DepositTerms, Instruction, MarketParams};
use zxmr_monero::sim::SimWallet;
use zxmr_program_core::{devnet, state_account, State};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).unwrap_or_else(|| usage());
    match args.first().map(String::as_str) {
        Some("checkpoint") => println!("{}", hex::encode(borsh::to_vec(&devnet::checkpoint()).unwrap())),
        Some("header") => {
            let n: usize = arg(1).parse().unwrap_or_else(|_| usage());
            let mut relay = devnet::Relay::new();
            let ix = (0..n).map(|_| relay.next(&[])).last().unwrap_or_else(|| usage());
            print_ix(&ix);
        }
        Some("ix") => print_ix(&parse(arg(1))),
        Some("message") => {
            let ix = borsh::to_vec(&parse(arg(1))).unwrap();
            let caller = account(arg(2));
            let now: u64 = arg(3).parse().unwrap_or_else(|_| usage());
            let mut m = vec![1u8];
            m.extend(caller);
            m.extend(now.to_le_bytes());
            m.extend((ix.len() as u32).to_le_bytes());
            m.extend(ix);
            println!("{}", hex::encode(m));
        }
        Some("open-market") => {
            let (curator, token) = (account(arg(1)), account(arg(2)));
            let mut params = MarketParams::with_defaults(1000);
            params.timelock = 30_000;
            params.min_stake_bps = 0;
            let spec =
                CollateralSpec { token, feed: curator, secure_ratio_bps: 15_000, liquidation_ratio_bps: 12_000 };
            print_ix(&Instruction::OpenMarket { params, collaterals: vec![spec], stake_index: 0, stake: 1_000_000 });
        }
        Some("register-vault") => {
            let operator = account(arg(1));
            let wallet = SimWallet::random(&mut StdRng::seed_from_u64(7));
            let ownership = wallet.sign(reserve_message(1, &operator).as_bytes(), &mut StdRng::seed_from_u64(8));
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
        Some("now") => println!(
            "{}",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis()
        ),
        Some("decode") => {
            let bytes = hex::decode(arg(1).trim()).expect("hex");
            let s: State = borsh::from_slice(&bytes).expect("a zxmr state");
            let tip = s.program.chain.tip();
            let b = &s.program.bridge;
            let summary = serde_json::json!({
                "bytes": bytes.len(),
                "tip": { "height": tip.height, "hash": hex::encode(tip.hash) },
                "relayer": hex::encode(s.relayer),
                "markets": (0..8).filter_map(|m| b.market(m)).map(|m| serde_json::json!({
                    "id": m.id, "curator": hex::encode(m.curator),
                    "prices": m.collaterals.iter().map(|c| c.price.map(|p| p.collateral_per_xmr.to_string())).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "vaults": (0..8).filter_map(|v| b.vault(v)).map(|v| serde_json::json!({
                    "id": v.id, "market": v.market, "operator": hex::encode(v.operator), "collateral": v.collateral.to_string(),
                })).collect::<Vec<_>>(),
                "escrow": s.ledger.escrow.iter().map(|(t, a)| (hex::encode(t), a.to_string())).collect::<Vec<_>>(),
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
