//! Text from the hardware and the system on its way into a report that
//! people paste elsewhere.

/// Metadata may contain line breaks or control characters. Keep each value on
/// one line, bound its size, and prevent it from closing the Markdown code block.
pub fn one_line(value: &str) -> String {
    value
        .chars()
        .take(256)
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                ' '
            } else if c == '`' {
                '\''
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_owned()
}
