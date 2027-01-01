//! Finalizing a relayer's own headers by hand.
//!
//! On a `FraudProof` attestation a header claimed becomes final only when someone finalizes it once its
//! challenge window has run, and a stake is not withdrawn while a claim of its is pending.
//! `monero_attestation_module` finalizes as part of automatic pushing and has no call for it, so a relayer
//! who pushes by hand does it here: [`ready`] says how many of the account's claims can be finalized now and
//! [`run`] sends them, as `monero_attestation_module`'s `finalize_claims` does.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use borsh::BorshDeserialize;
use monero_attestation_types::{
    claim_key, claims_at_key, record_account, stake_key, AttestationHead, AttestationMessage, ClaimId, ClaimState,
    Finalized, PowMode, Stake, StakeStatus, Work, WorkClaim, CACHE_CLAIMS,
};
use serde_json::{json, Value};

use crate::{
    curate::fmt::{count, duration},
    forge::{ms, RelaySetup},
    fraud::{attestation_head, dry, send},
    AccountId, Lez, Result,
};

/// The most headers finalized at once: ten transactions, which take a minute or two, and other jobs wait
/// behind them.
const MOST: u64 = 60;
/// The most claims a `FinalizeAll` holds, `monero_attestation_module`'s `FINALIZE_BATCH`: about 2.2M cycles.
const BATCH: usize = 6;
/// How far below the attestation's tip own claims are looked for: another relayer's claims of the same
/// blocks may have been finalized first.
const BELOW: u64 = 120;
/// The most claims read at one height: anyone staked adds to them.
const AT_HEIGHT: usize = 16;

/// LEZ, each account read once: the dry runs ask for the same records again. Forgotten when something is sent.
struct Once<'a, L> {
    lez: &'a L,
    read: RefCell<BTreeMap<String, Value>>,
}

impl<L: Lez> Lez for Once<'_, L> {
    fn send(
        &self,
        accounts: Vec<String>,
        root: u64,
        signers: Vec<bool>,
        message: Vec<u8>,
        actor_programs: Vec<String>,
    ) -> Result<Value> {
        self.read.borrow_mut().clear();
        self.lez.send(accounts, root, signers, message, actor_programs)
    }

    fn account(&self, id: &str) -> Result<Value> {
        if let Some(v) = self.read.borrow().get(id) {
            return Ok(v.clone());
        }
        let v = self.lez.account(id)?;
        self.read.borrow_mut().insert(id.to_owned(), v.clone());
        Ok(v)
    }

    fn now_ms(&self) -> Result<u64> {
        self.lez.now_ms()
    }
}

/// Why no claim of the account can be finalized now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    /// The first one's challenge window runs for this long yet, in milliseconds.
    Window(u64),
    /// The first one is challenged.
    Disputed,
    /// None was found where it could be finalized.
    Elsewhere,
}

impl Wait {
    fn text(self) -> String {
        match self {
            Wait::Window(left) => format!("The first is ready in {}.", duration(left.max(1_000))),
            Wait::Disputed => "The first is being challenged: it waits for the dispute to end.".into(),
            Wait::Elsewhere => "They follow another relayer's headers that are not final yet, or are far below the \
                                attested tip. Automatic pushing finalizes them when it can."
                .into(),
        }
    }
}

/// What the account has pending.
#[derive(Debug, Default, PartialEq, Eq)]
struct Found {
    /// Its claims not final yet: headers, and the RandomX caches they run on.
    pending: u64,
    /// How many of its headers above the tip can be finalized, one after the other, up to [`MOST`].
    above: u64,
    /// Its headers below the tip that can be, lowest first.
    below: Vec<ClaimId>,
    /// Its cache claims that can be.
    caches: Vec<ClaimId>,
    /// Why, when nothing can be.
    wait: Option<Wait>,
}

impl Found {
    fn headers(&self) -> u64 {
        self.above.saturating_add(self.below.len() as u64).min(MOST)
    }
}

