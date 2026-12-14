//! What Relay · Headers has read of Monero's chain and of the attestation, kept
//! per height, and the work of reading it. The view asks [`Store::view`] for the
//! rows it draws; a worker (glue.rs) does the reading in the background with
//! [`Store::next_job`] and [`Store::apply`], from the time the view first asks,
//! whether or not the page shows.
//!
//! The cache is the point. A height read stays: Monero's blocks (the newest few
//! are read again, a chain may reorganise), and what the attestation holds at a
//! height once it is final with nothing pending there. What is not final yet
//! (a header in its challenge window, a height above the tip) is read again
//! when it is shown and has gone stale. So switching the list between following
//! Monero and following LEZ re-draws from the cache and reads only what it lacks,
//! and the rows are checked newest first, then older ones, before anybody scrolls
//! to them.
//!
//! Pure: the reads go through [`Source`], so the tests below read from a fake one
//! and count its calls. Times are milliseconds, passed in.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::headers;

type Result<T> = std::result::Result<T, String>;

/// What the store reads. glue.rs's is `monero_node_module` and
/// `monero_attestation_module`.
pub trait Source {
    /// `network|attestation`: what the reads are of. A cache of another is dropped.
    fn scope(&self) -> Result<String>;
    /// The node's number of blocks (its newest block is one below).
    fn node_height(&self) -> Result<u64>;
    /// The attestation's tip height.
    fn tip(&self) -> Result<u64>;
    /// The node's blocks from `from` to `to`: `{ height, hash, timestamp, miner_tx_hash }`.
    fn monero(&self, from: u64, to: u64) -> Result<Vec<Value>>;
    /// What the attestation holds at each height (its `headers`, at most [`LEZ_CHUNK`]).
    fn lez(&self, from: u64, to: u64) -> Result<Vec<Value>>;
}

/// Heights in one read of each side.
pub const MONERO_CHUNK: u64 = headers::MONERO_CHUNK;
pub const LEZ_CHUNK: u64 = headers::ATTESTED_CHUNK;
/// How far below its newest height the background walk goes.
pub const WALK_DEPTH: u64 = 640;
/// The newest Monero blocks read again from time to time (a reorganisation).
const RECENT: u64 = 12;
/// A page that polls is watching for this long after its last poll.
const ACTIVE_MS: u64 = 20_000;
/// How old a node height, a tip, a not-final entry or the recent blocks may be, watched and not.
const NODE_MS: (u64, u64) = (5_000, 30_000);
const TIP_MS: (u64, u64) = (8_000, 30_000);
const LEZ_MS: (u64, u64) = (8_000, 60_000);
const RECENT_MS: (u64, u64) = (15_000, 60_000);
/// A side that failed is not read again for this long, unless the person asks.
const BACKOFF_MS: u64 = 30_000;
/// A busy attestation module (it is sending) is asked again after this, doubled for each time it was
/// found busy in a row, up to eight times.
const BUSY_MS: u64 = 4_000;
/// Heights in one read of LEZ while it is busy: a smaller read answers before it times out.
const LEZ_CHUNK_BUSY: u64 = 6;

/// One read for the worker to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Scope,
    NodeHeight,
    Tip,
    Monero(u64, u64),
    Lez(u64, u64),
    /// A look for headers pushed above the tip.
    Scan(u64, u64),
}

#[derive(Default)]
struct Want {
    /// Following LEZ's newest header, not Monero's.
    lez: bool,
    shown: u64,
    visible: bool,
    at: u64,
}

#[derive(Default)]
pub struct Store {
    scope: Option<String>,
    scope_at: u64,
    node_height: Option<(u64, u64)>,
    tip: Option<(u64, u64)>,
    monero: BTreeMap<u64, Value>,
    /// Heights asked of the node that it did not have: not asked again.
    monero_gone: BTreeSet<u64>,
    recent_at: u64,
    /// The attestation's entry at each height, and when it was read.
    lez: BTreeMap<u64, (Value, u64)>,
    /// The highest height found with a header pending on it.
    claims_to: Option<u64>,
    /// The next height to look at above the tip, while looking for headers pushed there.
    scan: Option<u64>,
    scan_at: u64,
    /// The first look above the tip is done: the newest header on LEZ is known.
    looked: bool,
    lez_error: Option<String>,
    lez_failed_at: u64,
    monero_error: Option<String>,
    monero_failed_at: u64,
    busy_until: u64,
    /// Reads in a row that found the attestation module busy.
    busy_n: u32,
    /// The person's push is running: the module sends a transaction for each header, and its reads
    /// wait behind them (they time out), which is not a failure of the rows.
    pushing: bool,
    want: Want,
    /// Reads made, for tests and for the log.
    pub reads: u64,
}

