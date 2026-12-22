//! "Push a false header": a header on a `FraudProof` attestation that is
//! false on purpose, so a person can play with the fraud-proof protocol: a
//! watcher flags it (`invalid_pow`), they challenge it from Disputes, and the
//! forger, which never answers, loses its stake to the challenger.
//!
//! It is what `zxmr_smoke forge` (`tools/demo-forge.sh`) does, through this
//! module's own LEZ and Monero access:
//!
//! 1. a **new account** of the LEZ wallet, the forger, never the person's own
//!    relayer account, so the person's stake is never at risk;
//! 2. the configured account pays it just the stake and the fees ([`FEES`]);
//! 3. the forger stakes as a relayer on the attestation, claims the cache of
//!    the block's RandomX seed (true: the dispute is over the hash part),
//! 4. and claims a **sibling** of the node's block at the attestation's tip
//!    plus one: that block with its nonce changed, with a RandomX hash of
//!    zero. It meets any difficulty and is not the block's hash, so a watcher
//!    lists it as `invalid_pow` and Disputes offers Challenge. The forger
//!    answers nothing, so a challenger wins by timeout one response window
//!    after the challenge.
//!
//! It is refused on mainnet (the module's network or the attestation
//! module's) and on an attestation that is not `FraudProof`. Both calls
//! ([`status`], [`forge`]) say why, in words for the Relay page: the view
//! draws them. Funding and fees are the person's to lose: the confirmation
//! says so first.

use std::sync::atomic::{AtomicBool, Ordering};

use monero_attestation_types::{
    dry_run, record_account, state_account, Attestation, AttestationHead, AttestationMessage, CacheWork, Claim,
    FraudProofParams, HeaderWork, PowMode,
};
use monero_lightclient::{block::hash_block, chain::seed_height, fraud::CacheCommit};
use monero_randomx::{
    fraud::RandomX,
    prover::{Run, SealedCache},
};
use serde_json::{json, Value};
use zxmr_program_types::tokens::NATIVE_TOKEN_PROGRAM;

use crate::{
    curate::fmt::{native_meta, units},
    headers::{duration, group},
    AccountId, Chain, Config, Hash, Lez, Result,
};

/// What the forger gets for its fees, beside its stake (base units): three
/// transactions of its own (stake, cache claim, header claim). What is left
/// stays in the throwaway account.
pub const FEES: u128 = 2_000_000_000;

/// What `monero_attestation_module` is set to, as far as a false header
/// needs it: the same node and attestation the Relay page shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RelaySetup {
    /// `mainnet`, `stagenet`, `testnet` or `regtest`: the module's network.
    pub network: String,
    /// The attestation it relays to and reads, hex; empty if none.
    pub attestation: String,
    /// The LEZ account it signs with (the relayer's), hex; "" if none.
    pub account: String,
    /// Why the attestation module will not send to that attestation (its
    /// program check failed), if it will not.
    pub check_failed: Option<String>,
}

/// A block of the node, as `monero_attestation_module`'s `block(height)`
/// gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeBlock {
    pub height: u64,
    pub hash: Hash,
    /// The serialized header.
    pub header: Vec<u8>,
    /// The root of its transaction tree.
    pub tx_root: Hash,
    /// Its transaction count, the miner transaction included.
    pub tx_count: u64,
}

/// Why a false header cannot be pushed now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// A code the view may branch on; the words are `reason`.
    pub code: &'static str,
    pub reason: String,
    /// What to do about it: `settings`, or empty.
    pub action: &'static str,
}

fn refuse<T>(code: &'static str, reason: impl Into<String>) -> std::result::Result<T, Refusal> {
    let action = if matches!(code, "no_attestation" | "no_account") { "settings" } else { "" };
    Err(Refusal { code, reason: reason.into(), action })
}

/// What a false header would do, if nothing stops it.
struct Plan {
    program: AccountId,
    head: AttestationHead,
    params: FraudProofParams,
    funder: AccountId,
    balance: u128,
    /// The attestation's final tip.
    tip: u64,
    /// The block the false header is a sibling of.
    block: NodeBlock,
    /// The seed block of its RandomX hash.
    seed_hash: Hash,
}

impl Plan {
    fn stake(&self) -> u128 {
        self.params.stake
    }

    fn cost(&self) -> u128 {
        self.params.stake.saturating_add(FEES)
    }
}

/// Mainnet is never played with: neither this module's network nor the
/// attestation module's may be it.
fn is_mainnet(config: &Config, relay: &RelaySetup) -> bool {
    config.network == "mainnet" || relay.network == "mainnet"
}

/// Everything a false header needs, or the first reason it cannot be pushed.
/// Reads LEZ and the node; sends nothing. The node's block is read only once
/// everything else is in order.
fn plan(chain: &impl Chain, lez: &impl Lez, config: &Config) -> std::result::Result<Plan, Refusal> {
    plan_with(chain, lez, config, &relay_setup(chain)?)
}

/// What the attestation module is set to, or why it cannot be read.
fn relay_setup(chain: &impl Chain) -> std::result::Result<RelaySetup, Refusal> {
    chain.relay_setup().map_err(|e| Refusal {
        code: "no_attestation_module",
        reason: format!("Your node cannot read the attestation yet: {e}"),
        action: "",
    })
}