/// The attestation as the relayer's account sees it at one moment.
struct View<'a, L> {
    lez: Once<'a, L>,
    program: AccountId,
    me: AccountId,
    head: AttestationHead,
    /// The challenge window, in the attestation's clock units.
    window: u64,
    now: u64,
}

impl<'a, L: Lez> View<'a, L> {
    /// None on an attestation whose headers are final as they are sent.
    fn open(lez: &'a L, relay: &RelaySetup) -> Result<Option<Self>> {
        let program = crate::hash(&relay.attestation).map_err(|_| "No attestation is set yet: set one in Settings.")?;
        let me = crate::hash(&relay.account).ok().filter(|a| *a != [0; 32]);
        let me = me.ok_or("Select the relayer account in the LEZ wallet first (Relay · Stakes).")?;
        let lez = Once { lez, read: RefCell::default() };
        let head = attestation_head(&lez, &program, &relay.account)?;
        let PowMode::FraudProof(params) = head.config.pow else { return Ok(None) };
        let now = lez.now_ms()?;
        Ok(Some(View { lez, program, me, head, window: params.challenge_window, now }))
    }

    fn record<T: BorshDeserialize>(&self, key: &[u8]) -> Result<Option<T>> {
        crate::actor_state_of(&self.lez, &record_account(&self.program, key), &self.program)?
            .map(|bytes| borsh::from_slice(&bytes).map_err(|e| format!("attestation record: {e}")))
            .transpose()
    }

    /// The account's pending claims at a height, or its cache claims ([`CACHE_CLAIMS`]).
    fn own_at(&self, height: u64) -> Result<Vec<(ClaimId, WorkClaim)>> {
        let ids: Vec<ClaimId> = self.record(&claims_at_key(height))?.unwrap_or_default();
        let mut own = Vec::new();
        for id in ids.into_iter().take(AT_HEIGHT) {
            let claim: Option<WorkClaim> = self.record(&claim_key(&id))?;
            own.extend(claim.filter(|c| c.claimant == self.me && c.state == ClaimState::Pending).map(|c| (id, c)));
        }
        Ok(own)
    }

    /// Why `c` is not ready, if it is not.
    fn wait(&self, c: &WorkClaim) -> Option<Wait> {
        let run = c.clock.elapsed_at(self.now);
        if c.open > 0 || c.clock.running_since.is_none() {
            Some(Wait::Disputed)
        } else if run < self.window {
            Some(Wait::Window(ms(self.window - run, self.head.config.second.max(1))))
        } else {
            None
        }
    }

    /// What the account can finalize now. The reads are bounded: its headers above the tip are one run, so
    /// their number is found by halving, and below the tip [`BELOW`] heights are looked at, only when some
    /// of its headers are not above it.
    fn find(&self) -> Result<Found> {
        let tip = self.head.chain.tip.height;
        let stake: Option<Stake> = self.record(&stake_key(&self.me))?;
        let Some(stake) = stake.filter(|s| s.pending > 0 && s.status != StakeStatus::Slashed) else {
            return Ok(Found::default());
        };
        let pending = u64::from(stake.pending);
        let caches = self.own_at(CACHE_CLAIMS)?;
        let headers = pending.saturating_sub(caches.len() as u64);
        let mut found = Found { pending, ..Found::default() };
        found.caches = caches.iter().filter(|(_, c)| self.wait(c).is_none()).map(|(id, _)| *id).collect();

        let first = self.own_at(tip + 1)?;
        let mut above = 0;
        if let Some((_, c)) = first.first().filter(|_| headers > 0) {
            // A header waits for the cache claim it runs on as well.
            let cache = match c.work {
                Work::Header { cache, .. } => caches.iter().find(|(id, _)| *id == cache),
                Work::Cache { .. } => None,
            };
            found.wait = self.wait(c).or_else(|| cache.and_then(|(_, c)| self.wait(c)));
            if found.wait.is_none() {
                found.above =
                    last(headers.min(MOST), |k| Ok(self.own_at(tip + k)?.iter().any(|(_, c)| self.wait(c).is_none())))?;
            }
            above = last(headers, |k| Ok(!self.own_at(tip + k)?.is_empty()))?;
        }
        let mut seen = above;
        for height in (tip.saturating_sub(BELOW)..=tip).rev() {
            if seen >= headers {
                break;
            }
            for (id, c) in self.own_at(height)? {
                seen += 1;
                match self.wait(&c) {
                    None => found.below.push(id),
                    wait => found.wait = found.wait.or(wait),
                }
            }
        }
        found.below.reverse();
        // The cache claims go with the headers that run on them, or alone when none is left.
        if headers > 0 && found.headers() == 0 {
            found.caches.clear();
        }
        if found.headers() > 0 || !found.caches.is_empty() {
            found.wait = None;
        } else {
            let cache = caches.iter().find_map(|(_, c)| self.wait(c));
            found.wait = found.wait.or(cache).or(Some(Wait::Elsewhere));
        }
        Ok(found)
    }

