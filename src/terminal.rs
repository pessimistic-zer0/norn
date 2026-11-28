//! Text from the record made safe to print on a terminal (D-175, D-178).
//!
//! Much of what norn prints was written by the agent's side: paths and
//! command words in a call, a command's output, a model's words, error
//! messages that quote a path, file names a run created. A control character
//! such as ESC in that text would be read by the person's terminal as a
//! command: to move the cursor, clear a line, retitle the window. On the
//! screen where a person decides (`norn approve`) that could make a call look
//! like another. Every control character but a line break and a tab is shown
//! as `\u{..}` instead. JSON output needs none of this: `serde_json` escapes
//! control characters itself.

/// `text` with every control character except `\n` and `\t` written as
/// `\u{..}`.
pub fn for_terminal(text: &str) -> String {
    if !text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() && c != '\n' && c != '\t' {
            out.push_str(&format!("\\u{{{:x}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::for_terminal;

    #[test]
    fn control_characters_are_shown_not_sent() {
        assert_eq!(for_terminal("plain\ttext\nnext"), "plain\ttext\nnext");
        assert_eq!(for_terminal("\u{1b}]0;owned\u{7}x"), "\\u{1b}]0;owned\\u{7}x");
        assert_eq!(for_terminal("a\rb\u{9b}c"), "a\\u{d}b\\u{9b}c");
    }
}
