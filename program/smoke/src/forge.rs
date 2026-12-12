//! `zxmr_smoke forge`: one false header claim on a `FraudProof` attestation,
//! for a devnet's watcher to find and a person to challenge
//! (`tools/demo-forge.sh`, the lez-e2e run).
//!
//! A new account, the forger, funded from the payer, stakes, claims its own
//! (true) cache of the block's RandomX seed and then claims a sibling of a
//! real block: the node's block with its nonce changed, so a block the node
//! never saw, with a RandomX hash of zero, which meets any difficulty and is
//! not the block's. The forger then answers nothing: a challenger wins by
//! `Timeout` once the response window runs out, and takes the bond and half
//! the forger's stake. It is how logos-monero-attestation's
//! `attestation_smoke duties` makes its forged claims, on a live LEZ.
//!
//! ```text
//! LEE_WALLET_HOME_DIR=<wallet> zxmr_smoke forge <attestation> <payer> <header hex> <tx root hex> <tx count> <seed hash hex>
//! ```
//!
//! `header`, `tx root` and `tx count` are the node's block whose parent is
//! final on the attestation (`monero_attestation_module.block(height)`), and
//! `seed hash` the hash of its RandomX seed block. Prints one JSON line,
//! `forge: {...}`: the forger, the claim, the forged block's hash and height.

use std::collections::BTreeMap;

use anyhow::{anyhow, bail, ensure, Context as _, Result};
use lee::{AccountId, Actor, Authority};
use lee_core::native_token;
use monero_attestation_module::duties::{seed, true_hash};
use monero_lightclient::block::hash_block;
use monero_randomx::fraud::RandomX;
use wallet::WalletCore;
use zxmr_program_core::{
    attestation::{self, burn_account, state_account, Attestation, CacheWork, HeaderWork, PowMode},
    record_account,
    tokens::TokenPrograms,
    AttestationMessage,
};

use crate::{now_ms, Smoke, LAG};

/// What the forger gets for its fees, beside its stake (base units).
const FEES: u128 = 2_000_000_000;

pub async fn run(args: &[String]) -> Result<()> {
    let [att, payer, header, tx_root, tx_count, seed_hash] = args else {
        bail!("usage: zxmr_smoke forge <attestation> <payer> <header hex> <tx root hex> <tx count> <seed hash hex>");
    };
    let att: AccountId = account(att)?;
    let payer: AccountId = account(payer)?;
    let mut header = hex::decode(header.trim()).context("header hex")?;
    let tx_root: [u8; 32] = hex32(tx_root).context("tx root")?;
    let tx_count: u64 = tx_count.parse().context("tx count")?;
    let seed_hash = hex32(seed_hash).context("seed hash")?;
    let w = WalletCore::from_env()?;
    let tokens = TokenPrograms { token: [0; 32], ata: [0; 32] };
    let mut s = Smoke { w, payer, zxmr: att, att, tokens, feed: att };
    let PowMode::FraudProof(params) = s.att_root().await?.config.pow else {
        bail!("the attestation is not in FraudProof mode: nothing to challenge");
    };

    // The node's block, its nonce (the header's last four bytes) changed.
    let real = hash_block(&header, &tx_root, tx_count).map_err(|e| anyhow!("header: {e:?}"))?;
    let n = header.len();
    ensure!(n > 4, "header too short");
    for b in &mut header[n - 4..] {
        *b ^= 0x5a;
    }
    let forged = hash_block(&header, &tx_root, tx_count).map_err(|e| anyhow!("forged header: {e:?}"))?;
    ensure!(forged.hash != real.hash);

    // The forger: funded with its stake and its fees, then paying its own
    // fees, so the payer (a relayer, signing on its own) signs only the
    // funding.
    let forger = s.w.create_new_account_public(None).0;
    s.w.store_persistent_data()?;
    s.fund(forger, params.stake + FEES).await?;
    s.payer = forger;
    s.stake(forger).await?;

    // Its cache claim of the seed: true (the dispute is over the hash part).
    let sd = seed(&seed_hash).map_err(|e| anyhow!(e))?;
    let work = CacheWork { key: seed_hash, commit: sd.commit, steps: sd.steps };
    let now = now_ms()? - LAG;
    let (out, claims) = s.att_dry(|a| a.claim_cache(forger.value(), &work, &sd.programs, &RandomX, now)).await?;
    let cache = out.map_err(|e| anyhow!("cache claim refused: {e:?}"))?;
    let m =
        AttestationMessage::ClaimCache { claimant: *forger.value(), now, work, programs: sd.programs.clone(), claims };
    s.fraud_send("forger: ClaimCache", &m, Some(forger), None, false).await?;

    // The forged header claim: the true run's steps, a RandomX hash of zero.
    let (true_r, steps) = true_hash(&sd, &forged.pow_blob);
    ensure!(true_r != [0; 32]);
    let work = HeaderWork { r: [0; 32], steps, cache, parent: None };
    let now = now_ms()? - LAG;
    let (out, claims) = s.att_dry(|a| a.claim_header(forger.value(), &header, &tx_root, tx_count, &work, now)).await?;
    let claim = out.map_err(|e| anyhow!("header claim refused: {e:?}"))?;
    let m = AttestationMessage::ClaimHeader {
        claimant: *forger.value(),
        now,
        header: header.clone(),
        tx_root,
        tx_count,
        work,
        claims,
    };
    s.fraud_send("forger: ClaimHeader (forged)", &m, Some(forger), None, false).await?;
    let (height, _) = s.att_dry(|a| a.fraud().pending_block(&forged.hash).map(|b| b.entry.height)).await?;
    let out = serde_json::json!({
        "forger": hex::encode(forger.value()),
        "forgerBase58": forger.to_string(),
        "claim": hex::encode(claim),
        "cacheClaim": hex::encode(cache),
        "blockHash": hex::encode(forged.hash),
        "realBlockHash": hex::encode(real.hash),
        "height": height,
        "trueHash": hex::encode(true_r),
        "challengeWindowMs": params.challenge_window,
        "responseWindowMs": params.response_window,
        "challengerBond": params.challenger_bond.to_string(),
    });
    println!("forge: {out}");
    Ok(())
}