    /// The claims the next `FinalizeAll` may hold, at most `most`: the caches, `below`, then the headers above
    /// the tip in order, those of them the program would finalize now.
    fn next(&self, below: &[ClaimId], sent: &BTreeSet<ClaimId>, most: usize) -> Result<Vec<ClaimId>> {
        let ready = |own: Vec<(ClaimId, WorkClaim)>| {
            own.into_iter().filter(|(id, c)| self.wait(c).is_none() && !sent.contains(id)).map(|(id, _)| id)
        };
        let mut ids: Vec<ClaimId> = ready(self.own_at(CACHE_CLAIMS)?).collect();
        ids.extend(below.iter().filter(|id| !sent.contains(*id)));
        let mut height = self.head.chain.tip.height;
        while ids.len() < most {
            height += 1;
            let had = ids.len();
            ids.extend(ready(self.own_at(height)?));
            if ids.len() == had {
                break;
            }
        }
        ids.truncate(most);
        let (ready, _) = dry(&self.lez, &self.program, &self.head, |a| {
            ids.iter().filter(|id| a.finalize(id, self.now).is_ok()).copied().collect::<Vec<_>>()
        })?;
        Ok(ready)
    }

    /// Finalize `ids`, all of them or none: what became of each.
    fn send(&self, ids: &[ClaimId]) -> Result<Vec<Finalized>> {
        let (out, claims) = dry(&self.lez, &self.program, &self.head, |a| a.finalize_all(ids, self.now))?;
        let done = out.map_err(|e| format!("finalizing is refused: {e:?}"))?;
        let m = AttestationMessage::FinalizeAll { now: self.now, ids: ids.to_vec(), claims };
        send(&self.lez, &self.program, &self.me, &m, false)?;
        Ok(done)
    }
}

/// The last of `1..=n` for which `holds`, which is true up to some point and false after it; 0 for none.
fn last(n: u64, holds: impl Fn(u64) -> Result<bool>) -> Result<u64> {
    let (mut yes, mut no) = (0, n.saturating_add(1));
    while no - yes > 1 {
        let k = yes + (no - yes) / 2;
        if holds(k)? {
            yes = k;
        } else {
            no = k;
        }
    }
    Ok(yes)
}

/// Whether `e` is LEZ's wallet refusing a transaction that would run out of cycles, before it is sent
/// (`monero_attestation_module`'s `out_of_cycles`).
fn out_of_cycles(e: &str) -> bool {
    let e = e.to_ascii_lowercase();
    let code = "wallet ffi error 26";
    e.match_indices(code).any(|(i, _)| !e[i + code.len()..].starts_with(|c: char| c.is_ascii_digit()))
        || ["cycle budget", "simulatedrevert", "simulated revert", "wouldrevert"].iter().any(|w| e.contains(w))
}

fn headers_text(n: u64) -> String {
    if n == 1 {
        "1 header".to_owned()
    } else {
        format!("{} headers", count(n.into()))
    }
}

