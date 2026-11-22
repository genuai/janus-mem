//! The freshness state, and the instrument that can see it (R4).
//!
//! One file in the index directory, `.janus/freshness.json`, carries what the
//! freshness loop concludes: the loop's state (idle, updating or error), how
//! many files changed, when the newest change was, and when the index was
//! last updated. `janus_status` reports that file, and `index.stale` stays
//! the floor beneath it: freshness is a computed fact, not a rumor.
//!
//! The file is telemetry, and every rule in this module follows from that.
//! A file the writer cannot write, or one that no longer parses, changes
//! nothing about the index. A record that is unchanged is not rewritten.
//! And a manual `janus index` records itself, so a build that cures what the
//! loop last failed on leaves no stale error behind.

use std::fs;
use std::path::Path;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::config::{self, Config};
use crate::index::build::BuildStats;

/// The state file, in the index directory.
pub const FILE: &str = "freshness.json";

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
}
