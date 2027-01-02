//! Fuzzing with the stable toolchain, for tests only: a target is an ordinary
//! test named `fuzz_…` that feeds damaged copies of real inputs to a parser,
//! and fails with the smallest input that still panics, stalls or asks for an
//! unreasonable allocation.
//!
//! `cargo test` runs a fixed number of cases with a fixed seed and measures
//! no time, so a busy machine cannot fail it. `ARGUS_FUZZ_SECONDS` runs each
//! target for that long instead, `ARGUS_FUZZ_SEED` gives other cases,
//! `ARGUS_FUZZ_OUT` is a folder for the inputs that failed, and
//! `ARGUS_FUZZ_INPUT` runs one such input alone. `scripts/fuzz.mjs` runs all
//! targets that way (`docs/development/README.md`).
//!
//! A crate whose tests use this one gets its allocator (`alloc`) with it.
mod alloc;
#[cfg(windows)]
mod crash;
mod mutate;
mod source;

pub use source::Source;

use mutate::Random;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

/// A case that takes this long each time is a stall.
const SLOW: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 1500 });
/// A case that has not returned by then never will: the process ends.
const STUCK: Duration = Duration::from_secs(45);

/// Runs `check` over damaged copies of its seeds.
pub struct Fuzz<'a> {
    name: &'a str,
    seeds: Vec<Vec<u8>>,
    words: &'a [&'a str],
    json: bool,
    longest: usize,
    cases: usize,
}

impl<'a> Fuzz<'a> {
    /// `name` also names the folder of its findings; `seeds` are valid inputs.
    pub fn new(name: &'a str, seeds: impl IntoIterator<Item = impl Into<Vec<u8>>>) -> Self {
        let seeds: Vec<Vec<u8>> = seeds.into_iter().map(Into::into).collect();
        assert!(!seeds.is_empty(), "{name} needs a seed");
        Self {
            name,
            seeds,
            words: &[],
            json: false,
            longest: 64 << 10,
            cases: 500,
        }
    }

    /// Inputs that `Source` reads typed values from: no format to keep to.
    pub fn values(name: &'a str) -> Self {
        let mut random = Random::new(hash(name));
        let seeds: Vec<Vec<u8>> = (0..8)
            .map(|i| (0..32 << (i % 5)).map(|_| random.next() as u8).collect())
            .collect();
        Self::new(name, seeds).longest(4 << 10)
    }

    /// What the format is made of, to be put in here and there.
    pub fn words(self, words: &'a [&'a str]) -> Self {
        Self { words, ..self }
    }

    /// The seeds are JSON: half the cases damage values, not bytes.
    pub fn json(self) -> Self {
        Self { json: true, ..self }
    }

    /// The most bytes of an input, 64 KiB unless given.
    pub fn longest(self, longest: usize) -> Self {
        Self { longest, ..self }
    }

    /// How many damaged inputs `cargo test` tries, 500 unless given: fewer
    /// where a case is slow, to stay well under a second.
    pub fn cases(self, cases: usize) -> Self {
        Self { cases, ..self }
    }

    /// Fails with every kind of failure `check` met.
    pub fn run(self, mut check: impl FnMut(&[u8])) {
        if let Some(path) = std::env::var_os("ARGUS_FUZZ_INPUT") {
            return check(&std::fs::read(path).expect("ARGUS_FUZZ_INPUT is a file"));
        }
        let seconds: Option<u64> = setting("ARGUS_FUZZ_SECONDS");
        let seed: u64 = setting("ARGUS_FUZZ_SEED").unwrap_or(1);
        let out = std::env::var_os("ARGUS_FUZZ_OUT").map(|o| PathBuf::from(o).join(self.name));
        if let Some(out) = &out {
            std::fs::create_dir_all(out).expect("ARGUS_FUZZ_OUT is a folder");
        }
        hook();
        FUZZING.with(|f| *f.borrow_mut() = Some(Vec::new()));
        let running = Arc::new(Running::default());
        if seconds.is_some() {
            #[cfg(windows)]
            crash::watch(&running, out.clone());
            watch(self.name, &running, out.clone());
        }

        let mut random = Random::new(hash(self.name) ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let began = Instant::now();
        let mut last = Vec::new();
        let mut findings: BTreeMap<String, Finding> = BTreeMap::new();
        let mut runs = 0;
        loop {
            let input = if let Some(seed) = self.seeds.get(runs) {
                seed.clone()
            } else if seconds.map_or(runs >= self.seeds.len() + self.cases, |s| {
                began.elapsed().as_secs() >= s
            }) {
                break;
            } else {
                self.damaged(&mut random, &last)
            };
            runs += 1;
            let mut fails = |bytes: &[u8]| case(&running, bytes, seconds.is_some(), &mut check);
            if let Some(failure) = fails(&input) {
                let key = failure.key.clone();
                if let Some(found) = findings.get_mut(&key) {
                    found.times += 1;
                } else {
                    let input = if failure.kind == "stall" {
                        input.clone()
                    } else {
                        smallest(input.clone(), |b| fails(b).is_some_and(|f| f.key == key))
                    };
                    let found = Finding {
                        failure,
                        input,
                        times: 1,
                    };
                    if let Some(out) = &out {
                        let file = out.join(format!("{}-{}", found.failure.kind, findings.len()));
                        let _ = std::fs::write(file.with_extension("bin"), &found.input);
                        let _ = std::fs::write(file.with_extension("txt"), found.to_string());
                    }
                    findings.insert(key, found);
                }
            }
            last = input;
        }
        running.started.store(DONE, Ordering::Relaxed);
        FUZZING.with(|f| *f.borrow_mut() = None);
        let summary = format!(
            "fuzz {}: {runs} runs in {:.1} s, seed {seed}, {} findings",
            self.name,
            began.elapsed().as_secs_f64(),
            findings.len(),
        );
        eprintln!("{summary}");
        if !findings.is_empty() {
            let shown: String = findings.values().map(Finding::to_string).collect();
            panic!("{summary}\n{shown}");
        }
    }

    /// A seed with a few changes; now and then the last input with more.
    fn damaged(&self, random: &mut Random, last: &[u8]) -> Vec<u8> {
        let mut input = if random.below(4) == 0 {
            last.to_vec()
        } else {
            random.pick(&self.seeds).clone()
        };
        if !(self.json && random.below(2) == 0 && mutate::damage_json(random, &mut input)) {
            let other = random.pick(&self.seeds).clone();
            mutate::damage(random, &mut input, &other, self.words);
        }
        input.truncate(self.longest);
        input
    }
}