fn whole(v: &Value) -> u64 {
    v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())).unwrap_or(0)
}

fn period(pair: (u64, u64), active: bool) -> u64 {
    if active {
        pair.0
    } else {
        pair.1
    }
}

/// An entry nothing will change: a final block with no header pending beside it.
fn settled(v: &Value) -> bool {
    !v["block"].is_null() && v["claims"].as_array().is_none_or(|c| c.is_empty())
}

impl Store {
    pub fn new() -> Self {
        Self::default()
    }

    fn active(&self, now: u64) -> bool {
        self.want.visible || now.saturating_sub(self.want.at) < ACTIVE_MS
    }

    fn node_top(&self) -> Option<u64> {
        self.node_height.and_then(|(h, _)| h.checked_sub(1))
    }

    fn tip_height(&self) -> Option<u64> {
        self.tip.map(|(t, _)| t)
    }

    /// The newest header the attestation has: its tip, or a pending header above it.
    fn lez_top(&self) -> Option<u64> {
        let tip = self.tip_height()?;
        let node_top = self.node_top().unwrap_or(tip);
        Some(tip.max(self.claims_to.unwrap_or(0)).min(node_top.max(tip)))
    }

    /// The heights the list shows: `(from, top)`, once they are known.
    fn window(&self) -> Option<(u64, u64)> {
        let node_top = self.node_top()?;
        let top = if self.want.lez {
            if self.lez_known() {
                self.lez_top()?
            } else {
                return None;
            }
        } else {
            node_top
        };
        let shown = self.want.shown.max(1);
        Some(((top + 1).saturating_sub(shown), top))
    }

    /// Whether the newest header on LEZ is known: the tip, and a look above it (nothing to look at when
    /// Monero has no block above the tip).
    fn lez_known(&self) -> bool {
        let Some(tip) = self.tip_height() else { return false };
        self.looked || self.node_top().is_some_and(|t| self.rescan_from(tip) > t.max(tip))
    }

    fn monero_backoff(&self, now: u64) -> bool {
        self.monero_error.is_some() && now < self.monero_failed_at + BACKOFF_MS
    }

    fn lez_backoff(&self, now: u64) -> bool {
        now < self.busy_until || (self.lez_error.is_some() && now < self.lez_failed_at + BACKOFF_MS)
    }

    /// The newest run of up to `chunk` heights in `lo..=hi` that `has` says are not held.
    fn gap(lo: u64, hi: u64, chunk: u64, has: impl Fn(u64) -> bool) -> Option<(u64, u64)> {
        if lo > hi {
            return None;
        }
        let top = (lo..=hi).rev().find(|h| !has(*h))?;
        let mut from = top;
        while from > lo && top - from + 1 < chunk && !has(from - 1) {
            from -= 1;
        }
        Some((from, top))
    }

    fn lez_chunk(&self) -> u64 {
        if self.busy_n > 0 {
            LEZ_CHUNK_BUSY
        } else {
            LEZ_CHUNK
        }
    }

    fn monero_has(&self, h: u64) -> bool {
        self.monero.contains_key(&h) || self.monero_gone.contains(&h)
    }

    /// Whether the attestation's entry at `h` is held and, if it can still change, read lately.
    fn lez_has(&self, h: u64, now: u64, fresh_ms: Option<u64>) -> bool {
        match self.lez.get(&h) {
            None => false,
            Some((v, at)) => settled(v) || fresh_ms.is_none_or(|ms| now.saturating_sub(*at) < ms),
        }
    }

