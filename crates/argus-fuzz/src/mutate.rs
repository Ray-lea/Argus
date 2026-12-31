//! What is done to an input: bytes, integers, numbers in text, words of the
//! format, and values of a JSON document.

use serde_json::{Number, Value};

/// xorshift64*: repeatable, so a seed finds a failure again.
#[derive(Clone)]
pub(crate) struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Self {
        // splitmix64, so that near seeds give unlike sequences.
        let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        Self((z ^ (z >> 31)) | 1)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub fn below(&mut self, end: usize) -> usize {
        ((self.next() >> 8) % end.max(1) as u64) as usize
    }

    pub fn pick<'a, T>(&mut self, of: &'a [T]) -> &'a T {
        &of[self.below(of.len())]
    }
}

const INTEGERS: &[u64] = &[
    0,
    1,
    2,
    3,
    4,
    7,
    8,
    15,
    16,
    31,
    32,
    63,
    64,
    100,
    127,
    128,
    255,
    256,
    1023,
    1024,
    4095,
    4096,
    32767,
    32768,
    65535,
    65536,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
    0x1_0000_0000,
    0x7fff_ffff_ffff_ffff,
    0x8000_0000_0000_0000,
    0xffff_ffff_ffff_ffff,
    0xffff_ffff_ffff_fff0,
];

const NUMBERS: &[&str] = &[
    "0",
    "-0",
    "1",
    "-1",
    "0.5",
    "00",
    "9",
    "99",
    "100",
    "255",
    "256",
    "65535",
    "65536",
    "2147483647",
    "-2147483648",
    "4294967295",
    "4294967296",
    "9007199254740993",
    "9223372036854775807",
    "-9223372036854775808",
    "18446744073709551615",
    "18446744073709551616",
    "1e-320",
    "1e38",
    "1e39",
    "1e308",
    "-1e308",
    "1e999",
    "3.4028235e38",
    "NaN",
    "inf",
];

const TEXTS: &[&str] = &[
    "",
    " ",
    "\0",
    "\n",
    "\r\n",
    "\t",
    "\"",
    "'",
    "\\",
    "\\\\?\\",
    "\\\\.\\",
    "%",
    "%%",
    "%PATH%",
    "/",
    ":",
    ";",
    ",",
    ".",
    "..",
    "-",
    "--",
    "=",
    "|",
    "{",
    "}",
    "[",
    "]",
    "(",
    ")",
    "<",
    ">",
    "*",
    "**",
    "`",
    "#",
    "é",
    "ß",
    "İ",
    "ﬀ",
    "日本",
    "😀",
    "👩‍👩‍👧",
    "\u{301}",
    "\u{200d}",
    "\u{202e}",
    "\u{feff}",
    "\u{a0}",
    "\u{3000}",
    "ａ",
    "٣",
];

/// Damages `input` in one to eight places; `other` is an input to take
/// pieces from.
pub(crate) fn damage(random: &mut Random, input: &mut Vec<u8>, other: &[u8], words: &[&str]) {
    for _ in 0..=[0, 0, 1, 1, 2, 3, 5, 7][random.below(8)] {
        let at = random.below(input.len() + 1);
        let end = (at + 1 + random.below(16)).min(input.len());
        match random.below(16) {
            0 if at < input.len() => input[at] ^= 1 << random.below(8),
            1 if at < input.len() => input[at] = random.next() as u8,
            2 if at < input.len() => {
                let by = random.below(16) as u8 + 1;
                input[at] = if random.below(2) == 0 {
                    input[at].wrapping_add(by)
                } else {
                    input[at].wrapping_sub(by)
                };
            }
            3 | 4 => {
                let width = [1, 2, 4, 8][random.below(4)];
                let mut value = random.pick(INTEGERS).to_le_bytes();
                if random.below(4) == 0 {
                    value[..width].reverse();
                }
                let to = (at + width).min(input.len());
                if random.below(4) == 0 {
                    input.splice(at..at, value[..width].iter().copied());
                } else {
                    let len = to - at;
                    input[at..to].copy_from_slice(&value[..len]);
                }
            }
            5 => drop(input.drain(at..end)),
            6 => {
                let long = random.below(input.len() + 1 - at);
                input.drain(at..at + long);
            }
            7 => {
                let copy = input[at..end].to_vec();
                let to = random.below(input.len() + 1);
                input.splice(to..to, copy);
            }
            8 => {
                let times = 1 + random.below(64);
                let copy = input[at..end].repeat(times);
                input.splice(at..at, copy);
            }
            9 => {
                let from = random.below(other.len() + 1);
                let to = from + random.below(other.len() + 1 - from);
                input.splice(at..end, other[from..to].iter().copied());
            }
            10 => {
                let from = random.below(other.len() + 1);
                input.truncate(at);
                input.extend_from_slice(&other[from..]);
            }
            11 => {
                let text = random.pick(TEXTS);
                input.splice(at..at, text.bytes());
            }
            12 | 13 if !words.is_empty() => {
                let word = random.pick(words);
                let to = if random.below(2) == 0 { at } else { end };
                input.splice(at..to.max(at), word.bytes());
            }
            14 => number(random, input),
            15 => input.truncate(at),
            _ => {
                for byte in &mut input[at..end] {
                    *byte = random.next() as u8;
                }
            }
        }
    }
}