/// What the relayer's account can finalize now, for the button: `{ pending, ready, transactions, spend,
/// button, reason, nextAt }`. `pending` is its claims not final yet (0: no button), `ready` the headers a
/// [`run`] finalizes now, `spend` what it costs (`spending.rs`), `reason` why there is nothing to do yet
/// and `nextAt` when the first is ready (wall clock, milliseconds), if that is known.
pub fn ready(lez: &impl Lez, relay: &RelaySetup) -> Result<Value> {
    let Some(view) = View::open(lez, relay)? else {
        return Ok(json!({ "pending": 0, "ready": 0 }));
    };
    let found = view.find()?;
    let headers = found.headers();
    let claims = headers + found.caches.len() as u64;
    let transactions = claims.div_ceil(BATCH as u64);
    let button = match headers {
        0 if claims > 0 => "Finalize the RandomX cache claim".to_owned(),
        0 => "Finalize ready headers".to_owned(),
        1 => "Finalize 1 ready header".to_owned(),
        n => format!("Finalize {} ready headers", count(n.into())),
    };
    Ok(json!({
        "pending": found.pending,
        "ready": headers,
        "transactions": transactions,
        "spend": [
            { "spend": "finalize_batch", "count": transactions },
            { "spend": "finalize_header", "count": claims },
        ],
        "button": button,
        "reason": found.wait.map(Wait::text).unwrap_or_default(),
        "nextAt": match found.wait {
            Some(Wait::Window(left)) => Value::from(crate::service::now_ms().saturating_add(left)),
            _ => Value::Null,
        },
    }))
}

/// What a run has done so far.
#[derive(Default)]
struct Done {
    headers: u64,
    stale: u64,
    caches: u64,
}

impl Done {
    fn text(&self) -> String {
        let mut said = Vec::new();
        if self.headers > 0 {
            said.push(format!("Finalized {}.", headers_text(self.headers)));
        } else if self.caches > 0 {
            said.push("The RandomX cache claim is final.".to_owned());
        }
        if self.stale > 0 {
            let were = if self.stale == 1 { "was" } else { "were" };
            said.push(format!("{} could no longer join the chain and {were} closed.", headers_text(self.stale)));
        }
        if said.is_empty() {
            return "Nothing was ready to finalize.".to_owned();
        }
        said.join(" ")
    }
}