fn setting<T: std::str::FromStr>(name: &str) -> Option<T> {
    let value = std::env::var(name).ok()?;
    let parsed = value.parse().ok();
    assert!(parsed.is_some(), "{name} is not a whole number: {value}");
    parsed
}

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// What went wrong with one input. Failures with the same `key` are one.
struct Failure {
    kind: &'static str,
    key: String,
    detail: String,
    trace: String,
}

struct Finding {
    failure: Failure,
    input: Vec<u8>,
    times: u32,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Failure {
            kind,
            key,
            detail,
            trace,
        } = &self.failure;
        writeln!(f, "[{kind}] {key} ({}x)\n  {detail}", self.times)?;
        writeln!(
            f,
            "  input ({} bytes): {}",
            self.input.len(),
            shown(&self.input)
        )?;
        f.write_str(trace)
    }
}

/// The running case, as the watchdog and the crash report see it.
#[derive(Default)]
struct Running {
    /// When it started (`now`), 0 between cases, `DONE` after the last.
    started: AtomicU64,
    input: Mutex<Vec<u8>>,
}

const DONE: u64 = u64::MAX;

fn case(
    running: &Running,
    input: &[u8],
    timed: bool,
    check: &mut impl FnMut(&[u8]),
) -> Option<Failure> {
    if timed {
        let mut slot = running.input.lock().unwrap();
        slot.clear();
        slot.extend_from_slice(input);
    }
    let mut run = || {
        let began = Instant::now();
        running.started.store(now(), Ordering::Relaxed);
        let done = catch_unwind(AssertUnwindSafe(|| check(input)));
        running.started.store(0, Ordering::Relaxed);
        (done.is_ok(), began.elapsed())
    };
    alloc::watch();
    let (returned, mut took) = run();
    let allocation = alloc::seen();
    if !returned {
        let last = LAST.with(|l| l.borrow_mut().take());
        // Without one, another test took the panic hook: it is a panic still.
        return last.or_else(|| {
            Some(Failure {
                kind: "panic",
                key: "?".into(),
                detail: String::new(),
                trace: String::new(),
            })
        });
    }
    if let Some((bytes, trace)) = allocation {
        return Some(Failure {
            kind: "allocation",
            key: trace.lines().next().unwrap_or("?").trim().to_owned(),
            detail: format!("{bytes} bytes at once"),
            trace,
        });
    }
    // A busy machine pauses a process for seconds: only a case that is slow
    // each time is slow itself.
    for _ in 0..2 {
        if !timed || took < SLOW {
            return None;
        }
        took = took.min(run().1);
    }
    (took >= SLOW).then(|| Failure {
        kind: "stall",
        key: "stall".into(),
        detail: format!("{took:?}"),
        trace: String::new(),
    })
}

/// Removes ever smaller pieces while the input still fails the same way.
fn smallest(mut input: Vec<u8>, mut fails: impl FnMut(&[u8]) -> bool) -> Vec<u8> {
    let until = Instant::now() + Duration::from_secs(4);
    let mut size = input.len().div_ceil(2);
    while size > 0 {
        let (mut at, mut shorter) = (0, false);
        while at < input.len() {
            if Instant::now() >= until {
                return input;
            }
            let end = (at + size).min(input.len());
            let mut less = input.clone();
            less.drain(at..end);
            if fails(&less) {
                input = less;
                shorter = true;
            } else {
                at = end;
            }
        }
        // Single bytes go round again: one may need another gone first.
        if size > 1 || !shorter {
            size /= 2;
        }
    }
    input
}

