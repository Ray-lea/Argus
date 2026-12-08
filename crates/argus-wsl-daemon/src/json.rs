//! Minimal zero-dependency JSON writer and flat-object reader for the
//! line-delimited stdin/stdout protocol.

use std::fmt::Write;

/// Writes a JSON-escaped string including surrounding quotes.
pub fn push_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn push_opt_str(out: &mut String, s: Option<&str>) {
    match s {
        Some(v) => push_str(out, v),
        None => out.push_str("null"),
    }
}

pub fn push_opt_u64(out: &mut String, v: Option<u64>) {
    match v {
        Some(n) => {
            let _ = write!(out, "{n}");
        }
        None => out.push_str("null"),
    }
}

/// Extracts a top-level string field from a flat JSON object line.
pub fn get_str(line: &str, key: &str) -> Option<String> {
    let raw = find_value(line, key)?;
    if !raw.starts_with('"') {
        return None;
    }
    let mut chars = raw[1..].chars();
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code)?);
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// Extracts a top-level unsigned integer field from a flat JSON object line.
pub fn get_u64(line: &str, key: &str) -> Option<u64> {
    let raw = find_value(line, key)?;
    let end = raw.find(|c: char| !c.is_ascii_digit()).unwrap_or(raw.len());
    raw[..end].parse().ok()
}

fn find_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\"");
    let mut rest = line;
    while let Some(pos) = rest.find(&needle) {
        let after_key = rest[pos + needle.len()..].trim_start();
        if let Some(after_colon) = after_key.strip_prefix(':') {
            return Some(after_colon.trim_start());
        }
        rest = &rest[pos + needle.len()..];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{get_str, get_u64, push_str};

    #[test]
    fn escapes_control_characters_and_quotes() {
        let mut s = String::new();
        push_str(&mut s, "a\"b\\c\n\t\x01");
        assert_eq!(s, "\"a\\\"b\\\\c\\n\\t\\u0001\"");
    }

    #[test]
    fn parses_flat_request_fields() {
        let line = r#"{"cmd":"signal","pid":1234,"starttime":98765,"sig":"term"}"#;
        assert_eq!(get_str(line, "cmd").as_deref(), Some("signal"));
        assert_eq!(get_u64(line, "pid"), Some(1234));
        assert_eq!(get_u64(line, "starttime"), Some(98765));
        assert_eq!(get_str(line, "sig").as_deref(), Some("term"));
    }
}
