//! Deploy the zxmr program to a LEZ v0.4.1 sequencer and drive it with raw
//! public transactions: initialize from a synthetic checkpoint, submit two
//! headers, fund collateral, open a market, approve an operator through the
//! timelock, set a price and register a vault. Each message is first run here
//! on records fetched from the sequencer as the run asks for them (a dry
//! run), then sent with the records it uses as claims and their accounts
//! declared. Prints each transaction's gas and the records it touched.
//!
//! ```text
//! LEE_WALLET_HOME_DIR=<wallet> zxmr_smoke <zxmr.bin> <payer> [<program address>]
//! ```
//!
//! `payer` is a funded public account of the wallet (base58); it signs every
//! message and is the header submitter, curator, price feed and operator. With a
//! program address the program is not deployed again.

use std::{collections::BTreeMap, time::Duration};

use anyhow::{anyhow, bail, Context as _, Result};
use common::transaction::LeeTransaction;
use lee::{
    public_transaction::{Message as TxMessage, WitnessSet},
    signature::Signer,
    AccountId, Actor, Authority, FeeDeclaration, PublicAccountEvidence, PublicTransaction,
};
use lee_core::{program::PdaSeed, signing_key::KeyType};
use program_loader_core::MAX_SEGMENT_DATA_LEN;
use rand::{rngs::StdRng, SeedableRng};
use sequencer_service_rpc::RpcClient as _;
use wallet::{max_fee_for, program_facades::program_loader::ProgramLoader, WalletCore};

type Wallet = WalletCore<sequencer_service_rpc::SequencerClient>;
use zxmr_core::{
    market_domain, reserve_message, tags, Change, CollateralSpec, DepositTerms, Instruction, Market, MarketParams,
    Vault,
};
use zxmr_monero::{
    keys::Network,
    sim::SimWallet,
    store::{RunError, Table},
};
use zxmr_program_core::{devnet, dry_run, record_account, state_seed, Claim, Message, Refusal, Root, State};

/// The collateral token of the smoke market (a name in the internal ledger).
/// The smoke market's timelock (ms).
const TIMELOCK: u64 = 30_000;
/// How far behind the wall clock `now` is put, so the next block's stamp is in the window.
const LAG: u64 = 5_000;

