//! The freshness pass (R4): the index is always current.
//!
//! One rule, in three steps. A pass **measures** the corpus (a metadata-only
//! walk), **decides** against the manifest (a cold field moved, or the corpus
//! or config moved since the build), and **acts** by publishing a generation
//! that describes the corpus as it is. The update is incremental: every token
//! and every row that is still valid is reused, and only the changed
//! documents go through the pipeline again. A full rebuild happens only when
//! a cold field — format, tokenizer, chunker, corpus id, embedder — demands
//! one, because then the stored bytes mean something different.
//!
//! Each pass records its outcome in `.janus/freshness.json`, which
//! `janus_status` reports, and `index.stale` stays the floor beneath it:
//! freshness is a computed fact, not a rumor.
//!
//! The pass is off by default: reads and `janus index` already keep an index
//! current on demand, and a pass nobody asked for is a surprise. A corpus
//! that wants the index always current sets `[freshness] enabled = true`,
//! and then `janus watch` runs one pass and exits.
//!
//! [`Loop::tick`] is the unit of work, and it is hermetic: it reads no wall
//! clock, waits no real time, and fires no filesystem notification.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use chrono::{DateTime, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::clock::Clock;
use crate::config::{self, Config};
use crate::error::JanusError;
use crate::index::build::BuildStats;
use crate::index::embed::Embedder;
use crate::index::refresh::{self, Signature, Witness};
use crate::index::store::{self, INDEX_FILE, Manifest};
use crate::vault::{self, DiscoveredFile, WalkOptions};

/// The state file, in the index directory.
pub const FILE: &str = "freshness.json";

/// The default interval between passes when no file event arrives.
pub const DEFAULT_INTERVAL_SECS: u64 = 5;

// ───────────────────────────── the state file ───────────────────────────────

/// What the loop's last pass concluded, as recorded in the state file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopState {
    /// The last pass found the corpus matched the index.
    #[default]
    Idle,
    /// A pass is in flight, writing a new generation.
    Updating,
    /// The last pass failed. The last good generation is intact.
    Error,
}

impl LoopState {
    /// The word `janus_status` reports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Updating => "updating",
            Self::Error => "error",
        }
    }
}

/// The counts of one published pass, so a reader can tell a refresh from a
/// rebuild.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pass {
    /// Build passes that ran: one on a quiet corpus, more when the corpus
    /// changed while the build ran.
    pub passes: u32,
    /// Documents whose chunks were tokenized again.
    pub rebuilt: usize,
    /// Documents whose tokens were carried over from the previous generation.
    pub reused: usize,
    /// Chunks that went through the tokenizer.
    pub retokenized: usize,
    /// Chunks that went through the embedder.
    pub embedded: usize,
    /// Vector rows copied from the previous generation.
    pub reused_vectors: usize,
}

impl Pass {
    /// The pass's numbers, from the build that finished.
    fn of(passes: u32, stats: &BuildStats) -> Self {
        Self {
            passes,
            rebuilt: stats.rebuilt_documents,
            reused: stats.reused_documents,
            retokenized: stats.retokenized_chunks,
            embedded: stats.embedded_chunks,
            reused_vectors: stats.reused_vector_chunks,
        }
    }
}

/// The telemetry one loop keeps in [`FILE`].
///
/// Everything here is rebuildable cache: a state file the loop cannot write,
/// or one that no longer parses, changes nothing about the index. Every field
/// defaults, and a missing field means "unknown", never "zero".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// What the loop's last pass concluded.
    pub state: LoopState,
    /// Files that changed since the pass before the last, when the loop can
    /// say.
    pub pending: usize,
    /// The newest mtime the pass saw change, in RFC 3339.
    pub last_change_at: Option<String>,
    /// The day the loop last published a generation, in the injected clock's
    /// date form.
    pub last_update_at: Option<String>,
    /// What the last pass failed with, when the state is error.
    pub last_error: Option<String>,
    /// The counts of the last published pass.
    pub last_pass: Option<Pass>,
}