    /// The next read the worker should make, or none when everything wanted is held.
    pub fn next_job(&self, now: u64) -> Option<Job> {
        let active = self.active(now);
        if self.scope_at == 0 || now.saturating_sub(self.scope_at) >= period(TIP_MS, active) * 4 {
            return Some(Job::Scope);
        }
        let node_ok = !self.monero_backoff(now);
        let lez_ok = !self.lez_backoff(now);
        if node_ok && self.node_height.is_none_or(|(_, at)| now.saturating_sub(at) >= period(NODE_MS, active)) {
            return Some(Job::NodeHeight);
        }
        let tip_due = lez_ok && self.tip.is_none_or(|(_, at)| now.saturating_sub(at) >= period(TIP_MS, active));
        // Following LEZ needs the tip and a look above it before the list has a window.
        if self.want.lez && self.tip.is_none() && tip_due {
            return Some(Job::Tip);
        }
        let node_top = self.node_top()?;
        let window = self.window();
        // Monero's newest block (the tip line) and the window's blocks, newest first.
        if node_ok {
            if !self.monero_has(node_top) && window.is_none_or(|(_, top)| top != node_top) {
                return Some(Job::Monero(node_top, node_top));
            }
            if let Some((from, top)) = window {
                if let Some((a, b)) = Self::gap(from, top, MONERO_CHUNK, |h| self.monero_has(h)) {
                    return Some(Job::Monero(a, b));
                }
            }
        }
        if tip_due {
            return Some(Job::Tip);
        }
        let tip = self.tip_height();
        if lez_ok {
            // Look for headers pushed above the tip, from the tip up, a chunk at a time.
            if let Some(tip) = tip {
                let due = now.saturating_sub(self.scan_at) >= period(LEZ_MS, active);
                let from = match self.scan {
                    Some(f) => Some(f),
                    None if due || !self.looked => Some(self.rescan_from(tip)),
                    None => None,
                };
                let bound = node_top.max(tip);
                if let Some(from) = from.filter(|f| *f <= bound) {
                    return Some(Job::Scan(from, (from + self.lez_chunk() - 1).min(bound)));
                }
            }
            if let Some((from, top)) = window {
                let fresh = Some(period(LEZ_MS, active));
                if let Some((a, b)) = Self::gap(from, top, self.lez_chunk(), |h| self.lez_has(h, now, fresh)) {
                    return Some(Job::Lez(a, b));
                }
            }
        }
        // Recent Monero blocks again, from time to time.
        if node_ok && now.saturating_sub(self.recent_at) >= period(RECENT_MS, active) && self.recent_at > 0 {
            return Some(Job::Monero(node_top.saturating_sub(RECENT - 1), node_top));
        }
        // The walk: what is not read yet below the window, newest first: LEZ's side, then Monero's.
        let newest = self.lez_top().unwrap_or(node_top);
        let floor = newest.saturating_sub(WALK_DEPTH);
        // (Not while the person's push runs: it keeps the module busy as it is.)
        if lez_ok && tip.is_some() && !self.pushing {
            if let Some((a, b)) = Self::gap(floor, newest, self.lez_chunk(), |h| self.lez_has(h, now, None)) {
                return Some(Job::Lez(a, b));
            }
        }
        if node_ok {
            if let Some((a, b)) =
                Self::gap(node_top.saturating_sub(WALK_DEPTH), node_top, MONERO_CHUNK, |h| self.monero_has(h))
            {
                return Some(Job::Monero(a, b));
            }
        }
        None
    }

    /// Where the look above the tip starts again: at the newest pending header's chunk, or the tip's.
    fn rescan_from(&self, tip: u64) -> u64 {
        match self.claims_to {
            Some(c) if c > tip => c.saturating_sub(LEZ_CHUNK - 1).max(tip + 1),
            _ => tip + 1,
        }
    }

