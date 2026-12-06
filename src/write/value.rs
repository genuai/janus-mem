//! How one value becomes bytes on a line (SPEC §7.3, plan §1.12b).
//!
//! A value is written bare only when it reads back as a YAML **string** that is
//! the same text. A coerced scalar is not enough: `true` reads back as the
//! string "true" through this project's typed reader, but the file would hold a
//! boolean, and every other consumer of the vault — an editor's property panel,
//! a linter, a static site generator — would see a type the caller did not ask
//! for. The same rule catches `1.0`, `007` and `null`.
//!
//! Otherwise the value is double-quoted with the smallest escape set that still
//! round-trips. The parse-back decides; the character class below is only a
//! cheap way to reject the values that obviously need quoting.
//!
//! Why the parse-back and not a class: `a: b` and `- x` both pass a permissive
//! class and both change meaning when written bare. YAML decides, so YAML is
//! asked.

use oneyaml::Value;

/// The value one frontmatter key carries in a write request (SPEC §7.3 step 5).
///
/// Three shapes, and nothing else. A block sequence, a nested mapping and a
/// multi-line scalar are not request shapes: the writer refuses them at the
/// boundary, so no caller can ask for one by accident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchValue {
    /// `null`, which is a value and not an absence (M7-6).
    Null,
    /// A scalar: bare when it reads back as the same string, else quoted.
    Scalar(String),
    /// A flow sequence of scalars, written `[a, b]`. Empty writes `[]`.
    Flow(Vec<String>),
}

impl PatchValue {
    /// The scalar bytes this value carries, or `None` for a null or a flow.
    ///
    /// A flow sequence has no scalar form, so a checked key can refuse it by
    /// shape alone rather than by trying to read a list as a date.
    #[must_use]
    pub fn as_scalar(&self) -> Option<&str> {
        match self {
            Self::Null => None,
            Self::Scalar(text) => Some(text),
            Self::Flow(_) => None,
        }
    }

    /// Whether this value is a flow sequence.
    #[must_use]
    pub fn is_flow(&self) -> bool {
        matches!(self, Self::Flow(_))
    }
}

impl From<Option<String>> for PatchValue {
    fn from(value: Option<String>) -> Self {
        match value {
            None => Self::Null,
            Some(text) => Self::Scalar(text),
        }
    }
}

impl From<&str> for PatchValue {
    fn from(value: &str) -> Self {
        Self::Scalar(value.to_owned())
    }
}

impl From<String> for PatchValue {
    fn from(value: String) -> Self {
        Self::Scalar(value)
    }
}

/// Renders a patch value as the bytes that go after `key: `.
///
/// `None` writes `null`, which is a value (M7-6). Deleting a key is not part of
/// this milestone.
#[must_use]
pub fn render_value(value: Option<&str>) -> String {
    match value {
        None => "null".to_owned(),
        Some(text) if plain_is_safe(text) && reads_back_bare(text) => text.to_owned(),
        Some(text) => quoted(text),
    }
}

/// Renders a [`PatchValue`] as the bytes that go after `key: `.
#[must_use]
pub fn render_patch_value(value: &PatchValue) -> String {
    match value {
        PatchValue::Null => "null".to_owned(),
        PatchValue::Scalar(text) => render_value(Some(text)),
        PatchValue::Flow(items) => flow(items),
    }
}

/// Renders a flow sequence: `[a, b]`, one space after each comma.
///
/// Every item goes through the same rule a bare scalar does, so an item that
/// would change meaning is quoted instead. Inside a flow collection a comma or
/// a closing bracket is ordinary text once quoted, which is why `quoted` is
/// enough here and no second escaper is needed.
fn flow(items: &[String]) -> String {
    let rendered: Vec<String> = items
        .iter()
        .map(|item| {
            if plain_is_safe(item) && reads_back_flow_item(item) {
                item.clone()
            } else {
                quoted(item)
            }
        })
        .collect();
    format!("[{}]", rendered.join(", "))
}

/// Whether `text` written bare inside a flow sequence reads back as the same
/// string.
///
/// The bare-scalar check asks "does `k: text` read back as a string". A flow
/// item is asked a different question: does `k: [text]` read back as a one-item
/// sequence of that string. Both answers decide the same way, through the
/// parser, so the two paths cannot drift apart.
fn reads_back_flow_item(expected: &str) -> bool {
    if is_yaml_1_1_bool(expected) {
        return false;
    }
    let line = format!("k: [{expected}]\n");
    let parsed: Value = match oneyaml::from_str(&line) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let Some(mapping) = parsed.as_mapping() else {
        return false;
    };
    let Some(Value::Sequence(seq)) = mapping.get_str("k") else {
        return false;
    };
    matches!(seq.as_slice(), [Value::String(text)] if text == expected)
}

/// The fast path: the bytes a bare scalar may hold, minus the shapes YAML reads
/// as structure.
///
/// This is a filter for a refusal, never an acceptance: a value that passes it
/// is still parsed back before it is written bare.
fn plain_is_safe(text: &str) -> bool {
    let first = text.chars().next();
    let last = text.chars().last();
    let Some(first) = first else {
        // The empty string is a value, and `key:` with nothing after it is a
        // null. Only `""` says "empty string".
        return false;
    };

    // A leading `-`, `?` or `:` opens a structure; `@` and `%` are reserved at
    // the start of a scalar. A leading or trailing space is trimmed by the
    // parser. A trailing `:` or an inner `: ` turns the value into a mapping.
    if matches!(first, '-' | '?' | ':' | '@' | '%') || first == ' ' {
        return false;
    }
    if last == Some(' ') || last == Some(':') || text.contains(": ") {
        return false;
    }

    text.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '/' | ':' | '@' | '+' | '-')
    })
}

/// Whether a bare write of `text` parses back as the same *string*.
///
/// Only `Value::String` is accepted. A number, a boolean or a null is a
/// different type in the file, even when this project's typed reader would render
/// it as the same text. `k` is a scratch key because only the value is under
/// test.
fn reads_back_bare(expected: &str) -> bool {
    if is_yaml_1_1_bool(expected) {
        return false;
    }
    let line = format!("k: {expected}\n");
    let parsed: Value = match oneyaml::from_str(&line) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let Some(mapping) = parsed.as_mapping() else {
        return false;
    };
    matches!(mapping.get_str("k"), Some(Value::String(text)) if text == expected)
}

/// Spellings that a YAML 1.1 reader treats as a boolean.
///
/// YAML 1.2 reads `yes` as a string, so the parse-back alone would write it
/// bare. A YAML 1.1 consumer would then see a boolean, so these are quoted
/// too.
fn is_yaml_1_1_bool(text: &str) -> bool {
    ["yes", "no", "true", "false", "on", "off"]
        .iter()
        .any(|word| text.eq_ignore_ascii_case(word))
}

/// A double-quoted scalar with the smallest escape set that round-trips.
///
/// `\\`, `\"`, `\n`, `\r`, `\t` are written as the short forms. Every other
/// character below `0x20`, and `0x7f`, is written as `\uXXXX`. Bytes above
/// `0x7f` are UTF-8 and are written as they are.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\u{:04X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