fn plan_with(
    chain: &impl Chain,
    lez: &impl Lez,
    config: &Config,
    relay: &RelaySetup,
) -> std::result::Result<Plan, Refusal> {
    if is_mainnet(config, relay) {
        return refuse("mainnet", "A false header is never pushed on Monero's mainnet.");
    }
    if relay.attestation.is_empty() {
        return refuse("no_attestation", "No attestation is set yet: set one in Settings first.");
    }
    let program = crate::hash(&relay.attestation).map_err(|e| Refusal {
        code: "no_attestation",
        reason: format!("The attestation is not a program account: {e}"),
        action: "settings",
    })?;
    // The relayer's account pays: the one Relay · Headers shows, the attestation module's.
    let account = hex::decode(relay.account.trim()).ok().and_then(|a| <AccountId>::try_from(a).ok());
    let Some(funder) = account.filter(|a| *a != [0; 32]) else {
        return refuse(
            "no_account",
            "Select the relayer account in the LEZ wallet first (Relay · Stakes): it pays for the false header.",
        );
    };
    let head = match attestation_head(lez, &program, &relay.account) {
        Ok(h) => h,
        Err(e) => {
            return match crate::absent_code(&e) {
                Some(crate::WALLET_CLOSED) => {
                    refuse("wallet_closed", "Unlock your LEZ wallet first: your node signs with it.")
                }
                Some(code) if code.ends_with(crate::NOT_DEPLOYED) => {
                    refuse("attestation_not_deployed", "The attestation is not on LEZ yet.")
                }
                Some(_) => refuse("attestation_not_initialized", "The attestation is not started yet."),
                None => refuse("attestation_unreadable", format!("The attestation cannot be read: {e}")),
            };
        }
    };
    let PowMode::FraudProof(params) = head.config.pow else {
        return refuse(
            "not_fraud_proof",
            "This attestation does not check headers by fraud proofs, so a false header would never be challenged: \
             there is nothing to play with.",
        );
    };
    if let Some(why) = &relay.check_failed {
        return refuse("attestation_unverified", format!("Your node will not send to this attestation: {why}"));
    }
    let tip = head.chain.tip.height;
    let count = chain.node_height().map_err(|e| Refusal {
        code: "node_unreadable",
        reason: format!("The Monero node cannot be read: {e}"),
        action: "",
    })?;
    // The false header is a sibling of the node's block at tip + 1: the node
    // must have it.
    if count <= tip + 1 {
        let what = if relay.network == "regtest" || config.network == "regtest" {
            "mine a block first"
        } else {
            "wait for the next block"
        };
        return refuse(
            "no_block",
            format!("The Monero node has no block above the attestation's tip ({}) yet: {what}.", group(tip)),
        );
    }
    let balance = lez.native_balance(&hex::encode(funder)).unwrap_or(0);
    let cost = params.stake.saturating_add(FEES);
    if balance < cost {
        let sym = native_meta();
        return refuse(
            "too_poor",
            format!(
                "A false header costs {} (the throwaway account's stake and fees) and your account holds {}.",
                units(cost, Some(&sym)),
                units(balance, Some(&sym))
            ),
        );
    }
    let block = chain.node_block(tip + 1).map_err(|e| Refusal {
        code: "node_unreadable",
        reason: format!("The Monero node's block {} cannot be read: {e}", group(tip + 1)),
        action: "",
    })?;
    let seed_at = seed_height(block.height);
    let seed_hash = if seed_at == block.height {
        block.hash
    } else {
        chain
            .node_block(seed_at)
            .map_err(|e| Refusal {
                code: "node_unreadable",
                reason: format!("The Monero node's block {} cannot be read: {e}", group(seed_at)),
                action: "",
            })?
            .hash
    };
    Ok(Plan { program, head, params, funder, balance, tip, block, seed_hash })
}

/// The attestation's root, with the codes of an attestation that is not set
/// up ([`crate::absent_code`]).
fn attestation_head(lez: &impl Lez, program: &AccountId, account: &str) -> Result<AttestationHead> {
    let data = crate::actor_state_of(lez, &state_account(program), program)?.ok_or_else(|| {
        let id = hex::encode(program);
        match crate::deploy::absent(lez, program, account) {
            crate::NOT_DEPLOYED => format!("attestation_{}: no program is deployed at {id}", crate::NOT_DEPLOYED),
            crate::NOT_INITIALIZED => {
                format!("attestation_{}: the attestation {id} is deployed but not initialized", crate::NOT_INITIALIZED)
            }
            code => format!("{code}: LEZ gave no account at {id}: is the LEZ wallet unlocked and synced?"),
        }
    })?;
    borsh::from_slice(&data).map_err(|e| format!("attestation root: {e}"))
}

/// Whether a false header may be pushed now, and what it would cost and say,
/// for the Relay page: `{ hidden, available, code, reason, action, network,
/// height, tip, funder, balance, stake, fees, cost, challengeWindowMs,
/// responseWindowMs, challengerBond, confirm: { title, lines, button } }`.
/// `hidden` on mainnet: the page does not show the button at all. Amounts
/// are decimal strings of the native token's base units. Never fails: what
/// cannot be read is the reason.
pub fn status(chain: &impl Chain, lez: &impl Lez, config: &Config) -> Value {
    let relay = match relay_setup(chain) {
        Ok(r) => r,
        Err(r) => {
            let (hidden, network) = (config.network == "mainnet", config.network.clone());
            return json!({ "hidden": hidden, "available": false, "code": r.code, "reason": r.reason, "action": "", "network": network });
        }
    };
    let network = if relay.network.is_empty() { config.network.clone() } else { relay.network.clone() };
    match plan_with(chain, lez, config, &relay) {
        Ok(p) => {
            let second = p.head.config.second.max(1);
            let sym = native_meta();
            let (stake, fees, cost) = (p.stake(), FEES, p.cost());
            json!({
                "hidden": false,
                "available": true,
                "code": "ok",
                "reason": "",
                "action": "",
                "network": network,
                "height": p.block.height,
                "tip": p.tip,
                "funder": hex::encode(p.funder),
                "balance": p.balance.to_string(),
                "stake": stake.to_string(),
                "fees": fees.to_string(),
                "cost": cost.to_string(),
                "challengeWindowMs": ms(p.params.challenge_window, second),
                "responseWindowMs": ms(p.params.response_window, second),
                "challengerBond": p.params.challenger_bond.to_string(),
                "confirm": confirm(&p, &sym),
            })
        }
        Err(r) => json!({
            "hidden": r.code == "mainnet",
            "available": false,
            "code": r.code,
            "reason": r.reason,
            "action": r.action,
            "network": network,
        }),
    }
}

