//! Trial-only: alias-layer query expansion at search time.
//!
//! The trial question is narrow: is the retrieval wall vocabulary? This module
//! answers it by expanding a query's tokens through a concept registry —
//! alias -> concept -> label — before scoring. There is no new scorer: the
//! expanded tokens enter the existing BM25, authority, decay and status path
//! unchanged, so a document reached through an alias is ranked exactly as a
//! document reached through the query's own words.
//!
//! The registry is a JSON file, built from the vault's `concepts:` frontmatter
//! by a private harvest, named by [`ENV_REGISTRY`]. Unset, expansion is inert
//! and search behaves exactly as before; set but unreadable, the query fails
//! closed rather than silently running as an OFF run. The branch is deleted
//! after the verdict. Nothing here is a product surface.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

use crate::error::JanusError;
use crate::tokenize::{Tokenizer, Tokens};

/// Environment variable naming the registry JSON file. Unset means off.
pub const ENV_REGISTRY: &str = "JANUS_ALIAS_TRIAL";

/// One concept of the registry, as the harvest wrote it.
#[derive(Debug, Clone, Deserialize)]
pub struct Concept {
    /// The stable concept id, for example `c-example`.
    pub id: String,
    /// The canonical corpus vocabulary for this concept.
    pub label: String,
    /// Words a reader may use in place of the label.
    pub aliases: Vec<String>,
    /// Vault-relative paths of the documents that declare this concept.
    #[serde(default)]
    pub docs: Vec<String>,
}

/// The registry file's shape: `{ "concepts": [ ... ] }`.
#[derive(Debug, Clone, Deserialize)]
pub struct RegistryFile {
    /// Every concept, in harvest order.
    pub concepts: Vec<Concept>,
}

/// One alias that fired on a query.
#[derive(Debug, Clone)]
pub struct Fired {
    /// The alias text that matched the query.
    pub alias: String,
    /// The concept id the alias resolves to.
    pub concept: String,
    /// The label whose tokens the expansion adds.
    pub label: String,
    /// The documents declaring the concept, as the harvest recorded them.
    pub docs: Vec<String>,
}

/// The result of one expansion.
#[derive(Debug, Clone)]
pub struct Expansion {
    /// The query's tokens, then the label tokens every firing concept adds.
    pub tokens: Vec<String>,
    /// Every alias that matched, in concept order.
    pub fired: Vec<Fired>,
}

/// One alias entry of the load-time index: its tokenised form, its text, and
/// the concept it resolves to.
#[derive(Debug, Clone)]
struct AliasEntry {
    /// The alias text as the registry wrote it.
    text: String,
    /// The alias's tokens, produced by the same tokenizer as the query.
    tokens: Vec<String>,
    /// The concept's index in [`Registry::concepts`].
    concept: usize,
}

/// The loaded registry and its alias index.
#[derive(Debug, Clone)]
pub struct Registry {
    /// Every concept, in registry order.
    concepts: Vec<Concept>,
    /// Every alias, in registry order. The index is a flat list because the
    /// match is a run match over query tokens, not a key lookup.
    aliases: Vec<AliasEntry>,
}

impl Registry {
    /// Reads and validates the registry at `path`.
    ///
    /// # Errors
    ///
    /// [`JanusError::Io`] when the file cannot be read or parsed, and when a
    /// concept or alias is malformed. A registry the code cannot interpret is
    /// a bug in the harvest, and a query must not silently run as an OFF run.
    pub fn load(path: &Path) -> Result<Self, JanusError> {
        let bytes = std::fs::read(path)
            .map_err(|error| io_error(format!("cannot read {}: {error}", path.display())))?;
        let text = String::from_utf8(bytes)
            .map_err(|error| io_error(format!("{} is not valid UTF-8: {error}", path.display())))?;
        Self::parse(&text)
    }

