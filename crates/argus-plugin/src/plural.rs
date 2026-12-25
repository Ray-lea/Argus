//! CLDR's cardinal plural rules, by language. A plugin names a language and
//! never a rule. `tests/plurals.txt` holds what ICU gives for each.

/// Which plural form a language uses for a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PluralRule(Rule);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    /// No plural forms, or a language this table does not know.
    None,
    /// `1`, not `1.0`.
    WholeOne,
    /// `WholeOne`, with a form for whole millions.
    WholeOneMillions,
    /// 1 in any notation.
    One,
    OneMillions,
    /// Anything below 2, with a form for whole millions.
    BelowTwoMillions,
    BelowTwo,
    /// 0 and 1.
    ZeroOne,
    /// 1 and anything below 1.
    UpToOne,
    Danish,
    Icelandic,
    Macedonian,
    Sinhala,
    Filipino,
    EastSlavic,
    Belarusian,
    Polish,
    Czech,
    SouthSlavic,
    Slovenian,
    Lithuanian,
    Latvian,
    Romanian,
    Irish,
    ScottishGaelic,
    Welsh,
    Maltese,
    Hebrew,
    Arabic,
}

/// A number as written: CLDR's operands.
struct Number {
    /// The whole part.
    i: u64,
    /// Whether it has decimals (`v` is not 0).
    decimals: bool,
    /// How many.
    v: usize,
    /// The decimals as a number, and without trailing zeros.
    f: u64,
    t: u64,
}

impl Number {
    fn parse(count: &str) -> Option<Self> {
        let count = count.trim_start_matches(['-', '+']);
        let (whole, decimals) = count.split_once('.').unwrap_or((count, ""));
        let digits = |text: &str| text.bytes().all(|b| b.is_ascii_digit());
        if whole.is_empty() || !digits(whole) || !digits(decimals) {
            return None;
        }
        let number = |text: &str| {
            if text.is_empty() {
                Some(0)
            } else {
                text.parse().ok()
            }
        };
        Some(Self {
            i: whole.parse().ok()?,
            decimals: !decimals.is_empty(),
            v: decimals.len(),
            f: number(decimals)?,
            t: number(decimals.trim_end_matches('0'))?,
        })
    }

    /// Whether the value is the whole number `n`, as `1` and `1.0` are 1.
    fn is(&self, n: u64) -> bool {
        self.t == 0 && self.i == n
    }

    fn whole(&self) -> bool {
        self.t == 0
    }
}

impl PluralRule {
    /// The rule of a language, by the first part of its tag.
    pub fn of(language: &str) -> Self {
        Self(match language {
            "de" | "en" | "et" | "fi" | "fy" | "gl" | "ia" | "io" | "nl" | "sv" | "sw" | "ur"
            | "yi" => Rule::WholeOne,
            "it" | "ca" | "scn" | "vec" | "lld" => Rule::WholeOneMillions,
            "es" => Rule::OneMillions,
            "fr" | "pt" => Rule::BelowTwoMillions,
            "hy" | "ff" | "kab" => Rule::BelowTwo,
            "af" | "an" | "asa" | "az" | "bal" | "bem" | "bez" | "bg" | "brx" | "ce" | "cgg"
            | "chr" | "ckb" | "dv" | "ee" | "el" | "eo" | "eu" | "fo" | "fur" | "gsw" | "ha"
            | "haw" | "hu" | "ka" | "kk" | "kl" | "ks" | "ku" | "ky" | "lb" | "lg" | "ml"
            | "mn" | "mr" | "nah" | "nb" | "nd" | "ne" | "nn" | "no" | "nr" | "ny" | "om"
            | "or" | "os" | "pap" | "ps" | "rm" | "sd" | "sn" | "so" | "sq" | "ss" | "st"
            | "syr" | "ta" | "te" | "tk" | "tn" | "tr" | "ts" | "ug" | "uz" | "ve" | "vo"
            | "xh" => Rule::One,
            "ak" | "bho" | "ln" | "mg" | "nso" | "pa" | "ti" | "wa" => Rule::ZeroOne,
            "am" | "as" | "bn" | "doi" | "fa" | "gu" | "hi" | "kn" | "zu" => Rule::UpToOne,
            "da" => Rule::Danish,
            "is" => Rule::Icelandic,
            "mk" => Rule::Macedonian,
            "si" => Rule::Sinhala,
            "fil" | "tl" | "ceb" => Rule::Filipino,
            "ru" | "uk" => Rule::EastSlavic,
            "be" => Rule::Belarusian,
            "pl" => Rule::Polish,
            "cs" | "sk" => Rule::Czech,
            "sr" | "hr" | "bs" | "sh" => Rule::SouthSlavic,
            "sl" => Rule::Slovenian,
            "lt" => Rule::Lithuanian,
            "lv" | "prg" => Rule::Latvian,
            "ro" | "mo" => Rule::Romanian,
            "ga" => Rule::Irish,
            "gd" => Rule::ScottishGaelic,
            "cy" => Rule::Welsh,
            "mt" => Rule::Maltese,
            "he" => Rule::Hebrew,
            "ar" | "ars" => Rule::Arabic,
            _ => Rule::None,
        })
    }

