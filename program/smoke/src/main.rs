//! Deploy the zxmr program, with LEZ's token and ATA programs, to a LEZ
//! v0.4.1 sequencer and drive it with raw public transactions:
//!
//! 1. create a collateral token with the token program and mint some to the
//!    payer's associated holding;
//! 2. initialize zxmr from a synthetic checkpoint, submit two headers and
//!    create market 1's zXMR token;
//! 3. open the market (the stake goes into its escrow), approve an operator
//!    through the timelock, set a price, register a vault (collateral in),
//!    request a deposit (bond in), cancel it once it lapses (the bond out to
//!    the operator) and withdraw some collateral (out).
//!
//! Each zxmr message is first run here on records fetched from the sequencer
//! as the run asks for them (a dry run); it is sent with the records it uses
//! as claims, their accounts declared, and the token accounts its effects
//! reach declared too. Prints each transaction's gas, records and token calls,
//! and the token balances that moved.
//!
//! ```text
//! LEE_WALLET_HOME_DIR=<wallet> zxmr_smoke <zxmr.bin> <token.bin> <ata.bin> <payer> [<zxmr> <token> <ata>]
//! ```
//!
//! `payer` is a funded public account of the wallet (base58); it signs every
//! message and is the header submitter, curator, price feed, operator and
//! depositor. With program addresses the programs are not deployed again;
//! `-` for zxmr deploys a fresh one (a program initializes once).

use std::{collections::BTreeMap, time::Duration};

use anyhow::{anyhow, bail, Context as _, Result};
use common::transaction::LeeTransaction;
use lee::{
    public_transaction::{Message as TxMessage, WitnessSet},
    signature::{initial_key, Signer},
    AccountId, Actor, Authority, FeeDeclaration, PublicAccountEvidence, PublicTransaction,
};
use lee_core::{program::PdaSeed, signing_key::KeyType};
use program_loader_core::MAX_SEGMENT_DATA_LEN;
use rand::{rngs::StdRng, SeedableRng};
use sequencer_service_rpc::RpcClient as _;
use token_core::TokenState;
use wallet::{max_fee_for, program_facades::program_loader::ProgramLoader, WalletCore};

type Wallet = WalletCore<sequencer_service_rpc::SequencerClient>;
use zxmr_core::{
    market_domain, reserve_message, tags, Change, CollateralSpec, DepositTerms, Instruction, Market, MarketParams,
    Outcome, Returned, Vault,
};
use zxmr_monero::{
    keys::Network,
    sim::SimWallet,
    store::{RunError, Table},
};
use zxmr_program_core::{
    devnet, dry_run, record_account, state_seed,
    tokens::{escrow, zxmr_definition, AtaMessage, TokenMessage, TokenPlan, TokenPrograms},
    Claim, Message, Root, State,
};

/// The smoke market's timelock (ms).
const TIMELOCK: u64 = 30_000;
/// How long a deposit request waits for payment, and the grace after (ms).
const DEPOSIT_PERIOD: u64 = 5_000;
/// How far behind the wall clock `now` is put, so the next block's stamp is in the window.
const LAG: u64 = 5_000;
/// The collateral the payer starts with.
const MINTED: u128 = 1_000_000_000_000;

