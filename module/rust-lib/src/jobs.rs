//! Background jobs: how the module keeps one long call from stalling the rest.
//!
//! A call that sends to LEZ builds a dry run, asks the wallet and the node
//! for evidence, sends, and waits for the transaction's block, which takes
//! seconds to minutes (a forged header, a justified spend, many transactions).
//! Such a call does not run in the call that asked for it: it is queued here,
//! the call answers at once with the job (`{ job, kind, state, text, … }`) and
//! `job_status(job)` says how far it is, and, once it is over, what it
//! returned or why it failed.
//!
//! One thread runs the jobs, one after the other, in the order they were
//! asked for. That is deliberate: every job that sends signs as the same LEZ
//! account, whose nonce a second concurrent send would race, and so does the
//! oracle's worker, which queues its posts here as well. Nothing is held while
//! a job runs but the job's own thread: the table is locked for a moment to
//! read or write a job's state, never across a call to another module.

use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use serde_json::{json, Value};

use crate::spending::Cost;
use crate::unsent::Unsent;
use crate::Result;

/// How many finished jobs are kept to be asked for.
const KEPT: usize = 64;

/// A job's number, which `job_status` takes.
pub type JobId = u64;

/// Where a job is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Waiting for the jobs ahead of it.
    Queued,
    Running,
    Done,
    Failed,
}

impl State {
    fn name(self) -> &'static str {
        match self {
            State::Queued => "queued",
            State::Running => "running",
            State::Done => "done",
            State::Failed => "failed",
        }
    }
}

/// What a job does: it says what it is doing through [`Progress`].
type Work = Box<dyn FnOnce(&Progress) -> Result<Value> + Send>;

/// A transaction that is in a block: its hash, the block's id and what it cost (base units of LGO),
/// when LEZ says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tx {
    pub hash: String,
    pub block: Option<u64>,
    pub cost: Option<Cost>,
}

struct Job {
    kind: &'static str,
    /// What it is, in words: "Sending the instruction to LEZ".
    label: String,
    state: State,
    /// The job's own stage ("Transaction 2 of 3"), before the step.
    stage: String,
    /// What it does now.
    step: String,
    queued_ms: u64,
    started_ms: u64,
    finished_ms: u64,
    result: Value,
    error: String,
    /// The transactions it got into a block, in order.
    txs: Vec<Tx>,
    /// It has what it needs (a signature, a proof) and is on its LEZ transaction.
    sending: bool,
    /// A transaction was given to LEZ and the answer does not say whether it took it.
    unsure: bool,
    /// A job the module asks for itself (the oracle's posts): not listed, not kept.
    hidden: bool,
}

#[derive(Default)]
struct Table {
    next: JobId,
    jobs: HashMap<JobId, Job>,
    queue: VecDeque<(JobId, Work)>,
    /// The finished ones, oldest first, kept up to [`KEPT`].
    finished: VecDeque<JobId>,
    closed: bool,
}

struct Shared {
    table: Mutex<Table>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The queue and its thread.
pub struct Jobs {
    shared: Arc<Shared>,
}

impl Drop for Jobs {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.wake.notify_all();
    }
}

impl Default for Jobs {
    fn default() -> Self {
        Jobs::new()
    }
}

/// What a running job tells: its stage and what it does now. A [`Progress`]
/// of nothing (reads) ignores both.
#[derive(Clone)]
pub struct Progress {
    at: Option<(Arc<Shared>, JobId)>,
}

impl Progress {
    /// A progress nobody reads.
    pub fn none() -> Progress {
        Progress { at: None }
    }

    /// What the job does now, in words ("Waiting for LEZ's block").
    pub fn say(&self, step: &str) {
        self.with(|j| j.step = step.to_owned());
    }

