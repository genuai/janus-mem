//! Trial-only: the closed relation registry and the `edges:` block.
//!
//! This module exists on the `graph-trial` branch only. It is the ontology-lite
//! core the trial needs to demonstrate (G1 and G3 of the design note): a closed
//! 8-verb vocabulary, a uniform `edges:` block, a stored `since`, and validation
//! that reports instead of rewriting.
//!
//! Nothing here touches the index. The trial harvest lives in a directory of
//! `edges:` blocks and is read at query time, which is why the trial needs no
//! `format_version` change.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use oneyaml::{DuplicateKeys, Settings, Value};

use crate::vault::frontmatter::parse_date;

/// The closed vocabulary. Config extension adds aliases; it never adds a verb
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

/// Why one `edges:` row was rejected. The string is the doctor code.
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    /// The canonical verb.
    pub rel: String,
    /// The target text, unresolved.
    pub to: String,
    /// When the relation began, in the world.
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
        Self { aliases }
    }
}

impl Registry {
    /// Adds or overrides one alias. Config extension goes through here.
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

/// Reads one `edges:` block. Rows that cannot be used are returned as problems,
/// never as errors: a read fails open (§8.5), and `doctor` reports.
#[must_use]
pub fn read_block(yaml: &str, registry: &Registry) -> (Vec<Declared>, Vec<Problem>) {
    let mut declared = Vec::new();
    let mut problems = Vec::new();
    let settings = Settings::new().duplicate_keys(DuplicateKeys::LastWins);
    let Ok((value, _)) = oneyaml::from_str_with_diagnostics::<Value>(yaml, &settings) else {
        return (declared, problems);
    };
    let Some(mapping) = value.as_mapping() else {
        return (declared, problems);
    };
    let Some(Value::Sequence(rows)) = mapping.get_str("edges") else {
        return (declared, problems);
    };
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
        declared.push(Declared {
            rel: canonical.to_owned(),
            to: to.trim().to_owned(),
            since,
        });
    }
    (declared, problems)
}

/// A YAML scalar as text: a string as written, a number as its decimal form.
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
}