const TOKEN: [u8; 32] = *b"zxmr-smoke-collateral-token-0001";

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [bin, payer, rest @ ..] = args.as_slice() else {
        bail!("usage: zxmr_smoke <zxmr.bin> <payer> [<program address>]");
    };
    let payer: AccountId = payer.trim_start_matches("Public/").parse().map_err(|e| anyhow!("payer: {e:?}"))?;
    let mut w = WalletCore::from_env()?;

    let program = match rest.first() {
        Some(address) => address.parse().map_err(|e| anyhow!("program: {e:?}"))?,
        None => deploy(&mut w, std::fs::read(bin).context("program binary")?, payer).await?,
    };
    let state = AccountId::for_public_pda(&program, &PdaSeed::new(state_seed()));
    println!("program {program} (hex {})", hex::encode(program.value()));
    println!("state actor {state} (hex {})", hex::encode(state.value()));

    let me = *payer.value();
    // A synthetic chain whose tip, after the two headers below, is the wall clock.
    let now_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    let blocks = zxmr_monero::difficulty::DIFFICULTY_BLOCKS_COUNT as u64 + 2;
    let cp = devnet::checkpoint_from(now_s - blocks * devnet::BLOCK_TIME);
    let checkpoint = borsh::to_vec(&cp)?;
    let records: Vec<Vec<u8>> = State::new(cp.chain()?).records().into_iter().map(|(k, _)| k).collect();
    let init = Message::Initialize { checkpoint, admin: *payer.value() };
    send(&w, program, payer, "initialize", &init, &records).await?;
    report_root(&w, program).await?;

    let mut relay = devnet::Relay::at(&cp);
    for n in 1..=2 {
        execute(&w, program, payer, &format!("header {n}"), relay.next(&[])).await?;
    }
    let amount = 1_000_000_000_000;
    let claims = claims(&w, program, |s| s.fund(TOKEN, me, amount)).await?;
    let keys: Vec<Vec<u8>> = claims.iter().map(|c| c.key.clone()).collect();
    let fund = Message::Fund { caller: *payer.value(), token: TOKEN, amount, claims };
    send(&w, program, payer, "fund", &fund, &keys).await?;

    let mut params = MarketParams::with_defaults(1000);
    // A change can be executed for one timelock after it matures; blocks come every 15 s.
    params.timelock = TIMELOCK;
    let spec = CollateralSpec { token: TOKEN, feed: me, secure_ratio_bps: 15_000, liquidation_ratio_bps: 12_000 };
    let open = Instruction::OpenMarket {
        network: Network::Mainnet,
        params,
        collaterals: vec![spec],
        stake_index: 0,
        stake: 1_000_000_000,
    };
    // A fresh bridge numbers markets, changes and vaults from one counter
    // starting at 1.
    let (market, change, vault_id) = (1, 2, 3);
    execute(&w, program, payer, "open market", open).await?;
    let approve = Change::ApproveOperator { operator: me, cap: 1_000 * 1_000_000_000_000 };
    let proposed =
        execute(&w, program, payer, "propose approval", Instruction::Propose { market, change: approve }).await?;
    while now_ms()? < proposed + TIMELOCK + LAG + 1_000 {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    execute(&w, program, payer, "execute approval", Instruction::Execute { market, change }).await?;
    let price = Instruction::SetPrice { market, index: 0, collateral_per_xmr: 300_000_000 };
    execute(&w, program, payer, "set price", price).await?;
    let reserve = SimWallet::random(&mut StdRng::seed_from_u64(7));
    let domain = market_domain(program.value(), Network::Mainnet, market);
    let ownership = reserve.sign(reserve_message(&domain, &me).as_bytes(), &mut StdRng::seed_from_u64(8));
    let register = Instruction::RegisterVault {
        market,
        collateral_index: 0,
        reserve_address: reserve.address(),
        ownership,
        collateral: 10_000_000_000,
        terms: DepositTerms { bond_bps: 100, operator_fee_bps: 0 },
    };
    // Known limit: checking the reserve's signature without curve
    // acceleration, on top of re-encoding the state, runs past the 10M-cycle
    // cap, so this reverts. `examples/tests/smoke_flow.rs` runs it on the host.
    let registered = execute(&w, program, payer, "register vault", register).await;
    if let Err(e) = &registered {
        println!("KNOWN LIMIT: {e}: the guest runs out of cycles (README.md, Measured)");
    }

    let root = report_root(&w, program).await?;
    assert_eq!(root.head.chain.tip.height, devnet::BASE + 735 + 1);
    let m: Market = record(&w, program, Table::<u64, Market>::stored_key(tags::MARKET, &market))
        .await?
        .ok_or(anyhow!("no market"))?;
    assert_eq!(m.curator, me);
    assert!(m.approvals.contains_key(&me));
    assert_eq!(m.collaterals[0].price.as_ref().map(|p| p.collateral_per_xmr), Some(300_000_000));
    println!("ok: tip {}, market {market} with an approved operator and a price", root.head.chain.tip.height);
    if registered.is_ok() {
        let vault: Vault = record(&w, program, Table::<u64, Vault>::stored_key(tags::VAULT, &vault_id))
            .await?
            .ok_or(anyhow!("no vault"))?;
        assert_eq!(vault.operator, me);
        println!("ok: vault {vault_id} with {} collateral", vault.collateral);
    }
    println!("done");
    Ok(())
}

/// Run `ix` as `payer`, returning the `now` it was sent with.
async fn execute(w: &Wallet, program: AccountId, payer: AccountId, what: &str, ix: Instruction) -> Result<u64> {
    let now = now_ms()? - LAG;
    let me = *payer.value();
    let claims = claims(w, program, |s| s.execute(me, now, ix.clone()).map(drop)).await?;
    let keys: Vec<Vec<u8>> = claims.iter().map(|c| c.key.clone()).collect();
    let m = Message::Execute { caller: *payer.value(), now, ix: borsh::to_vec(&ix)?, claims };
    send(w, program, payer, what, &m, &keys).await?;
    Ok(now)
}

/// Dry-run `f` on the deployed records, fetching each as the run asks for
/// it: the claims a message running `f` carries.
async fn claims(
    w: &Wallet,
    program: AccountId,
    mut f: impl FnMut(&mut State) -> Result<(), Refusal>,
) -> Result<Vec<Claim>> {
    let root = report_root(w, program).await?;
    let mut fetched: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
    loop {
        let fetch = |k: &[u8]| fetched.get(k).cloned().ok_or_else(|| k.to_vec());
        match dry_run(&root, fetch, &mut f) {
            Ok((out, claims)) => {
                out.map_err(|e| anyhow!("refused in the dry run: {e:?}"))?;
                return Ok(claims);
            }
            Err(RunError::Fetch(key)) => {
                let value = record_bytes(w, program, &key).await?;
                fetched.insert(key, value);
            }
            Err(e) => bail!("dry run: {e:?}"),
        }
    }
}

