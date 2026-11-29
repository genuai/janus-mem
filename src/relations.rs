//! Declared relations: the closed verb registry and the `edges:` block.
//!
//! One fact gets one key (§6.7, M7-59). Supersession keeps its two keys
//! (`supersedes`, `superseded_by`); every other relation goes in one uniform
//! `edges:` block. The vocabulary is closed: eight verbs, extended only by an
//! alias in `[relations]` of `janus.toml`. An unknown verb keeps its text, earns
//! a `doctor` note and never fails a read (§8.5).
//!
//! An edge carries a stored `since`: when the relation began in the world. It
//! defaults to the declaring document's `effective_from`, so `--as-of` is a
//! filter on a stored date and not a second derivation path.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use oneyaml::{DuplicateKeys, Mapping, Settings, Value};

use crate::vault::frontmatter::parse_date;

/// The closed vocabulary. Config extension adds an alias; it never adds a verb
/// silently, because an unknown verb must stay visible to `doctor`.
pub const VERBS: [&str; 8] = [
    "about",
    "blocks",
    "cites",
    "depends-on",
    "implements",
    "produced",
    "refines",
    "supersedes",
];

/// Whether a verb names a relation in time. The index records the answer so
/// `--as-of` knows what to filter (design note §4).
#[must_use]
pub fn is_temporal(canonical: &str) -> bool {
    matches!(canonical, "supersedes" | "refines")
}

/// Why one `edges:` row was rejected. The string is the `doctor` code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemCode {
    /// The verb is not in the registry.
    UnknownRelation,
    /// The row names no target.
    MissingTarget,
    /// `since` does not parse as a date.
    BadSince,
    /// Supersession belongs to `supersedes:`/`superseded_by:`, not here.
    SupersessionInEdges,
}

impl ProblemCode {
    /// The stable code `doctor` prints.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownRelation => "unknown_relation",
            Self::MissingTarget => "edge_missing_target",
            Self::BadSince => "edge_bad_since",
            Self::SupersessionInEdges => "supersession_in_edges",
        }
    }
}

/// One declared relation as the frontmatter wrote it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeclaredEdge {
    /// The canonical verb.
    pub rel: String,
    /// The target text, unresolved.
    pub to: String,
    /// When the relation began, in the world. Resolved at scan time: an explicit
    /// `since`, else the declaring document's `effective_from`, else its date.
    pub since: Option<NaiveDate>,
}

/// One rejected row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// What was wrong.
    pub code: ProblemCode,
    /// The verb the row carried.
    pub verb: String,
    /// The target the row carried, or empty.
    pub to: String,
}

/// Alias → canonical verb. Seeded with the shipped eight and their spellings.
#[derive(Debug, Clone)]
pub struct Registry {
    aliases: BTreeMap<String, String>,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            aliases: default_aliases(),
        }
    }
}

/// The shipped alias table: every canonical verb, plus the spellings the design
/// note allows. `[relations]` in `janus.toml` merges over this.
#[must_use]
pub fn default_aliases() -> BTreeMap<String, String> {
    let mut aliases = BTreeMap::new();
    for verb in VERBS {
        aliases.insert(verb.to_owned(), verb.to_owned());
    }
    for (alias, canon) in [
        ("relates-to", "about"),
        ("refers-to", "about"),
        ("topic", "about"),
        ("blocked-by", "blocks"),
        ("references", "cites"),
        ("sources", "cites"),
        ("builds", "implements"),
        ("extends", "refines"),
        ("updates", "refines"),
        ("depends_on", "depends-on"),
        ("requires", "depends-on"),
        ("produces", "produced"),
        ("supersede", "supersedes"),
    ] {
        aliases.insert(alias.to_owned(), canon.to_owned());
    }
    aliases
}

impl Registry {
    /// Builds the registry from a resolved alias table (config merged over
    /// [`default_aliases`]).
    #[must_use]
    pub fn from_pairs(aliases: &BTreeMap<String, String>) -> Self {
        Self {
            aliases: aliases.clone(),
        }
    }

    /// Adds or overrides one alias.
    pub fn insert(&mut self, alias: &str, canonical: &str) {
        self.aliases
            .insert(alias.trim().to_owned(), canonical.trim().to_owned());
    }

    /// The canonical verb for a written verb, if the registry holds one.
    #[must_use]
    pub fn canonical(&self, raw: &str) -> Option<&str> {
        self.aliases
            .get(raw.trim().to_ascii_lowercase().as_str())
            .map(String::as_str)
    }
}

/// The weight one verb gives an expansion. `about` and `refines` say the two
/// documents are the same subject; a citation is weaker evidence of that.
#[must_use]
pub fn weight(canonical: &str) -> f64 {
    match canonical {
        "about" | "refines" => 1.0,
        "implements" | "depends-on" => 0.9,
        "cites" | "produced" => 0.8,
        "blocks" => 0.6,
        "supersedes" => 0.5,
        _ => 0.0,
    }
}

/// Reads the `edges:` rows of an already-parsed frontmatter mapping.
#[must_use]
pub fn read_mapping(mapping: &Mapping, registry: &Registry) -> (Vec<DeclaredEdge>, Vec<Problem>) {
    let Some(Value::Sequence(rows)) = mapping.get_str("edges") else {
        return (Vec::new(), Vec::new());
    };
    read_rows(rows.as_slice(), registry)
}

