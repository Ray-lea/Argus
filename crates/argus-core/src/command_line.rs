//! Command lines of the programs Argus starts.

/// `value` as one argument of a Windows command line, quoted the way
/// `CommandLineToArgvW` and the C runtime split one: backslashes count only
/// before a quote. Not for a shell: `cmd.exe` reads `%`, `^` and `&` inside.
pub fn quote(value: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for ch in value.chars() {
        if ch == '\\' {
            slashes += 1;
            continue;
        }
        result.push_str(&"\\".repeat(if ch == '"' { slashes * 2 + 1 } else { slashes }));
        slashes = 0;
        result.push(ch);
    }
    result.push_str(&"\\".repeat(slashes * 2));
    result.push('"');
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_arguments_are_quoted_without_shell_interpretation() {
        assert_eq!(quote(r"C:\with space\"), "\"C:\\with space\\\\\"");
        assert_eq!(
            quote(r"C:\path with spaces\"),
            "\"C:\\path with spaces\\\\\""
        );
        assert_eq!(quote("a\"b"), "\"a\\\"b\"");
    }
}
