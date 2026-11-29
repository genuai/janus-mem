//! `janus graph`: the declared relations that touch one document.
//!
//! Reads the corpus, resolves every declared edge target through the §6.9
//! ladder (current path, declared id, unique title, recorded alias), and reports
//! the edges in both directions. Supersession keeps its own keys and is reported
//! beside the `edges:` block, never merged into it (§6.7, M7-59).
//!
//! `--as-of` filters on the stored `since`: an edge whose relation began after
//! the asked date did not exist then. An edge with no `since` always answers.
//! Every row is declared; no derived edge is reported (D37).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use chrono::NaiveDate;
use serde::Serialize;

use crate::api::API_VERSION;
use crate::clock::Clock;
use crate::config::Config;
use crate::document::Document;
use crate::error::JanusError;
use crate::id::DocId;
use crate::index::store;
use crate::relations::{self, Registry};
use crate::vault::{self, identity, resolve};

/// What `janus graph` was asked.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The corpus path whose relations to report.
    pub path: PathBuf,
    /// Canonical verbs to keep. Empty keeps every verb.
    pub rels: Vec<String>,
    /// Valid-time filter on each edge's stored `since`.
    pub as_of: Option<NaiveDate>,
    /// Emit one JSON object on stdout instead of the table.
    pub json: bool,
}

/// One reported relation.
#[derive(Debug, Clone, Serialize)]
struct Row {
    /// The canonical verb.
    rel: String,
    /// `out` when the named document declared it, `in` when another did.
    direction: &'static str,
    /// The other document's path, when it resolved.
    path: Option<String>,
    /// The target as written, when it did not resolve.
    declared: Option<String>,
    /// When the relation began, in the world.
    since: Option<NaiveDate>,
    /// Whether the index records this verb as temporal.
    temporal: bool,
}

/// The `--json` report.
#[derive(Debug, Serialize)]
struct Report {
    /// Contract version.
    api: u32,
    /// True when the query resolved the named document.
    ok: bool,
    /// The named document's corpus path.
    path: String,
    /// One row per relation, sorted by `(rel, direction, path)`.
    edges: Vec<Row>,
    /// Rows the registry refused, as `(code, detail)`.
    notes: Vec<Note>,
}

/// One tolerated irregularity beside the edges.
#[derive(Debug, Serialize)]
struct Note {
    /// Stable code.
    code: String,
    /// One human sentence.
    message: String,
}