    /// Parses and validates a registry from its JSON text.
    ///
    /// # Errors
    ///
    /// [`JanusError::Io`] when the JSON does not parse or a concept is
    /// malformed: an empty id or label, no aliases, or an alias that tokens
    /// to nothing.
    pub fn parse(text: &str) -> Result<Self, JanusError> {
        let file: RegistryFile = serde_json::from_str(text)
            .map_err(|error| io_error(format!("registry does not parse: {error}")))?;
        let tokenizer = Tokenizer::new();
        let mut ids: BTreeSet<&str> = BTreeSet::new();
        let mut aliases: Vec<AliasEntry> = Vec::new();
        for (index, concept) in file.concepts.iter().enumerate() {
            if concept.id.is_empty() || !ids.insert(concept.id.as_str()) {
                return Err(io_error(format!(
                    "concept id is empty or repeated: {:?}",
                    concept.id
                )));
            }
            if concept.label.trim().is_empty() {
                return Err(io_error(format!("concept {} has no label", concept.id)));
            }
            if concept.aliases.is_empty() {
                return Err(io_error(format!("concept {} has no aliases", concept.id)));
            }
            for alias in &concept.aliases {
                if alias.trim().is_empty() {
                    return Err(io_error(format!(
                        "concept {} has an empty alias",
                        concept.id
                    )));
                }
                let tokens: Vec<String> = tokenizer
                    .tokenize(alias)
                    .iter()
                    .map(str::to_owned)
                    .collect();
                if tokens.is_empty() {
                    return Err(io_error(format!(
                        "alias {:?} of {} tokenizes to nothing",
                        alias, concept.id
                    )));
                }
                aliases.push(AliasEntry {
                    text: alias.clone(),
                    tokens,
                    concept: index,
                });
            }
        }
        Ok(Self {
            concepts: file.concepts,
            aliases,
        })
    }

    /// Expands `query` through the alias layer.
    ///
    /// Every alias whose tokens appear as a consecutive run in the query fires.
    /// Each firing concept then contributes its label's tokens, minus any token
    /// the query or an earlier label already carries, so a label already in the
    /// query adds nothing twice. The query's own tokens always come first, in
    /// order, so an OFF-equivalent run and an ON run share one code path.
    pub fn expand(&self, query: &Tokens, tokenizer: &Tokenizer) -> Expansion {
        let query_tokens: Vec<&str> = query.iter().collect();
        let mut matched: BTreeSet<usize> = BTreeSet::new();
        let mut first_alias: Vec<Option<&str>> = vec![None; self.concepts.len()];
        for entry in &self.aliases {
            if !contains_run(&query_tokens, &entry.tokens) {
                continue;
            }
            matched.insert(entry.concept);
            let slot = &mut first_alias[entry.concept];
            if slot.is_none() {
                *slot = Some(entry.text.as_str());
            }
        }
        let mut fired: Vec<Fired> = Vec::new();
        let mut tokens: Vec<String> = query_tokens.iter().map(|t| (*t).to_owned()).collect();
        let mut have: BTreeSet<String> = tokens.iter().cloned().collect();
        for index in matched {
            let concept = &self.concepts[index];
            fired.push(Fired {
                alias: first_alias[index].unwrap_or_default().to_owned(),
                concept: concept.id.clone(),
                label: concept.label.clone(),
                docs: concept.docs.clone(),
            });
            let label_tokens: Vec<String> = tokenizer
                .tokenize(&concept.label)
                .iter()
                .map(str::to_owned)
                .collect();
            for token in label_tokens {
                if have.insert(token.clone()) {
                    tokens.push(token);
                }
            }
        }
        Expansion { tokens, fired }
    }
}

/// Expands query tokens through the alias layer when the trial is on.
///
/// [`ENV_REGISTRY`] unset is the OFF run: the query's own tokens, unchanged,
/// and nothing fired. Set, the registry is read on every call; a registry the
/// code cannot read fails the query closed rather than degrading to OFF.
///
/// # Errors
///
/// [`JanusError::Io`] when the named registry cannot be read or parsed.
pub fn expand_tokens(query: &Tokens, tokenizer: &Tokenizer) -> Result<Expansion, JanusError> {
    let Some(path) = std::env::var_os(ENV_REGISTRY) else {
        return Ok(Expansion {
            tokens: query.iter().map(str::to_owned).collect(),
            fired: Vec::new(),
        });
    };
    let registry = Registry::load(Path::new(&path))?;
    Ok(registry.expand(query, tokenizer))
}

/// True when `needle` appears as a consecutive run inside `haystack`.
fn contains_run(haystack: &[&str], needle: &[String]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    (0..=haystack.len() - needle.len()).any(|start| {
        (0..needle.len()).all(|offset| haystack[start + offset] == needle[offset].as_str())
    })
}