/// Attestation clock units to milliseconds.
fn ms(units: u64, second: u64) -> u64 {
    u64::try_from(u128::from(units) * 1000 / u128::from(second)).unwrap_or(u64::MAX)
}

/// What the confirmation says before anything is sent.
fn confirm(p: &Plan, sym: &crate::curate::model::TokenMeta) -> Value {
    let second = p.head.config.second.max(1);
    let share = (10_000 - u64::from(p.params.burn_bps.min(10_000))) / 100;
    let lines = vec![
        format!(
            "Your node will push a header for Monero block {} that is false on purpose: a copy of the real block with \
             another nonce, claimed with a hash of zero. A watcher can flag it, and you can challenge it in Disputes.",
            group(p.block.height)
        ),
        "It is pushed by a new throwaway relayer account, not by your relayer account: your own stake is never at risk."
            .to_owned(),
        format!(
            "Your account {} pays the throwaway account {}: its stake of {} and {} for fees. You do not get it back. \
             Nobody answers for the false header, so once it is challenged the stake is lost: the challenger takes {}% \
             of it and the rest is burnt.",
            crate::account_short(&hex::encode(p.funder)),
            units(p.cost(), Some(sym)),
            units(p.stake(), Some(sym)),
            units(FEES, Some(sym)),
            share
        ),
        format!(
            "The claim stands open to challenges for {}, then it would be accepted as Monero's block {}.",
            duration(ms(p.params.challenge_window, second)),
            group(p.block.height)
        ),
    ];
    json!({ "title": "Push a false header?", "lines": lines, "button": "Push the false header" })
}

/// Refuses a second false header while one is being sent: it makes accounts
/// and sends several transactions, and the person's second click would race
/// the first.
struct Running<'a>(&'a AtomicBool);

static RUNNING: AtomicBool = AtomicBool::new(false);