/// Runs `janus graph`.
///
/// # Errors
///
/// Corpus discovery, config and walk failures. A document the corpus does not
/// hold is a usage error. A missing index is not: the alias ladder simply has one
/// rung fewer.
pub fn run(
    root: &Path,
    config: &Config,
    clock: &dyn Clock,
    options: Options,
) -> Result<(), JanusError> {
    let walk = vault::walk(root, config, vault::WalkOptions::default())?;
    let (mut documents, _skips) = resolve::resolve_all(&walk.files, config);
    let basis = store::validated_snapshot(root, config, clock.today());
    let _ = identity::resolve(&mut documents, basis.as_ref(), config, clock.today());

    let registry = Registry::from_pairs(&config.relations);
    let wanted: Option<BTreeSet<String>> = if options.rels.is_empty() {
        None
    } else {
        let mut set = BTreeSet::new();
        for raw in &options.rels {
            let Some(canonical) = registry.canonical(raw) else {
                return Err(crate::search::usage(format!(
                    "unknown relation `{raw}`; the verbs are {}",
                    relations::VERBS.join(", ")
                )));
            };
            set.insert(canonical.to_owned());
        }
        Some(set)
    };

    let lookup = Lookup::new(&documents, basis.as_ref());
    let named = lookup
        .resolve_path(&options.path.to_string_lossy())
        .ok_or_else(|| {
            crate::search::usage(format!(
                "`{}` is not a document in this corpus; pass a vault-relative path",
                options.path.display()
            ))
        })?;
    let named_path = documents[named].rel_path.clone();

    let mut rows = Vec::new();
    let mut notes = Vec::new();
    let own_date = documents[named].effective_from.or(documents[named].date);
    for edge in &documents[named].frontmatter.edges {
        push_edge(
            &mut rows,
            &mut notes,
            &lookup,
            &registry,
            &wanted,
            options.as_of,
            "out",
            &edge.rel,
            &edge.to,
            edge.since,
            &named_path,
        );
    }
    for (index, document) in documents.iter().enumerate() {
        if index == named {
            continue;
        }
        for edge in &document.frontmatter.edges {
            let Some(target) = lookup.resolve(&edge.to) else {
                continue;
            };
            if target != named {
                continue;
            }
            push_edge(
                &mut rows,
                &mut notes,
                &lookup,
                &registry,
                &wanted,
                options.as_of,
                "in",
                &edge.rel,
                &document.rel_path,
                edge.since,
                document.rel_path.as_str(),
            );
        }
    }
    // Supersession keeps its keys, so it is reported from them (§6.7).
    // §6.10: the replacement takes effect on the successor's date, which for a
    // `supersedes` declaration is this document's own date.
    for target in &documents[named].frontmatter.supersedes.clone() {
        let since = own_date;
        push_edge(
            &mut rows,
            &mut notes,
            &lookup,
            &registry,
            &wanted,
            options.as_of,
            "out",
            "supersedes",
            target,
            since,
            &named_path,
        );
    }
    // The replaced side names its successor, so the effect date is the
    // successor's date, not this document's.
    for target in &documents[named].frontmatter.superseded_by.clone() {
        let since = lookup
            .resolve(target)
            .and_then(|index| documents[index].effective_from.or(documents[index].date));
        push_edge(
            &mut rows,
            &mut notes,
            &lookup,
            &registry,
            &wanted,
            options.as_of,
            "out",
            "supersedes",
            target,
            since,
            &named_path,
        );
    }
    rows.sort_by(|left, right| {
        (
            left.rel.as_str(),
            left.direction,
            &left.path,
            &left.declared,
        )
            .cmp(&(
                right.rel.as_str(),
                right.direction,
                &right.path,
                &right.declared,
            ))
    });

    let report = Report {
        api: API_VERSION,
        ok: true,
        path: named_path.clone(),
        edges: rows,
        notes,
    };
    let mut out = io::stdout().lock();
    if options.json {
        let json = serde_json::to_string_pretty(&report)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let _ = writeln!(out, "{json}");
        return Ok(());
    }
    if report.edges.is_empty() {
        let _ = writeln!(out, "{}: no declared relations", report.path);
        return Ok(());
    }
    for row in &report.edges {
        let target = row
            .path
            .as_deref()
            .or(row.declared.as_deref())
            .unwrap_or("-");
        let since = row
            .since
            .map_or_else(|| "-".to_owned(), |date| date.to_string());
        let unresolved = if row.path.is_none() {
            "  (unresolved)"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "{}  {} {}  {}{}",
            row.rel, row.direction, target, since, unresolved
        );
    }
    for note in &report.notes {
        let _ = writeln!(out, "note: {} {}", note.code, note.message);
    }
    Ok(())
}

/// Adds one row, applies the verb filter and the as-of filter, and records a
/// refused verb.
#[allow(clippy::too_many_arguments)]
fn push_edge(
    rows: &mut Vec<Row>,
    notes: &mut Vec<Note>,
    lookup: &Lookup<'_>,
    registry: &Registry,
    wanted: &Option<BTreeSet<String>>,
    as_of: Option<NaiveDate>,
    direction: &'static str,
    rel: &str,
    to: &str,
    since: Option<NaiveDate>,
    declared_by: &str,
) {
    let Some(canonical) = registry.canonical(rel) else {
        notes.push(Note {
            code: "unknown_relation".to_owned(),
            message: format!("`{declared_by}` declares the unknown verb `{rel}` on `{to}`"),
        });
        return;
    };
    if let Some(wanted) = wanted
        && !wanted.contains(canonical)
    {
        return;
    }
    if let Some(as_of) = as_of
        && since.is_some_and(|since| since > as_of)
    {
        return;
    }
    let resolved = lookup.resolve(to);
    rows.push(Row {
        rel: canonical.to_owned(),
        direction,
        path: resolved.map(|index| lookup.paths[index].to_owned()),
        declared: resolved.is_none().then(|| to.to_owned()),
        since,
        temporal: relations::is_temporal(canonical),
    });
}

/// The path ladder: exact path, declared id, unique title, then the recorded
/// alias table when a generation exists (§6.9).
struct Lookup<'a> {
    paths: Vec<&'a str>,
    by_path: BTreeMap<&'a str, usize>,
    by_id: BTreeMap<&'a str, usize>,
    by_title: BTreeMap<&'a str, usize>,
    alias: BTreeMap<String, DocId>,
    by_doc: BTreeMap<DocId, usize>,
}