    /// Which part of a longer job this is ("Transaction 2 of 3"); empty for
    /// none. What the job did before is not what it does now: the step is
    /// cleared until it says the next.
    pub fn stage(&self, stage: &str) {
        self.with(|j| {
            j.stage = stage.to_owned();
            j.step.clear();
        });
    }

    /// A transaction of the job is in a block.
    pub fn included(&self, tx: Tx) {
        self.with(|j| j.txs.push(tx));
    }

    /// What the job needed before its LEZ transaction is done.
    pub fn sending(&self) {
        self.with(|j| j.sending = true);
    }

    /// LEZ may have taken a transaction of the job: its answer was lost, or its block did not come in time.
    pub fn unsure(&self) {
        self.with(|j| j.unsure = true);
    }

    /// Whether [`Progress::unsure`] was said.
    pub fn is_unsure(&self) -> bool {
        self.with(|j| j.unsure).unwrap_or(false)
    }

    /// The transactions that are in blocks.
    pub fn txs(&self) -> Vec<Tx> {
        self.with(|j| j.txs.clone()).unwrap_or_default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut Job) -> T) -> Option<T> {
        let (shared, id) = self.at.as_ref()?;
        shared.lock().jobs.get_mut(id).map(f)
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl Jobs {
    pub fn new() -> Jobs {
        let shared =
            Arc::new(Shared { table: Mutex::new(Table { next: 1, ..Table::default() }), wake: Condvar::new() });
        let worker = Arc::clone(&shared);
        std::thread::Builder::new()
            .name("zxmr-jobs".into())
            .spawn(move || run(&worker))
            .expect("the jobs' thread starts");
        Jobs { shared }
    }

    /// Queue `work`; the job is [`Jobs::status`]'s `id`.
    pub fn submit(
        &self,
        kind: &'static str,
        label: &str,
        work: impl FnOnce(&Progress) -> Result<Value> + Send + 'static,
    ) -> JobId {
        let mut t = self.shared.lock();
        let id = Self::push(&mut t, kind, label, false, Box::new(work));
        drop(t);
        self.shared.wake.notify_all();
        id
    }

    /// Queue `work` for the module's own sake unless a job of `kind` waits or
    /// runs already; whether it was queued. Not listed, not kept.
    pub fn submit_unique(
        &self,
        kind: &'static str,
        label: &str,
        work: impl FnOnce(&Progress) -> Result<Value> + Send + 'static,
    ) -> bool {
        self.queue_unique(kind, label, Box::new(work))
    }

    fn queue_unique(&self, kind: &'static str, label: &str, work: Work) -> bool {
        // The check and the queueing under one lock: two callers do not both queue.
        let mut t = self.shared.lock();
        if t.jobs.values().any(|j| j.kind == kind && matches!(j.state, State::Queued | State::Running)) {
            return false;
        }
        Self::push(&mut t, kind, label, true, work);
        drop(t);
        self.shared.wake.notify_all();
        true
    }

    fn push(t: &mut Table, kind: &'static str, label: &str, hidden: bool, work: Work) -> JobId {
        let id = t.next;
        t.next += 1;
        t.jobs.insert(
            id,
            Job {
                kind,
                label: label.to_owned(),
                state: State::Queued,
                stage: String::new(),
                step: String::new(),
                queued_ms: now_ms(),
                started_ms: 0,
                finished_ms: 0,
                result: Value::Null,
                error: String::new(),
                txs: Vec::new(),
                sending: false,
                unsure: false,
                hidden,
            },
        );
        t.queue.push_back((id, work));
        id
    }

    /// Whether a job of `kind` is waiting or running.
    pub fn has(&self, kind: &str) -> bool {
        self.shared.lock().jobs.values().any(|j| j.kind == kind && matches!(j.state, State::Queued | State::Running))
    }

    /// Whether a job is waiting or running.
    pub fn busy(&self) -> bool {
        self.shared.lock().jobs.values().any(|j| matches!(j.state, State::Queued | State::Running))
    }

    /// Job `id`: `{ job, kind, label, state (queued|running|done|failed),
    /// text, step, ahead, queuedAt, startedAt, finishedAt, elapsedMs,
    /// result, error, refusal, sending, unsure }`, the times in milliseconds
    /// of the wall clock (null before they happen). `text` is the sentence to
    /// show; `result` is what the call that was made a job would have
    /// returned; `error` why it failed, and `refusal` the same in parts when
    /// that is a transaction that was not sent ([`Unsent::view`], else null);
    /// `sending` whether it got to its LEZ transaction; `unsure` whether LEZ
    /// may have taken one without saying so.
    pub fn status(&self, id: JobId) -> Result<Value> {
        let t = self.shared.lock();
        let job = t.jobs.get(&id).ok_or_else(|| {
            format!("no job {id}: it is older than the last {KEPT} jobs or the module was restarted since")
        })?;
        // The running job and the ones queued before it.
        let ahead = match t.queue.iter().position(|(q, _)| *q == id) {
            Some(i) => i + t.jobs.values().filter(|j| j.state == State::Running).count(),
            None => 0,
        };
        Ok(describe(id, job, ahead, now_ms()))
    }
}

/// How long, in words: "8 s", "2 min 5 s".
pub fn lasted(ms: u64) -> String {
    let s = ms / 1000;
    match (s / 60, s % 60) {
        (0, secs) => format!("{secs} s"),
        (mins, 0) => format!("{mins} min"),
        (mins, secs) => format!("{mins} min {secs} s"),
    }
}

/// The states a transaction goes through, in the words every send uses (the
/// jobs' `sent`, the plans' outcomes, the pages' notes):
///
/// ```text
/// Sending       the wallet checks it and the sequencer takes it
/// Refused       the wallet or the sequencer turned it down: nothing was sent
/// Sent          the sequencer has it; not in a block yet
/// Not included  it was sent but no block took it in time: it may still be included
/// Included      in LEZ block N
/// Failed        included in a block, but the program refused it there: it changed nothing
/// ```
///
/// What a job's transactions are now, "Included in LEZ block 1234, fee 0.0268
/// LGO" (two or more: "Included in LEZ blocks 1234 and 1236, fees 0.0536 LGO");
/// empty when none got in. The fee is said only when it is known of them all.
pub fn included_text(txs: &[Tx]) -> String {
    if txs.is_empty() {
        return String::new();
    }
    let mut blocks: Vec<String> = txs.iter().filter_map(|t| t.block.map(|b| b.to_string())).collect();
    blocks.dedup();
    let included = match blocks.as_slice() {
        [] => "Included in a LEZ block".to_owned(),
        [one] => format!("Included in LEZ block {one}"),
        [first @ .., last] => format!("Included in LEZ blocks {} and {last}", first.join(", ")),
    };
    match txs.iter().try_fold(Cost::NOTHING, |sum, t| Some(sum.and(t.cost?))) {
        Some(cost) => format!("{included}, {} {}", if txs.len() == 1 { "fee" } else { "fees" }, cost.text()),
        None => included,
    }
}

/// What a running job does: its stage, then its step.
fn doing(j: &Job) -> String {
    match (j.stage.as_str(), j.step.as_str()) {
        ("", "") => "working".to_owned(),
        (stage, "") => stage.to_owned(),
        ("", step) => step.to_owned(),
        (stage, step) => format!("{stage}: {step}"),
    }
}

fn describe(id: JobId, j: &Job, ahead: usize, now: u64) -> Value {
    let elapsed = match j.state {
        State::Queued => 0,
        State::Running => now.saturating_sub(j.started_ms),
        State::Done | State::Failed => j.finished_ms.saturating_sub(j.started_ms),
    };
    let refusal = Unsent::read(&j.error);
    let error = refusal.as_ref().map_or_else(|| j.error.clone(), Unsent::plain);
    let text = match j.state {
        State::Queued if ahead == 0 => format!("{}: starting", j.label),
        State::Queued => {
            format!("{}: waiting for {} other {}", j.label, ahead, if ahead == 1 { "job" } else { "jobs" })
        }
        State::Running => format!("{}: {} ({})", j.label, doing(j), lasted(elapsed)),
        State::Done => format!("{}: done ({})", j.label, lasted(elapsed)),
        State::Failed => format!("{}: failed: {error}", j.label),
    };
    let at = |ms: u64| if ms == 0 { Value::Null } else { json!(ms) };
    json!({
        "job": id,
        "kind": j.kind,
        "label": j.label,
        "state": j.state.name(),
        "text": text,
        "step": doing(j),
        "ahead": ahead,
        "queuedAt": j.queued_ms,
        "startedAt": at(j.started_ms),
        "finishedAt": at(j.finished_ms),
        "elapsedMs": elapsed,
        "txs": j.txs.iter().map(|t| json!({ "hash": t.hash, "block": t.block, "fee": t.cost.filter(|c| !c.at_most).map(|c| c.fee.to_string()) }))
            .collect::<Vec<_>>(),
        "sent": included_text(&j.txs),
        "result": if j.state == State::Done { j.result.clone() } else { Value::Null },
        "error": if j.state == State::Failed { Value::String(error) } else { Value::Null },
        "refusal": refusal.map(|r| r.view()),
        "sending": j.sending,
        "unsure": j.unsure,
    })
}

/// The jobs' thread: take the next, run it, record how it ended.
fn run(shared: &Arc<Shared>) {
    loop {
        let (id, work) = {
            let mut t = shared.lock();
            loop {
                if t.closed {
                    return;
                }
                if let Some(next) = t.queue.pop_front() {
                    if let Some(j) = t.jobs.get_mut(&next.0) {
                        j.state = State::Running;
                        j.started_ms = now_ms();
                    }
                    break next;
                }
                t = shared.wake.wait(t).unwrap_or_else(|e| e.into_inner());
            }
        };
        let progress = Progress { at: Some((Arc::clone(shared), id)) };
        // No lock is held while the work runs. A panic is a failed job, not the end of the thread.
        let outcome = catch_unwind(AssertUnwindSafe(|| work(&progress)))
            .unwrap_or_else(|_| Err("the job stopped unexpectedly (a bug in the module)".to_owned()));
        let mut t = shared.lock();
        let hidden = t.jobs.get(&id).is_some_and(|j| j.hidden);
        if let Some(j) = t.jobs.get_mut(&id) {
            j.finished_ms = now_ms();
            match outcome {
                Ok(v) => {
                    j.state = State::Done;
                    j.result = v;
                }
                Err(e) => {
                    j.state = State::Failed;
                    if hidden {
                        eprintln!("zxmr_module: {}: {e}", j.label);
                    }
                    j.error = e;
                }
            }
        }
        if hidden {
            t.jobs.remove(&id);
        } else {
            t.finished.push_back(id);
            while t.finished.len() > KEPT {
                if let Some(old) = t.finished.pop_front() {
                    t.jobs.remove(&old);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;

    fn tx(block: Option<u64>, fee: Option<u128>) -> Tx {
        Tx { hash: "ab12".into(), block, cost: fee.map(|fee| Cost { fee, at_most: false }) }
    }

    fn wait_for(jobs: &Jobs, id: JobId, state: &str) -> Value {
        wait_until(jobs, id, state, |s| s["state"] == state)
    }

    fn wait_until(jobs: &Jobs, id: JobId, what: &str, done: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let s = jobs.status(id).unwrap();
            if done(&s) {
                return s;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "job {id} never became {what}: {s}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_job_runs_in_the_background_and_keeps_its_result() {
        let jobs = Jobs::new();
        let (release, gate) = mpsc::channel::<()>();
        let id = jobs.submit("test", "Doing a thing", move |p| {
            p.say("Waiting for the gate");
            gate.recv().map_err(|e| e.to_string())?;
            Ok(json!({ "answer": 42 }))
        });
        // The job is running before it says its first step, so wait for the step itself.
        let s = wait_until(&jobs, id, "running at its first step", |s| s["step"] == "Waiting for the gate");
        assert_eq!(s["state"], "running");
        assert!(s["text"].as_str().unwrap().starts_with("Doing a thing: Waiting for the gate ("), "{s}");
        assert_eq!((s["result"].clone(), s["error"].clone()), (Value::Null, Value::Null));
        release.send(()).unwrap();
        let s = wait_for(&jobs, id, "done");
        assert_eq!(s["result"], json!({ "answer": 42 }));
        assert!(s["text"].as_str().unwrap().starts_with("Doing a thing: done ("), "{s}");
    }

    #[test]
    fn the_blocks_a_job_got_into_are_said_in_the_sends_words() {
        let none: [u64; 0] = [];
        let text = |blocks: &[u64]| included_text(&blocks.iter().map(|b| tx(Some(*b), None)).collect::<Vec<_>>());
        assert_eq!(text(&none), "");
        assert_eq!(text(&[1234]), "Included in LEZ block 1234");
        assert_eq!(included_text(&[tx(None, None)]), "Included in a LEZ block");
        assert_eq!(text(&[7, 9]), "Included in LEZ blocks 7 and 9");
        assert_eq!(text(&[7, 7]), "Included in LEZ block 7");
        assert_eq!(text(&[7, 8, 9]), "Included in LEZ blocks 7, 8 and 9");
    }

    #[test]
    fn the_fee_is_said_with_the_block_when_every_transactions_is_known() {
        let one = tx(Some(1234), Some(26_810_256));
        assert_eq!(included_text(std::slice::from_ref(&one)), "Included in LEZ block 1234, fee 0.0268 LGO");
        assert_eq!(included_text(&[tx(None, Some(26_810_256))]), "Included in a LEZ block, fee 0.0268 LGO");
        let two = [one.clone(), tx(Some(1236), Some(26_810_256))];
        assert_eq!(included_text(&two), "Included in LEZ blocks 1234 and 1236, fees 0.0536 LGO");
        // LEZ's receipt was not read: the most it may have cost, and the sum is a most as well.
        let offered = Tx { cost: Some(Cost { fee: 50_000_000, at_most: true }), ..tx(None, None) };
        let text = included_text(std::slice::from_ref(&offered));
        assert_eq!(text, "Included in a LEZ block, fee at most 0.05 LGO");
        assert!(included_text(&[one.clone(), offered]).ends_with(", fees at most 0.0768 LGO"));
        // One of them not known: a sum of the others would read as the whole cost.
        assert_eq!(included_text(&[one, tx(Some(1236), None)]), "Included in LEZ blocks 1234 and 1236");
    }

    #[test]
    fn a_job_says_the_transactions_it_got_into_a_block() {
        let jobs = Jobs::new();
        let id = jobs.submit("test", "Sending", |p| {
            p.included(tx(Some(1234), Some(26_810_256)));
            Ok(json!(1))
        });
        let s = wait_for(&jobs, id, "done");
        assert_eq!(s["sent"], "Included in LEZ block 1234, fee 0.0268 LGO");
        assert_eq!(s["txs"], json!([{ "hash": "ab12", "block": 1234, "fee": "26810256" }]));
        let none = jobs.submit("test", "Reading", |_| Ok(json!(1)));
        let s = wait_for(&jobs, none, "done");
        assert_eq!(s["sent"], "");
        assert_eq!(s["txs"], json!([]));
    }

    #[test]
    fn a_failure_and_a_panic_are_failed_jobs_and_the_queue_goes_on() {
        let jobs = Jobs::new();
        let bad = jobs.submit("test", "Failing", |_| Err("no luck".into()));
        let boom = jobs.submit("test", "Panicking", |_| panic!("bug"));
        let good = jobs.submit("test", "Working", |_| Ok(json!(1)));
        let s = wait_for(&jobs, bad, "failed");
        assert_eq!(s["error"], "no luck");
        assert_eq!(s["text"], "Failing: failed: no luck");
        assert!(wait_for(&jobs, boom, "failed")["error"].as_str().unwrap().contains("stopped unexpectedly"));
        assert_eq!(wait_for(&jobs, good, "done")["result"], json!(1));
    }

    #[test]
    fn jobs_run_one_after_the_other_in_the_order_asked() {
        let jobs = Jobs::new();
        let (release, gate) = mpsc::channel::<()>();
        let order = Arc::new(Mutex::new(Vec::new()));
        let o = Arc::clone(&order);
        let first = jobs.submit("test", "First", move |_| {
            gate.recv().map_err(|e| e.to_string())?;
            o.lock().unwrap().push(1);
            Ok(Value::Null)
        });
        let o = Arc::clone(&order);
        let second = jobs.submit("test", "Second", move |_| {
            o.lock().unwrap().push(2);
            Ok(Value::Null)
        });
        wait_for(&jobs, first, "running");
        let s = jobs.status(second).unwrap();
        // The second one is behind the running first.
        assert_eq!((s["state"].clone(), s["ahead"].clone()), (json!("queued"), json!(1)));
        assert!(jobs.busy());
        release.send(()).unwrap();
        wait_for(&jobs, second, "done");
        assert_eq!(*order.lock().unwrap(), vec![1, 2]);
    }

    #[test]
    fn a_queued_job_says_how_many_wait_ahead_of_it() {
        let jobs = Jobs::new();
        let (release, gate) = mpsc::channel::<()>();
        let first = jobs.submit("test", "First", move |_| {
            gate.recv().map_err(|e| e.to_string())?;
            Ok(Value::Null)
        });
        wait_for(&jobs, first, "running");
        let a = jobs.submit("test", "A", |_| Ok(Value::Null));
        let b = jobs.submit("test", "B", |_| Ok(Value::Null));
        assert_eq!(jobs.status(a).unwrap()["text"], "A: waiting for 1 other job");
        assert_eq!(jobs.status(b).unwrap()["text"], "B: waiting for 2 other jobs");
        release.send(()).unwrap();
        wait_for(&jobs, b, "done");
    }

    #[test]
    fn the_module_own_job_is_queued_once_and_not_kept() {
        let jobs = Jobs::new();
        let (release, gate) = mpsc::channel::<()>();
        assert!(jobs.submit_unique("oracle", "Posting prices", move |_| {
            gate.recv().map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }));
        assert!(!jobs.submit_unique("oracle", "Posting prices", |_| Ok(Value::Null)));
        release.send(()).unwrap();
        let start = Instant::now();
        while jobs.busy() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(jobs.submit_unique("oracle", "Posting prices", |_| Ok(Value::Null)));
    }

    #[test]
    fn an_unknown_job_is_an_error_and_old_ones_are_forgotten() {
        let jobs = Jobs::new();
        assert!(jobs.status(99).unwrap_err().contains("no job 99"));
        let ids: Vec<JobId> = (0..KEPT + 3).map(|_| jobs.submit("test", "Quick", |_| Ok(Value::Null))).collect();
        wait_for(&jobs, *ids.last().unwrap(), "done");
        assert!(jobs.status(ids[0]).is_err());
        assert!(jobs.status(*ids.last().unwrap()).is_ok());
    }

    #[test]
    fn durations_are_in_words() {
        assert_eq!(lasted(8_400), "8 s");
        assert_eq!(lasted(125_000), "2 min 5 s");
        assert_eq!(lasted(120_000), "2 min");
    }
}