    /// What a read made for `job` came to.
    pub fn apply(&mut self, job: &Job, result: Result<Value>, now: u64) {
        self.reads += 1;
        let busy = |e: &str| e.starts_with("busy:");
        match (job, result) {
            (Job::Scope, Ok(v)) => {
                let s = v.as_str().unwrap_or("").to_owned();
                if self.scope.as_deref().is_some_and(|old| old != s) {
                    *self = Store { want: std::mem::take(&mut self.want), reads: self.reads, ..Store::default() };
                }
                self.scope = Some(s);
                self.scope_at = now;
            }
            // Not readable now: the reads that follow say so.
            (Job::Scope, Err(_)) => self.scope_at = now,
            (Job::NodeHeight, Ok(v)) => {
                self.node_height = Some((whole(&v), now));
                self.monero_error = None;
            }
            (Job::Tip, Ok(v)) => {
                let tip = whole(&v);
                if self.tip_height().is_some_and(|old| tip > old) {
                    self.scan = None;
                    self.scan_at = 0;
                }
                self.tip = Some((tip, now));
                self.lez_error = None;
            }
            (Job::Monero(a, b), Ok(v)) => {
                let list = v.as_array().cloned().unwrap_or_default();
                for h in &list {
                    self.monero.insert(whole(&h["height"]), h.clone());
                }
                for h in *a..=*b {
                    if !self.monero.contains_key(&h) {
                        self.monero_gone.insert(h);
                    }
                }
                if self.node_top().is_some_and(|t| *b >= t) {
                    self.recent_at = now;
                }
                self.monero_error = None;
            }
            (Job::Lez(a, b) | Job::Scan(a, b), Ok(v)) => {
                let mut pending = false;
                let mut found = BTreeSet::new();
                for e in v.as_array().cloned().unwrap_or_default() {
                    let h = whole(&e["height"]);
                    if e["claims"].as_array().is_some_and(|c| !c.is_empty()) {
                        pending = true;
                        self.claims_to = Some(self.claims_to.map_or(h, |c| c.max(h)));
                    }
                    found.insert(h);
                    self.lez.insert(h, (e, now));
                }
                // A height the module did not list holds nothing.
                for h in *a..=*b {
                    if !found.contains(&h) {
                        self.lez.insert(h, (json!({ "height": h, "block": null, "claims": [] }), now));
                    }
                }
                self.lez_error = None;
                self.busy_n = 0;
                if matches!(job, Job::Scan(..)) {
                    // On while a chunk had a pending header and Monero has blocks above it.
                    let bound = self.node_top().unwrap_or(0).max(self.tip_height().unwrap_or(0));
                    self.scan = (pending && *b < bound).then_some(*b + 1);
                    if self.scan.is_none() {
                        self.scan_at = now;
                        self.looked = true;
                    }
                }
            }
            // The module is busy, or sending the person's push, which keeps its reads waiting until they
            // time out: neither is a failure of the rows. Asked again later, with more patience each time.
            (Job::Tip | Job::Lez(..) | Job::Scan(..), Err(e)) if busy(&e) || self.pushing => {
                self.busy_n = (self.busy_n + 1).min(3);
                self.busy_until = now + (BUSY_MS << self.busy_n);
                self.scan = None;
            }
            (Job::Tip | Job::Lez(..) | Job::Scan(..), Err(e)) => {
                self.lez_error = Some(e);
                self.lez_failed_at = now;
                // Looking for the newest header failed: the list is anchored at the tip.
                self.looked = self.looked || self.tip.is_some();
                self.scan = None;
            }
            (Job::NodeHeight | Job::Monero(..), Err(e)) => {
                self.monero_error = Some(format!("The Monero node: {e}"));
                self.monero_failed_at = now;
            }
        }
    }

    /// The person asks to read what failed again.
    pub fn retry(&mut self) {
        self.lez_error = None;
        self.lez_failed_at = 0;
        self.monero_error = None;
        self.monero_failed_at = 0;
        self.busy_until = 0;
    }