/// Puts another number in place of one written in the text.
fn number(random: &mut Random, input: &mut Vec<u8>) {
    let from = random.below(input.len() + 1);
    let Some(at) = input[from..].iter().position(u8::is_ascii_digit) else {
        return;
    };
    let at = from + at;
    let end = input[at..]
        .iter()
        .position(|b| !b.is_ascii_digit() && *b != b'.')
        .map_or(input.len(), |len| at + len);
    input.splice(at..end, random.pick(NUMBERS).bytes());
}

/// Damages values of the JSON document in `input`; false where it holds none.
pub(crate) fn damage_json(random: &mut Random, input: &mut Vec<u8>) -> bool {
    let Ok(mut document) = serde_json::from_slice::<Value>(input) else {
        return false;
    };
    for _ in 0..=random.below(4) {
        let count = nodes(&document);
        let donor = nth(&mut document, random.below(count)).clone();
        let node = nth(&mut document, random.below(count));
        match random.below(12) {
            0..=3 => *node = scalar(random),
            4 => *node = donor,
            5 => *node = Value::Array(vec![donor; random.below(6)]),
            6 | 7 => match node {
                Value::Object(map) if !map.is_empty() => {
                    let key = map.keys().nth(random.below(map.len())).unwrap().clone();
                    let value = map.remove(&key).unwrap();
                    if random.below(2) == 0 {
                        map.insert(random.pick(TEXTS).to_string(), value);
                    }
                }
                Value::Array(list) if !list.is_empty() => {
                    let at = random.below(list.len());
                    if random.below(2) == 0 {
                        list.remove(at);
                    } else {
                        let copy = list[at].clone();
                        let times = 1 + random.below(40);
                        list.extend(std::iter::repeat_n(copy, times));
                    }
                }
                _ => *node = scalar(random),
            },
            8 | 9 => match node {
                Value::Number(_) => *node = near(random, node),
                Value::String(text) => {
                    let mut bytes = text.clone().into_bytes();
                    damage(random, &mut bytes, b"", &[]);
                    *text = String::from_utf8_lossy(&bytes).into_owned();
                }
                Value::Bool(b) => *b = !*b,
                _ => *node = Value::Null,
            },
            _ => {
                if let Value::Object(map) = node {
                    map.insert(random.pick(TEXTS).to_string(), donor);
                } else {
                    *node = scalar(random);
                }
            }
        }
    }
    *input = serde_json::to_vec(&document).unwrap_or_default();
    true
}

fn near(random: &mut Random, value: &Value) -> Value {
    if let Some(n) = value.as_i64() {
        let by = 1i64 << random.below(63);
        return Value::from(match random.below(4) {
            0 => n.wrapping_add(by),
            1 => n.wrapping_sub(by),
            2 => n.wrapping_neg(),
            _ => n.wrapping_mul(by),
        });
    }
    let n = value.as_f64().unwrap_or_default();
    Number::from_f64(n * [-1., 0., 1e10, 1e-10, 1e300][random.below(5)])
        .map_or(Value::Null, Value::Number)
}

fn scalar(random: &mut Random) -> Value {
    match random.below(8) {
        0 => Value::Null,
        1 => Value::Bool(random.below(2) == 0),
        2 => Value::from(*random.pick(INTEGERS)),
        3 => Value::from((*random.pick(INTEGERS)).wrapping_neg() as i64),
        4 => serde_json::from_str(random.pick(NUMBERS)).unwrap_or(Value::Null),
        5 => Value::from(random.pick(NUMBERS).to_string()),
        6 => {
            let mut text = String::new();
            for _ in 0..random.below(5) {
                text.push_str(random.pick(TEXTS));
            }
            Value::from(text)
        }
        _ => Value::from("x".repeat(1 << random.below(14))),
    }
}

fn nodes(value: &Value) -> usize {
    1 + match value {
        Value::Array(list) => list.iter().map(nodes).sum(),
        Value::Object(map) => map.values().map(nodes).sum(),
        _ => 0,
    }
}

fn nth(value: &mut Value, mut n: usize) -> &mut Value {
    if n == 0 {
        return value;
    }
    n -= 1;
    let children: Vec<&mut Value> = match value {
        Value::Array(list) => list.iter_mut().collect(),
        Value::Object(map) => map.values_mut().collect(),
        _ => unreachable!("counted"),
    };
    for child in children {
        let size = nodes(child);
        if n < size {
            return nth(child, n);
        }
        n -= size;
    }
    unreachable!("counted")
}
