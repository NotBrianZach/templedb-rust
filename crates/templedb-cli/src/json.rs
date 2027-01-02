//! Text as Python's `json.dumps` writes it.

/// A JSON string as `json.dumps` writes it: ASCII only, with a surrogate
/// pair for what does not fit in one `\u` escape.
pub fn string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The expected text is `json.dumps` of the same string.
    #[test]
    fn strings_are_escaped_as_json_dumps_escapes_them() {
        assert_eq!(
            string("a\"b\\c\n\r\t\u{8}\u{c}\u{1}\u{7f}é—🔍/~"),
            r#""a\"b\\c\n\r\t\b\f\u0001\u007f\u00e9\u2014\ud83d\udd0d/~""#
        );
    }
}