/// The state file, or `None` when it is absent or does not parse.
fn read_state(dir: &Path) -> Option<State> {
    let bytes = fs::read(dir.join(FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Writes the state file only when its content would change.
///
/// The byte comparison is what makes a no-op pass write nothing: a pass that
/// finds nothing to do leaves every file in the index directory untouched. A
/// write failure warns instead of erroring — the file is telemetry, and the
/// index is what matters.
fn persist(dir: &Path, state: &State) {
    let path = dir.join(FILE);
    let json = match serde_json::to_vec_pretty(state) {
        Ok(json) => json,
        Err(err) => {
            tracing::warn!("cannot encode {}: {err}", path.display());
            return;
        }
    };
    if fs::read(&path).map(|bytes| bytes == json).unwrap_or(false) {
        return;
    }
    if let Err(err) = fs::create_dir_all(dir) {
        tracing::warn!("cannot create {}: {err}", dir.display());
    }
    if let Err(err) = fs::write(&path, &json) {
        tracing::warn!("cannot write {}: {err}", path.display());
    }
}

// ───────────────────────────── the measurement ──────────────────────────────

/// One walked file, in the encoding the corpus signature digests.
///
/// The loop keeps the previous walk as facts in memory, so it can count what
/// changed without re-reading the corpus. The fields are the same ones the
/// digest hashes — path, size, mtime — so the count and the digest cannot
/// disagree about a change.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fact {
    rel_path: String,
    size: u64,
    tag: u8,
    secs: u64,
    nanos: u32,
}

impl Fact {
    /// The signature encoding of one walked file.
    fn of(file: &DiscoveredFile) -> Self {
        let (tag, secs, nanos) = refresh::encode_mtime(file.mtime);
        Self {
            rel_path: file.rel_path.clone(),
            size: file.size,
            tag,
            secs,
            nanos,
        }
    }

    /// The mtime of this fact, in RFC 3339, for the state file.
    fn time(&self) -> Option<String> {
        // Full signed nanoseconds since the epoch, the epoch side encoded
        // by `tag` so a pre-epoch mtime survives round-trips.
        let magnitude = i128::from(self.secs) * 1_000_000_000 + i128::from(self.nanos);
        let total = if self.tag == refresh::BEFORE_EPOCH {
            -magnitude
        } else {
            magnitude
        };
        // Normalize to seconds plus a non-negative remainder, the shape
        // `from_timestamp` takes.
        let mut secs = (total / 1_000_000_000) as i64;
        let mut nano = (total % 1_000_000_000) as i64;
        if nano < 0 {
            secs -= 1;
            nano += 1_000_000_000;
        }
        DateTime::from_timestamp(secs, nano as u32).map(|at| at.to_rfc3339())
    }
}

/// The entries of `current` that differ from `baseline`, by path, size or
/// mtime.
///
/// A rename reads as a deletion plus an addition: one path leaves and another
/// arrives. The output is sorted by `rel_path`, so two walks of one corpus
/// diff the same way on every machine.
fn changed(baseline: Option<&[Fact]>, current: &[Fact]) -> Vec<Fact> {
    let old: BTreeMap<&str, &Fact> = baseline
        .map(|baseline| {
            baseline
                .iter()
                .map(|fact| (fact.rel_path.as_str(), fact))
                .collect()
        })
        .unwrap_or_default();
    let present: BTreeSet<&str> = current.iter().map(|fact| fact.rel_path.as_str()).collect();
    let mut out = Vec::new();
    for fact in current {
        match old.get(fact.rel_path.as_str()) {
            // Edited in place.
            Some(previous) if **previous != *fact => out.push(fact.clone()),
            // Added since the previous walk.
            None => out.push(fact.clone()),
            // The path, size and mtime all agree.
            Some(_) => {}
        }
    }
    // Deleted: in the previous walk, gone from the corpus.
    for (_path, fact) in old {
        if !present.contains(fact.rel_path.as_str()) {
            out.push(fact.clone());
        }
    }
    out
}

// ───────────────────────────────── the loop ─────────────────────────────────

/// The embedder a pass embeds with, resolved from the config the pass just
/// read.
///
/// A model that appears or disappears between passes changes the next pass
/// rather than a stale one, and the embedder the pass resolves is the one the
/// manifest it publishes records.
pub type Factory = Box<dyn Fn(&Config) -> Option<Box<dyn Embedder>> + Send + Sync>;

/// The manifest as the loop reads it at the start of a pass.
enum ManifestRead {
    /// No build has run.
    None,
    /// The file exists but does not parse.
    Corrupt(String),
    /// The manifest, as published.
    Ok(Box<Manifest>),
}

/// Reads the manifest, distinguishing an absent one from a broken one.
fn read_manifest(dir: &Path) -> ManifestRead {
    let path = dir.join(store::MANIFEST_FILE);
    match fs::read(&path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => ManifestRead::None,
        Err(err) => ManifestRead::Corrupt(format!("{} is unreadable: {err}", path.display())),
        Ok(bytes) => match serde_json::from_slice::<Manifest>(&bytes) {
            Ok(manifest) => ManifestRead::Ok(Box::new(manifest)),
            Err(err) => ManifestRead::Corrupt(format!("{} does not parse: {err}", path.display())),
        },
    }
}

/// `mtime(index.bin)`, for the pre-M4D witness fallback.
fn index_mtime(dir: &Path) -> Option<SystemTime> {
    fs::metadata(dir.join(INDEX_FILE))
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// What a pass will do about a measured corpus.
enum Plan {
    /// A cold field moved — or no index exists — so only a full build cures it.
    Full(String),
    /// The corpus or config moved, so an incremental refresh cures it.
    Refresh(String),
}

impl Plan {
    fn full(&self) -> bool {
        matches!(self, Self::Full(_))
    }

    /// The word the receipt uses for why the pass ran.
    fn reason(&self) -> &str {
        match self {
            Self::Full(reason) => reason,
            Self::Refresh(reason) => reason,
        }
    }
}

/// The loop over one corpus: what a pass needs that the disk does not hold.
///
/// The config is deliberately *not* here: each pass re-reads `janus.toml`, so
/// an edit to `[freshness]`, `[paths]` or `[embedding]` applies on the next
/// pass without a restart. What is held is what a pass cannot re-derive: the
/// corpus root, the index directory, the embedder resolution, the clock, the
/// last walk — the diff's baseline — and the last state file, whose fields a
/// new state carries forward.
pub struct Loop {
    root: PathBuf,
    dir: PathBuf,
    factory: Factory,
    clock: Arc<dyn Clock>,
    last: Option<Vec<Fact>>,
    prev: Option<State>,
}

impl Loop {
    /// One loop over one corpus.
    #[must_use]
    pub fn new(root: PathBuf, dir: PathBuf, factory: Factory, clock: Arc<dyn Clock>) -> Self {
        Self {
            root,
            dir,
            factory,
            clock,
            last: None,
            prev: None,
        }
    }

    /// The embedder the given config resolves, for the pass that uses it.
    fn embedder(&self, config: &Config) -> Option<Box<dyn Embedder>> {
        (self.factory)(config)
    }

    /// One measure → decide → act cycle, and the unit the contract tests
    /// drive: no wall clock, no sleep, no filesystem notification.
    ///
    /// 1. Re-read the corpus config; `[freshness] enabled = false` ends the
    ///    pass here, without a write of any kind.
    /// 2. Walk the corpus and digest the signature — one metadata-only scan.
    /// 3. Decide: a missing manifest or a moved cold field is a full build;
    ///    a changed corpus or config is a refresh; nothing changed is nothing.
    /// 4. Act under the writer lock: a writer that published while the pass
    ///    waited is adopted instead of overwritten, and then the pass
    ///    builds and publishes. A failed pass never leaves a half index,
    ///    because publication happens only after the whole plan succeeds and
    ///    the previous generation stays readable in the meantime.
    ///
    /// # Errors
    ///
    /// A config, walk, lock or publication failure, once the state file
    /// records it.
    pub fn tick(&mut self) -> Result<TickOutcome, JanusError> {
        self.prev = read_state(&self.dir);
        let config = match Config::load(&self.root) {
            Ok(config) => config,
            Err(err) => {
                self.record_error(&err.to_string(), None, None);
                return Err(err);
            }
        };
        if !config.freshness.enabled {
            return Ok(TickOutcome::Disabled);
        }
        let walk = match vault::walk(&self.root, &config, WalkOptions::default()) {
            Ok(walk) => walk,
            Err(err) => {
                self.record_error(&err.to_string(), None, None);
                return Err(err);
            }
        };
        let facts: Vec<Fact> = walk.files.iter().map(Fact::of).collect();
        let digest = Signature::of(&walk.files).digest();
        let embedder = self.embedder(&config);
        let manifest = read_manifest(&self.dir);
        let plan = decide(
            &self.root,
            &manifest,
            &walk.files,
            &config,
            embedder.as_deref(),
            index_mtime(&self.dir),
        );
        let changed = changed(self.last.as_deref(), &facts);
        let last_change = changed.iter().filter_map(|fact| fact.time()).max();

        let Some(plan) = plan else {
            let prev = self.prev.clone().unwrap_or_default();
            persist(
                &self.dir,
                &State {
                    state: LoopState::Idle,
                    pending: 0,
                    last_change_at: prev.last_change_at,
                    last_update_at: prev.last_update_at,
                    last_error: None,
                    last_pass: prev.last_pass,
                },
            );
            self.last = Some(facts);
            return Ok(TickOutcome::Unchanged);
        };

        self.run_pass(&plan, &config, &digest, &facts, &changed, last_change, walk)
    }

    /// Records a failed pass in the state file.
    ///
    /// The index on disk is untouched — a pass that fails publishes nothing —
    /// and the state file says so, so a reader that asks "is this current?"
    /// hears about the failure instead of guessing.
    fn record_error(&mut self, reason: &str, pending: Option<usize>, last_change: Option<String>) {
        let prev = self.prev.clone().unwrap_or_default();
        persist(
            &self.dir,
            &State {
                state: LoopState::Error,
                pending: pending.unwrap_or(prev.pending),
                last_change_at: last_change.or(prev.last_change_at),
                last_update_at: prev.last_update_at,
                last_error: Some(reason.to_owned()),
                last_pass: prev.last_pass,
            },
        );
    }

    /// The pass: record the flight, take the lock, adopt or build, record the
    /// landing. The caller measured the work; this does it.
    #[allow(clippy::too_many_arguments)]
    fn run_pass(
        &mut self,
        plan: &Plan,
        config: &Config,
        digest: &str,
        facts: &[Fact],
        changed: &[Fact],
        last_change: Option<String>,
        walk: vault::WalkResult,
    ) -> Result<TickOutcome, JanusError> {
        let now = self.clock.today();
        let prev = self.prev.clone().unwrap_or_default();
        // `last_update_at` is cloned, because the pass writes it in three
        // places: the flight record, the adoption, and the landing.
        let prev_update = prev.last_update_at.clone();
        persist(
            &self.dir,
            &State {
                state: LoopState::Updating,
                pending: changed.len(),
                last_change_at: last_change.clone(),
                last_update_at: prev_update.clone(),
                last_error: None,
                last_pass: prev.last_pass,
            },
        );

        let lock = match store::Lock::acquire(&self.dir, store::LOCK_TIMEOUT) {
            Ok(lock) => lock,
            Err(err) => {
                self.record_error(&err.to_string(), Some(changed.len()), last_change);
                return Err(err);
            }
        };
        let embedder = self.embedder(config);
        let config_hash = config.config_hash();
        // A writer that published while this pass waited has the corpus this
        // pass walked: adopt its manifest instead of building again.
        if let ManifestRead::Ok(manifest) = read_manifest(&self.dir) {
            let adoptable = manifest.corpus_sig.as_deref() == Some(digest)
                && manifest.config_hash.as_deref() == Some(config_hash.as_str())
                && !store::Expected::new(&self.root, config, embedder.as_deref())
                    .check(&manifest)
                    .needs_full_build();
            if adoptable {
                self.last = Some(facts.to_vec());
                persist(
                    &self.dir,
                    &State {
                        state: LoopState::Idle,
                        pending: 0,
                        last_change_at: last_change,
                        last_update_at: prev_update,
                        last_error: None,
                        last_pass: prev.last_pass,
                    },
                );
                return Ok(TickOutcome::Unchanged);
            }
        }

        let basis = store::previous_snapshot(&self.dir);
        let rebuild = plan.full();
        let outcome = match store::build_until_stable(
            &self.dir,
            &self.root,
            config,
            embedder.as_deref(),
            now,
            walk,
            basis.as_ref(),
            &BTreeSet::new(),
            rebuild,
            None,
            &lock,
        ) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.record_error(&err.to_string(), Some(changed.len()), last_change);
                return Err(err);
            }
        };
        // The final walk is the pass's last view of the corpus: the next diff
        // starts from it, so a file that changed during the build is not lost.
        self.last = Some(outcome.final_walk.files.iter().map(Fact::of).collect());
        let stats = Pass::of(outcome.passes, &outcome.plan.stats);
        persist(
            &self.dir,
            &State {
                state: LoopState::Idle,
                pending: 0,
                last_change_at: last_change,
                last_update_at: Some(format!("{now}T00:00:00Z")),
                last_error: None,
                last_pass: Some(stats),
            },
        );
        drop(lock);
        Ok(TickOutcome::Updated {
            full: rebuild,
            reason: plan.reason().to_owned(),
            stats,
        })
    }
}

/// What one pass did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TickOutcome {
    /// `[freshness] enabled = false`: the pass did nothing and wrote nothing.
    Disabled,
    /// The corpus and the config match the manifest: no write of any kind.
    Unchanged,
    /// A pass published a generation.
    Updated {
        /// True when a cold field forced a full build instead of a refresh.
        full: bool,
        /// Why the pass ran, in the words the decision used.
        reason: String,
        /// The counts of the pass that finished.
        stats: Pass,
    },
}

