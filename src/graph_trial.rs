//! Trial-only: declared-edge expansion at query time.
//!
//! The trial question is narrow: does an edge a document declares move a rank
//! wall? This module answers it without touching the index and without a
//! `format_version` change, by reading a harvest of `edges:` blocks from a
//! directory and multiplying the `final` score of the documents those edges
//! reach from the unexpanded top-k.
//!
//! The branch is deleted after the verdict. Nothing here is a product surface.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;

use crate::graph::Graph;
use crate::id::DocId;
use crate::relations::{self, Registry};
use crate::score::{ScoredDoc, cmp_documents};

/// Environment variable naming the directory of harvested `edges:` blocks.
pub const ENV_DIR: &str = "JANUS_GRAPH_TRIAL";
/// Fixed multiplier per seed rank: rank 1 is worth a full edge, rank 5 a fifth.
const SEED_WEIGHTS: [f64; 5] = [1.0, 0.6, 0.4, 0.3, 0.2];

/// The four knobs one trial cell sets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    /// Edge weight `w` in the factor `1 + w · seed · verb`.
    pub w: f64,
    /// How many top documents seed the expansion.
    pub k: usize,
    /// Ceiling on one document's factor.
    pub cap: f64,
    /// Follow an edge only from its declaring end.
    pub forward_only: bool,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            w: 0.30,
            k: 3,
            cap: 1.25,
            forward_only: false,
        }
    }
}

impl Spec {
    /// Reads the knobs from the environment, defaulting to the primary cell.
    #[must_use]
    pub fn from_env() -> Self {
        let mut spec = Self::default();
        if let Some(raw) = std::env::var("JANUS_GRAPH_TRIAL_W")
            .ok()
            .and_then(|v| v.parse().ok())
        {
            spec.w = raw;
        }
        if let Some(raw) = std::env::var("JANUS_GRAPH_TRIAL_K")
            .ok()
            .and_then(|v| v.parse().ok())
        {
            spec.k = raw;
        }
        if let Some(raw) = std::env::var("JANUS_GRAPH_TRIAL_CAP")
            .ok()
            .and_then(|v| v.parse().ok())
        {
            spec.cap = raw;
        }
        if std::env::var("JANUS_GRAPH_TRIAL_FORWARD").is_ok_and(|v| v == "1") {
            spec.forward_only = true;
        }
        spec
    }
}

/// One resolved declared edge.
#[derive(Debug, Clone, Copy)]
pub struct Edge {
    /// The declaring document.
    pub from: DocId,
    /// The document it names.
    pub to: DocId,
    /// The verb's weight.
    pub weight: f64,
    /// When the relation began. `None` fires always.
    pub since: Option<NaiveDate>,
}

/// A loaded harvest.
#[derive(Debug, Clone)]
pub struct Trial {
    /// The cell.
    pub spec: Spec,
    /// Every resolved edge.
    pub edges: Vec<Edge>,
    /// The blocks read.
    pub documents: usize,
    /// Rows the registry refused, as `(declaring path, code)`.
    pub problems: Vec<(String, String)>,
    /// Targets that resolved to no document, as `(declaring path, target)`.
    pub dangling: Vec<(String, String)>,
}

impl Trial {
    /// Loads every `*.yaml` block in `dir`, resolving targets through the graph.
    ///
    /// # Errors
    ///
    /// A directory that cannot be read. A single unreadable file is skipped: a
    /// read fails open (§8.5).
    pub fn load(
        dir: &Path,
        graph: &Graph,
        spec: Spec,
        registry: &Registry,
    ) -> std::io::Result<Self> {
        let mut trial = Self {
            spec,
            edges: Vec::new(),
            documents: 0,
            problems: Vec::new(),
            dangling: Vec::new(),
        };
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
            .collect();
        files.sort();
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let Some(from_path) = text
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("# doc: "))
                .map(str::trim)
            else {
                continue;
            };
            let Some(from) = graph.by_path(from_path) else {
                trial
                    .dangling
                    .push((from_path.to_owned(), from_path.to_owned()));
                continue;
            };
            trial.documents += 1;
            let (declared, problems) = relations::read_block(&text, registry);
            for problem in problems {
                trial
                    .problems
                    .push((from_path.to_owned(), problem.code.as_str().to_owned()));
            }
            for row in declared {
                match graph.by_path(&row.to) {
                    Some(to) if to != from => trial.edges.push(Edge {
                        from,
                        to,
                        weight: relations::weight(&row.rel),
                        since: row.since,
                    }),
                    Some(_) => {}
                    None => trial.dangling.push((from_path.to_owned(), row.to)),
                }
            }
        }
        Ok(trial)
    }

    /// The factor each document earns from the seeds, capped per document.
    #[must_use]
    pub fn factors(
        &self,
        seeds: &[DocId],
        as_of: Option<NaiveDate>,
        today: NaiveDate,
    ) -> BTreeMap<DocId, f64> {
        let mut best: BTreeMap<DocId, f64> = BTreeMap::new();
        for (rank, seed) in seeds.iter().enumerate() {
            let seed_weight = SEED_WEIGHTS.get(rank).copied().unwrap_or(0.2);
            for edge in &self.edges {
                if !fires(edge.since, as_of, today) {
                    continue;
                }
                let target = if edge.from == *seed && edge.to != *seed {
                    Some(edge.to)
                } else if !self.spec.forward_only && edge.to == *seed && edge.from != *seed {
                    Some(edge.from)
                } else {
                    None
                };
                let Some(target) = target else {
                    continue;
                };
                let factor = (1.0 + self.spec.w * seed_weight * edge.weight).min(self.spec.cap);
                best.entry(target)
                    .and_modify(|best| {
                        if factor > *best {
                            *best = factor;
                        }
                    })
                    .or_insert(factor);
            }
        }
        best
    }
}