/// Finalize the relayer account's own ready headers, oldest first, signing as it: `{ headers, text }`.
/// `allowed` is asked before each transaction (nothing else may send as the account meanwhile), `step` told
/// how far it is. A transaction LEZ's wallet refuses for want of cycles is sent again with half the claims.
pub fn run(lez: &impl Lez, relay: &RelaySetup, allowed: &dyn Fn() -> Result<()>, step: &dyn Fn(&str)) -> Result<Value> {
    if let Some(why) = &relay.check_failed {
        return Err(format!("Your node will not send to this attestation: {why}"));
    }
    let mut done = Done::default();
    let mut go = || -> Result<()> {
        let Some(first) = View::open(lez, relay)? else {
            return Err("The headers of this attestation are final as they are sent.".into());
        };
        step("Looking for your headers that are ready");
        let found = first.find()?;
        if found.headers() == 0 && found.caches.is_empty() {
            return Ok(());
        }
        // No more than the person agreed to ([`ready`]), though others become ready meanwhile.
        let most = found.headers() as usize + found.caches.len();
        let below = found.below;
        let mut sent = BTreeSet::new();
        let mut size = BATCH;
        while sent.len() < most {
            allowed()?;
            // Its tip, and the clock, have moved since the last transaction.
            let Some(view) = View::open(lez, relay)? else { break };
            let mut ids = view.next(&below, &sent, size.min(most - sent.len()))?;
            if ids.is_empty() {
                break;
            }
            let out = loop {
                match view.send(&ids) {
                    Err(e) if ids.len() > 1 && out_of_cycles(&e) => {
                        size = ids.len() / 2;
                        ids.truncate(size);
                    }
                    out => break out?,
                }
            };
            sent.extend(ids);
            for f in out {
                match f {
                    Finalized::Cache => done.caches += 1,
                    Finalized::Header(_) | Finalized::Already => done.headers += 1,
                    Finalized::Stale => done.stale += 1,
                }
            }
            step(&done.text());
        }
        Ok(())
    };
    match go() {
        Ok(()) => Ok(json!({ "headers": done.headers, "text": done.text() })),
        Err(e) if done.headers > 0 => Err(format!("{} Then it stopped: {e}", done.text())),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::OnceLock;

    use monero_attestation_types::{devnet, Attestation, CacheWork, HeaderWork};
    use monero_lightclient::chain::seed_height;
    use monero_randomx::fraud::RandomX;

    use super::*;
    use crate::forge::{seed, Seed};
    use crate::fraud::sim::{easy_checkpoint, params, Sim, ATT};

    const ME: AccountId = [0x71; 32];
    const OTHER: AccountId = [0x72; 32];
    /// The challenge window of [`params`], 10 minutes.
    const WINDOW: u64 = 600_000;

    /// An attestation and the headers above its tip, as relayers claim them.
    struct Net {
        att: Attestation,
        chain: devnet::Relay,
        headers: Vec<devnet::Header>,
        seed: &'static Seed,
        tip: u64,
        start: u64,
    }

    /// A relayer's own claims: its cache, and its last header.
    struct Relayer {
        who: AccountId,
        cache: ClaimId,
        last: Option<ClaimId>,
        next: usize,
    }

    impl Net {
        fn new() -> Net {
            static SEED: OnceLock<Seed> = OnceLock::new();
            let cp = easy_checkpoint();
            let tip = *cp.entries.last().unwrap();
            let seed = SEED.get_or_init(|| {
                let at = seed_height(tip.height + 1);
                let hash = cp.seeds.iter().find(|s| s.0 == at).map(|s| s.1);
                let hash = hash.or_else(|| cp.entries.iter().find(|e| e.height == at).map(|e| e.hash));
                seed(&hash.unwrap()).unwrap()
            });
            let start = tip.timestamp * 1000 + 200 * devnet::BLOCK_TIME * 1000;
            let att = cp.start(PowMode::FraudProof(params()), start).unwrap();
            Net { att, chain: devnet::Relay::at(&cp), headers: Vec::new(), seed, tip: tip.height, start }
        }

        fn join(&mut self, who: AccountId, now: u64) -> Relayer {
            let s = self.seed;
            self.att.stake(&who, now).unwrap();
            let work = CacheWork { key: s.key, commit: s.commit, steps: s.steps };
            let cache = self.att.claim_cache(&who, &work, &s.programs, &RandomX, now).unwrap();
            Relayer { who, cache, last: None, next: 0 }
        }

        /// `r` claims the next `n` headers above the tip, each on its own last.
        fn push(&mut self, r: &mut Relayer, n: usize, now: u64) {
            for _ in 0..n {
                while self.headers.len() <= r.next {
                    self.headers.push(self.chain.next(&[]));
                }
                let h = &self.headers[r.next];
                let work = HeaderWork { r: [0; 32], steps: 1_000, cache: r.cache, parent: r.last };
                let id = self.att.claim_header(&r.who, &h.header, &h.tx_root, h.tx_count, &work, now).unwrap();
                (r.last, r.next) = (Some(id), r.next + 1);
            }
        }

        fn sim(&self, clock: u64) -> Sim {
            Sim::new(&self.att, BTreeMap::new(), clock)
        }
    }

    fn relay() -> RelaySetup {
        RelaySetup {
            network: "regtest".into(),
            attestation: hex::encode(ATT),
            account: hex::encode(ME),
            check_failed: None,
        }
    }

    fn finalize(sim: &Sim) -> Result<Value> {
        run(sim, &relay(), &|| Ok(()), &|_| {})
    }

    fn pending(sim: &Sim, who: AccountId) -> u32 {
        let key = stake_key(&who);
        let bytes = crate::actor_state_of(sim, &record_account(&ATT, &key), &ATT).unwrap().unwrap();
        borsh::from_slice::<Stake>(&bytes).unwrap().pending
    }

    fn tip(sim: &Sim) -> u64 {
        borsh::from_slice::<AttestationHead>(&sim.root.borrow()).unwrap().chain.tip.height
    }

    #[test]
    fn a_relayer_finalizes_its_own_ready_headers_and_no_others() {
        let mut net = Net::new();
        let (mut me, mut other) = (net.join(ME, net.start), net.join(OTHER, net.start));
        net.push(&mut me, 2, net.start);
        net.push(&mut me, 1, net.start + WINDOW / 2);
        net.push(&mut other, 4, net.start);
        let sim = net.sim(net.start + WINDOW);

        // Two of its three headers, and the cache they run on, have run their window.
        let r = ready(&sim, &relay()).unwrap();
        assert_eq!(
            (r["pending"].clone(), r["ready"].clone(), r["transactions"].clone()),
            (4.into(), 2.into(), 1.into())
        );
        assert_eq!((r["button"].as_str(), r["reason"].as_str()), (Some("Finalize 2 ready headers"), Some("")));
        assert_eq!(r["spend"][1], json!({ "spend": "finalize_header", "count": 3 }));

        let done = finalize(&sim).unwrap();
        assert_eq!(done, json!({ "headers": 2, "text": "Finalized 2 headers." }));
        assert_eq!(*sim.log.borrow(), ["FinalizeAll"]);
        assert_eq!(tip(&sim), net.tip + 2);
        assert_eq!((pending(&sim, ME), pending(&sim, OTHER)), (1, 5), "the other relayer's claims are its own");

        // The third waits for its window.
        let r = ready(&sim, &relay()).unwrap();
        assert_eq!((r["pending"].clone(), r["ready"].clone()), (1.into(), 0.into()));
        assert_eq!(r["reason"], "The first is ready in 5 min.");
        assert!(r["nextAt"].as_u64().unwrap() > crate::service::now_ms());
        assert_eq!(finalize(&sim).unwrap()["text"], "Nothing was ready to finalize.");
        assert_eq!(sim.log.borrow().len(), 1, "nothing was sent");

        sim.clock.set(net.start + 2 * WINDOW);
        assert_eq!(finalize(&sim).unwrap()["text"], "Finalized 1 header.");
        assert_eq!(pending(&sim, ME), 0);
        assert_eq!(ready(&sim, &relay()).unwrap()["pending"], 0);
    }

    #[test]
    fn a_transaction_without_the_cycles_is_sent_again_with_half_the_headers() {
        let mut net = Net::new();
        let mut me = net.join(ME, net.start);
        net.push(&mut me, 7, net.start);
        let sim = net.sim(net.start + WINDOW);
        sim.fits.set(4);
        // Six claims do not fit: three, then three, then the last two.
        assert_eq!(finalize(&sim).unwrap()["text"], "Finalized 7 headers.");
        assert_eq!(*sim.log.borrow(), ["FinalizeAll"; 3]);
        assert_eq!((tip(&sim), pending(&sim, ME)), (net.tip + 7, 0));
        // Another refusal is not tried again.
        assert!(out_of_cycles("Refused by LEZ, nothing was sent: wallet FFI error 26"));
        assert!(!out_of_cycles("Refused by LEZ, nothing was sent: wallet FFI error 261"));
        assert!(!out_of_cycles("lez_core: timeout"));
    }

    #[test]
    fn headers_that_become_ready_during_a_run_wait_for_another_click() {
        let mut net = Net::new();
        let mut me = net.join(ME, net.start);
        net.push(&mut me, 7, net.start);
        net.push(&mut me, 4, net.start + WINDOW / 2);
        let sim = net.sim(net.start + WINDOW);
        // The others' windows end as soon as the run has looked.
        let allowed = || {
            sim.clock.set(net.start + 2 * WINDOW);
            Ok(())
        };
        assert_eq!(ready(&sim, &relay()).unwrap()["ready"], 7);
        assert_eq!(run(&sim, &relay(), &allowed, &|_| {}).unwrap()["text"], "Finalized 7 headers.");
        assert_eq!(ready(&sim, &relay()).unwrap()["button"], "Finalize 4 ready headers");
    }

    #[test]
    fn many_ready_headers_are_counted_with_few_reads_and_finalized_by_sixty() {
        let mut net = Net::new();
        let mut me = net.join(ME, net.start);
        net.push(&mut me, 90, net.start);
        let sim = net.sim(net.start + WINDOW);
        let r = ready(&sim, &relay()).unwrap();
        assert_eq!(
            (r["pending"].clone(), r["ready"].clone(), r["transactions"].clone()),
            (91.into(), 60.into(), 11.into())
        );
        assert!(sim.reads.get() <= 40, "{} reads", sim.reads.get());
        assert_eq!(finalize(&sim).unwrap()["text"], "Finalized 60 headers.");
        assert_eq!(tip(&sim), net.tip + 60);
        assert_eq!(ready(&sim, &relay()).unwrap()["button"], "Finalize 30 ready headers");
    }

    #[test]
    fn headers_another_relayers_claims_made_final_first_are_closed() {
        let mut net = Net::new();
        let (mut me, mut other) = (net.join(ME, net.start), net.join(OTHER, net.start));
        net.push(&mut me, 3, net.start);
        net.push(&mut other, 3, net.start);
        let sim = net.sim(net.start + WINDOW);
        let others = RelaySetup { account: hex::encode(OTHER), ..relay() };
        run(&sim, &others, &|| Ok(()), &|_| {}).unwrap();
        assert_eq!((tip(&sim), pending(&sim, ME)), (net.tip + 3, 4));
        // Its stake is held by claims of blocks that are final: they are below the tip.
        assert_eq!(ready(&sim, &relay()).unwrap()["button"], "Finalize 3 ready headers");
        assert_eq!(finalize(&sim).unwrap()["text"], "Finalized 3 headers.");
        assert_eq!(pending(&sim, ME), 0);
    }

    #[test]
    fn what_keeps_the_headers_from_being_final_is_said() {
        let mut net = Net::new();
        let mut me = net.join(ME, net.start);
        net.push(&mut me, 1, net.start);
        net.att.challenge(&OTHER, &me.last.unwrap(), &RandomX, net.start + 1).unwrap();
        let r = ready(&net.sim(net.start + 2 * WINDOW), &relay()).unwrap();
        assert_eq!(r["ready"], 0);
        assert_eq!(r["reason"], "The first is being challenged: it waits for the dispute to end.");

        // A cache claim left alone holds the stake as well.
        let mut net = Net::new();
        net.join(ME, net.start);
        let sim = net.sim(net.start + WINDOW);
        assert_eq!(ready(&sim, &relay()).unwrap()["button"], "Finalize the RandomX cache claim");
        assert_eq!(finalize(&sim).unwrap()["text"], "The RandomX cache claim is final.");
        assert_eq!(pending(&sim, ME), 0);

        // It stops when automatic pushing is switched on meanwhile, and before anything is sent.
        let mut net = Net::new();
        let mut me = net.join(ME, net.start);
        net.push(&mut me, 1, net.start);
        let sim = net.sim(net.start + WINDOW);
        let refused = run(&sim, &relay(), &|| Err("Automatic pushing is on".into()), &|_| {}).unwrap_err();
        assert_eq!(refused, "Automatic pushing is on");
        assert!(sim.log.borrow().is_empty());

        // An attestation whose program is not the one expected is sent nothing, as by the attestation module.
        let unchecked = RelaySetup { check_failed: Some("its build is not the reviewed one".into()), ..relay() };
        assert!(run(&sim, &unchecked, &|| Ok(()), &|_| {}).unwrap_err().contains("not the reviewed one"));

        // No stake, and an attestation without challenge windows: nothing to finalize.
        let nobody = RelaySetup { account: hex::encode(OTHER), ..relay() };
        assert_eq!(ready(&sim, &nobody).unwrap()["pending"], 0);
        let at_once = easy_checkpoint().start(PowMode::Unchecked, net.start).unwrap();
        assert_eq!(ready(&Sim::new(&at_once, BTreeMap::new(), net.start), &relay()).unwrap()["pending"], 0);
    }
}