thread_local! {
    /// The places whose panics this thread's target has already shown.
    static FUZZING: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
    static LAST: RefCell<Option<Failure>> = const { RefCell::new(None) };
}

/// Notes where a target's panics come from, quietly; others print as ever.
fn hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !FUZZING.with(|f| f.borrow().is_some()) {
                return before(info);
            }
            let key = info
                .location()
                .map_or_else(|| "?".to_owned(), |l| format!("{}:{}", l.file(), l.line()));
            let detail = info.payload_as_str().unwrap_or_default().to_owned();
            // These end the process whatever catches them: say it now.
            if detail.contains("unsafe precondition") || detail.contains("cannot unwind") {
                eprintln!("fuzz: {key}: {detail}\n{}", trace());
                return;
            }
            let new = FUZZING.with(|f| {
                let mut known = f.borrow_mut();
                let known = known.get_or_insert_default();
                let new = !known.contains(&key);
                if new {
                    known.push(key.clone());
                }
                new
            });
            // Resolving symbols takes far longer than a case.
            let trace = if new { trace() } else { String::new() };
            LAST.with(|l| {
                *l.borrow_mut() = Some(Failure {
                    kind: "panic",
                    key,
                    detail,
                    trace,
                });
            });
        }));
    });
}

/// The frames of this repository in a backtrace.
fn trace() -> String {
    let text = std::backtrace::Backtrace::force_capture().to_string();
    let lines: Vec<&str> = text.lines().collect();
    let mut out = String::new();
    for pair in lines.windows(2) {
        let Some(at) = pair[1].trim().strip_prefix("at ") else {
            continue;
        };
        let foreign = |folder| ["rustc", "library", "argus-fuzz"].contains(&folder);
        if !at.split(['/', '\\']).any(foreign) {
            out.push_str(&format!("    {} at {at}\n", pair[0].trim()));
        }
    }
    out
}

/// Milliseconds since the first call, never 0.
fn now() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Ends the process on a case that never returns: nothing can unwind it.
fn watch(name: &str, running: &Arc<Running>, out: Option<PathBuf>) {
    let (running, name) = (running.clone(), name.to_owned());
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let started = running.started.load(Ordering::Relaxed);
            if started == DONE {
                return;
            }
            if started != 0 && now().saturating_sub(started) > STUCK.as_millis() as u64 {
                let input = running.input.lock().unwrap().clone();
                if let Some(out) = &out {
                    let _ = std::fs::write(out.join("stuck.bin"), &input);
                }
                eprintln!("fuzz {name}: a case never returned: {}", shown(&input));
                std::process::abort();
            }
        }
    });
}

fn shown(input: &[u8]) -> String {
    let part = &input[..input.len().min(600)];
    match std::str::from_utf8(part) {
        Ok(text) if !text.chars().any(|c| c.is_control() && c != '\n') => format!("{text:?}"),
        _ => part.iter().map(|b| format!("{b:02x}")).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(name: &str, seed: &str, check: impl FnMut(&[u8])) -> String {
        let run = || Fuzz::new(name, [seed]).run(check);
        let failed = catch_unwind(AssertUnwindSafe(run)).expect_err("a finding");
        failed.downcast_ref::<String>().cloned().unwrap()
    }

    #[test]
    fn a_panic_is_found_and_its_input_made_small() {
        let text = found("self-panic", "some words before ab and after", |input| {
            assert!(input.len() < 4 || !input.windows(2).any(|w| w == b"ab"));
        });
        assert!(text.contains("[panic]"), "{text}");
        assert!(text.contains("input (4 bytes)"), "{text}");
    }

    #[test]
    fn a_huge_allocation_is_found() {
        let text = found("self-allocation", "x", |input| {
            if input.len() > 1 {
                std::hint::black_box(Vec::<u8>::with_capacity(alloc::HUGE));
            }
        });
        assert!(text.contains("[allocation]"), "{text}");
    }

    #[test]
    fn only_a_case_that_is_always_slow_is_a_stall() {
        let running = Running::default();
        let mut paused = false;
        let mut once = |_: &[u8]| {
            if !std::mem::replace(&mut paused, true) {
                std::thread::sleep(SLOW);
            }
        };
        assert!(case(&running, b"", true, &mut once).is_none());
        let mut always = |_: &[u8]| std::thread::sleep(SLOW);
        assert_eq!(
            case(&running, b"", true, &mut always).unwrap().kind,
            "stall"
        );
        assert!(case(&running, b"", false, &mut always).is_none());
    }

    #[test]
    fn the_same_seed_gives_the_same_cases() {
        let cases = || {
            let mut seen = Vec::new();
            let fuzz = Fuzz::new("self-seed", [r#"{"a":[1,"b"],"c":null}"#]);
            fuzz.json().run(|input| seen.push(input.to_vec()));
            seen
        };
        assert_eq!(cases().len(), 501);
        assert!(cases() == cases());
    }
}