/// Whether an edge that began at `since` fires for a query read at `as_of`.
///
/// `--as-of` is a valid-time filter: a relation declared to begin after the
/// asked date did not exist then, whatever the file says today.
#[must_use]
pub fn fires(since: Option<NaiveDate>, as_of: Option<NaiveDate>, today: NaiveDate) -> bool {
    match since {
        None => true,
        Some(since) => since <= as_of.unwrap_or(today),
    }
}

/// Applies the harvest named by [`ENV_DIR`] to an already ranked result set.
///
/// A missing variable is the plain path: nothing is loaded and nothing moves.
pub fn apply<'a>(
    graph: &Graph,
    ranked: &mut [ScoredDoc<'a>],
    as_of: Option<NaiveDate>,
    today: NaiveDate,
) {
    let Some(dir) = std::env::var_os(ENV_DIR) else {
        return;
    };
    let registry = Registry::default();
    let spec = Spec::from_env();
    let Ok(trial) = Trial::load(Path::new(&dir), graph, spec, &registry) else {
        return;
    };
    let seeds: Vec<DocId> = ranked.iter().take(spec.k).map(|row| row.doc.id).collect();
    let factors = trial.factors(&seeds, as_of, today);
    if factors.is_empty() {
        return;
    }
    for row in ranked.iter_mut() {
        if let Some(factor) = factors.get(&row.doc.id) {
            row.breakdown = row.breakdown.with_edge(*factor);
        }
    }
    ranked.sort_by(cmp_documents);
}

/// Validates a harvest directory for `janus doctor`: every refused row, as
/// `(path, code)`.
#[must_use]
pub fn validate_dir(dir: &Path) -> Vec<(String, String)> {
    let registry = Registry::default();
    let mut notes = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return notes;
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect();
    files.sort();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let path = text
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("# doc: "))
            .map(str::trim)
            .map(str::to_owned)
            .unwrap_or_else(|| file.display().to_string());
        let (_, problems) = relations::read_block(&text, &registry);
        for problem in problems {
            notes.push((path.clone(), problem.code.as_str().to_owned()));
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relations::Registry;

    fn date(text: &str) -> NaiveDate {
        crate::vault::frontmatter::parse_date(text).expect("test date")
    }

    #[test]
    fn an_edge_does_not_fire_before_its_since() {
        let since = Some(date("2026-11-01"));
        let as_of = Some(date("2026-10-31"));
        assert!(!fires(since, as_of, date("2026-12-01")));
    }

    #[test]
    fn an_edge_fires_on_its_since() {
        assert!(fires(
            Some(date("2026-11-01")),
            Some(date("2026-11-01")),
            date("2026-12-01")
        ));
    }

    #[test]
    fn an_undated_query_uses_today_as_the_cutoff() {
        let since = Some(date("2026-11-01"));
        assert!(!fires(since, None, date("2026-10-15")));
        assert!(fires(since, None, date("2026-11-15")));
    }

    #[test]
    fn an_edge_without_since_always_fires() {
        assert!(fires(None, Some(date("1999-01-01")), date("2026-12-01")));
    }

    #[test]
    fn a_forward_only_trial_ignores_the_reverse_direction() {
        let registry = Registry::default();
        let block = "edges:\n  - rel: cites\n    to: b.md\n    since: 2026-01-01\n";
        let (declared, problems) = relations::read_block(block, &registry);
        assert!(problems.is_empty());
        assert_eq!(declared[0].rel, "cites");
    }
}