impl<'a> Lookup<'a> {
    fn new(documents: &'a [Document], basis: Option<&crate::index::Snapshot>) -> Self {
        let paths: Vec<&str> = documents.iter().map(|d| d.rel_path.as_str()).collect();
        let mut by_path = BTreeMap::new();
        let mut by_id = BTreeMap::new();
        let mut by_title: BTreeMap<&str, usize> = BTreeMap::new();
        let mut by_doc = BTreeMap::new();
        for (index, document) in documents.iter().enumerate() {
            by_path.insert(document.rel_path.as_str(), index);
            by_doc.insert(document.id, index);
            if let Some(id) = document.frontmatter.id.as_deref() {
                by_id.insert(id, index);
            }
            match by_title.get(document.title.as_str()) {
                Some(_) => {
                    by_title.insert(document.title.as_str(), usize::MAX);
                }
                None => {
                    by_title.insert(document.title.as_str(), index);
                }
            }
        }
        let mut alias = BTreeMap::new();
        if let Some(snapshot) = basis {
            for (id, entries) in &snapshot.path_history {
                for entry in entries {
                    alias.insert(entry.rel_path.clone(), *id);
                }
            }
        }
        Self {
            paths,
            by_path,
            by_id,
            by_title,
            alias,
            by_doc,
        }
    }

    /// Resolves a corpus path given on the command line.
    fn resolve_path(&self, raw: &str) -> Option<usize> {
        self.resolve(raw).or_else(|| {
            let trimmed = raw.trim_start_matches("./").trim_start_matches('/');
            self.by_path.get(trimmed).copied()
        })
    }

    /// The §6.9 ladder for one declared target.
    fn resolve(&self, to: &str) -> Option<usize> {
        if let Some(index) = self.by_path.get(to) {
            return Some(*index);
        }
        if let Some(index) = self.by_id.get(to) {
            return Some(*index);
        }
        if let Some(index) = self.by_title.get(to)
            && *index != usize::MAX
        {
            return Some(*index);
        }
        if let Some(id) = self.alias.get(to) {
            return self.by_doc.get(id).copied();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Document, Frontmatter};
    use crate::id::DocId;

    fn document(
        id: u8,
        path: &str,
        title: &str,
        declared: Option<&str>,
        edges: Vec<relations::DeclaredEdge>,
    ) -> Document {
        let mut bytes = [0_u8; 16];
        bytes[0] = id;
        Document {
            id: DocId::from_bytes(bytes),
            id_source: crate::document::IdentityTier::RelPath,
            path: PathBuf::from(path),
            rel_path: path.to_owned(),
            content_hash: crate::id::Blake3Hash::of_bytes(path.as_bytes()),
            frontmatter: Frontmatter {
                id: declared.map(str::to_owned),
                edges,
                ..Frontmatter::default()
            },
            raw_frontmatter: None,
            body: String::new(),
            span: crate::document::FrontmatterSpan::default(),
            mtime: std::time::SystemTime::UNIX_EPOCH,
            size: 0,
            title: title.to_owned(),
            type_name: "note".to_owned(),
            type_spec: crate::config::TypeSpec::default(),
            status: crate::document::Status::Active,
            date: None,
            date_source: crate::document::DateSource::None,
            effective_from: None,
            effective_to: None,
            scope: "global".to_owned(),
            shared_with: Vec::new(),
            notes: Vec::new(),
        }
    }

    #[test]
    fn the_ladder_prefers_path_then_id_then_unique_title() {
        let documents = vec![
            document(1, "a/first.md", "First", None, Vec::new()),
            document(2, "b/second.md", "Second", Some("pinned-1"), Vec::new()),
        ];
        let lookup = Lookup::new(&documents, None);
        assert_eq!(lookup.resolve("a/first.md"), Some(0));
        assert_eq!(lookup.resolve("Second"), Some(1));
        assert_eq!(lookup.resolve("pinned-1"), Some(1));
        assert_eq!(lookup.resolve("missing.md"), None);
    }

    #[test]
    fn a_shared_title_resolves_to_nothing() {
        let documents = vec![
            document(1, "a/one.md", "Same", None, Vec::new()),
            document(2, "b/two.md", "Same", None, Vec::new()),
        ];
        let lookup = Lookup::new(&documents, None);
        assert_eq!(lookup.resolve("Same"), None);
    }
}