impl<'a> Running<'a> {
    fn take(flag: &'a AtomicBool) -> Result<Self> {
        if flag.swap(true, Ordering::SeqCst) {
            return Err("a false header is being pushed already: wait for it".into());
        }
        Ok(Running(flag))
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Push a false header (see the module's documentation). Returns `{ forger,
/// height, claim, cacheClaim, blockHash, realBlockHash, claimedAt,
/// windowEndsAt, challengeWindowMs, responseWindowMs, funded, stake, fees,
/// funder, text }`: the throwaway account, the height claimed, the claim's
/// id, the false block's hash and the real one's, the clocks of the
/// attestation (a claim is open to challenges until `windowEndsAt`), what was
/// paid into the account and a sentence for the page. Takes a minute: a
/// RandomX cache, a funding transfer and three transactions, each waited for.
///
/// `step` is told the part it is at, in words (for the job that runs it).
pub fn forge(chain: &impl Chain, lez: &impl Lez, config: &Config, step: &dyn Fn(&str)) -> Result<Value> {
    step("Checking the attestation and Monero's block");
    let p = plan(chain, lez, config).map_err(|r| r.reason)?;
    let _running = Running::take(&RUNNING)?;
    let program = p.program;

    // The node's block, its nonce (the header's last four bytes) changed.
    let mut header = p.block.header.clone();
    let real = hash_block(&header, &p.block.tx_root, p.block.tx_count).map_err(|e| format!("header: {e:?}"))?;
    let n = header.len();
    if n <= 4 {
        return Err("the node's header is too short".into());
    }
    for b in &mut header[n - 4..] {
        *b ^= 0x5a;
    }
    let forged =
        hash_block(&header, &p.block.tx_root, p.block.tx_count).map_err(|e| format!("forged header: {e:?}"))?;
    if forged.hash == real.hash {
        return Err("the changed header has the real block's hash".into());
    }

    // The block's RandomX cache (seconds in a release build), before any
    // account is made or paid: a failure here costs nothing.
    step("Computing the block's RandomX cache");
    let seed = seed(&p.seed_hash)?;
    let (true_r, steps) = true_hash(&seed, &forged.pow_blob);
    if true_r == [0; 32] {
        return Err("the false block's true RandomX hash is zero".into());
    }

    // The forger: a new account of the wallet, paid its stake and its fees,
    // then paying its own transactions. The wallet keeps its key.
    step("Making the throwaway account and paying it");
    let forger_hex = lez.new_account()?;
    let forger = crate::hash(&forger_hex)?;
    lez.persist()?;
    lez.transfer(&hex::encode(p.funder), &forger_hex, p.cost())
        .map_err(|e| format!("paying the throwaway account {}: {e}", crate::account_short(&forger_hex)))?;

    let stage = |what: &str, e: String| {
        format!("{what} (the throwaway account is {}): {e}", crate::account_address(&forger_hex))
    };
    step("Staking the throwaway account");
    let now = lez.now_ms()?;
    let (out, claims) = dry(lez, &program, &p.head, |a| a.stake(&forger, now))?;
    out.map_err(|e| stage("the stake is refused", format!("{e:?}")))?;
    send(lez, &program, &forger, &AttestationMessage::Stake { relayer: forger, now, claims }, true)
        .map_err(|e| stage("staking failed", e))?;

    // Its cache claim of the seed: true (the dispute is over the hash part).
    step("Claiming the block's RandomX cache");
    let work = CacheWork { key: seed.key, commit: seed.commit, steps: seed.steps };
    let now = lez.now_ms()?;
    let (out, claims) = dry(lez, &program, &p.head, |a| a.claim_cache(&forger, &work, &seed.programs, &RandomX, now))?;
    let cache = out.map_err(|e| stage("the cache claim is refused", format!("{e:?}")))?;
    let m = AttestationMessage::ClaimCache { claimant: forger, now, work, programs: seed.programs.clone(), claims };
    send(lez, &program, &forger, &m, false).map_err(|e| stage("the cache claim failed", e))?;

    // The false header claim: the true run's steps, a RandomX hash of zero.
    step("Claiming the false header");
    let work = HeaderWork { r: [0; 32], steps, cache, parent: None };
    let now = lez.now_ms()?;
    let (out, claims) = dry(lez, &program, &p.head, |a| {
        a.claim_header(&forger, &header, &p.block.tx_root, p.block.tx_count, &work, now)
    })?;
    let claim = out.map_err(|e| stage("the header claim is refused", format!("{e:?}")))?;
    let m = AttestationMessage::ClaimHeader {
        claimant: forger,
        now,
        header: header.clone(),
        tx_root: p.block.tx_root,
        tx_count: p.block.tx_count,
        work,
        claims,
    };
    send(lez, &program, &forger, &m, false).map_err(|e| stage("the header claim failed", e))?;

    step("Reading the claim back");
    let head = attestation_head(lez, &program, &hex::encode(p.funder))?;
    let (height, _) = dry(lez, &program, &head, |a| a.fraud().pending_block(&forged.hash).map(|b| b.entry.height))?;
    let height = height.unwrap_or(p.block.height);
    Ok(outcome(
        &p,
        &forger_hex,
        Claimed { height, claim, cache, false_hash: forged.hash, real_hash: real.hash, at: now },
    ))
}

/// What a false header made.
struct Claimed {
    height: u64,
    claim: Hash,
    cache: Hash,
    false_hash: Hash,
    real_hash: Hash,
    /// The clock the claim was dated with.
    at: u64,
}

/// What [`forge`] returns.
fn outcome(p: &Plan, forger_hex: &str, c: Claimed) -> Value {
    let second = p.head.config.second.max(1);
    let window_ms = ms(p.params.challenge_window, second);
    let funded = p.cost();
    let text = format!(
        "Pushed a false header for height {} from the throwaway account {}, paid {} from your account. \
         Your node's watcher flags it once it has checked it; then challenge it in Disputes within {}.",
        group(c.height),
        crate::account_short(forger_hex),
        units(funded, Some(&native_meta())),
        duration(window_ms)
    );
    json!({
        "forger": forger_hex,
        "height": c.height,
        "claim": hex::encode(c.claim),
        "cacheClaim": hex::encode(c.cache),
        "blockHash": hex::encode(c.false_hash),
        "realBlockHash": hex::encode(c.real_hash),
        "claimedAt": c.at,
        "windowEndsAt": c.at.saturating_add(p.params.challenge_window),
        "challengeWindowMs": window_ms,
        "responseWindowMs": ms(p.params.response_window, second),
        "funder": hex::encode(p.funder),
        "funded": funded.to_string(),
        "stake": p.stake().to_string(),
        "fees": FEES.to_string(),
        "text": text,
    })
}

/// Dry-run `f` on the attestation's records, fetching each it asks for from
/// LEZ: what it returned and the claims a message running it carries.
fn dry<T>(
    lez: &impl Lez,
    program: &AccountId,
    head: &AttestationHead,
    f: impl FnMut(&mut Attestation) -> T,
) -> Result<(T, Vec<Claim>)> {
    let fetch = |key: &[u8]| crate::actor_state_of(lez, &record_account(program, key), program);
    let (out, _, claims) = dry_run(head, fetch, f).map_err(|e| format!("dry run: {e:?}"))?;
    Ok((out, claims))
}

/// Send `m` to the attestation's root: its records declared, `signer`
/// signing as its actor under the attestation and, with `deposit`, paying
/// from its native balance into the attestation's vault (a stake).
fn send(lez: &impl Lez, program: &AccountId, signer: &AccountId, m: &AttestationMessage, deposit: bool) -> Result<()> {
    let vault = state_account(program);
    let mut actors = vec![(vault, *program, false)];
    actors.extend(m.declared_records().iter().map(|k| (record_account(program, k), *program, false)));
    actors.push((*signer, *program, true));
    if deposit {
        actors.push((vault, NATIVE_TOKEN_PROGRAM, false));
        actors.push((*signer, NATIVE_TOKEN_PROGRAM, true));
    }
    lez.send(
        actors.iter().map(|a| hex::encode(a.0)).collect(),
        0,
        actors.iter().map(|a| a.2).collect(),
        borsh::to_vec(m).map_err(|e| e.to_string())?,
        actors.iter().map(|a| hex::encode(a.1)).collect(),
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// RandomX, as logos-monero-attestation's duties run it (`duties::seed` and
// `duties::true_hash`), without keeping the 256 MiB cache after the call.

/// A seed's cache, and what a cache claim of it says.
struct Seed {
    key: Hash,
    steps: u64,
    commit: CacheCommit,
    programs: Vec<u8>,
    sealed: std::sync::Arc<SealedCache>,
}

fn seed(key: &Hash) -> Result<Seed> {
    let mut run = Run::cache(key).ok_or("RandomX: bad seed key")?;
    let steps = run.run_to_end();
    let (root, programs_hash) = run.cache_commit().ok_or("RandomX: the cache part did not halt")?;
    let programs = borsh::to_vec(&run.state().superscalar).map_err(|e| e.to_string())?;
    let sealed = std::sync::Arc::new(run.into_sealed().ok_or("RandomX: no cache")?);
    Ok(Seed { key: *key, steps, commit: CacheCommit { root, programs: programs_hash }, programs, sealed })
}

/// The RandomX hash of `blob` under `seed` and the steps its hash part takes.
fn true_hash(seed: &Seed, blob: &[u8]) -> (Hash, u64) {
    let mut run = Run::hash(seed.sealed.clone(), blob);
    run.set_interval(0);
    let steps = run.run_to_end();
    let r = run.state().result().expect("a halted hash part has a hash");
    (r, steps)
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::BTreeMap};

    use monero_attestation_types::devnet;
    use monero_lightclient::{fraud::StepMachine, store::Partial};

    use super::*;

    /// The node, the attestation module and LEZ as a test sets them.
    struct World {
        relay: RelaySetup,
        blocks: u64,
    }

    impl Chain for World {
        fn evidence(&self, _: &str) -> Result<crate::Evidence> {
            Err("no evidence".into())
        }
        fn relay_setup(&self) -> Result<RelaySetup> {
            Ok(self.relay.clone())
        }
        fn node_height(&self) -> Result<u64> {
            Ok(self.blocks)
        }
        fn node_block(&self, height: u64) -> Result<NodeBlock> {
            Ok(NodeBlock { height, hash: [height as u8; 32], header: vec![7; 80], tx_root: [1; 32], tx_count: 1 })
        }
    }

    /// LEZ with the accounts it is given, and the transfers it was asked for.
    #[derive(Default)]
    struct Ledger {
        accounts: BTreeMap<String, Value>,
        balances: BTreeMap<String, u128>,
        sends: RefCell<Vec<String>>,
        made: RefCell<u32>,
    }

    impl Lez for Ledger {
        fn send(&self, _: Vec<String>, _: u64, _: Vec<bool>, _: Vec<u8>, _: Vec<String>) -> Result<Value> {
            self.sends.borrow_mut().push("send".into());
            Err("no sends".into())
        }
        fn account(&self, id: &str) -> Result<Value> {
            Ok(self.accounts.get(id).cloned().unwrap_or(Value::Null))
        }
        fn native_balance(&self, id: &str) -> Result<u128> {
            Ok(self.balances.get(id).copied().unwrap_or(0))
        }
        fn new_account(&self) -> Result<String> {
            *self.made.borrow_mut() += 1;
            Ok(hex::encode([0xee; 32]))
        }
        fn transfer(&self, _: &str, _: &str, _: u128) -> Result<()> {
            self.sends.borrow_mut().push("transfer".into());
            Ok(())
        }
    }

    const ATT: AccountId = [0x6b; 32];
    const ME: AccountId = [0x71; 32];

    fn params() -> FraudProofParams {
        FraudProofParams {
            machine: RandomX.id(),
            challenge_window: 600_000,
            response_window: 300_000,
            stake: 20_000_000_000,
            burn_bps: 5_000,
            withdraw_delay: 60_000,
            challenger_bond: 5_000_000_000,
            split: 16,
        }
    }

    fn config(network: &str) -> Config {
        Config { network: network.into(), account: hex::encode(ME), ..Config::default() }
    }

    /// The devnet attestation's tip: 735 blocks from 3,000,000.
    const TIP: u64 = devnet::BASE + 734;

    fn world(network: &str) -> World {
        World {
            relay: RelaySetup {
                network: network.into(),
                attestation: hex::encode(ATT),
                account: hex::encode(ME),
                check_failed: None,
            },
            blocks: TIP + 5,
        }
    }

    fn root_account(head: &AttestationHead) -> Value {
        json!({ "nonce": "0", "actor_states": [{ "program": hex::encode(ATT), "data": hex::encode(borsh::to_vec(head).unwrap()) }] })
    }

    /// An attestation on LEZ, its tip [`TIP`], in the given mode, with `ME` holding `balance`.
    fn ledger(pow: PowMode, balance: u128) -> Ledger {
        let head = devnet::checkpoint().start(pow, 1_700_100_000_000).unwrap().head();
        let mut l = Ledger::default();
        l.accounts.insert(hex::encode(state_account(&ATT)), root_account(&head));
        l.balances.insert(hex::encode(ME), balance);
        l
    }

    fn fraud() -> PowMode {
        PowMode::FraudProof(params())
    }

    #[test]
    fn mainnet_is_refused_and_hidden() {
        let l = ledger(fraud(), 100_000_000_000);
        // By this module's network, and by the attestation module's.
        for (mine, theirs) in [("mainnet", "regtest"), ("regtest", "mainnet"), ("mainnet", "mainnet")] {
            let s = status(&world(theirs), &l, &config(mine));
            assert_eq!(s["hidden"], true, "{mine}/{theirs}");
            assert_eq!(s["available"], false);
            assert_eq!(s["code"], "mainnet");
            let e = forge(&world(theirs), &l, &config(mine), &|_| {}).unwrap_err();
            assert!(e.contains("mainnet"), "{e}");
        }
        assert_eq!(*l.made.borrow(), 0, "no account was made");
        assert!(l.sends.borrow().is_empty(), "nothing was sent");
    }

    #[test]
    fn an_attestation_that_is_not_fraud_proof_is_refused() {
        let l = ledger(PowMode::Unchecked, 100_000_000_000);
        let s = status(&world("regtest"), &l, &config("regtest"));
        assert_eq!(s["hidden"], false);
        assert_eq!(s["available"], false);
        assert_eq!(s["code"], "not_fraud_proof");
        assert!(s["reason"].as_str().unwrap().contains("fraud proofs"));
        let e = forge(&world("regtest"), &l, &config("regtest"), &|_| {}).unwrap_err();
        assert!(e.contains("nothing to play with"), "{e}");
        assert_eq!(*l.made.borrow(), 0);
        assert!(l.sends.borrow().is_empty());
    }

    #[test]
    fn what_is_missing_is_said() {
        let rich = 100_000_000_000;
        let code = |w: &World, l: &Ledger, c: &Config| status(w, l, c)["code"].as_str().unwrap().to_owned();
        // No attestation set.
        let mut w = world("regtest");
        w.relay.attestation.clear();
        assert_eq!(code(&w, &ledger(fraud(), rich), &config("regtest")), "no_attestation");
        // No account.
        let mut w = world("regtest");
        w.relay.account.clear();
        assert_eq!(code(&w, &ledger(fraud(), rich), &config("regtest")), "no_account");
        w.relay.account = hex::encode([0; 32]);
        assert_eq!(code(&w, &ledger(fraud(), rich), &config("regtest")), "no_account");
        // Another role's account is not the relayer's.
        let mut c = config("regtest");
        c.accounts.curator = hex::encode([9; 32]);
        c.accounts.oracle = hex::encode([8; 32]);
        assert_eq!(status(&world("regtest"), &ledger(fraud(), rich), &c)["funder"], hex::encode(ME));
        // A locked wallet: LEZ answers nothing at all.
        let s = status(&world("regtest"), &Ledger::default(), &config("regtest"));
        assert_eq!(s["code"], "wallet_closed");
        assert!(s["reason"].as_str().unwrap().contains("Unlock"));
        // The attestation module will not send to it.
        let mut w = world("regtest");
        w.relay.check_failed = Some("its build id is not the reviewed one".into());
        let s = status(&w, &ledger(fraud(), rich), &config("regtest"));
        assert_eq!(s["code"], "attestation_unverified");
        assert!(s["reason"].as_str().unwrap().contains("reviewed"));
        // No block above the tip: the node's last block is the tip's.
        let mut w = world("regtest");
        w.blocks = TIP + 1;
        let s = status(&w, &ledger(fraud(), rich), &config("regtest"));
        assert_eq!(s["code"], "no_block");
        assert!(s["reason"].as_str().unwrap().contains("mine a block first"), "{s}");
        w.relay.network = "stagenet".into();
        let s = status(&w, &ledger(fraud(), rich), &config("stagenet"));
        assert!(s["reason"].as_str().unwrap().contains("wait for the next block"), "{s}");
        // Too little to pay the throwaway account.
        let s = status(&world("regtest"), &ledger(fraud(), 1_000_000_000), &config("regtest"));
        assert_eq!(s["code"], "too_poor");
        assert!(s["reason"].as_str().unwrap().contains("22.00 LGO"), "{s}");
        assert!(s["reason"].as_str().unwrap().contains("1.00 LGO"), "{s}");
    }

    #[test]
    fn when_it_can_run_the_confirmation_says_what_it_costs() {
        let s = status(&world("regtest"), &ledger(fraud(), 100_000_000_000), &config("regtest"));
        assert_eq!(s["available"], true, "{s}");
        assert_eq!(s["hidden"], false);
        assert_eq!(s["height"], TIP + 1);
        assert_eq!(s["tip"], TIP);
        assert_eq!(s["stake"], "20000000000");
        assert_eq!(s["fees"], "2000000000");
        assert_eq!(s["cost"], "22000000000");
        assert_eq!(s["challengeWindowMs"], 600_000);
        let lines: Vec<String> =
            s["confirm"]["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_owned()).collect();
        let all = lines.join("\n");
        assert!(all.contains("Monero block 3,000,735"), "{all}");
        assert!(all.contains("not by your relayer account"), "{all}");
        assert!(all.contains("22.00 LGO"), "{all}");
        assert!(all.contains("20.00 LGO"), "{all}");
        assert!(all.contains("takes 50% of it"), "{all}");
        assert!(all.contains("10 min"), "{all}");
    }

    /// The node, built from the devnet's relay, and the attestation module's setup.
    struct Node {
        relay: std::rc::Rc<RefCell<devnet::Relay>>,
        seeds: Vec<(u64, Hash)>,
    }

    impl Chain for Node {
        fn evidence(&self, _: &str) -> Result<crate::Evidence> {
            Err("no evidence".into())
        }
        fn relay_setup(&self) -> Result<RelaySetup> {
            Ok(RelaySetup {
                network: "regtest".into(),
                attestation: hex::encode(ATT),
                account: hex::encode(ME),
                check_failed: None,
            })
        }
        fn node_height(&self) -> Result<u64> {
            Ok(self.relay.borrow().chain.tip().height + 1)
        }
        fn node_block(&self, height: u64) -> Result<NodeBlock> {
            let r = self.relay.borrow();
            let Some(hash) = r.chain.main_hash(height).copied() else {
                // A seed block below the checkpoint: its hash is all that is used.
                let hash = self.seeds.iter().find(|s| s.0 == height).ok_or("no such block")?.1;
                return Ok(NodeBlock { height, hash, header: Vec::new(), tx_root: [0; 32], tx_count: 0 });
            };
            let (header, leaves) = r.block(&hash).ok_or("a checkpoint block")?;
            let tx_root = monero_lightclient::merkle::root(leaves).unwrap();
            Ok(NodeBlock { height, hash, header: header.to_vec(), tx_root, tx_count: leaves.len() as u64 })
        }
    }

    /// LEZ in memory: the attestation program's root and records, which run
    /// the stake and the claims as the program does (each record declared,
    /// each signer signing), and native balances.
    struct Sim {
        root: RefCell<Vec<u8>>,
        records: RefCell<BTreeMap<Vec<u8>, Vec<u8>>>,
        balances: RefCell<BTreeMap<AccountId, u128>>,
        clock: u64,
        made: RefCell<u8>,
        log: RefCell<Vec<String>>,
    }

    impl Lez for Sim {
        fn send(
            &self,
            accounts: Vec<String>,
            root: u64,
            signers: Vec<bool>,
            message: Vec<u8>,
            actor_programs: Vec<String>,
        ) -> Result<Value> {
            use monero_attestation_types::{applies, Write};
            assert_eq!(root, 0);
            let h = |s: &String| crate::hash(s).unwrap();
            let declared: Vec<(AccountId, AccountId, bool)> =
                accounts.iter().zip(&actor_programs).zip(signers).map(|((a, p), s)| (h(a), h(p), s)).collect();
            assert_eq!(declared[0], (state_account(&ATT), ATT, false), "the root first");
            let m: AttestationMessage = borsh::from_slice(&message).map_err(|e| e.to_string())?;
            let claims = m.claims().ok_or("no claims")?.to_vec();
            let mut records = self.records.borrow_mut();
            for c in &claims {
                if !declared.contains(&(record_account(&ATT, &c.key), ATT, false)) {
                    return Err(format!("record {:02x?} not declared", c.key));
                }
                if c.value.as_ref() != records.get(&c.key) {
                    return Err(format!("claim on {:02x?} is stale", c.key));
                }
            }
            let mut att = Attestation::partial(borsh::from_slice(&self.root.borrow()).unwrap());
            for c in &claims {
                att.load(&c.key, c.value.as_deref()).map_err(|e| format!("{e:?}"))?;
            }
            att.make_strict();
            let signed = |who: &AccountId| declared.contains(&(*who, ATT, true));
            let mut deposit = None;
            let e = |e| format!("{e:?}");
            let name = match m {
                AttestationMessage::Stake { relayer, now, .. } => {
                    assert!(signed(&relayer), "the staker signs");
                    deposit = Some((relayer, att.stake(&relayer, now).map_err(e)?));
                    "Stake"
                }
                AttestationMessage::ClaimCache { claimant, now, work, programs, .. } => {
                    assert!(signed(&claimant), "the claimant signs");
                    att.claim_cache(&claimant, &work, &programs, &RandomX, now).map_err(e)?;
                    "ClaimCache"
                }
                AttestationMessage::ClaimHeader { claimant, now, header, tx_root, tx_count, work, .. } => {
                    assert!(signed(&claimant), "the claimant signs");
                    att.claim_header(&claimant, &header, &tx_root, tx_count, &work, now).map_err(e)?;
                    "ClaimHeader"
                }
                m => return Err(format!("not a message a false header sends: {m:?}")),
            };
            let vault = state_account(&ATT);
            if let Some((who, amount)) = deposit {
                assert!(declared.contains(&(who, NATIVE_TOKEN_PROGRAM, true)), "the deposit's payer signs");
                assert!(declared.contains(&(vault, NATIVE_TOKEN_PROGRAM, false)), "the vault is declared");
                let mut b = self.balances.borrow_mut();
                let from = b.entry(who).or_default();
                *from = from.checked_sub(amount).ok_or("not enough to deposit")?;
                *b.entry(vault).or_default() += amount;
            }
            let mut changes = Vec::new();
            att.changes(&mut changes);
            for (key, _, write) in applies(&claims, changes).map_err(|k| format!("unclaimed {k:02x?}"))? {
                match write {
                    Write::Keep => {}
                    Write::Put(v) => {
                        records.insert(key, v);
                    }
                    Write::Delete => {
                        records.remove(&key);
                    }
                }
            }
            *self.root.borrow_mut() = borsh::to_vec(&att.head()).unwrap();
            self.log.borrow_mut().push(name.to_owned());
            Ok(json!({ "success": true }))
        }

        fn account(&self, id: &str) -> Result<Value> {
            let data = if id == hex::encode(state_account(&ATT)) {
                Some(self.root.borrow().clone())
            } else {
                self.records
                    .borrow()
                    .iter()
                    .find(|(k, _)| hex::encode(record_account(&ATT, k)) == id)
                    .map(|(_, v)| v.clone())
            };
            Ok(match data {
                Some(d) => {
                    json!({ "nonce": "0", "actor_states": [{ "program": hex::encode(ATT), "data": hex::encode(d) }] })
                }
                None => Value::Null,
            })
        }

        fn native_balance(&self, id: &str) -> Result<u128> {
            Ok(self.balances.borrow().get(&crate::hash(id)?).copied().unwrap_or(0))
        }

        fn new_account(&self) -> Result<String> {
            *self.made.borrow_mut() += 1;
            Ok(hex::encode([0xa0 + *self.made.borrow(); 32]))
        }

        fn transfer(&self, from: &str, to: &str, amount: u128) -> Result<()> {
            let (from, to) = (crate::hash(from)?, crate::hash(to)?);
            let mut b = self.balances.borrow_mut();
            let f = b.entry(from).or_default();
            *f = f.checked_sub(amount).ok_or("not enough to transfer")?;
            *b.entry(to).or_default() += amount;
            self.log.borrow_mut().push("transfer".into());
            Ok(())
        }

        fn now_ms(&self) -> Result<u64> {
            Ok(self.clock)
        }
    }

    /// The whole of a false header, on an in-memory LEZ and a devnet chain
    /// with real RandomX at difficulty 1: a throwaway account is made and
    /// paid, stakes, claims the cache and then a sibling of the node's next
    /// block; the claim is pending, it is false (its hash is zero, the
    /// block's is not), nobody but the throwaway account staked and the
    /// funder paid exactly the stake and the fees.
    #[test]
    fn a_false_header_is_pushed_from_a_throwaway_account() {
        let mut cp = devnet::checkpoint();
        for (i, e) in cp.entries.iter_mut().enumerate() {
            e.cumulative_difficulty = i as u128 + 1;
        }
        let tip = *cp.entries.last().unwrap();
        let clock = tip.timestamp * 1000 + 3 * devnet::BLOCK_TIME * 1000;
        let att = cp.start(fraud(), clock).unwrap();
        let sim = Sim {
            root: RefCell::new(borsh::to_vec(&att.head()).unwrap()),
            records: RefCell::new(att.records().into_iter().filter_map(|(k, v)| Some((k, v?))).collect()),
            balances: RefCell::new([(ME, 100_000_000_000)].into()),
            clock,
            made: RefCell::new(0),
            log: RefCell::new(Vec::new()),
        };
        let relay = std::rc::Rc::new(RefCell::new(devnet::Relay::at(&cp)));
        for _ in 0..2 {
            relay.borrow_mut().next(&[]);
        }
        let node = Node {
            relay: relay.clone(),
            seeds: cp.seeds.iter().copied().chain(cp.entries.iter().map(|e| (e.height, e.hash))).collect(),
        };
        let config = config("regtest");

        let s = status(&node, &sim, &config);
        assert_eq!(s["available"], true, "{s}");
        assert_eq!(s["height"], tip.height + 1);

        let r = forge(&node, &sim, &config, &|_| {}).unwrap();
        let forger = crate::hash(r["forger"].as_str().unwrap()).unwrap();
        assert_ne!(forger, ME, "never the person's own account");
        assert_eq!(r["height"], tip.height + 1);
        assert_eq!(r["funded"], "22000000000");
        assert_eq!(r["claimedAt"], clock);
        assert_eq!(r["windowEndsAt"], clock + 600_000);
        assert_eq!(*sim.log.borrow(), ["transfer", "Stake", "ClaimCache", "ClaimHeader"]);

        // The funder paid the stake and the fees, once; the stake is in the
        // vault; the throwaway account keeps its fees.
        let b = sim.balances.borrow();
        assert_eq!(b[&ME], 100_000_000_000 - 22_000_000_000);
        assert_eq!(b[&state_account(&ATT)], 20_000_000_000);
        assert_eq!(b[&forger], FEES);

        // The attestation holds the claim: a pending sibling of the real block.
        let head: AttestationHead = borsh::from_slice(&sim.root.borrow()).unwrap();
        let real = node.node_block(tip.height + 1).unwrap();
        let false_hash = crate::hash(r["blockHash"].as_str().unwrap()).unwrap();
        assert_ne!(false_hash, real.hash);
        assert_eq!(r["realBlockHash"], hex::encode(real.hash));
        let records = sim.records.borrow();
        let (out, _, _) = dry_run(
            &head,
            |k| Ok::<_, ()>(records.get(k).cloned()),
            |a| {
                (
                    a.fraud().pending_block(&false_hash).map(|b| b.entry.height),
                    a.fraud().pending_block(&real.hash).is_some(),
                    a.fraud().stake(&forger).map(|s| s.amount),
                    a.fraud().stake(&ME).is_some(),
                )
            },
        )
        .unwrap();
        assert_eq!(out, (Some(tip.height + 1), false, Some(20_000_000_000), false));
        assert!(r["text"].as_str().unwrap().contains("false header for height 3,000,735"));
    }

    /// The answers of `ui/tests/fixtures/forge_calls.json`: what the view's
    /// fixture (tests and screenshots, in place of zxmr_module) says to
    /// `forge_status` in each state it draws, and to `forge_header`, made by
    /// this code on the demo fixture's numbers (an attestation whose tip is
    /// 3,412,086, a stake of 3.2 LGO, a challenge window of an hour, the demo
    /// account holding 20 LGO). Without `UPDATE_FORGE_FIXTURE=1` the test
    /// checks the file is current.
    #[test]
    fn the_views_fixture_answers_are_the_modules() {
        const DEMO_TIP: u64 = 3_412_086;
        const DEMO_ACCOUNT: &str = "2744ccd10c7533bd736ad890f9dd5cab2adb27b07d500b9493f29cdc420cb2e0";
        let fraud = PowMode::FraudProof(FraudProofParams {
            challenge_window: 3_600_000,
            response_window: 1_800_000,
            stake: 3_200_000_000,
            challenger_bond: 5_200_000_000,
            ..params()
        });
        let ledger = |pow: PowMode, balance: u128| {
            let mut head = devnet::checkpoint().start(pow, 1_700_100_000_000).unwrap().head();
            head.chain.tip.height = DEMO_TIP;
            let mut l = Ledger::default();
            l.accounts.insert(hex::encode(state_account(&ATT)), root_account(&head));
            l.balances.insert(DEMO_ACCOUNT.to_owned(), balance);
            l
        };
        let world = |network: &str, blocks: u64| World {
            relay: RelaySetup {
                network: network.into(),
                attestation: hex::encode(ATT),
                account: DEMO_ACCOUNT.into(),
                check_failed: None,
            },
            blocks,
        };
        let config = Config { network: "regtest".into(), account: DEMO_ACCOUNT.into(), ..Config::default() };
        // The Monero node's last block is 3,412,090.
        let top = DEMO_TIP + 5;
        let rich = 20_000_000_000;
        let mut none = world("regtest", top);
        none.relay.attestation.clear();
        let ready = ledger(fraud, rich);
        let p = plan(&world("regtest", top), &ready, &config).expect("ready");
        let result = outcome(
            &p,
            &hex::encode([0x9d; 32]),
            Claimed {
                height: DEMO_TIP + 1,
                claim: [0xc1; 32],
                cache: [0xca; 32],
                false_hash: [0xfa; 32],
                real_hash: p.block.hash,
                at: 1_797_069_600_000,
            },
        );
        let mut doc = json!({
            "ready": status(&world("regtest", top), &ready, &config),
            "unchecked": status(&world("regtest", top), &ledger(PowMode::Unchecked, rich), &config),
            "mainnet": status(&world("mainnet", top), &ready, &config),
            "wallet_closed": status(&world("regtest", top), &Ledger::default(), &config),
            "no_block": status(&world("regtest", DEMO_TIP + 1), &ready, &config),
            "too_poor": status(&world("regtest", top), &ledger(fraud, 1_000_000_000), &config),
            "no_attestation": status(&none, &ready, &config),
            "result": result,
        });
        // As the service replies: each account with its address.
        crate::address::decorate(&mut doc);
        let file =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../ui/tests/fixtures/forge_calls.json");
        let now = serde_json::to_string_pretty(&sorted(&doc)).expect("JSON") + "\n";
        if std::env::var_os("UPDATE_FORGE_FIXTURE").is_some() {
            std::fs::write(&file, &now).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        } else {
            let had = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            assert_eq!(had, now, "run UPDATE_FORGE_FIXTURE=1 cargo test --no-default-features --lib forge");
        }
    }

    /// Every object's keys in order, whether or not the crate keeps insertion order.
    fn sorted(v: &Value) -> Value {
        match v {
            Value::Array(a) => Value::Array(a.iter().map(sorted).collect()),
            Value::Object(m) => {
                let mut keys: Vec<&String> = m.keys().collect();
                keys.sort();
                Value::Object(keys.into_iter().map(|k| (k.clone(), sorted(&m[k]))).collect())
            }
            other => other.clone(),
        }
    }

    #[test]
    fn a_second_false_header_waits_for_the_first() {
        let flag = AtomicBool::new(false);
        let first = Running::take(&flag).unwrap();
        assert!(Running::take(&flag).is_err());
        drop(first);
        assert!(Running::take(&flag).is_ok());
    }
}