/// Decides what a measured corpus needs.
///
/// The order is the one a read uses: a cold field is compared first, because
/// it invalidates the bytes, and only then does the witness decide whether
/// the corpus or the config moved. A moved root is a repair, not a refusal,
/// so a vault that was copied stays refreshable.
fn decide(
    root: &Path,
    manifest: &ManifestRead,
    files: &[DiscoveredFile],
    config: &Config,
    embedder: Option<&dyn Embedder>,
    index_mtime: Option<SystemTime>,
) -> Option<Plan> {
    let manifest = match manifest {
        ManifestRead::None => return Some(Plan::Full("no index".to_owned())),
        // A broken manifest is a repair, not a rebuild: the previous snapshot
        // still supplies the identity, and a refresh reuses what it can.
        ManifestRead::Corrupt(reason) => {
            return Some(Plan::Refresh(format!("index repaired: {reason}")));
        }
        ManifestRead::Ok(manifest) => manifest,
    };
    let check = store::Expected::new(root, config, embedder).check(manifest);
    if check.needs_full_build() {
        // Every check that needs a full build carries the reason it does.
        let mismatch = check.mismatch()?;
        return Some(Plan::Full(mismatch.to_string()));
    }
    let witness = Witness::of(files, manifest, index_mtime, Some(&config.config_hash()));
    if !witness.stale {
        return None;
    }
    let reason = if witness.corpus {
        if witness.config {
            "corpus and config changed"
        } else {
            "corpus changed"
        }
    } else {
        "config changed"
    };
    Some(Plan::Refresh(reason.to_owned()))
}