    /// Said when the attestation module is busy and the rows wait for it, else "".
    fn busy_text(&self) -> &'static str {
        match (self.busy_n > 0, self.pushing) {
            (false, _) => "",
            (true, true) => "LEZ is busy with your push: rows will be read again when it's done.",
            (true, false) => "Your node is busy: rows will be read again in a moment.",
        }
    }

    /// Whether what the list shows is still being read.
    fn reading(&self, window: Option<(u64, u64)>) -> bool {
        match window {
            None => self.monero_error.is_none(),
            Some((from, top)) => {
                (self.monero_error.is_none() && (from..=top).any(|h| !self.monero_has(h)))
                    || (self.lez_error.is_none() && (from..=top).any(|h| !self.lez.contains_key(&h)))
            }
        }
    }

    /// What the list shows now. `env`: `{ follow: "monero" | "lez", shown, visible, retry, now, tip: { height,
    /// hash, prev } | null, advancedAt, suspicious, fraud, answers }`: the view's own words for what it asks
    /// and what only it knows. Answer: `{ rows, window: { from, to } | null, top, lezTop, more, nodeHeight,
    /// moneroTop: { height, timestamp } | null, reading, error, lez: "ok" | "failed", lezError, busy (the words when
    /// the attestation module is busy, else ""), reads }`. `pushing` in `env`: the person's push is running.
    pub fn view(&mut self, env: &Value, now: u64) -> Result<Value> {
        let follow = match env["follow"].as_str().unwrap_or("monero") {
            "monero" => false,
            "lez" => true,
            other => return Err(format!("follow: monero or lez, not {other}")),
        };
        if env["retry"].as_bool().unwrap_or(false) {
            self.retry();
        }
        self.pushing = env["pushing"].as_bool().unwrap_or(false);
        self.want = Want {
            lez: follow,
            shown: env["shown"].as_u64().unwrap_or(headers::PAGE),
            visible: env["visible"].as_bool().unwrap_or(false),
            at: now,
        };
        let window = self.window();
        let lez = if self.lez_error.is_some() { "failed" } else { "ok" };
        let (rows, more) = match window {
            Some((from, top)) => {
                let headers: Vec<Value> = (from..=top).rev().filter_map(|h| self.monero.get(&h).cloned()).collect();
                let attested: serde_json::Map<String, Value> =
                    (from..=top).filter_map(|h| self.lez.get(&h).map(|(v, _)| (h.to_string(), v.clone()))).collect();
                let rows_env = json!({
                    "now": env["now"], "headers": headers, "window": { "from": from, "to": top },
                    "tip": env["tip"], "advancedAt": env["advancedAt"], "attested": attested, "placed": null,
                    "suspicious": env["suspicious"], "lez": lez, "lezError": self.lez_error, "fraud": env["fraud"],
                    "answers": env["answers"]
                });
                (headers::rows(&rows_env)?, from > 0)
            }
            None => (json!([]), false),
        };
        let money = self
            .node_top()
            .and_then(|t| self.monero.get(&t))
            .map_or(Value::Null, |h| json!({ "height": whole(&h["height"]), "timestamp": whole(&h["timestamp"]) }));
        Ok(json!({
            "rows": rows,
            "window": window.map_or(Value::Null, |(from, to)| json!({ "from": from, "to": to })),
            "top": window.map_or(Value::Null, |(_, top)| json!(top)),
            "lezTop": self.lez_top(),
            "more": more,
            "nodeHeight": self.node_height.map(|(h, _)| h),
            "moneroTop": money,
            "reading": self.reading(window),
            "error": self.monero_error,
            "lez": lez,
            "lezError": self.lez_error,
            "busy": self.busy_text(),
            "reads": self.reads,
        }))
    }

    /// One pass of the worker: make the next read and keep what it says. Whether it did one.
    pub fn step(store: &std::sync::Mutex<Store>, source: &dyn Source, now: u64) -> bool {
        let job = match store.lock() {
            Ok(s) => s.next_job(now),
            Err(_) => return false,
        };
        let Some(job) = job else { return false };
        let result = match &job {
            Job::Scope => source.scope().map(Value::String),
            Job::NodeHeight => source.node_height().map(Value::from),
            Job::Tip => source.tip().map(Value::from),
            Job::Monero(a, b) => source.monero(*a, *b).map(Value::Array),
            Job::Lez(a, b) | Job::Scan(a, b) => source.lez(*a, *b).map(Value::Array),
        };
        if let Ok(mut s) = store.lock() {
            s.apply(&job, result, now);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A chain of `node` blocks and an attestation with its tip at `tip`, headers pending from
    /// `tip + 1` to `pending`, and a log of each read.
    struct Fake {
        node: u64,
        tip: u64,
        pending: u64,
        log: RefCell<Vec<String>>,
        fail_lez: RefCell<Option<String>>,
    }

    impl Fake {
        fn new(node: u64, tip: u64, pending: u64) -> Self {
            Fake { node, tip, pending, log: RefCell::new(Vec::new()), fail_lez: RefCell::new(None) }
        }
        fn count(&self, what: &str) -> usize {
            self.log.borrow().iter().filter(|l| l.starts_with(what)).count()
        }
    }

    impl Source for Fake {
        fn scope(&self) -> Result<String> {
            Ok("regtest|aa".into())
        }
        fn node_height(&self) -> Result<u64> {
            self.log.borrow_mut().push("height".into());
            Ok(self.node)
        }
        fn tip(&self) -> Result<u64> {
            self.log.borrow_mut().push("tip".into());
            Ok(self.tip)
        }
        fn monero(&self, from: u64, to: u64) -> Result<Vec<Value>> {
            self.log.borrow_mut().push(format!("monero {from}-{to}"));
            Ok((from..=to.min(self.node - 1))
                .map(|h| json!({ "height": h, "hash": format!("{h:x}"), "timestamp": 1000 + h, "miner_tx_hash": "00" }))
                .collect())
        }
        fn lez(&self, from: u64, to: u64) -> Result<Vec<Value>> {
            self.log.borrow_mut().push(format!("lez {from}-{to}"));
            if let Some(e) = self.fail_lez.borrow().clone() {
                return Err(e);
            }
            Ok((from..=to)
                .map(|h| {
                    if h <= self.tip {
                        json!({ "height": h, "block": { "hash": format!("{h:x}"), "timestamp": 1000 + h }, "claims": [] })
                    } else if h <= self.pending {
                        json!({ "height": h, "block": null, "claims": [{ "claim": format!("c{h}"), "hash": format!("{h:x}"),
                                 "relayer": "27".repeat(32), "ours": true, "claimedAt": 5, "windowEndsAt": 90_000 }] })
                    } else {
                        json!({ "height": h, "block": null, "claims": [] })
                    }
                })
                .collect())
        }
    }

    fn env(follow: &str, shown: u64) -> Value {
        json!({ "follow": follow, "shown": shown, "visible": true, "now": 50_000, "fraud": true,
                "tip": { "height": 1500, "hash": "5dc", "prev": "5db" }, "advancedAt": 40_000 })
    }

    /// The worker, until it has nothing to read (at most `limit` reads).
    fn run(store: &std::sync::Mutex<Store>, source: &Fake, now: u64) -> usize {
        let mut n = 0;
        while Store::step(store, source, now) {
            n += 1;
            assert!(n < 500, "the worker does not stop");
        }
        n
    }

    fn states(v: &Value) -> Vec<String> {
        v["rows"].as_array().unwrap().iter().map(|r| r["state"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn the_page_asking_starts_the_reads_and_rows_come_from_what_is_held() {
        let src = Fake::new(1_601, 1_500, 1_520);
        let store = std::sync::Mutex::new(Store::new());
        // Nothing read: no rows, and the view says it is reading.
        let v = store.lock().unwrap().view(&env("monero", 20), 50_000).unwrap();
        assert_eq!(v["rows"], json!([]));
        assert_eq!(v["reading"], true);
        run(&store, &src, 50_000);
        let v = store.lock().unwrap().view(&env("monero", 20), 50_000).unwrap();
        assert_eq!(v["window"], json!({ "from": 1581, "to": 1600 }));
        assert_eq!(v["rows"].as_array().unwrap().len(), 20);
        assert_eq!(v["reading"], false);
        assert_eq!(v["moneroTop"]["height"], 1600);
        // The newest height is not on LEZ (pending only up to 1,520, and the tip is 1,500).
        assert_eq!(v["rows"][0]["state"], "absent");
    }

    #[test]
    fn switching_between_monero_and_lez_reads_nothing_it_holds() {
        let src = Fake::new(1_601, 1_500, 1_520);
        let store = std::sync::Mutex::new(Store::new());
        store.lock().unwrap().view(&env("monero", 20), 50_000).unwrap();
        run(&store, &src, 50_000);
        let before = src.log.borrow().len();
        // LEZ's newest header is 1,520: the list is anchored there at once, from the cache of what the walk read.
        let v = store.lock().unwrap().view(&env("lez", 20), 50_100).unwrap();
        assert_eq!(v["window"], json!({ "from": 1501, "to": 1520 }));
        assert_eq!(v["rows"].as_array().unwrap().len(), 20, "the rows stand without a read");
        assert_eq!(states(&v), vec!["window"; 20]);
        assert_eq!(src.log.borrow().len(), before, "the view reads nothing");
        // And the worker finds nothing more to read in the moment after the toggle.
        assert_eq!(run(&store, &src, 50_100), 0, "{:?}", &src.log.borrow()[before..]);
        // Back to Monero: the same.
        let v = store.lock().unwrap().view(&env("monero", 20), 50_200).unwrap();
        assert_eq!(v["window"], json!({ "from": 1581, "to": 1600 }));
        assert_eq!(run(&store, &src, 50_200), 0);
        assert_eq!(src.count("height"), 1);
    }

    #[test]
    fn the_background_walk_checks_heights_newest_first_before_they_are_shown() {
        let src = Fake::new(1_601, 1_500, 1_520);
        let store = std::sync::Mutex::new(Store::new());
        // Watched once, then not: the walk goes on and reaches far below the window.
        store.lock().unwrap().view(&env("monero", 20), 50_000).unwrap();
        run(&store, &src, 50_000);
        let lez: Vec<String> = src.log.borrow().iter().filter(|l| l.starts_with("lez")).cloned().collect();
        assert!(lez.len() > 3, "{lez:?}");
        // Newest first: the window's heights (1,581 to 1,600), then downwards.
        let first_below: u64 =
            lez.iter().filter_map(|l| l[4..].split('-').next()?.parse().ok()).find(|a: &u64| *a < 1500).unwrap();
        assert!(first_below > 1_400, "{lez:?}");
        // A row far below the window, scrolled to later, is already checked.
        let v = store.lock().unwrap().view(&env("monero", 200), 50_000).unwrap();
        assert_eq!(v["rows"].as_array().unwrap().len(), 200);
        // Those at or below LEZ's newest header (1,520) are read; the ones above it are asked for when shown.
        for r in v["rows"].as_array().unwrap() {
            if r["height"].as_u64().unwrap() <= 1_520 {
                assert_ne!(r["state"], "checking", "{r}");
            }
        }
    }

    #[test]
    fn only_what_is_missing_is_read_when_the_list_grows() {
        let src = Fake::new(1_601, 1_500, 1_520);
        let store = std::sync::Mutex::new(Store::new());
        store.lock().unwrap().view(&env("monero", 20), 50_000).unwrap();
        run(&store, &src, 50_000);
        // Beyond what the walk read.
        let n = src.log.borrow().len();
        store.lock().unwrap().view(&env("monero", 1_000), 50_000).unwrap();
        run(&store, &src, 50_000);
        let again: Vec<String> = src.log.borrow()[n..].to_vec();
        // Nothing in the window's first 640 heights is asked of a side again.
        let mut seen = BTreeSet::new();
        for l in again.iter().filter(|l| l.starts_with("monero")) {
            let (a, b) = l[7..].split_once('-').unwrap();
            for h in a.parse::<u64>().unwrap()..=b.parse().unwrap() {
                assert!(seen.insert(h), "{h} read twice: {again:?}");
            }
        }
        assert!(seen.iter().all(|h| *h < 1_601 - 640 || *h > 1_600), "{seen:?}");
    }

    #[test]
    fn a_header_not_final_is_read_again_when_it_is_shown_and_has_gone_stale() {
        let src = Fake::new(1_601, 1_500, 1_520);
        let store = std::sync::Mutex::new(Store::new());
        store.lock().unwrap().view(&env("lez", 20), 50_000).unwrap();
        run(&store, &src, 50_000);
        let n = src.count("lez");
        let logged = src.log.borrow().len();
        // A moment later nothing is read; a minute later the pending ones in view are.
        assert_eq!(run(&store, &src, 51_000), 0);
        run(&store, &src, 70_000);
        assert!(src.count("lez") > n);
        // The final ones (the tip and below) were not asked for again: look at the reads that reached below it.
        let again: Vec<String> =
            src.log.borrow().iter().skip(logged).filter(|l| l.starts_with("lez")).cloned().collect();
        assert!(again.iter().all(|l| l[4..].split('-').next().unwrap().parse::<u64>().unwrap() > 1_440), "{again:?}");
    }

    #[test]
    fn a_new_tip_or_header_is_found_without_a_read_of_what_is_held() {
        let mut src = Fake::new(1_601, 1_500, 1_520);
        let store = std::sync::Mutex::new(Store::new());
        store.lock().unwrap().view(&env("lez", 20), 50_000).unwrap();
        run(&store, &src, 50_000);
        src.node = 1_603;
        src.pending = 1_530;
        run(&store, &src, 90_000);
        let v = store.lock().unwrap().view(&env("lez", 20), 90_000).unwrap();
        assert_eq!(v["lezTop"], 1_530);
        assert_eq!(v["nodeHeight"], 1_603);
        assert_eq!(v["window"], json!({ "from": 1511, "to": 1530 }));
    }

    #[test]
    fn a_failed_read_of_lez_is_said_and_the_monero_side_stands() {
        let src = Fake::new(1_601, 1_500, 1_520);
        *src.fail_lez.borrow_mut() = Some("lez_core: timeout".into());
        let store = std::sync::Mutex::new(Store::new());
        store.lock().unwrap().view(&env("monero", 20), 50_000).unwrap();
        run(&store, &src, 50_000);
        let v = store.lock().unwrap().view(&env("monero", 20), 50_000).unwrap();
        assert_eq!(v["lez"], "failed");
        assert_eq!(v["lezError"], "lez_core: timeout");
        assert_eq!(v["rows"].as_array().unwrap().len(), 20);
        assert_eq!(v["rows"][0]["state"], "unreadable");
        assert_eq!(v["rows"][0]["retry"], true);
        // Not read again until the person asks (or the wait is over).
        let n = src.log.borrow().len();
        assert_eq!(run(&store, &src, 52_000), 0, "{:?}", &src.log.borrow()[n..]);
        *src.fail_lez.borrow_mut() = None;
        let mut e = env("monero", 20);
        e["retry"] = json!(true);
        store.lock().unwrap().view(&e, 55_000).unwrap();
        run(&store, &src, 55_000);
        let v = store.lock().unwrap().view(&env("monero", 20), 55_000).unwrap();
        assert_eq!(v["lez"], "ok");
        assert_eq!(v["rows"][0]["state"], "absent");
    }

    #[test]
    fn a_busy_module_is_asked_again_later_without_a_failure() {
        let src = Fake::new(1_601, 1_500, 1_520);
        *src.fail_lez.borrow_mut() = Some("busy: sending headers".into());
        let store = std::sync::Mutex::new(Store::new());
        store.lock().unwrap().view(&env("monero", 20), 50_000).unwrap();
        run(&store, &src, 50_000);
        let v = store.lock().unwrap().view(&env("monero", 20), 50_000).unwrap();
        assert_eq!(v["lez"], "ok");
        assert_eq!(v["rows"][0]["state"], "checking");
        *src.fail_lez.borrow_mut() = None;
        run(&store, &src, 60_000);
        let v = store.lock().unwrap().view(&env("monero", 20), 60_000).unwrap();
        assert_eq!(v["rows"][0]["state"], "absent");
    }

    #[test]
    fn while_a_push_runs_a_read_that_times_out_is_not_a_failure() {
        let src = Fake::new(1_601, 1_500, 1_520);
        *src.fail_lez.borrow_mut() =
            Some("monero_attestation_module.headers did not answer (timeout: call timed out after 30000ms)".into());
        let store = std::sync::Mutex::new(Store::new());
        let mut e = env("monero", 20);
        e["pushing"] = json!(true);
        store.lock().unwrap().view(&e, 50_000).unwrap();
        run(&store, &src, 50_000);
        let v = store.lock().unwrap().view(&e, 50_000).unwrap();
        assert_eq!(v["lez"], "ok", "not marked failed");
        assert_eq!(v["rows"][0]["state"], "checking");
        assert_eq!(v["busy"], "LEZ is busy with your push: rows will be read again when it's done.");
        // Asked again by itself, later, with more patience each time; smaller reads while it is busy.
        let tries = src.count("lez");
        assert_eq!(run(&store, &src, 52_000), 0);
        let mut t = 50_000;
        let mut gaps = Vec::new();
        for _ in 0..4 {
            let before = src.count("lez");
            while src.count("lez") == before {
                t += 1_000;
                run(&store, &src, t);
                assert!(t < 400_000);
            }
            gaps.push(t);
        }
        assert!(gaps.windows(2).all(|w| w[1] > w[0]), "{gaps:?}");
        assert!(src.count("lez") > tries);
        assert!(src.log.borrow().iter().any(|l| l == "lez 1501-1506"), "{:?}", src.log.borrow());
        // The push is done and LEZ answers: the rows are read, and nothing is said.
        *src.fail_lez.borrow_mut() = None;
        e["pushing"] = json!(false);
        store.lock().unwrap().view(&e, t + 200_000).unwrap();
        run(&store, &src, t + 200_000);
        let v = store.lock().unwrap().view(&e, t + 200_000).unwrap();
        assert_eq!(v["busy"], "");
        assert_eq!(v["rows"][0]["state"], "absent");
    }

    #[test]
    fn a_cache_of_another_attestation_is_dropped() {
        struct Other(Fake, std::cell::Cell<bool>);
        impl Source for Other {
            fn scope(&self) -> Result<String> {
                Ok(if self.1.get() { "regtest|bb" } else { "regtest|aa" }.into())
            }
            fn node_height(&self) -> Result<u64> {
                self.0.node_height()
            }
            fn tip(&self) -> Result<u64> {
                self.0.tip()
            }
            fn monero(&self, a: u64, b: u64) -> Result<Vec<Value>> {
                self.0.monero(a, b)
            }
            fn lez(&self, a: u64, b: u64) -> Result<Vec<Value>> {
                self.0.lez(a, b)
            }
        }
        let src = Other(Fake::new(1_601, 1_500, 1_520), std::cell::Cell::new(false));
        let store = std::sync::Mutex::new(Store::new());
        store.lock().unwrap().view(&env("monero", 20), 50_000).unwrap();
        while Store::step(&store, &src, 50_000) {}
        src.1.set(true);
        // The next look at the scope (a few periods on) finds another attestation: all of it is read anew.
        Store::step(&store, &src, 200_000);
        let v = store.lock().unwrap().view(&env("monero", 20), 200_000).unwrap();
        assert_eq!(v["rows"], json!([]));
    }
}