/// The programs and the payer.
struct Smoke {
    w: Wallet,
    payer: AccountId,
    zxmr: AccountId,
    tokens: TokenPrograms,
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [zxmr_bin, token_bin, ata_bin, payer, rest @ ..] = args.as_slice() else {
        bail!("usage: zxmr_smoke <zxmr.bin> <token.bin> <ata.bin> <payer> [<zxmr> <token> <ata>]");
    };
    let payer: AccountId = payer.trim_start_matches("Public/").parse().map_err(|e| anyhow!("payer: {e:?}"))?;
    let mut w = WalletCore::from_env()?;
    let parse = |s: &String| -> Result<AccountId> { s.parse().map_err(|e| anyhow!("program: {e:?}")) };
    let (zxmr, token, ata) = match rest {
        // `-` deploys a fresh zxmr against token programs already there.
        [z, t, a] if z == "-" => {
            let bytes = std::fs::read(zxmr_bin).context("zxmr binary")?;
            (deploy(&mut w, "zxmr", bytes, payer).await?, parse(t)?, parse(a)?)
        }
        [z, t, a] => (parse(z)?, parse(t)?, parse(a)?),
        [] => {
            let mut deployed = Vec::new();
            for (name, bin) in [("zxmr", zxmr_bin), ("token", token_bin), ("ata", ata_bin)] {
                let bytes = std::fs::read(bin).with_context(|| format!("{name} binary"))?;
                deployed.push(deploy(&mut w, name, bytes, payer).await?);
            }
            (deployed[0], deployed[1], deployed[2])
        }
        _ => bail!("give all three program addresses or none"),
    };
    println!("programs: zxmr {zxmr} token {token} ata {ata}");
    let tokens = TokenPrograms { token: *token.value(), ata: *ata.value() };
    let mut s = Smoke { w, payer, zxmr, tokens };

    let collateral = s.collateral_token().await?;
    let mine = s.ata_holding(&payer, &collateral);
    println!("collateral {collateral}: payer holds {} in {mine}", s.balance(mine).await?);

    // zxmr: a synthetic chain whose tip, after the two headers below, is the wall clock.
    let now_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    let blocks = zxmr_monero::difficulty::DIFFICULTY_BLOCKS_COUNT as u64 + 2;
    let cp = devnet::checkpoint_from(now_s - blocks * devnet::BLOCK_TIME);
    let records: Vec<Vec<u8>> = State::new(cp.chain()?).records().into_iter().map(|(k, _)| k).collect();
    let init = Message::Initialize { checkpoint: borsh::to_vec(&cp)?, admin: *payer.value(), tokens };
    s.send_zxmr("initialize", &init, &records, &TokenPlan::default(), true, &[]).await?;
    s.report_root().await?;
    let mut relay = devnet::Relay::at(&cp);
    for n in 1..=2 {
        s.execute(&format!("header {n}"), relay.next(&[])).await?;
    }

    // A fresh bridge numbers markets, changes, vaults and requests from one
    // counter starting at 1.
    let (market, change, vault_id, deposit) = (1, 2, 3, 4);
    let first_holding = s.w.create_new_account_public(None).0;
    s.w.store_persistent_data()?;
    let create = Message::CreateToken { market, holding: *first_holding.value() };
    let plan = tokens.create_token(zxmr.value(), market, *first_holding.value());
    s.send_zxmr("create token", &create, &[], &plan, false, &[first_holding]).await?;
    let zxmr_token = AccountId::new(zxmr_definition(zxmr.value(), market));
    println!("market {market}'s zXMR: {zxmr_token}");