// ───────────────────────────── the status surface ───────────────────────────

/// What `janus_status` reports about the loop: its state, what it is waiting
/// on, and when it last moved.
///
/// The block is additive and always present in an answer: `off` when the
/// config disables the loop, one word and no numbers, while the `index`
/// staleness facts keep their shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    /// `off`, or the loop's state: `idle`, `updating` or `error`.
    #[serde(rename = "loop")]
    pub loop_state: &'static str,
    /// Files the loop saw change since its last pass, `None` when it has not
    /// measured yet.
    pub pending: Option<usize>,
    /// The newest change the loop saw, in RFC 3339.
    pub last_change_at: Option<String>,
    /// The day the loop last published a generation, in the clock's date form.
    pub last_update_at: Option<String>,
    /// The last pass's failure, present when the state is `error`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// The answer when the config disabled the loop: one word, no numbers.
fn off() -> Report {
    Report {
        loop_state: "off",
        pending: None,
        last_change_at: None,
        last_update_at: None,
        last_error: None,
    }
}

/// The loop's state, as of now, for the status surface.
///
/// A status call never builds and never takes the writer lock (M6-6), so this
/// is a plain read of the state file: an absent or unparseable file answers
/// `idle` and `None`, which is what "the loop has not measured yet" says.
#[must_use]
pub fn report(root: &Path, config: &Config) -> Report {
    if !config.freshness.enabled {
        return off();
    }
    let dir = config::resolve_index_dir(root, &config.index_dir);
    match read_state(&dir) {
        None => Report {
            loop_state: "idle",
            pending: None,
            last_change_at: None,
            last_update_at: None,
            last_error: None,
        },
        Some(state) => Report {
            loop_state: state.state.as_str(),
            pending: Some(state.pending),
            last_change_at: state.last_change_at,
            last_update_at: state.last_update_at,
            last_error: state.last_error,
        },
    }
}

