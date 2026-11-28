//! One rule for text this tool prints: a control character never reaches the
//! terminal as itself (2026-11-22 audit, finding 4).
//!
//! A vault document's path is data. A path can hold `\u{1b}[31m`, and a terminal
//! obeys it: text can be hidden, recoloured, or a line rewritten after the fact.
//! The JSON surfaces are safe by construction (`serde_json` escapes control
//! characters), so this module exists for the human tables and diagnostics.

use std::borrow::Cow;

/// The escapes this function writes: anything the Unicode standard calls a
/// control character, plus DEL. Tab is not a control here: it never moves the
/// cursor off the line and a table already owns its layout.
fn is_control(character: char) -> bool {
    matches!(character, '\u{7f}') || (character.is_control() && character != '\t')
}

/// Returns `text` with every control character spelled `\u{<hex>}`.
///
/// Borrowed when there is nothing to escape, so the common path allocates
/// nothing.
#[must_use]
pub fn escape_control(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_control) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for character in text.chars() {
        if is_control(character) {
            out.push_str(&format!("\\u{{{:x}}}", u32::from(character)));
        } else {
            out.push(character);
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::escape_control;

    #[test]
    fn ordinary_text_is_borrowed_and_unchanged() {
        assert!(matches!(
            escape_control("notes/a.md"),
            std::borrow::Cow::Borrowed(_)
        ));
        assert_eq!(escape_control("café/日本.md"), "café/日本.md");
    }

    #[test]
    fn an_escape_sequence_cannot_reach_the_terminal() {
        let escaped = escape_control("notes/\u{1b}[31mred.md");
        assert!(
            !escaped.contains('\u{1b}'),
            "the escape survived: {escaped:?}"
        );
        assert_eq!(escaped, "notes/\\u{1b}[31mred.md");
    }

    #[test]
    fn a_tab_is_layout_not_an_attack() {
        assert_eq!(escape_control("a\tb"), "a\tb");
    }

    #[test]
    fn del_and_the_other_control_bands_are_escaped() {
        assert_eq!(escape_control("a\u{7f}b"), "a\\u{7f}b");
        assert_eq!(escape_control("a\u{9b}b"), "a\\u{9b}b");
    }
}