    let me = *payer.value();
    let mut params = MarketParams::with_defaults(1000);
    // A change can be executed for one timelock after it matures; blocks come every 15 s.
    params.timelock = TIMELOCK;
    params.deposit_period = DEPOSIT_PERIOD;
    params.payment_grace = DEPOSIT_PERIOD;
    let spec = CollateralSpec {
        token: *collateral.value(),
        feed: me,
        secure_ratio_bps: 15_000,
        liquidation_ratio_bps: 12_000,
    };
    let stake = 1_000_000_000;
    let open =
        Instruction::OpenMarket { network: Network::Mainnet, params, collaterals: vec![spec], stake_index: 0, stake };
    s.execute("open market", open).await?;
    let escrow = AccountId::new(escrow(zxmr.value(), market, collateral.value()));
    assert_eq!(s.balance(escrow).await?, stake);
    let approve = Change::ApproveOperator { operator: me, cap: 1_000 * 1_000_000_000_000 };
    let proposed = s.execute("propose approval", Instruction::Propose { market, change: approve }).await?;
    while now_ms()? < proposed + TIMELOCK + LAG + 1_000 {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    s.execute("execute approval", Instruction::Execute { market, change }).await?;
    let price = Instruction::SetPrice { market, index: 0, collateral_per_xmr: 300_000_000 };
    s.execute("set price", price).await?;
    let reserve = SimWallet::random(&mut StdRng::seed_from_u64(7));
    let domain = market_domain(zxmr.value(), Network::Mainnet, market);
    let ownership = reserve.sign(reserve_message(&domain, &me).as_bytes(), &mut StdRng::seed_from_u64(8));
    let vault_collateral = 10_000_000_000;
    let terms = DepositTerms { bond_bps: 100, operator_fee_bps: 0 };
    let register = Instruction::RegisterVault {
        market,
        collateral_index: 0,
        reserve_address: reserve.address(),
        ownership,
        collateral: vault_collateral,
        terms,
    };
    s.execute("register vault", register).await?;
    assert_eq!(s.balance(escrow).await?, stake + vault_collateral);

    let request = Instruction::RequestDeposit { vault: vault_id, amount: 1_000_000_000_000, terms, curator_fee_bps: 0 };
    let requested = s.execute("request deposit", request).await?;
    let bond = s.balance(escrow).await? - stake - vault_collateral;
    println!("bond {bond} in escrow");
    assert!(bond > 0);
    while now_ms()? < requested + 2 * DEPOSIT_PERIOD + LAG + 1_000 {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let before = s.balance(mine).await?;
    s.execute("cancel deposit", Instruction::CancelDeposit { deposit }).await?;
    assert_eq!(s.balance(mine).await?, before + bond, "the lapsed bond goes to the operator");
    let withdrawn = 1_000_000_000;
    s.execute("withdraw collateral", Instruction::WithdrawCollateral { vault: vault_id, amount: withdrawn }).await?;
    assert_eq!(s.balance(escrow).await?, stake + vault_collateral - withdrawn);
    assert_eq!(s.balance(mine).await?, MINTED - stake - vault_collateral + withdrawn);

    let root = s.report_root().await?;
    assert_eq!(root.head.chain.tip.height, devnet::BASE + 735 + 1);
    let m: Market =
        s.record(Table::<u64, Market>::stored_key(tags::MARKET, &market)).await?.ok_or(anyhow!("no market"))?;
    assert!(m.approvals.contains_key(&me));
    let vault: Vault =
        s.record(Table::<u64, Vault>::stored_key(tags::VAULT, &vault_id)).await?.ok_or(anyhow!("no vault"))?;
    assert_eq!(vault.collateral, vault_collateral - withdrawn);
    println!(
        "ok: escrow {} (stake + collateral), payer {} of {MINTED}, zXMR supply {}",
        s.balance(escrow).await?,
        s.balance(mine).await?,
        s.supply(zxmr_token).await?
    );
    println!("done");
    Ok(())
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

    /// Run `ix` as the payer, returning the `now` it was sent with.
    async fn execute(&mut self, what: &str, ix: Instruction) -> Result<u64> {
        let now = now_ms()? - LAG;
        let me = *self.payer.value();
        let (out, claims) = self.dry_run(|s| s.execute(me, now, ix.clone())).await?;
        let plan = self.tokens.effects(self.zxmr.value(), &out.effects);
        let keys: Vec<Vec<u8>> = claims.iter().map(|c| c.key.clone()).collect();
        let m = Message::Execute { caller: me, now, ix: borsh::to_vec(&ix)?, claims };
        self.send_zxmr(what, &m, &keys, &plan, false, &[]).await?;
        Ok(now)
    }

    /// Dry-run `f` on the deployed records, fetching each as the run asks
    /// for it: what it returned (its effects) and the claims a message
    /// running `f` carries.
    async fn dry_run(
        &self,
        mut f: impl FnMut(&mut State) -> Result<Outcome<Returned>, zxmr_core::Error>,
    ) -> Result<(Outcome<Returned>, Vec<Claim>)> {
        let root = self.report_root().await?;
        let mut fetched: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
        loop {
            let fetch = |k: &[u8]| fetched.get(k).cloned().ok_or_else(|| k.to_vec());
            match dry_run(&root, fetch, &mut f) {
                Ok((out, claims)) => {
                    let out = out.map_err(|e| anyhow!("refused in the dry run: {e:?}"))?;
                    return Ok((out, claims));
                }
                Err(RunError::Fetch(key)) => {
                    let value = self.record_bytes(&key).await?;
                    fetched.insert(key, value);
                }
                Err(e) => bail!("dry run: {e:?}"),
            }
        }
    }

    /// Send `message` to zxmr's root, declaring the records `records`, the
    /// token actors `plan` reaches and the payer's actor (signing), signed
    /// also by `signers`.
    async fn send_zxmr(
        &mut self,
        what: &str,
        message: &Message,
        records: &[Vec<u8>],
        plan: &TokenPlan,
        initialize: bool,
        new_signers: &[AccountId],
    ) -> Result<()> {
        let program = self.zxmr;
        let state = AccountId::for_public_pda(&program, &PdaSeed::new(state_seed()));
        let root = Actor::new(state, program);
        let mut actors = vec![(root, Authority::None), (Actor::new(self.payer, program), Authority::Signer)];
        for key in records {
            let account = AccountId::new(record_account(program.value(), key));
            actors.push((Actor::new(account, program), Authority::None));
        }
        for d in plan.actors() {
            let actor = Actor::new(AccountId::new(d.actor.account), AccountId::new(d.actor.program));
            actors.push((actor, if d.signer { Authority::Signer } else { Authority::None }));
        }
        // Only the root PDA needs admission evidence, and only when
        // `Initialize` creates it: it is the root of that transaction, which
        // no seed grant can reach. The root admits each record it creates,
        // and each token PDA it names, by granting the seed.
        let pda = initialize.then(|| PublicAccountEvidence::Pda { program, seed: PdaSeed::new(state_seed()) });
        let gas = self.submit_with(what, root, message, actors, new_signers, new_signers, pda).await?;
        println!(
            "  {} records, {} token calls ({} actors); exec gas {gas}",
            records.len(),
            plan.calls.len(),
            plan.actors().len()
        );
        Ok(())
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
        let w = &self.w;
        let mut accounts = vec![self.payer];
        accounts.extend(signers.iter().filter(|a| **a != self.payer));
        let nonces = w.get_accounts_nonces(&accounts).await?;
        let mut keys = Vec::new();
        let mut evidence: Vec<PublicAccountEvidence> = pda.into_iter().collect();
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
                if !receipt.success {
                    bail!("{what} reverted");
                }
                return Ok(receipt.fee.gas_exec);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        bail!("{what}: not included")
    }

    /// A record's stored value, `None` if absent.
    async fn record_bytes(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        let program = self.zxmr;
        let account = AccountId::new(record_account(program.value(), key));
        let view =
            self.w.client_owned().get_account_view(Actor::new(account, program)).await.map_err(|e| anyhow!("{e}"))?;
        let bytes: Option<Vec<u8>> = view.map(|a| a.data.actor_state(program).to_vec());
        Ok(bytes.filter(|b| !b.is_empty()))
    }

    async fn record<T: borsh::BorshDeserialize>(&self, key: Vec<u8>) -> Result<Option<T>> {
        Ok(match self.record_bytes(&key).await? {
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

    async fn report_root(&self) -> Result<Root> {
        let program = self.zxmr;
        let state = AccountId::for_public_pda(&program, &PdaSeed::new(state_seed()));
        let account = self
            .w
            .client_owned()
            .get_account_view(Actor::new(state, program))
            .await
            .map_err(|e| anyhow!("{e}"))?
            .ok_or(anyhow!("no root account"))?;
        Ok(borsh::from_slice(account.data.actor_state(program))?)
    }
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