/// Records a manual `janus index` build in the state file.
///
/// The file is the loop's telemetry, so a manual build that cures what the
/// loop failed on must not leave the loop reporting a failure it has fixed.
pub fn note_manual_build(dir: &Path, today: &NaiveDate, stats: &BuildStats, passes: u32) {
    persist(
        dir,
        &State {
            state: LoopState::Idle,
            pending: 0,
            // A manual build does not watch, so it cannot date the change.
            last_change_at: None,
            last_update_at: Some(format!("{today}T00:00:00Z")),
            last_error: None,
            last_pass: Some(Pass::of(passes, stats)),
        },
    );
}

// ─────────────────────────────── unit tests ─────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn file(rel_path: &str, size: u64) -> DiscoveredFile {
        DiscoveredFile {
            path: Path::new(rel_path).to_path_buf(),
            rel_path: rel_path.to_owned(),
            size,
            mtime: SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000),
        }
    }

    fn fact(rel_path: &str, size: u64) -> Fact {
        Fact {
            rel_path: rel_path.to_owned(),
            size,
            tag: refresh::AFTER_EPOCH,
            secs: 1_000_000,
            nanos: 0,
        }
    }

    #[test]
    fn the_diff_sees_an_edit_and_an_add_and_ignores_the_rest() {
        let baseline = vec![fact("a.md", 10), fact("b.md", 20), fact("c.md", 30)];
        let current = vec![
            file("a.md", 11).into_fact(),
            file("b.md", 20).into_fact(),
            file("c.md", 30).into_fact(),
            file("d.md", 40).into_fact(),
        ];

        let changed = changed(Some(&baseline), &current);
        let paths: Vec<&str> = changed.iter().map(|f| f.rel_path.as_str()).collect();
        assert_eq!(paths, vec!["a.md", "d.md"]);
    }

    #[test]
    fn the_diff_counts_a_rename_as_two() {
        let baseline = vec![fact("old.md", 10)];
        let current = vec![file("new.md", 10).into_fact()];

        let changed = changed(Some(&baseline), &current);
        assert_eq!(changed.len(), 2, "one path left and one arrived");
    }

    #[test]
    fn the_diff_counts_a_delete() {
        let baseline = vec![fact("a.md", 10), fact("b.md", 20)];
        let current = vec![file("a.md", 10).into_fact()];

        let changed = changed(Some(&baseline), &current);
        assert_eq!(changed.len(), 1, "b.md left");
        assert_eq!(changed[0].rel_path, "b.md");
    }

    #[test]
    fn an_absent_baseline_changes_everything() {
        let current = vec![fact("a.md", 1), fact("b.md", 2)];
        assert_eq!(changed(None, &current).len(), 2);
    }

    #[test]
    fn the_mtime_renders_before_and_after_the_epoch_apart() {
        let after =
            Fact::of(&file("a.md", 1).with_mtime(SystemTime::UNIX_EPOCH + Duration::from_secs(90)));
        let before =
            Fact::of(&file("a.md", 1).with_mtime(SystemTime::UNIX_EPOCH - Duration::from_secs(90)));

        assert_eq!(after.tag, refresh::AFTER_EPOCH);
        assert_eq!(before.tag, refresh::BEFORE_EPOCH);
        assert_eq!(after.time(), Some("1970-01-01T00:01:30+00:00".to_owned()));
        assert_eq!(before.time(), Some("1969-12-31T23:58:30+00:00".to_owned()));
    }

    impl DiscoveredFile {
        fn into_fact(self) -> Fact {
            Fact::of(&self)
        }

        fn with_mtime(mut self, mtime: SystemTime) -> Self {
            self.mtime = mtime;
            self
        }
    }

    #[test]
    fn the_state_file_round_trips_and_tolerates_a_foreign_field() {
        let dir = tempfile::tempdir().expect("a directory");
        let state = State {
            state: LoopState::Error,
            pending: 3,
            last_change_at: Some("1970-01-01T00:01:30Z".to_owned()),
            last_update_at: Some("2026-01-01T00:00:00Z".to_owned()),
            last_error: Some("boom".to_owned()),
            last_pass: None,
        };
        persist(dir.path(), &state);
        assert_eq!(read_state(dir.path()).as_ref(), Some(&state));

        // A newer file with a field this binary does not know must still read.
        let path = dir.path().join(FILE);
        let bytes = fs::read_to_string(&path).expect("read the state file");
        fs::write(
            &path,
            bytes.replace("\"pending\": 3", "\"pending\": 3, \"new_field\": 1"),
        )
        .expect("write the foreign field");
        let foreign = read_state(dir.path()).expect("a new field is tolerated");
        assert_eq!(foreign.pending, 3);
    }

    #[test]
    fn a_pass_that_writes_identical_content_writes_nothing() {
        let dir = tempfile::tempdir().expect("a directory");
        persist(dir.path(), &State::default());
        let path = dir.path().join(FILE);
        let before = fs::read(&path).expect("read the state file");
        let before_mtime = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .expect("an mtime");
        persist(dir.path(), &State::default());
        assert_eq!(fs::read(&path).expect("read again"), before);
        let after_mtime = fs::metadata(&path)
            .and_then(|metadata| metadata.modified())
            .expect("an mtime");
        assert_eq!(before_mtime, after_mtime, "a no-op pass writes nothing");
    }

    #[test]
    fn report_reads_the_file_and_off_reads_only_the_config() {
        let dir = tempfile::tempdir().expect("a directory");
        let root = dir.path();
        let config_path = root.join(config::CONFIG_FILE);
        fs::write(
            &config_path,
            "index_dir = \".janus\"\ncorpus_id = \"fresh\"\n\n[freshness]\nenabled = true\n",
        )
        .expect("write the config");
        let config = Config::load(root).expect("the config parses");

        let off = Config::from_toml(
            "index_dir = \".janus\"\ncorpus_id = \"fresh\"\n\n[freshness]\nenabled = false\n",
            &config_path,
        )
        .expect("the config parses");
        assert_eq!(report(root, &off).loop_state, "off");
        assert_eq!(report(root, &off).pending, None);

        let absent = report(root, &config);
        assert_eq!(absent.loop_state, "idle");
        assert_eq!(absent.pending, None);

        persist(
            &config::resolve_index_dir(root, &config.index_dir),
            &State {
                state: LoopState::Updating,
                pending: 2,
                ..State::default()
            },
        );
        let live = report(root, &config);
        assert_eq!(live.loop_state, "updating");
        assert_eq!(live.pending, Some(2));
    }

    // ─────────────────────────── the behavior contract ──────────────────────

    use crate::clock::FixedClock;

    fn scratch_corpus(name: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::Builder::new()
            .prefix(name)
            .tempdir()
            .expect("a scratch directory");
        let root = dir.path().to_path_buf();
        fs::write(
            root.join(config::CONFIG_FILE),
            "corpus_id = \"freshness-contract\"\n\n[freshness]\nenabled = true\ninterval = 5\n",
        )
        .expect("write the config");
        (dir, root)
    }

    fn write_document(root: &Path, name: &str, body: &str) {
        fs::write(root.join(name), body).expect("write a document");
    }

    /// One full build under a fresh lock, the same path the command takes.
    fn build_index(root: &Path, config: &Config, clock: &FixedClock) {
        let dir = config::resolve_index_dir(root, &config.index_dir);
        let walk = vault::walk(root, config, WalkOptions::default()).expect("a walk");
        let lock = store::Lock::acquire(&dir, store::LOCK_TIMEOUT).expect("a lock");
        let outcome = store::build_until_stable(
            &dir,
            root,
            config,
            None,
            clock.today(),
            walk,
            None,
            &BTreeSet::new(),
            false,
            None,
            &lock,
        )
        .expect("a build");
        drop(outcome);
        drop(lock);
    }

    fn a_loop(root: &Path, dir: &Path) -> Loop {
        Loop::new(
            root.to_path_buf(),
            dir.to_path_buf(),
            Box::new(|_config: &Config| None),
            Arc::new(FixedClock(
                NaiveDate::from_ymd_opt(2026, 1, 1).expect("a date"),
            )),
        )
    }

    fn index_bytes(index_dir: &Path) -> (Vec<u8>, Vec<u8>) {
        let manifest = fs::read(index_dir.join(store::MANIFEST_FILE)).expect("the manifest");
        let index = fs::read(index_dir.join(store::INDEX_FILE)).expect("the index");
        (manifest, index)
    }

    #[test]
    fn a_change_while_idle_is_seen_by_the_next_tick() {
        let (_dir, root) = scratch_corpus("contract_change");
        let config = Config::load(&root).expect("a config");
        write_document(&root, "rule.md", "# rule\nfirst version\n");
        let index_dir = config::resolve_index_dir(&root, &config.index_dir);
        build_index(
            &root,
            &config,
            &FixedClock(NaiveDate::from_ymd_opt(2026, 1, 1).expect("a date")),
        );

        let mut loop_ = a_loop(&root, &index_dir);
        assert!(
            matches!(loop_.tick().expect("tick"), TickOutcome::Unchanged),
            "a corpus that matches its index is unchanged"
        );

        write_document(
            &root,
            "rule.md",
            "# rule\nsecond version, and a different length\n",
        );
        let outcome = loop_.tick().expect("tick");
        assert!(
            matches!(outcome, TickOutcome::Updated { full: false, .. }),
            "the edit is a refresh, not a rebuild: {outcome:?}"
        );
    }

    #[test]
    fn a_burst_of_changes_is_one_pass() {
        let (_dir, root) = scratch_corpus("contract_burst");
        let config = Config::load(&root).expect("a config");
        for n in 0..5 {
            write_document(
                &root,
                &format!("doc{n}.md"),
                &format!("# doc {n}\noriginal body\n"),
            );
        }
        let index_dir = config::resolve_index_dir(&root, &config.index_dir);
        build_index(
            &root,
            &config,
            &FixedClock(NaiveDate::from_ymd_opt(2026, 1, 1).expect("a date")),
        );

        let mut loop_ = a_loop(&root, &index_dir);
        assert!(matches!(
            loop_.tick().expect("tick"),
            TickOutcome::Unchanged
        ));
        for n in 0..5 {
            write_document(
                &root,
                &format!("doc{n}.md"),
                &format!("# doc {n}\nchanged body, longer now\n"),
            );
        }
        match loop_.tick().expect("five changes, one pass") {
            TickOutcome::Updated { full, stats, .. } => {
                assert!(!full, "a moved corpus is a refresh");
                assert_eq!(stats.rebuilt, 5, "one pass rebuilds all five documents");
            }
            other => panic!("five changes are one pass, got {other:?}"),
        }
        let state = read_state(&index_dir).expect("the state file");
        assert_eq!(state.state, LoopState::Idle);
        assert_eq!(state.pending, 0);
        assert!(state.last_update_at.is_some());
    }

    #[test]
    fn a_failed_pass_keeps_the_last_good_index_and_reports_the_error() {
        let (_dir, root) = scratch_corpus("contract_failure");
        let config = Config::load(&root).expect("a config");
        write_document(&root, "rule.md", "# rule\nfirst version\n");
        let index_dir = config::resolve_index_dir(&root, &config.index_dir);
        build_index(
            &root,
            &config,
            &FixedClock(NaiveDate::from_ymd_opt(2026, 1, 1).expect("a date")),
        );
        let (manifest, index) = index_bytes(&index_dir);

        // A config the loader refuses is the failure: the pass must stop.
        let config_path = root.join(config::CONFIG_FILE);
        fs::write(&config_path, "corpus_id = \"").expect("corrupt the config");

        let mut loop_ = a_loop(&root, &index_dir);
        loop_.tick().expect_err("a broken config fails the pass");
        let state = read_state(&index_dir).expect("the state file records the failure");
        assert_eq!(state.state, LoopState::Error);
        assert!(state.last_error.is_some(), "the failure is reported");
        assert_eq!(
            index_bytes(&index_dir).0,
            manifest,
            "the manifest is untouched"
        );
        assert_eq!(index_bytes(&index_dir).1, index, "the index is untouched");

        // A repair heals it: the next pass is a quiet one and clears the error.
        fs::write(
            &config_path,
            "corpus_id = \"freshness-contract\"\n\n[freshness]\nenabled = true\ninterval = 5\n",
        )
        .expect("repair the config");
        assert!(matches!(
            loop_.tick().expect("tick"),
            TickOutcome::Unchanged
        ));
        let state = read_state(&index_dir).expect("the state file");
        assert_eq!(state.state, LoopState::Idle);
        assert_eq!(state.last_error, None);
    }

    #[test]
    fn a_no_op_tick_writes_nothing() {
        let (_dir, root) = scratch_corpus("contract_noop");
        let config = Config::load(&root).expect("a config");
        write_document(&root, "rule.md", "# rule\nfirst version\n");
        let index_dir = config::resolve_index_dir(&root, &config.index_dir);
        build_index(
            &root,
            &config,
            &FixedClock(NaiveDate::from_ymd_opt(2026, 1, 1).expect("a date")),
        );

        let mut loop_ = a_loop(&root, &index_dir);
        loop_.tick().expect("the first tick records the baseline");
        let state_bytes = fs::read(index_dir.join(FILE)).expect("the state file");
        let (manifest, index) = index_bytes(&index_dir);

        assert!(matches!(
            loop_.tick().expect("tick"),
            TickOutcome::Unchanged
        ));
        assert_eq!(
            fs::read(index_dir.join(FILE)).expect("the state file"),
            state_bytes,
            "a no-op tick rewrites nothing"
        );
        assert_eq!(index_bytes(&index_dir).0, manifest);
        assert_eq!(index_bytes(&index_dir).1, index);
    }

    #[test]
    fn a_cold_field_forces_a_full_build() {
        let (_dir, root) = scratch_corpus("contract_cold");
        let config = Config::load(&root).expect("a config");
        write_document(&root, "rule.md", "# rule\nfirst version\n");
        let index_dir = config::resolve_index_dir(&root, &config.index_dir);
        build_index(
            &root,
            &config,
            &FixedClock(NaiveDate::from_ymd_opt(2026, 1, 1).expect("a date")),
        );

        let mut loop_ = a_loop(&root, &index_dir);
        assert!(matches!(
            loop_.tick().expect("tick"),
            TickOutcome::Unchanged
        ));

        // The corpus moves and a cold field moves with the config.
        write_document(
            &root,
            "rule.md",
            "# rule\nsecond version, and a different length\n",
        );
        fs::write(
            root.join(config::CONFIG_FILE),
            "corpus_id = \"renamed\"\n\n[freshness]\nenabled = true\ninterval = 5\n",
        )
        .expect("move a cold field");

        let outcome = loop_.tick().expect("tick");
        assert!(
            matches!(outcome, TickOutcome::Updated { full: true, .. }),
            "a moved cold field invalidates the stored bytes: {outcome:?}"
        );
    }
}
