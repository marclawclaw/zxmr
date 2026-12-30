//! A breadth-first search of every state a scenario reaches.

use std::{
    collections::{hash_map::RandomState, BTreeMap, HashSet},
    hash::BuildHasher,
    panic::{catch_unwind, AssertUnwindSafe},
    time::Instant,
};

use super::{
    properties,
    steps::{Scenario, Start, State, Step},
};

/// A search past this is an error, never a pass: tighten the scenario instead.
const MAX_STATES: usize = 3_000_000;

/// A broken property and a shortest way to it.
pub struct Found {
    pub property: String,
    pub steps: Vec<String>,
}

/// Search every state of `s`. `None`: every property holds in all of them.
pub fn explore(s: &Scenario) -> Option<Found> {
    let began = Instant::now();
    let start = Start::new(s);
    let hashers = (RandomState::new(), RandomState::new());
    // 128 bits of the state stand for it: two states colliding is out of reach at these sizes.
    let digest = |key: &[u8]| (hashers.0.hash_one(key), hashers.1.hash_one(key));

    // A panic is caught and told as a step; its own message would drown the rest.
    std::panic::set_hook(Box::new(|p| {
        if !p.location().is_some_and(|l| l.file().contains("/src/")) {
            eprintln!("{p}");
        }
    }));
    let first = start.state(s);
    if let Err(property) = properties::check(&first, s.on_monero) {
        return Some(Found { property, steps: vec!["  0. vault 0 opens and takes a deposit of 4 XMR".into()] });
    }
    let mut seen = HashSet::from([digest(&first.key())]);
    // For each state, by number: the one before it and the step between.
    let mut came: Vec<Option<(usize, Step)>> = vec![None];
    let mut taken = BTreeMap::<String, u64>::new();
    let mut known = BTreeMap::<&str, u64>::new();
    let (mut level, mut depth, mut tried) = (vec![(0usize, first)], 0, 0u64);
    while !level.is_empty() {
        let mut next = Vec::new();
        for (from, state) in &level {
            let before = state.key();
            for step in state.steps(s) {
                tried += 1;
                let mut after = state.clone();
                let result = catch_unwind(AssertUnwindSafe(|| {
                    let accepted = after.take(&step)?;
                    let key = after.key();
                    if accepted {
                        properties::check(&after, s.on_monero)?;
                    } else if key != before {
                        return Err("refusal: the bridge refused the step but its state changed".to_string());
                    }
                    Ok(accepted.then_some(key))
                }))
                .unwrap_or_else(|_| match state.known_panic(&step) {
                    Some(finding) => {
                        *known.entry(finding).or_default() += 1;
                        Ok(None)
                    }
                    None => Err("panic: the bridge panicked, so the step can never be taken".into()),
                });
                match result {
                    Err(property) => {
                        came.push(Some((*from, step)));
                        println!("{}: broken after {} states, {:.0?}", s.name, seen.len(), began.elapsed());
                        return Some(Found { property, steps: tell(&start, s, &came) });
                    }
                    Ok(Some(key)) if seen.insert(digest(&key)) => {
                        let name = format!("{step:?}");
                        *taken.entry(name.split(['(', ' ']).next().unwrap_or_default().into()).or_default() += 1;
                        came.push(Some((*from, step)));
                        next.push((came.len() - 1, after));
                        assert!(seen.len() <= MAX_STATES, "{}: more than {MAX_STATES} states: not a pass", s.name);
                    }
                    Ok(_) => {}
                }
            }
        }
        depth += usize::from(!next.is_empty());
        level = next;
    }
    println!(
        "{}: holds in all {} states ({tried} steps tried, up to {depth} in a row), {:.0?}\n  taken: {taken:?}",
        s.name,
        seen.len(),
        began.elapsed()
    );
    for (finding, times) in &known {
        println!("  KNOWN FINDING, still there ({times} times): {finding}");
    }
    assert_eq!(!known.is_empty(), s.known_panic, "{}: update `known_panic` in the scenario and in State", s.name);
    None
}

/// The steps to the last state of `came`, in words, by taking them again.
fn tell(start: &Start, s: &Scenario, came: &[Option<(usize, Step)>]) -> Vec<String> {
    let (mut path, mut at) = (Vec::new(), came.len() - 1);
    while let Some((from, step)) = &came[at] {
        path.push(step.clone());
        at = *from;
    }
    path.reverse();
    let mut state: State = start.state(s);
    let mut told = Vec::new();
    for (i, step) in path.iter().enumerate() {
        told.push(format!("  {}. {}", i + 1, state.tell(step)));
        // The last one may panic again.
        let _ = catch_unwind(AssertUnwindSafe(|| state.take(step)));
    }
    told
}