fn account(s: &str) -> Result<AccountId> {
    let s = s.trim_start_matches("Public/");
    if s.len() == 64 {
        return Ok(AccountId::new(hex32(s)?));
    }
    s.parse().map_err(|e| anyhow!("account {s}: {e:?}"))
}

fn hex32(s: &str) -> Result<[u8; 32]> {
    hex::decode(s.trim())?.try_into().map_err(|_| anyhow!("not 32 bytes"))
}

impl Smoke {
    /// Move `amount` of the payer's native balance to `to`, an account of the
    /// wallet's that may be new.
    pub(crate) async fn fund(&mut self, to: AccountId, amount: u128) -> Result<()> {
        let from = Actor::native_balance(self.payer);
        let actors = vec![(from, Authority::Signer), (Actor::native_balance(to), Authority::None)];
        let m = native_token::Message::Transfer { to, amount };
        self.submit(&format!("fund {to}"), from, &m, actors, &[to], &[to]).await?;
        Ok(())
    }

    /// Stake `relayer` on the attestation, from its native balance.
    pub(crate) async fn stake(&mut self, relayer: AccountId) -> Result<()> {
        let now = now_ms()? - LAG;
        let (out, claims) = self.att_dry(|a| a.stake(relayer.value(), now)).await?;
        out.map_err(|e| anyhow!("stake refused: {e:?}"))?;
        let m = AttestationMessage::Stake { relayer: *relayer.value(), now, claims };
        self.fraud_send(&format!("stake {relayer}"), &m, Some(relayer), Some(relayer), false).await?;
        Ok(())
    }

    /// Dry-run `f` on the attestation's records, fetching them as it asks:
    /// what it returned and the claims a message running it carries.
    pub(crate) async fn att_dry<T>(
        &self,
        mut f: impl FnMut(&mut Attestation) -> T,
    ) -> Result<(T, Vec<attestation::Claim>)> {
        let head = self.att_root().await?;
        let mut fetched: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
        loop {
            let fetch = |k: &[u8]| fetched.get(k).cloned().ok_or_else(|| k.to_vec());
            match attestation::dry_run(&head, fetch, &mut f) {
                Ok((out, _, claims)) => return Ok((out, claims)),
                Err(monero_lightclient::store::RunError::Fetch(key)) => {
                    let value = self.record_bytes(self.att, &key).await?;
                    fetched.insert(key, value);
                }
                Err(e) => bail!("dry run: {e:?}"),
            }
        }
    }

    /// Send a fraud-proof message to the attestation's root: `signer` signs
    /// as its actor under the program, `deposit` pays from its native
    /// balance (signing that too), and, if `burns`, the burn sink is
    /// credited.
    async fn fraud_send(
        &mut self,
        what: &str,
        m: &AttestationMessage,
        signer: Option<AccountId>,
        deposit: Option<AccountId>,
        burns: bool,
    ) -> Result<u64> {
        let att = self.att;
        let vault = AccountId::new(state_account(att.value()));
        let root = Actor::new(vault, att);
        let mut actors = vec![(root, Authority::None)];
        for c in m.claims().unwrap_or_default() {
            actors.push((Actor::new(AccountId::new(record_account(att.value(), &c.key)), att), Authority::None));
        }
        let mut signers = Vec::new();
        if let Some(p) = signer {
            actors.push((Actor::new(p, att), Authority::Signer));
            signers.push(p);
        }
        if deposit.is_some() || burns {
            actors.push((Actor::native_balance(vault), Authority::None));
        }
        if let Some(p) = deposit {
            actors.push((Actor::native_balance(p), Authority::Signer));
            if !signers.contains(&p) {
                signers.push(p);
            }
        }
        if burns {
            let sink = AccountId::new(burn_account(att.value()));
            actors.push((Actor::new(sink, att), Authority::None));
            actors.push((Actor::native_balance(sink), Authority::None));
        }
        let (ok, gas) = self.submit_raw(what, root, m, actors, &signers, &[], Vec::new()).await?;
        ensure!(ok, "{what} reverted");
        Ok(gas)
    }
}