/// A record's stored value, `None` if absent.
async fn record_bytes(w: &Wallet, program: AccountId, key: &[u8]) -> Result<Option<Vec<u8>>> {
    let account = AccountId::new(record_account(program.value(), key));
    let view = w.client_owned().get_account_view(Actor::new(account, program)).await.map_err(|e| anyhow!("{e}"))?;
    let bytes: Option<Vec<u8>> = view.map(|a| a.data.actor_state(program).to_vec());
    Ok(bytes.filter(|b| !b.is_empty()))
}

async fn record<T: borsh::BorshDeserialize>(w: &Wallet, program: AccountId, key: Vec<u8>) -> Result<Option<T>> {
    Ok(match record_bytes(w, program, &key).await? {
        Some(b) => Some(borsh::from_slice(&b)?),
        None => None,
    })
}

fn now_ms() -> Result<u64> {
    Ok(u64::try_from(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis())?)
}

/// Send `message` to the state actor, signed by `payer` (who pays and is the caller).
async fn send(
    w: &Wallet,
    program: AccountId,
    payer: AccountId,
    what: &str,
    message: &Message,
    records: &[Vec<u8>],
) -> Result<()> {
    let state = AccountId::for_public_pda(&program, &PdaSeed::new(state_seed()));
    let root = Actor::new(state, program);
    let caller = Actor::new(payer, program);
    let mut actors = vec![(root, Authority::None), (caller, Authority::Signer)];
    // Only the root PDA needs admission evidence, and only when `Initialize`
    // creates it: it is the root of that transaction, which no seed grant can
    // reach. The root admits each record it creates by granting the record's
    // seed in its `Apply` message, so records need declaring, not evidence.
    let evidence = if what == "initialize" {
        vec![PublicAccountEvidence::Pda { program, seed: PdaSeed::new(state_seed()) }]
    } else {
        Vec::new()
    };
    for key in records {
        let account = AccountId::new(record_account(program.value(), key));
        actors.push((Actor::new(account, program), Authority::None));
    }
    let nonce = w.get_accounts_nonces(&[payer]).await?[0];
    let secret = w.storage().key_chain().pub_account_secret(payer).ok_or(anyhow!("payer key not in wallet"))?;
    let signer = Signer::new(secret, nonce, KeyType::Schnorr, KeyType::Schnorr);
    let gas_limit = w.config().gas_limit;
    let fee = FeeDeclaration::new(payer, gas_limit, 0, max_fee_for(gas_limit));
    let bytes = borsh::to_vec(message)?;
    let tx_message = TxMessage::new(root, bytes.clone(), actors, BTreeMap::from([(payer, nonce)]), Some(fee), evidence);
    let witness = WitnessSet::sign(&tx_message, &w.zone().await?, &[signer]);
    let tx = PublicTransaction::new(tx_message, witness);
    let client = w.client_owned();
    let hash = client.send_transaction(LeeTransaction::Public(tx)).await.map_err(|e| anyhow!("{what}: {e}"))?;
    for _ in 0..120 {
        if let Some(receipt) = client.get_transaction_receipt(hash).await.map_err(|e| anyhow!("{e}"))? {
            println!(
                "{what}: {} records, {} message bytes, success {}, gas exec {} stor {}",
                records.len(),
                bytes.len(),
                receipt.success,
                receipt.fee.gas_exec,
                receipt.fee.gas_stor
            );
            if !receipt.success {
                bail!("{what} reverted");
            }
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    bail!("{what}: not included")
}

async fn report_root(w: &Wallet, program: AccountId) -> Result<Root> {
    let state = AccountId::for_public_pda(&program, &PdaSeed::new(state_seed()));
    let account = w
        .client_owned()
        .get_account_view(Actor::new(state, program))
        .await
        .map_err(|e| anyhow!("{e}"))?
        .ok_or(anyhow!("no root account"))?;
    let bytes: &[u8] = account.data.actor_state(program);
    Ok(borsh::from_slice(bytes)?)
}

async fn deploy(w: &mut Wallet, bytecode: Vec<u8>, payer: AccountId) -> Result<AccountId> {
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
    println!("deployed {program} in {} segments", segments.len());
    Ok(program)
}