    /// The forms the language has, `other` last. A message needs each of
    /// them, or a single text for all numbers.
    pub fn forms(self) -> &'static [&'static str] {
        match self.0 {
            Rule::None => &["other"],
            Rule::WholeOne
            | Rule::One
            | Rule::BelowTwo
            | Rule::ZeroOne
            | Rule::UpToOne
            | Rule::Danish
            | Rule::Icelandic
            | Rule::Macedonian
            | Rule::Sinhala
            | Rule::Filipino => &["one", "other"],
            Rule::WholeOneMillions | Rule::OneMillions | Rule::BelowTwoMillions => {
                &["one", "many", "other"]
            }
            Rule::EastSlavic | Rule::Belarusian | Rule::Polish | Rule::Czech | Rule::Lithuanian => {
                &["one", "few", "many", "other"]
            }
            Rule::SouthSlavic | Rule::Romanian => &["one", "few", "other"],
            Rule::Slovenian | Rule::ScottishGaelic => &["one", "two", "few", "other"],
            Rule::Latvian => &["zero", "one", "other"],
            Rule::Irish | Rule::Maltese => &["one", "two", "few", "many", "other"],
            Rule::Welsh | Rule::Arabic => &["zero", "one", "two", "few", "many", "other"],
            Rule::Hebrew => &["one", "two", "other"],
        }
    }

    /// The form for `count`, a plain number such as `21` or `1.5`.
    pub fn form(self, count: &str) -> &'static str {
        let Some(n) = Number::parse(count) else {
            return "other";
        };
        let (i10, i100) = (n.i % 10, n.i % 100);
        let millions = !n.decimals && n.i != 0 && n.i.is_multiple_of(1_000_000);
        let one_of = |digit: u64, hundred: u64| digit == 1 && hundred != 11;
        let few_of =
            |digit: u64, hundred: u64| (2..=4).contains(&digit) && !(12..=14).contains(&hundred);
        match self.0 {
            Rule::None => "other",
            Rule::WholeOne | Rule::WholeOneMillions if n.i == 1 && !n.decimals => "one",
            Rule::One | Rule::OneMillions if n.is(1) => "one",
            Rule::BelowTwo | Rule::BelowTwoMillions if n.i <= 1 => "one",
            Rule::WholeOneMillions | Rule::OneMillions | Rule::BelowTwoMillions if millions => {
                "many"
            }
            Rule::ZeroOne if n.is(0) || n.is(1) => "one",
            Rule::UpToOne if n.i == 0 || n.is(1) => "one",
            Rule::Danish if n.is(1) || n.t != 0 && n.i <= 1 => "one",
            Rule::Icelandic if n.whole() && one_of(i10, i100) || one_of(n.t % 10, n.t % 100) => {
                "one"
            }
            Rule::Macedonian if !n.decimals && one_of(i10, i100) || one_of(n.f % 10, n.f % 100) => {
                "one"
            }
            Rule::Sinhala if n.is(0) || n.is(1) || n.i == 0 && n.f == 1 => "one",
            Rule::Filipino
                if !n.decimals && ((1..=3).contains(&n.i) || !matches!(i10, 4 | 6 | 9))
                    || n.decimals && !matches!(n.f % 10, 4 | 6 | 9) =>
            {
                "one"
            }
            Rule::EastSlavic if !n.decimals => {
                if one_of(i10, i100) {
                    "one"
                } else if few_of(i10, i100) {
                    "few"
                } else {
                    "many"
                }
            }
            Rule::Belarusian if n.whole() => {
                if one_of(i10, i100) {
                    "one"
                } else if few_of(i10, i100) {
                    "few"
                } else {
                    "many"
                }
            }
            Rule::Polish if !n.decimals => {
                if n.i == 1 {
                    "one"
                } else if few_of(i10, i100) {
                    "few"
                } else {
                    "many"
                }
            }
            Rule::Czech => match (n.decimals, n.i) {
                (true, _) => "many",
                (false, 1) => "one",
                (false, 2..=4) => "few",
                _ => "other",
            },
            Rule::SouthSlavic => {
                let (digit, hundred) = if n.decimals {
                    (n.f % 10, n.f % 100)
                } else {
                    (i10, i100)
                };
                if one_of(digit, hundred) {
                    "one"
                } else if few_of(digit, hundred) {
                    "few"
                } else {
                    "other"
                }
            }
            Rule::Slovenian => match (n.decimals, i100) {
                (true, _) | (false, 3 | 4) => "few",
                (false, 1) => "one",
                (false, 2) => "two",
                _ => "other",
            },
            Rule::Lithuanian if n.t != 0 => "many",
            Rule::Lithuanian if !(11..=19).contains(&i100) => match i10 {
                1 => "one",
                2..=9 => "few",
                _ => "other",
            },
            Rule::Latvian => {
                let teens = |n: u64| (11..=19).contains(&(n % 100));
                if n.whole() && (i10 == 0 || teens(n.i)) || n.v == 2 && teens(n.f) {
                    "zero"
                } else if n.whole() && one_of(i10, i100)
                    || n.v == 2 && one_of(n.f % 10, n.f % 100)
                    || n.v != 2 && n.f % 10 == 1
                {
                    "one"
                } else {
                    "other"
                }
            }
            Rule::Romanian => {
                if n.i == 1 && !n.decimals {
                    "one"
                } else if n.decimals || n.i == 0 || (1..=19).contains(&i100) {
                    "few"
                } else {
                    "other"
                }
            }
            Rule::Irish if n.whole() => match n.i {
                1 => "one",
                2 => "two",
                3..=6 => "few",
                7..=10 => "many",
                _ => "other",
            },
            Rule::ScottishGaelic if n.whole() => match n.i {
                1 | 11 => "one",
                2 | 12 => "two",
                3..=10 | 13..=19 => "few",
                _ => "other",
            },
            Rule::Welsh if n.whole() => match n.i {
                0 => "zero",
                1 => "one",
                2 => "two",
                3 => "few",
                6 => "many",
                _ => "other",
            },
            Rule::Maltese if n.whole() => match (n.i, i100) {
                (1, _) => "one",
                (2, _) => "two",
                (0, _) | (_, 3..=10) => "few",
                (_, 11..=19) => "many",
                _ => "other",
            },
            Rule::Hebrew => match (n.i, n.decimals) {
                (1, false) | (0, true) => "one",
                (2, false) => "two",
                _ => "other",
            },
            Rule::Arabic if n.whole() => match (n.i, i100) {
                (0, _) => "zero",
                (1, _) => "one",
                (2, _) => "two",
                (_, 3..=10) => "few",
                (_, 11..=99) => "many",
                _ => "other",
            },
            _ => "other",
        }
    }
}