/// Reads one `edges:` block from YAML text. Used by the trial harvest, which
/// holds blocks outside the vault.
#[must_use]
pub fn read_block(yaml: &str, registry: &Registry) -> (Vec<DeclaredEdge>, Vec<Problem>) {
    let settings = Settings::new().duplicate_keys(DuplicateKeys::LastWins);
    let Ok((value, _)) = oneyaml::from_str_with_diagnostics::<Value>(yaml, &settings) else {
        return (Vec::new(), Vec::new());
    };
    let Some(mapping) = value.as_mapping() else {
        return (Vec::new(), Vec::new());
    };
    read_mapping(mapping, registry)
}

fn read_rows(rows: &[Value], registry: &Registry) -> (Vec<DeclaredEdge>, Vec<Problem>) {
    let mut declared = Vec::new();
    let mut problems = Vec::new();
    for row in rows {
        let Some(row) = row.as_mapping() else {
            continue;
        };
        let verb = row.get_str("rel").and_then(as_string).unwrap_or_default();
        let to = row.get_str("to").and_then(as_string).unwrap_or_default();
        let since_raw = row.get_str("since").and_then(as_string);
        let Some(canonical) = registry.canonical(verb) else {
            problems.push(Problem {
                code: ProblemCode::UnknownRelation,
                verb: verb.to_owned(),
                to: to.to_owned(),
            });
            continue;
        };
        if canonical == "supersedes" {
            problems.push(Problem {
                code: ProblemCode::SupersessionInEdges,
                verb: verb.to_owned(),
                to: to.to_owned(),
            });
            continue;
        }
        if to.trim().is_empty() {
            problems.push(Problem {
                code: ProblemCode::MissingTarget,
                verb: verb.to_owned(),
                to: to.to_owned(),
            });
            continue;
        }
        let since = match since_raw {
            None => None,
            Some(raw) => match parse_date(raw.trim()) {
                Some(date) => Some(date),
                None => {
                    problems.push(Problem {
                        code: ProblemCode::BadSince,
                        verb: verb.to_owned(),
                        to: to.to_owned(),
                    });
                    continue;
                }
            },
        };
        declared.push(DeclaredEdge {
            rel: canonical.to_owned(),
            to: to.trim().to_owned(),
            since,
        });
    }
    (declared, problems)
}

/// A YAML scalar as text: a string as written.
fn as_string(value: &Value) -> Option<&str> {
    match value {
        Value::String(text) => Some(text),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Registry {
        Registry::default()
    }

    #[test]
    fn a_typo_in_a_verb_is_reported() {
        let yaml = "edges:\n  - rel: refnes\n    to: docs/x.md\n";
        let (declared, problems) = read_block(yaml, &registry());
        assert!(declared.is_empty());
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].code.as_str(), "unknown_relation");
        assert_eq!(problems[0].verb, "refnes");
    }

    #[test]
    fn an_alias_resolves_to_its_canonical_verb() {
        let yaml = "edges:\n  - rel: references\n    to: docs/x.md\n";
        let (declared, problems) = read_block(yaml, &registry());
        assert!(problems.is_empty());
        assert_eq!(declared[0].rel, "cites");
    }

    #[test]
    fn a_configured_alias_resolves() {
        let mut aliases = default_aliases();
        aliases.insert("informs".to_owned(), "about".to_owned());
        let registry = Registry::from_pairs(&aliases);
        let yaml = "edges:\n  - rel: informs\n    to: docs/x.md\n";
        let (declared, problems) = read_block(yaml, &registry);
        assert!(problems.is_empty());
        assert_eq!(declared[0].rel, "about");
    }

    #[test]
    fn supersession_in_the_edges_block_is_refused() {
        let yaml = "edges:\n  - rel: supersedes\n    to: docs/x.md\n";
        let (declared, problems) = read_block(yaml, &registry());
        assert!(declared.is_empty());
        assert_eq!(problems[0].code.as_str(), "supersession_in_edges");
    }

    #[test]
    fn a_since_that_is_not_a_date_is_reported() {
        let yaml = "edges:\n  - rel: about\n    to: docs/x.md\n    since: last tuesday\n";
        let (declared, problems) = read_block(yaml, &registry());
        assert!(declared.is_empty());
        assert_eq!(problems[0].code.as_str(), "edge_bad_since");
    }

    #[test]
    fn a_clean_block_reads_every_row() {
        let yaml = "edges:\n  - rel: about\n    to: docs/x.md\n    since: 2026-11-01\n  - rel: cites\n    to: docs/y.md\n";
        let (declared, problems) = read_block(yaml, &registry());
        assert!(problems.is_empty());
        assert_eq!(declared.len(), 2);
        assert_eq!(declared[0].since, parse_date("2026-11-01"));
        assert_eq!(declared[1].since, None);
    }

    #[test]
    fn only_two_verbs_are_temporal() {
        let temporal: Vec<&str> = VERBS.into_iter().filter(|v| is_temporal(v)).collect();
        assert_eq!(temporal, ["refines", "supersedes"]);
    }
}