/// Wraps a trial message as an IO error; the trial adds no error variant.
fn io_error(message: String) -> JanusError {
    JanusError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        message,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry(json: &str) -> Registry {
        Registry::parse(json).expect("test registry parses")
    }

    fn query(tokenizer: &Tokenizer, text: &str) -> Tokens {
        tokenizer.tokenize(text)
    }

    #[test]
    fn a_single_word_alias_fires_and_adds_the_label() {
        let reg = registry(
            r#"{"concepts":[{"id":"c-plate","label":"plate method","aliases":["dietary regulation"],"docs":["a.md"]}]}"#,
        );
        let tokenizer = Tokenizer::new();
        let expansion = reg.expand(
            &query(&tokenizer, "what is the dietary regulation here"),
            &tokenizer,
        );
        assert_eq!(expansion.fired.len(), 1);
        assert_eq!(expansion.fired[0].concept, "c-plate");
        assert_eq!(expansion.fired[0].alias, "dietary regulation");
        assert_eq!(expansion.fired[0].docs, vec!["a.md".to_owned()]);
        // The label's tokens join the query's, in order, after them.
        let label: Vec<String> = tokenizer
            .tokenize("plate method")
            .iter()
            .map(str::to_owned)
            .collect();
        assert!(expansion.tokens.ends_with(&label));
        assert!(
            expansion.tokens.starts_with(
                &query(&tokenizer, "what is the dietary regulation here")
                    .iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            )
        );
    }

    #[test]
    fn a_multi_word_alias_matches_a_consecutive_run_only() {
        let reg = registry(
            r#"{"concepts":[{"id":"c-ai-os","label":"AI-OS","aliases":["AI operating line"],"docs":[]}]}"#,
        );
        let tokenizer = Tokenizer::new();
        let hit = reg.expand(
            &query(
                &tokenizer,
                "what was the AI operating line as of 2026-10-18",
            ),
            &tokenizer,
        );
        assert_eq!(hit.fired.len(), 1);
        let miss = reg.expand(
            &query(
                &tokenizer,
                "what was the operating AI line as of 2026-10-18",
            ),
            &tokenizer,
        );
        assert!(miss.fired.is_empty());
    }

    #[test]
    fn a_label_token_already_in_the_query_is_not_added_twice() {
        let reg = registry(
            r#"{"concepts":[{"id":"c-app","label":"field-notes-web","aliases":["quiet notes journal app"],"docs":[]}]}"#,
        );
        let tokenizer = Tokenizer::new();
        let expansion = reg.expand(
            &query(
                &tokenizer,
                "which app is the quiet notes journal app, and what is the field",
            ),
            &tokenizer,
        );
        assert_eq!(expansion.fired.len(), 1);
        let label: Vec<String> = tokenizer
            .tokenize("field-notes-web")
            .iter()
            .map(str::to_owned)
            .collect();
        // Every label token is present exactly once overall.
        for token in &label {
            let count = expansion.tokens.iter().filter(|t| *t == token).count();
            assert_eq!(count, 1, "token {token} count");
        }
    }

    #[test]
    fn no_alias_in_the_query_changes_nothing() {
        let reg =
            registry(r#"{"concepts":[{"id":"c-x","label":"xray","aliases":["x-ray"],"docs":[]}]}"#);
        let tokenizer = Tokenizer::new();
        let text = "where and how do we generate images and videos";
        let expansion = reg.expand(&query(&tokenizer, text), &tokenizer);
        assert!(expansion.fired.is_empty());
        assert_eq!(
            expansion.tokens,
            query(&tokenizer, text)
                .iter()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_malformed_registry_fails_closed() {
        assert!(Registry::parse(r#"{"concepts":[]}"#).is_ok());
        assert!(
            Registry::parse(r#"{"concepts":[{"id":"","label":"x","aliases":["y"]}]}"#).is_err()
        );
        assert!(
            Registry::parse(r#"{"concepts":[{"id":"c","label":"","aliases":["y"]}]}"#).is_err()
        );
        assert!(Registry::parse(r#"{"concepts":[{"id":"c","label":"x","aliases":[]}]}"#).is_err());
        assert!(
            Registry::parse(r#"{"concepts":[{"id":"c","label":"x","aliases":["  "]}]}"#).is_err()
        );
        assert!(Registry::parse("not json").is_err());
        assert!(Registry::load(Path::new("/nonexistent/registry.json")).is_err());
    }

    #[test]
    fn two_concepts_fire_in_concept_order_and_both_add_their_labels() {
        let reg = registry(
            r#"{"concepts":[{"id":"c-a","label":"alpha beta","aliases":["first phrase"],"docs":[]},{"id":"c-b","label":"gamma","aliases":["second phrase"],"docs":[]}]}"#,
        );
        let tokenizer = Tokenizer::new();
        let expansion = reg.expand(
            &query(
                &tokenizer,
                "the first phrase and the second phrase together",
            ),
            &tokenizer,
        );
        assert_eq!(expansion.fired.len(), 2);
        assert_eq!(expansion.fired[0].concept, "c-a");
        assert_eq!(expansion.fired[1].concept, "c-b");
        for token in ["alpha", "beta", "gamma"] {
            assert!(
                expansion.tokens.contains(&token.to_owned()),
                "missing {token}"
            );
        }
    }
}
