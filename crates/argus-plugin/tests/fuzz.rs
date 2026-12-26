//! Broken files of every kind: reading one may refuse it, never panic, and
//! what comes out always keeps the rules. The release build aborts on a
//! panic, so one would end Argus at each start.
//!
//! `cargo test` runs a fixed number of cases; `ARGUS_FUZZ_SECONDS` runs for
//! that long, `ARGUS_FUZZ_SEED` gives others, as for the targets that use
//! `argus-fuzz`. This crate may not depend on it
//! (`scripts/tests/plugin-policy.test.mjs`).
mod common;
use argus_plugin::{inspect, is_hidden, load_language, sync};
use common::{HOST, plugin};
use std::time::{Duration, Instant};

/// xorshift64*: repeatable, so a failure prints a seed that finds it again.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, end: usize) -> usize {
        (self.next() % end.max(1) as u64) as usize
    }
}

const PIECES: &[&str] = &[
    "{",
    "}",
    "[",
    "]",
    "\"",
    "\\",
    ",",
    ":",
    "\\u0000",
    "\\ud800",
    "\\udc00",
    "\\u202e",
    "\u{feff}",
    "\u{200d}",
    "\u{301}",
    "{count}",
    "{name}",
    "{",
    "<b>",
    "</b>",
    "<link>",
    "</link>",
    "://",
    "www.",
    ".com",
    "@",
    "--x",
    ".exe",
    "null",
    "1e999",
    "-0",
    "\n",
    "\t",
    "é",
    "日本",
    "😀",
    "argusPlugin",
    "texts",
    "rows.one",
    "months",
    "page.end",
    "danger.confirm",
    "\"\":[\"\",\"\"]",
    "[[[[[[[[",
];

fn broken(random: &mut Random, seeds: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = seeds[random.below(seeds.len())].clone();
    for _ in 0..=random.below(8) {
        let at = random.below(bytes.len() + 1);
        let end = (at + random.below(24)).min(bytes.len());
        match random.below(6) {
            0 if at < bytes.len() => bytes[at] = random.next() as u8,
            1 => drop(bytes.drain(at..end)),
            2 => {
                let piece = PIECES[random.below(PIECES.len())];
                bytes.splice(at..end, piece.bytes());
            }
            3 => {
                let piece = PIECES[random.below(PIECES.len())];
                bytes.splice(at..at, piece.bytes());
            }
            4 => {
                let copy = bytes[at..end].to_vec();
                bytes.splice(at..at, copy);
            }
            _ => bytes.truncate(random.below(bytes.len() + 1)),
        }
    }
    bytes
}

fn setting(name: &str) -> Option<u64> {
    let value = std::env::var(name).ok()?;
    Some(value.parse().expect("a whole number"))
}

#[test]
fn fuzz_language_plugins() {
    let began = Instant::now();
    let until = setting("ARGUS_FUZZ_SECONDS").map(|s| began + Duration::from_secs(s));
    let seeds: Vec<_> = [
        plugin("nl-NL", ""),
        plugin(
            "nl-NL",
            r#""page.end":["Einde {name}?","4a81a7ba"],"rows.one":["{count} rij",""],"rows.other":["{count} rijen",""],"page.rich":["<b>a</b> <link>b</link>","","x"],"months":["a b c",""]"#,
        ),
        plugin("fa-IR", r#""page.processes":["می‌شود",""],"rows":["{count} ردیف",""]"#),
    ]
    .into_iter()
    .map(String::into_bytes)
    .collect();
    // Another factor than the step from case to case below: with the same one,
    // the next seed would give the same cases, one further on.
    let mut seed = setting("ARGUS_FUZZ_SEED")
        .unwrap_or(1)
        .wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let (mut runs, mut read) = (0u32, 0u32);
    while until.map_or(runs < 2000, |until| Instant::now() < until) {
        for _ in 0..64 {
            seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let bytes = broken(&mut Random(seed | 1), &seeds);
            let done = std::panic::catch_unwind(|| {
                let _ = inspect(&bytes);
                let _ = sync(&bytes, &HOST, "0.9.2", false);
                let Ok((language, report)) = load_language(&bytes, &HOST) else {
                    return false;
                };
                assert_eq!(report.used, language.texts.len());
                for (key, text) in &language.texts {
                    assert!(!key.starts_with("danger."));
                    assert!(!text.trim().is_empty() && text.len() <= 4096);
                    assert!(!text.chars().any(
                        |c| is_hidden(c) && !matches!(c, '\u{200c}' | '\u{200d}' | '\t' | '\n')
                    ));
                    assert!(!text.contains("://"));
                }
                true
            });
            match done {
                Ok(true) => read += 1,
                Ok(false) => {}
                Err(_) => panic!("seed {seed:#x}: {:?}", String::from_utf8_lossy(&bytes)),
            }
            runs += 1;
        }
    }
    let took = began.elapsed().as_secs_f64();
    eprintln!("fuzz language-plugins: {runs} runs in {took:.1} s, {read} read");
    // Enough of them get past the JSON for the rules to be exercised.
    assert!(read > runs / 200, "{read} of {runs}");
}
