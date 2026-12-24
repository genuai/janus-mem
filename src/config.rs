//! Corpus config: `<root>/janus.toml` (SPEC §6.1, §6.6.1, §6.12, §16.1).
//!
//! # Two representations, on purpose
//!
//! `RawConfig` mirrors the TOML file one-for-one: every field is optional and
//! every key the user might omit has a serde default. It is a *faithful record
//! of what the file said*, and it is private.
//!
//! [`Config`] is what the rest of the engine consumes: aliases resolved into
//! fixed lists, authority weights merged over the built-in defaults, glob
//! patterns compiled once at load, and type resolution ready to run per
//! document. Turning one into the other is `parse, don't validate`: after
//! construction a `Config` cannot contain an uncompilable glob or an
//! unresolvable alias list, so no later code needs to re-check.
//!
//! # Merge rule
//!
//! Maps merge over the built-in defaults; lists replace them.
//!
//! * `[types]`, `[authority]`, `[decay.by_type]` — merged, so overriding one
//!   weight does not silently drop the other six.
//! * `[frontmatter]`, `[paths]`, `[index] exclude`, `[decay] timeless_types` —
//!   replaced, so a user can genuinely *remove* a default (`timeless_types =
//!   ["principle"]` stops treating decisions as timeless).
//!
//! # Never fatal
//!
//! Unknown keys are tolerated (forward compatibility), and questionable values
//! produce [`ConfigWarning`]s rather than errors. Refusing to start on a
//! slightly odd config would be a worse failure mode than starting and saying
//! what looked wrong.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use globset::{Glob, GlobMatcher, GlobSet, GlobSetBuilder};
use serde::Deserialize;

use crate::document::Status;
use crate::error::JanusError;
use crate::score::{Aggregate, DEFAULT_COVERAGE_WEIGHT, DEFAULT_TOP_WEIGHT};

/// The corpus config's filename, at the corpus root (§6.1).
pub const CONFIG_FILE: &str = "janus.toml";

/// The directory `.janus/` — index sidecar, always excluded (§8.6 rule 1).
pub const JANUS_DIR: &str = ".janus";

/// Directories the walk never descends into, whatever the config says.
///
/// `.janus/` and `.git/` are deliberately *not* configurable: an index that
/// indexes itself, or a walk that reads git's object database, is never what
/// anyone meant (§6.1, §8.6 rule 1).
///
/// The list is deliberately short, and every entry has to earn its place on two
/// counts:
///
/// 1. **Non-dot.** Anything dot-prefixed (`.venv`, `.next`, `.tox`,
///    `.mypy_cache`, `.gradle`, …) is already pruned by the hidden-file rule.
///    Listing it here would be redundant and, worse, misleading: it would look
///    like this table is what protects it.
/// 2. **Never a plausible home for a Markdown document.** `dist/`, `build/` and
///    `vendor/` are *not* listed even though they are usually generated, because
///    a vault may legitimately keep notes there and silently hiding a document is
///    a worse failure than walking a directory. Those belong in `[index]
///    exclude`, where the vault owner can see and change them (§6.1).
///
/// The remaining entries are tool caches that by construction hold no Markdown,
/// and that can be large enough to dominate a walk.
pub const ALWAYS_EXCLUDED_DIRS: [&str; 9] = [
    JANUS_DIR,
    ".git",
    // Rust build output.
    "target",
    // JavaScript dependencies: the single largest directory in most trees.
    "node_modules",
    // Obsidian's own configuration and plugin cache.
    ".obsidian",
    // Python bytecode. Non-dot, so the hidden rule does not cover it, and it
    // commonly holds thousands of small files in a tree that also holds notes.
    "__pycache__",
    // A virtualenv created without the leading dot.
    "venv",
    // Windows system directories. Not dot-prefixed, and reading them fails with
    // permission errors that would otherwise be reported as scan noise (§8.7).
    "System Volume Information",
    "$RECYCLE.BIN",
];

/// The two directories that are forbidden rather than merely ignored.
///
/// `.janus/` is janus-mem's own sidecar and `.git/` belongs to git; neither may
/// ever be read as vault content or written to (§8.6 rule 1). The difference
/// from [`ALWAYS_EXCLUDED_DIRS`] is severity: touching these is a refusal
/// (exit 4), not a skip.
pub const FORBIDDEN_DIRS: [&str; 2] = [JANUS_DIR, ".git"];

/// Authority applied to a type that is not in the registry (§6.6.1).
///
/// `1.00` is neutral, not fail-low. A new vault is made of unlisted words, so
/// an unlisted type is evidence of a new vocabulary, not of low authority.
pub const UNKNOWN_TYPE_AUTHORITY: f64 = 1.0;

/// The shipped example config, written by `janus init` and shipped at the repo
/// root (§8.1).
const DEFAULT_CONFIG: &str = include_str!("../janus.toml");

/// Default number of days at which relevance halves for decaying types (§16.1).
const DEFAULT_HALF_LIFE_DAYS: f64 = 180.0;

/// Default age, in days, that `[decay] undated = "age"` gives an undated
/// document (§16.1, R2b-6).
const DEFAULT_UNDATED_AGE_DAYS: f64 = 365.0;

/// Default semantic weight for hybrid scoring (§7.2, §3.3, V-27).
///
/// 0.5, not the plan's 0.65: the P5 α sweep measured one top-1 result broken by
/// the semantic term at 0.65 and none at 0.5, with the same `nDCG@10`
/// (`docs/m4-breakdown.md` §14). One line, no code change.
const DEFAULT_ALPHA: f64 = 0.5;

/// Default seconds between freshness passes when no file event arrives (R4).
const DEFAULT_FRESHNESS_INTERVAL_SECS: u64 = 5;

/// Largest `interval` the `[freshness]` resolver accepts, in seconds: one day.
///
/// A larger value parses, but it can only mean "poll rarely", and a value that
/// large is a typo on its face: no corpus waits a day for a pass it could run
/// in a tick.
const MAX_FRESHNESS_INTERVAL_SECS: f64 = 86_400.0;

/// Default weight of the title boost in `relevance` (§7.2, M4C §3.1).
///
/// `0.0` disables the boost and reproduces the pre-boost ranking. It is the
/// shipped default because the 2026-11-28 reach run on a real vault measured the
/// boost as a net loss: at `1.0` the 18-row bank read 17 of 18 in
/// corpus-vocabulary phrasing, at `0.0` 18 of 18, with no row worse and three
/// rows better (L5, L9, L12). The boost reads the title string, so a document
/// titled with a date can earn nothing while a digest whose title restates the
/// query earns up to 2.0.
///
/// A corpus of descriptively titled documents may still want `1.0`: the title
/// then carries vocabulary the body may not repeat. That is a per-corpus
/// decision, not a default (`docs/corpus-config.md` §3).
const DEFAULT_TITLE_BOOST: f64 = 0.0;

/// Default BM25 length normalization (v2 §4, §3.3).
///
/// Exposed as `[scoring] bm25_b` because the length wall (a 20-word rule inside a
/// 6,000-word journal) cannot be measured without it. The shipped value is
/// unchanged: the nine-cell sweep on the reference vault picked nothing (v2 §4).
const DEFAULT_BM25_B: f64 = 0.75;

/// Default BM25 term-frequency saturation (v2 §4, §3.3). The shipped value is
/// unchanged for the same reason as [`DEFAULT_BM25_B`].
const DEFAULT_BM25_K1: f64 = 1.2;

/// Upper bound on `[scoring] bm25_k1`. Past 3 a single repeated term dominates
/// every other signal, which is not a ranking a corpus can want.
const MAX_BM25_K1: f64 = 3.0;

/// Default number of documents the strict query must return (§7.2, R3-2).
const DEFAULT_MIN_RESULTS: usize = 3;

/// Tag that opens the bytes [`Config::config_hash`] hashes.
///
/// A new tag means a new encoding, so every index built under the old one is
/// stale once. That is the wanted outcome: the same config must never hash two
/// ways across binaries.
const CONFIG_HASH_TAG: &str = "janus-mem config hash v1";

/// Upper bound on alias-chain length. A vault with a 16-deep alias chain is not
/// expressing vocabulary, it is expressing a bug; the cap turns a potential
/// infinite loop into a deterministic fallback.
const MAX_ALIAS_HOPS: usize = 16;

// ───────────────────────────── resolved config ─────────────────────────────

/// What a read does when the corpus changed after the build (M4D §3.3, D-4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Refresh {
    /// Refresh the index when the corpus changed. The default.
    #[default]
    Auto,
    /// Never refresh because the corpus changed. A command must do it.
    Manual,
}

/// The `[freshness]` section: the control loop that keeps the index current
/// (R4, SPEC §8.4, §16.1).
///
/// Off by default: a read and `janus index` already keep an index current on
/// demand, and a watcher nobody asked for is a surprise. A corpus that wants
/// the index always current sets `enabled = true`, and then `janus watch` runs
/// the loop as a command and `janus mcp` runs it in a background thread. The
/// section is read per call, so it is not part of [`Config::config_hash`]: a
/// flip of the switch changes what runs, not what the index stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FreshnessConfig {
    /// Run the freshness loop.
    pub enabled: bool,
    /// Seconds between passes when no file event arrives.
    pub interval_secs: u64,
}

impl Default for FreshnessConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_secs: DEFAULT_FRESHNESS_INTERVAL_SECS,
        }
    }
}

/// A fully resolved corpus config. Cheap to read, expensive to build — build
/// once per process (§8.4).
#[derive(Debug, Clone)]
pub struct Config {
    /// Declared, stable corpus identity (§6.11). Never derived from a path.
    pub corpus_id: String,
    /// Index location, relative to the corpus root unless absolute.
    pub index_dir: PathBuf,
    /// What a read does when the corpus changed after the build (M4D §3.3).
    pub refresh: Refresh,
    /// Fallbacks applied when frontmatter declares nothing (§6.3).
    pub defaults: Defaults,
    /// Decay parameters (§6.6).
    pub decay: DecayConfig,
    /// Chunking parameters, consumed in M2 (§6.5).
    pub chunking: ChunkingConfig,
    /// Scoring parameters, consumed at query time (§7.2).
    pub scoring: ScoringConfig,
    /// Query matching parameters, read at query time (§7.2, R3-2).
    pub search: SearchConfig,
    /// Embedding parameters, consumed in M4.
    pub embedding: EmbeddingConfig,
    /// Link resolution parameters, consumed in M5.
    pub links: LinksConfig,
    /// MCP-server parameters, consumed in M6.
    pub mcp: McpConfig,
    /// Freshness-loop parameters, consumed by `janus watch` and the `janus mcp`
    /// background loop (R4).
    pub freshness: FreshnessConfig,
    /// Write policy, enforced by the writer (the 2026-11-21 decision).
    pub write: WriteConfig,
    /// Relation alias → canonical verb, merged over the shipped eight
    /// (`relations::default_aliases`). The vocabulary is closed: an alias may
    /// add a spelling, never a verb (§8.9).
    pub relations: BTreeMap<String, String>,
    /// Doc shapes declared in `[[shapes]]` (R26): date and field-presence
    /// constraints per target type. Read per call by `janus doctor` only;
    /// never part of the index or [`Config::config_hash`].
    pub shapes: Vec<Shape>,
    /// Everything odd but survivable about the file itself.
    pub warnings: Vec<ConfigWarning>,
    /// Frontmatter key aliases, indexed by [`Field`].
    aliases: Aliases,
    /// Alias → canonical type (§6.6.1). Merged over the defaults.
    types: BTreeMap<String, String>,
    /// Canonical type → authority weight. Merged over the defaults.
    authority: BTreeMap<String, f64>,
    /// Path hints, most specific first (§6.3, D33).
    path_hints: Vec<PathHint>,
    /// Exclusion globs against the vault-relative path (§6.1).
    excludes: GlobSet,
    /// Directories this walk must not enter, and the corpus that owns each one.
    /// A workspace derives them from its own corpus roots (§6.11, M6b-26).
    pruned: Vec<Prune>,
}

/// A directory a walk must not enter, and the corpus that owns it (§6.11).
///
/// A workspace derives one of these for every corpus root that lies inside
/// another corpus root, so the parent walks the tree once, as its owner does
/// (M6b-26). It is never written to a corpus's `janus.toml`: one corpus can be
/// primary in one workspace and archived in another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prune {
    /// The directory, vault-relative and `/`-separated.
    pub prefix: String,
    /// The id of the corpus that owns the tree, for the message a read gives.
    pub owner: String,
}

impl Prune {
    /// Whether `rel_path` is the pruned directory or lies below it.
    #[must_use]
    pub fn holds(&self, rel_path: &str) -> bool {
        rel_path == self.prefix
            || rel_path
                .strip_prefix(self.prefix.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    }
}

impl Config {
    /// Loads and resolves `<root>/janus.toml`.
    ///
    /// # Errors
    ///
    /// [`JanusError::ConfigMissing`] when the file is absent — config is
    /// required, because guessing a vault's conventions would silently misread
    /// the whole corpus (D47). [`JanusError::ConfigRead`] for IO or non-UTF-8,
    /// [`JanusError::ConfigParse`] for invalid TOML.
    pub fn load(root: &Path) -> Result<Self, JanusError> {
        let path = root.join(CONFIG_FILE);

        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Err(JanusError::ConfigMissing { path });
            }
            Err(source) => {
                return Err(JanusError::ConfigRead { path, source });
            }
        };

        let text = String::from_utf8(bytes).map_err(|err| JanusError::ConfigRead {
            path: path.clone(),
            source: io::Error::new(io::ErrorKind::InvalidData, err),
        })?;

        Self::from_toml(&text, &path)
    }

    /// Resolves config text.
    ///
    /// `origin` is used only to make error messages point somewhere useful, so
    /// tests can pass an inline name instead of creating files.
    ///
    /// # Errors
    ///
    /// [`JanusError::ConfigParse`] when the text is not valid TOML or a known
    /// key has the wrong type. Unknown keys are never an error.
    pub fn from_toml(text: &str, origin: &Path) -> Result<Self, JanusError> {
        let raw: RawConfig =
            toml::from_str(strip_bom(text)).map_err(|source| JanusError::ConfigParse {
                path: origin.to_path_buf(),
                source,
            })?;

        Ok(Self::from_raw(raw))
    }

    /// The config `janus init` writes, parsed — a useful self-check that the
    /// shipped example stays valid.
    ///
    /// # Errors
    ///
    /// Only if the compiled-in example is broken, which a test asserts.
    pub fn shipped_example() -> Result<Self, JanusError> {
        Self::from_toml(DEFAULT_CONFIG, Path::new("<shipped janus.toml>"))
    }

    /// The aliases configured for one frontmatter field, in match order.
    #[must_use]
    pub fn aliases(&self, field: Field) -> &[String] {
        self.aliases.get(field)
    }

    /// The field a frontmatter key belongs to, or `None` for a key the config
    /// does not interpret.
    ///
    /// The reverse of [`Config::aliases`]: the first field whose alias list holds
    /// `key`. A key outside every list belongs to the caller, and the writer
    /// stores it as the caller wrote it.
    #[must_use]
    pub fn field_of(&self, key: &str) -> Option<Field> {
        Field::ALL
            .into_iter()
            .find(|field| self.aliases(*field).iter().any(|alias| alias == key))
    }

    /// The alias → canonical type map, for inspection and tests.
    #[must_use]
    pub fn type_aliases(&self) -> &BTreeMap<String, String> {
        &self.types
    }

    /// The canonical type → authority map, for inspection and tests.
    #[must_use]
    pub fn authority_weights(&self) -> &BTreeMap<String, f64> {
        &self.authority
    }

    /// Resolves a declared type name to its canonical name and behaviour.
    ///
    /// Follows alias chains (`adr → decision`), and treats anything unlisted as
    /// a legitimate new type with the fallback weight — types are an open
    /// registry, so an unknown name is information, not an error (§6.6.1).
    ///
    /// Returns [`Cow::Borrowed`] in both branches: the canonical name is
    /// borrowed from the config, the unknown name straight from the caller's
    /// string. Per-document resolution therefore allocates nothing.
    #[must_use]
    pub fn resolve_type<'a>(&'a self, declared: &'a str) -> ResolvedType<'a> {
        let mut name: &'a str = declared.trim();

        let mut seen: [&'a str; MAX_ALIAS_HOPS] = [""; MAX_ALIAS_HOPS];
        seen[0] = name;
        let mut hops = 1;
        while let Some(canonical) = self.types.get(name) {
            if hops == MAX_ALIAS_HOPS || seen[..hops].contains(&canonical.as_str()) {
                // A cycle or an absurd chain. `from_raw` already reported it;
                // stop here with whatever name we reached.
                break;
            }
            name = canonical.as_str();
            seen[hops] = name;
            hops += 1;
        }

        let known = self.authority.contains_key(name);
        let authority = self
            .authority
            .get(name)
            .copied()
            .unwrap_or(UNKNOWN_TYPE_AUTHORITY);

        ResolvedType {
            name: Cow::Borrowed(name),
            spec: TypeSpec {
                authority,
                timeless: self.decay.timeless_types.contains(name),
                half_life_days: self.decay.half_life_for(name),
            },
            known,
        }
    }

    /// Resolves the configured default type, used when frontmatter is silent.
    #[must_use]
    pub fn default_type(&self) -> ResolvedType<'_> {
        self.resolve_type(&self.defaults.type_name)
    }

    /// The type implied by a document's location, if any.
    ///
    /// Consulted only when frontmatter declares no type (§6.3). Most specific
    /// pattern wins, so a nested hint can refine a broader one.
    #[must_use]
    pub fn path_type_hint(&self, rel_path: &str) -> Option<&str> {
        self.path_hints
            .iter()
            .find(|hint| hint.matches(rel_path))
            .map(|hint| hint.type_name.as_str())
    }

    /// blake3 of the config sections whose values the index caches (M7-1).
    ///
    /// The four sections are `[frontmatter]`, `[defaults]`, `[types]` and
    /// `[paths]`. They decide the type, the status and the dates a build stores
    /// per document, so a change here makes the index stale.
    ///
    /// Every other section is outside the hash on purpose: `[authority]`,
    /// `[decay]`, `[scoring]` and `[links]` are read per call, `[chunking]` has
    /// its own fingerprint in the manifest, and `[index] exclude` changes the
    /// admitted set, which the corpus signature already covers.
    ///
    /// The bytes are built in a fixed order, so two runs over the same config
    /// agree. A comment, a blank line or a reordered key changes nothing,
    /// because this hashes the resolved values and not the file.
    #[must_use]
    pub fn config_hash(&self) -> String {
        let mut bytes = Vec::new();
        push_str(&mut bytes, CONFIG_HASH_TAG);
        // `[frontmatter]`: one list per field, in `Field::ALL` order. The count
        // comes first, so two lists cannot encode as one.
        for field in Field::ALL {
            push_str(&mut bytes, field.as_str());
            let aliases = self.aliases.get(field);
            push_count(&mut bytes, aliases.len());
            for alias in aliases {
                push_str(&mut bytes, alias);
            }
        }
        // `[defaults]`.
        push_str(&mut bytes, &self.defaults.type_name);
        push_str(&mut bytes, self.defaults.status.as_str());
        // `[types]`: alias → canonical. A `BTreeMap`, so the order is the key
        // order and never the insertion order.
        push_count(&mut bytes, self.types.len());
        for (alias, name) in &self.types {
            push_str(&mut bytes, alias);
            push_str(&mut bytes, name);
        }
        // `[paths]`, most specific first: the order decides which hint wins.
        push_count(&mut bytes, self.path_hints.len());
        for hint in &self.path_hints {
            push_str(&mut bytes, &hint.pattern);
            push_str(&mut bytes, &hint.type_name);
        }
        blake3::hash(&bytes).to_hex().to_string()
    }

    /// Whether `[index] exclude` or the workspace's prune hides this
    /// vault-relative path.
    ///
    /// `rel_path` must use `/` separators (§8.7). Always-excluded directories
    /// are handled separately by [`is_always_excluded_dir`], because they are
    /// pruned during the walk rather than tested per file.
    #[must_use]
    pub fn is_excluded(&self, rel_path: &str) -> bool {
        self.excludes.is_match(rel_path) || self.prune_owner(rel_path).is_some()
    }

    /// Adds a directory this walk must not enter (§6.11, M6b-26).
    ///
    /// The caller derives it from a workspace, never from this corpus's file: a
    /// corpus is reusable across workspaces with different roles.
    pub fn prune_tree(&mut self, prune: Prune) {
        if !prune.prefix.is_empty() && !self.pruned.contains(&prune) {
            self.pruned.push(prune);
        }
    }

    /// The corpus that owns the pruned tree holding `rel_path`, if one does.
    #[must_use]
    pub fn prune_owner(&self, rel_path: &str) -> Option<&str> {
        self.pruned
            .iter()
            .find(|prune| prune.holds(rel_path))
            .map(|prune| prune.owner.as_str())
    }

    /// Whether a write may store a value under `key` (§9.3, the 2026-11-21
    /// decision).
    ///
    /// No allowlist: every key is writable, as before the key existed. With a
    /// list, a key passes on its own spelling, or through the field its alias
    /// resolves to: a vault whose `[frontmatter]` maps `state` to the status
    /// field writes `state` under an allowlist that lists `status`, exactly as
    /// the value check treats the same alias (M7b-7).
    #[must_use]
    pub fn write_allows(&self, key: &str) -> bool {
        let Some(allow) = &self.write.allow else {
            return true;
        };
        allow.contains(key)
            || self
                .field_of(key)
                .is_some_and(|field| allow.contains(field.as_str()))
    }

    /// Whether the document at this vault-relative path may not change (§9.3).
    ///
    /// `rel_path` uses `/` separators. A prefix matches its own directory and
    /// everything below it on whole-segment boundaries, so `journals` covers
    /// `journals/2026-11-21.md` but not `journals-notes/x.md`.
    #[must_use]
    pub fn write_append_only(&self, rel_path: &str) -> bool {
        self.write
            .append_only
            .iter()
            .any(|prefix| path_is_under(rel_path, prefix))
    }

    /// Builds the resolved config from the parsed file.
    fn from_raw(raw: RawConfig) -> Self {
        let mut warnings = Vec::new();

        let corpus_id = raw.corpus_id.unwrap_or_else(default_corpus_id);
        validate_corpus_id(&corpus_id, &mut warnings);

        let index_dir = PathBuf::from(
            raw.index_dir
                .filter(|dir| !dir.trim().is_empty())
                .unwrap_or_else(|| JANUS_DIR.to_owned()),
        );

        let aliases = Aliases::resolve(&raw.frontmatter);

        let mut relations = crate::relations::default_aliases();
        for (alias, canonical) in raw.relations {
            let canonical = canonical.trim().to_ascii_lowercase();
            if !crate::relations::VERBS.contains(&canonical.as_str()) {
                warnings.push(ConfigWarning::UnknownRelationVerb {
                    alias: alias.clone(),
                    canonical,
                });
                continue;
            }
            relations.insert(alias.trim().to_ascii_lowercase(), canonical);
        }

        let defaults = Defaults {
            type_name: raw
                .defaults
                .r#type
                .unwrap_or_else(|| "note".to_owned())
                .trim()
                .to_owned(),
            status: raw
                .defaults
                .status
                .as_deref()
                .map_or(Status::Active, Status::parse),
        };

        let mut types: BTreeMap<String, String> = default_type_aliases();
        types.extend(raw.types);
        report_alias_cycles(&types, &mut warnings);

        let mut authority = default_authority();
        authority.extend(raw.authority);
        for (type_name, weight) in &authority {
            // NaN is explicitly rejected too: it compares false against every
            // bound, so it would otherwise poison every score derived from it.
            if weight.is_nan() || *weight <= 0.0 {
                warnings.push(ConfigWarning::NonPositiveAuthority {
                    type_name: type_name.clone(),
                    weight: *weight,
                });
            }
        }

        let half_life_days = raw
            .decay
            .half_life_days
            .filter(|days| *days >= 0.0)
            .unwrap_or(DEFAULT_HALF_LIFE_DAYS);
        if let Some(days) = raw.decay.half_life_days
            && days < 0.0
        {
            warnings.push(ConfigWarning::NegativeHalfLife {
                scope: "decay.half_life_days".to_owned(),
                days,
            });
        }

        let mut by_type: BTreeMap<String, f64> = default_decay_by_type();
        by_type.extend(raw.decay.by_type);
        for (type_name, days) in &by_type {
            if *days < 0.0 {
                warnings.push(ConfigWarning::NegativeHalfLife {
                    scope: format!("decay.by_type.{type_name}"),
                    days: *days,
                });
            }
        }

        let (undated, undated_age_days) = resolve_undated(
            raw.decay.undated.as_deref(),
            raw.decay.undated_age_days,
            &mut warnings,
        );

        let decay = DecayConfig {
            half_life_days,
            undated,
            undated_age_days,
            timeless_types: raw
                .decay
                .timeless_types
                .map_or_else(default_timeless_types, |types| {
                    types
                        .into_iter()
                        .map(|name| name.trim().to_owned())
                        .collect()
                }),
            by_type,
        };

        let path_hints = build_path_hints(raw.paths, &mut warnings);
        let excludes = build_excludes(raw.index.exclude.as_deref().unwrap_or(&[]), &mut warnings);
        let refresh = resolve_refresh(raw.index.refresh.as_deref(), &mut warnings);

        // Alpha is a scoring preference, not a hard boundary: a bad value is a
        // warning and a clamp, never a refusal to start. NaN has no meaningful
        // clamp, so it falls back to the shipped default.
        let configured_alpha = raw.embedding.alpha.unwrap_or(DEFAULT_ALPHA);
        let alpha = if configured_alpha.is_nan() {
            DEFAULT_ALPHA
        } else {
            configured_alpha.clamp(0.0, 1.0)
        };
        if configured_alpha.is_nan() || !(0.0..=1.0).contains(&configured_alpha) {
            warnings.push(ConfigWarning::AlphaOutOfRange {
                value: configured_alpha,
            });
        }

        // The title weight follows the same rule as alpha: warn, then clamp.
        // The warning is tested on the configured value, so a value a user
        // typed is reported even though the engine used a safe one.
        let configured_title_boost = raw.scoring.title_boost.unwrap_or(DEFAULT_TITLE_BOOST);
        let title_boost = if configured_title_boost.is_nan() {
            DEFAULT_TITLE_BOOST
        } else {
            configured_title_boost.clamp(0.0, 1.0)
        };
        if configured_title_boost.is_nan() || !(0.0..=1.0).contains(&configured_title_boost) {
            warnings.push(ConfigWarning::TitleBoostOutOfRange {
                value: configured_title_boost,
            });
        }

        // The BM25 constants follow the same rule: warn on the configured value,
        // then use a value that cannot make the arithmetic meaningless.
        let (bm25_b, bm25_k1) = resolve_bm25(&raw.scoring, &mut warnings);

        // `[mcp] allow_write` is read so an existing config still parses, and it
        // decides nothing (M7-36). One warning says so.
        if raw.mcp.allow_write == Some(true) {
            warnings.push(ConfigWarning::WriteSettingIgnored);
        }
        let interval_secs =
            resolve_freshness_interval(raw.freshness.interval.as_ref(), &mut warnings);
        let freshness = FreshnessConfig {
            enabled: raw.freshness.enabled.unwrap_or(false),
            interval_secs,
        };

        // `[write]` policy. Both lists replace the built-in (absent) state, and
        // an empty entry is a typo to name, not a match to keep.
        let write = resolve_write(raw.write, &mut warnings);
        Self {
            corpus_id,
            index_dir,
            refresh,
            defaults,
            decay,
            chunking: ChunkingConfig {
                max_chars: raw.chunking.max_chars.unwrap_or(1800),
                overlap: raw.chunking.overlap.unwrap_or(0.15),
            },
            scoring: ScoringConfig {
                title_boost,
                bm25_b,
                bm25_k1,
                aggregate: resolve_aggregate(raw.scoring.aggregate.as_deref(), &mut warnings),
                top_weight: raw.scoring.top_weight.unwrap_or(DEFAULT_TOP_WEIGHT),
                coverage_weight: raw
                    .scoring
                    .coverage_weight
                    .unwrap_or(DEFAULT_COVERAGE_WEIGHT),
            },
            search: SearchConfig {
                require_terms: resolve_require_terms(
                    raw.search.require_terms.as_deref(),
                    &mut warnings,
                ),
                min_results: resolve_min_results(raw.search.min_results.as_ref(), &mut warnings),
            },
            embedding: EmbeddingConfig {
                enabled: raw.embedding.enabled.unwrap_or(true),
                model: raw
                    .embedding
                    .model
                    .unwrap_or_else(|| "AllMiniLML6V2".to_owned()),
                model_dir: raw
                    .embedding
                    .model_dir
                    .filter(|dir| !dir.trim().is_empty())
                    .map(PathBuf::from),
                batch_size: raw.embedding.batch_size.unwrap_or(32),
                alpha,
            },
            mcp: McpConfig {
                max_chars: raw.mcp.max_chars.unwrap_or(4000),
            },
            freshness,
            write,
            relations,
            links: LinksConfig {
                allow_disjoint_supersession: raw.links.allow_disjoint_supersession.unwrap_or(false),
            },
            warnings,
            aliases,
            types,
            authority,
            path_hints,
            excludes,
            pruned: Vec::new(),
            shapes: resolve_shapes(raw.shapes),
        }
    }
}

/// Resolves `[[shapes]]`: trims names and fields, drops a shape with no
/// target type, and keeps the first shape per target type (R26).
fn resolve_shapes(raw: Vec<RawShape>) -> Vec<Shape> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut shapes = Vec::new();
    for raw in raw {
        let Some(type_name) = raw
            .r#type
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        if !seen.insert(type_name.clone()) {
            continue;
        }
        let mut must_have: Vec<String> = Vec::new();
        for field in raw.must_have {
            let field = field.trim().to_owned();
            if !field.is_empty() && !must_have.contains(&field) {
                must_have.push(field);
            }
        }
        shapes.push(Shape {
            name: raw
                .name
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| type_name.clone()),
            type_name,
            must_have_date: raw.must_have_date,
            must_have,
        });
    }
    shapes
}

/// Behaviours a canonical type carries (§6.6.1), resolved once at config load
/// and handed to the scorer so scoring never re-reads config.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypeSpec {
    /// Multiplier applied after relevance.
    pub authority: f64,
    /// Exempt from time decay.
    pub timeless: bool,
    /// Days at which relevance halves; `<= 0` also disables decay.
    pub half_life_days: f64,
}

impl TypeSpec {
    /// Whether documents of this type lose relevance over time (§7.2).
    #[must_use]
    pub fn decays(&self) -> bool {
        !self.timeless && self.half_life_days > 0.0
    }
}

impl Default for TypeSpec {
    /// The unknown-type fallback. Used where no config is available — tests,
    /// and defensive defaults — never in a real scan.
    fn default() -> Self {
        Self {
            authority: UNKNOWN_TYPE_AUTHORITY,
            timeless: false,
            half_life_days: DEFAULT_HALF_LIFE_DAYS,
        }
    }
}

/// A declared type name resolved to its canonical name and behaviour.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedType<'a> {
    /// Canonical name after following aliases.
    pub name: Cow<'a, str>,
    /// Authority and decay behaviour.
    pub spec: TypeSpec,
    /// Whether the canonical name is in the authority registry. `false` means
    /// the fallback weight applies and a `doctor` note is due (§6.6.1).
    pub known: bool,
}

/// Fallbacks for keys the frontmatter leaves out (§6.3).
#[derive(Debug, Clone)]
pub struct Defaults {
    /// Type used when nothing declares one. `note` unless configured otherwise.
    pub type_name: String,
    /// Status used when nothing declares one. `active`, never `draft`.
    pub status: Status,
}

/// What decay an undated document receives (§6.3).
///
/// A document with no date has no age. `median` ages it by the corpus, `none`
/// leaves it undecayed, and `age` gives it a fixed age from
/// [`DecayConfig::undated_age_days`]. All three stay available: the rule was
/// measured on two corpora, and a corpus can re-measure it with one line
/// (R1-2, R1-12, R2b-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UndatedDecay {
    /// Age it by the median age of the dated documents.
    #[default]
    Median,
    /// Give it decay 1.0: a missing date is missing metadata, not age.
    None,
    /// Give it the fixed age in `undated_age_days`.
    Age,
}

impl UndatedDecay {
    /// Every rule, in the order the documentation lists them.
    pub const ALL: [Self; 3] = [Self::Median, Self::None, Self::Age];

    /// The config spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Median => "median",
            Self::None => "none",
            Self::Age => "age",
        }
    }

    /// Parses the config spelling; `None` means the value is not one of them.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|rule| rule.as_str() == raw.trim())
    }
}

/// Decay parameters (§6.6).
#[derive(Debug, Clone)]
pub struct DecayConfig {
    /// Global half-life in days; `0` disables decay for every type.
    pub half_life_days: f64,
    /// Decay for a document whose date resolves to nothing (§6.3).
    pub undated: UndatedDecay,
    /// Age in days that [`UndatedDecay::Age`] gives an undated document
    /// (§6.3, R2b-6). Always greater than zero: a bad value warns and the rule
    /// falls back to [`UndatedDecay::Median`] before it reaches here.
    pub undated_age_days: f64,
    /// Types exempt from decay regardless of their half-life.
    pub timeless_types: BTreeSet<String>,
    /// Per-type half-life overrides.
    by_type: BTreeMap<String, f64>,
}

impl DecayConfig {
    /// Half-life for a canonical type: the per-type override, else the global
    /// default.
    ///
    /// A global half-life of zero turns decay off for every type, so a
    /// `[decay.by_type]` entry cannot keep one type decaying (§6.3). A per-type
    /// override of zero keeps its own meaning: that type never decays.
    ///
    /// A negative global value is warned about and falls back to the default
    /// before it reaches here. The `<= 0.0` guard is a belt for a
    /// `DecayConfig` built directly in a test.
    #[must_use]
    pub fn half_life_for(&self, type_name: &str) -> f64 {
        if self.half_life_days <= 0.0 {
            return 0.0;
        }
        self.by_type
            .get(type_name)
            .copied()
            .unwrap_or(self.half_life_days)
    }

    /// Per-type overrides, for inspection and tests.
    #[must_use]
    pub fn overrides(&self) -> &BTreeMap<String, f64> {
        &self.by_type
    }
}

/// Chunking parameters (§6.5). Consumed in M2.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChunkingConfig {
    /// Soft ceiling on chunk length in characters.
    pub max_chars: usize,
    /// Fraction of a chunk repeated into the next one when splitting.
    pub overlap: f64,
}

/// Query matching parameters (§7.2). Consumed at query time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchConfig {
    /// Whether a result must hold every query term (§7.2, R3-2). Defaults to
    /// `document`; a key that names an unknown value falls back to `off`.
    pub require_terms: RequireTerms,
    /// The number of results the fill reaches for (§7.2, R3-2).
    pub min_results: usize,
}

/// What a query requires of a result (§7.2, R3-2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RequireTerms {
    /// Keep every document the ordinary ranking admits.
    Off,
    /// Keep only a document whose own text holds every query term.
    ///
    /// The shipped default since 0.4.0. R3 §2.3 fixed the rule before the
    /// numbers: the mode ships when the repository packet holds 4/10 at rank 1
    /// and 9/10 in the top three with it on. It held 4/10 and 10/10, and the
    /// blind judge read 20 of 22 against 17 without it.
    #[default]
    Document,
}

impl RequireTerms {
    /// Every mode, in the order the documentation lists them.
    pub const ALL: [Self; 2] = [Self::Off, Self::Document];

    /// The config spelling.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Document => "document",
        }
    }

    /// Parses the config spelling; `None` means the value is not one of them.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.as_str() == raw.trim())
    }
}

/// Scoring parameters (§7.2). Consumed at query time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScoringConfig {
    /// Weight of the title boost in `relevance` (M4C §3.1). `0.0` disables it
    /// and reproduces the pre-boost ranking. Clamped to `[0, 1]` with a warning.
    pub title_boost: f64,
    /// BM25 length normalization, `[0, 1]` (v2 §4). A value outside the range,
    /// or one that is not a number, warns and falls back to the shipped value.
    /// Query-time only: an index stores term frequencies, never a score.
    pub bm25_b: f64,
    /// BM25 term-frequency saturation, `(0, 3]` (v2 §4). Same rule and same
    /// fallback as [`ScoringConfig::bm25_b`].
    pub bm25_k1: f64,
    /// How a document's chunks combine into its one row (R2 plan §2.2).
    pub aggregate: Aggregate,
    /// Weight of the other two chunk scores in `aggregate = max_plus_top`.
    /// A value that cannot lift a score leaves the factor neutral.
    pub top_weight: f64,
    /// Weight of the matched-term share in `aggregate = coverage`. A value that
    /// cannot lift a score leaves the factor neutral.
    pub coverage_weight: f64,
}

/// Embedding parameters (§8.2). Consumed in M4.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddingConfig {
    /// Whether to embed at all; `false` runs lexical-only.
    pub enabled: bool,
    /// Model identifier recorded in the index manifest.
    pub model: String,
    /// Where the model files live, when configured (§3.2 V-25). `None` falls
    /// back to `JANUS_MODEL_DIR`, then the model cache; the precedence is
    /// resolved at the binary edge, never here.
    pub model_dir: Option<PathBuf>,
    /// Texts per embedding call.
    pub batch_size: usize,
    /// Weight of the semantic signal in `relevance` (§3.3, V-10); `0.0` is the
    /// exact lexical path. Clamped to `[0, 1]` with a warning.
    pub alpha: f64,
}

/// Link resolution parameters (§6.7, M5 §3.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinksConfig {
    /// Treat a supersession between disjoint scopes as effective.
    ///
    /// It defaults to `false`, because a disjoint edge must not silently retire
    /// another scope's facts (§6.12 rule 6). The stored edge is never deleted
    /// either way (M5-8).
    pub allow_disjoint_supersession: bool,
}

/// MCP-server parameters (§9.3). Consumed in M6.
///
/// There is deliberately no write switch here. `--allow-write` is the one
/// switch, it is read at the edge, and it arrives in [`crate::api::Writes`], so
/// no field of a config can look like it grants a write (M7-36, D4). The raw
/// key is still read, to warn about it and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpConfig {
    /// Response size cap protecting the agent's context window.
    pub max_chars: usize,
}

/// Write policy: what a write may touch, decided by the corpus (§9.3, the
/// 2026-11-21 write decision).
///
/// The decision has two parts. A frontmatter allowlist: only the listed keys
/// may be written, and a body a key-patch never touches. Append-only
/// directories: an existing document under one may not change, so a write
/// there may create a new document only.
#[derive(Debug, Clone, PartialEq)]
pub struct WriteConfig {
    /// The only frontmatter keys a write may write, trimmed and
    /// case-sensitive. `None` means no list, which keeps the behaviour before
    /// the key existed: any scalar key a request names is writable.
    pub allow: Option<BTreeSet<String>>,
    /// Directory prefixes whose existing documents may not change, `/`-separated
    /// and trailing-slash trimmed. An empty list refuses nothing.
    pub append_only: Vec<String>,
}

impl WriteConfig {
    /// The allowlist as one message piece: `"status", "type"`, in key order.
    #[must_use]
    pub fn allow_listed(&self) -> String {
        self.allow
            .as_ref()
            .map(|keys| {
                keys.iter()
                    .map(|key| format!("`{key}`"))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_else(|| "every key".to_owned())
    }
}

/// A frontmatter field the engine knows how to read (§6.3).
///
/// Aliases are configured per field, so lookup needs a stable index rather than
/// a string key — and an enum means a typo is a compile error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum Field {
    /// `id` — declared identity.
    Id = 0,
    /// `title`.
    Title,
    /// `author`.
    Author,
    /// `type`.
    Type,
    /// `status`.
    Status,
    /// `date`.
    Date,
    /// `effective_from`.
    EffectiveFrom,
    /// `effective_to`.
    EffectiveTo,
    /// `supersedes`.
    Supersedes,
    /// `superseded_by`.
    SupersededBy,
    /// `tags`.
    Tags,
    /// `doc_version`.
    Version,
    /// `scope`.
    Scope,
    /// `shared_with`.
    SharedWith,
}

impl Field {
    /// Number of fields; the length of the alias table.
    pub const COUNT: usize = 14;

    /// Every field, in declaration order.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Id,
        Self::Title,
        Self::Author,
        Self::Type,
        Self::Status,
        Self::Date,
        Self::EffectiveFrom,
        Self::EffectiveTo,
        Self::Supersedes,
        Self::SupersededBy,
        Self::Tags,
        Self::Version,
        Self::Scope,
        Self::SharedWith,
    ];

    /// Index into the alias table.
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The canonical name, as used in config files and diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::Title => "title",
            Self::Author => "author",
            Self::Type => "type",
            Self::Status => "status",
            Self::Date => "date",
            Self::EffectiveFrom => "effective_from",
            Self::EffectiveTo => "effective_to",
            Self::Supersedes => "supersedes",
            Self::SupersededBy => "superseded_by",
            Self::Tags => "tags",
            Self::Version => "version",
            Self::Scope => "scope",
            Self::SharedWith => "shared_with",
        }
    }
}

/// Appends a little-endian `u64` length and then the bytes, so two values can
/// never encode as one.
fn push_str(bytes: &mut Vec<u8>, value: &str) {
    bytes.extend_from_slice(&(value.len() as u64).to_le_bytes());
    bytes.extend_from_slice(value.as_bytes());
}

/// Appends a little-endian `u64` count, so a list of two cannot encode as two
/// lists of one.
fn push_count(bytes: &mut Vec<u8>, count: usize) {
    bytes.extend_from_slice(&(count as u64).to_le_bytes());
}

/// Frontmatter aliases, one list per [`Field`].
#[derive(Debug, Clone)]
struct Aliases {
    lists: [Box<[String]>; Field::COUNT],
}

impl Aliases {
    fn get(&self, field: Field) -> &[String] {
        &self.lists[field.index()]
    }

    fn resolve(raw: &RawAliases) -> Self {
        let lists = std::array::from_fn(|index| {
            let field = Field::ALL[index];
            match raw.declared(field) {
                // A present list replaces the default, so `tags = []` genuinely
                // disables the field instead of silently restoring the default.
                Some(list) => list
                    .iter()
                    .map(|alias| alias.trim().to_owned())
                    .filter(|alias| !alias.is_empty())
                    .collect(),
                None => default_aliases(field)
                    .iter()
                    .map(|alias| (*alias).to_owned())
                    .collect(),
            }
        });

        Self { lists }
    }
}

/// A configured `[paths]` hint, compiled once.
#[derive(Debug, Clone)]
struct PathHint {
    pattern: String,
    type_name: String,
    matcher: HintMatcher,
}

impl PathHint {
    fn matches(&self, rel_path: &str) -> bool {
        match &self.matcher {
            HintMatcher::Directory(needle) => contains_path_segments(rel_path, needle),
            HintMatcher::Glob(glob) => glob.is_match(rel_path),
        }
    }
}

/// How a path hint is matched. A plain `folder/` is treated as a directory
/// name; anything with a wildcard is a glob against the vault-relative path.
#[derive(Debug, Clone)]
enum HintMatcher {
    Directory(String),
    Glob(GlobMatcher),
}

/// Something odd about the config that the engine survived.
///
/// Warnings never stop a scan. They are surfaced by `janus doctor` (M5) and by
/// `janus scan` so a misconfiguration is visible instead of silently shaping
/// every score.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigWarning {
    /// Alias chains formed a cycle, so resolution stopped at a hop cap.
    AliasCycle {
        /// A type name participating in the cycle.
        alias: String,
    },
    /// An authority weight was zero, negative or NaN.
    NonPositiveAuthority {
        /// The canonical type name.
        type_name: String,
        /// The configured weight.
        weight: f64,
    },
    /// A half-life was negative, which is almost certainly a typo: `0` is the
    /// documented way to disable decay.
    NegativeHalfLife {
        /// Where the value came from, e.g. `decay.by_type.finding`.
        scope: String,
        /// The configured value.
        days: f64,
    },
    /// A pattern in `[paths]` or `[index] exclude` could not be compiled.
    InvalidGlob {
        /// The offending pattern.
        pattern: String,
        /// The compiler's complaint.
        message: String,
    },
    /// `[relations]` named a canonical verb that is not in the closed eight.
    UnknownRelationVerb {
        /// The alias the file declared.
        alias: String,
        /// The verb the alias pointed at.
        canonical: String,
    },
    /// `corpus_id` was empty or contained characters that break qualified
    /// cross-corpus links (`corpus:path`, §6.11).
    InvalidCorpusId {
        /// The configured value.
        value: String,
    },
    /// `[embedding] model` resolved to the built-in test double rather than a
    /// semantic model (§3.2). Its vectors are a bag of tokens, so it is fine
    /// for plumbing and unusable for calibration.
    TestDoubleEmbedder {
        /// The configured model name, e.g. `hash-64`.
        model: String,
    },
    /// `[embedding] alpha` was outside `[0, 1]` or not a number; the resolved
    /// config uses a clamped value (or the default for `NaN`).
    AlphaOutOfRange {
        /// The configured value.
        value: f64,
    },
    /// `[scoring] title_boost` was outside `[0, 1]` or not a number; the
    /// resolved config uses a clamped value (or the default for `NaN`).
    TitleBoostOutOfRange {
        /// The configured value.
        value: f64,
    },
    /// `[scoring] bm25_b` or `bm25_k1` was outside its range or not a number;
    /// the resolved config uses the shipped value (v2 §4).
    Bm25OutOfRange {
        /// The key, without the table prefix: `bm25_b` or `bm25_k1`.
        field: String,
        /// The configured value.
        value: f64,
    },
    /// `[index] refresh` was neither `auto` nor `manual`; the resolved config
    /// uses `auto`.
    UnknownRefresh {
        /// The configured value.
        value: String,
    },
    /// `[mcp] allow_write` cannot enable a write. The flag alone gates a server
    /// surface, because one decision with two switches is one switch too many
    /// (M7-36, D4).
    WriteSettingIgnored,
    /// `[decay] undated` was not one of the three modes; the resolved config
    /// uses `median`.
    UnknownUndatedDecay {
        /// The configured value.
        value: String,
    },
    /// `[decay] undated_age_days` was zero, negative or not a number; the
    /// resolved config uses the default, and the `age` mode falls back to
    /// `median`.
    NonPositiveUndatedAge {
        /// The configured value.
        days: f64,
    },
    /// `[scoring] aggregate` was not one of the three modes; the resolved
    /// config uses `max`.
    UnknownAggregate {
        /// The configured value.
        value: String,
    },
    /// `[search] require_terms` was neither `off` nor `document`; the resolved
    /// config uses `off`.
    UnknownRequireTerms {
        /// The configured value.
        value: String,
    },
    /// `[search] min_results` was zero, negative or not a whole number; the
    /// resolved config uses the default.
    InvalidMinResults {
        /// The configured value as TOML spelled it.
        value: String,
    },
    /// `[freshness] interval` is not a usable number of seconds; the resolved
    /// config uses the default.
    BadFreshnessInterval {
        /// The configured value as TOML spelled it.
        value: String,
    },
    /// A `[write]` entry was empty after trimming, so it matches nothing and
    /// was dropped.
    EmptyWriteKey {
        /// Which list the entry sat in, e.g. `write.allow`.
        scope: String,
        /// The entry as the file wrote it, trimmed for the message.
        key: String,
    },
}

impl fmt::Display for ConfigWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AliasCycle { alias } => write!(
                f,
                "type alias `{alias}` is part of a cycle; resolution stopped early"
            ),
            Self::NonPositiveAuthority { type_name, weight } => write!(
                f,
                "authority for `{type_name}` is {weight}; it must be greater than zero"
            ),
            Self::NegativeHalfLife { scope, days } => write!(
                f,
                "`{scope}` is {days}; use 0 to disable decay instead of a negative value"
            ),
            Self::InvalidGlob { pattern, message } => {
                write!(f, "invalid glob `{pattern}`: {message}")
            }
            Self::UnknownRelationVerb { alias, canonical } => write!(
                f,
                "`relations.{alias}` points at `{canonical}`, which is not one of the eight verbs; it was ignored"
            ),
            Self::InvalidCorpusId { value } => write!(
                f,
                "corpus_id `{value}` should be non-empty and contain no ':' and no whitespace"
            ),
            Self::TestDoubleEmbedder { model } => write!(
                f,
                "`model = {model}` is a test double; its vectors are bag-of-words, not semantic"
            ),
            Self::AlphaOutOfRange { value } => write!(
                f,
                "`embedding.alpha` is {value}; expected a number in [0, 1]"
            ),
            Self::TitleBoostOutOfRange { value } => write!(
                f,
                "`scoring.title_boost` is {value}; expected a number in [0, 1]"
            ),
            Self::Bm25OutOfRange { field, value } => {
                let expected = if field == "bm25_b" {
                    "a number in [0, 1]"
                } else {
                    "a number in (0, 3]"
                };
                write!(f, "`scoring.{field}` is {value}; expected {expected}")
            }
            Self::UnknownRefresh { value } => write!(
                f,
                "`index.refresh` is `{value}`; expected `auto` or `manual`, so `auto` is used"
            ),
            Self::UnknownUndatedDecay { value } => write!(
                f,
                "`decay.undated` is `{value}`; expected `median`, `none` or `age`, so `median` \
                 is used"
            ),
            Self::NonPositiveUndatedAge { days } => write!(
                f,
                "`decay.undated_age_days` is {days}; it must be greater than zero"
            ),
            Self::UnknownAggregate { value } => write!(
                f,
                "`scoring.aggregate` is `{value}`; expected `max`, `max_plus_top` or `coverage`, \
                 so `max` is used"
            ),
            Self::UnknownRequireTerms { value } => write!(
                f,
                "`search.require_terms` is `{value}`; expected `off` or `document`, so `off` is \
                 used"
            ),
            Self::InvalidMinResults { value } => write!(
                f,
                "`search.min_results` is {value}; expected a whole number greater than zero, so \
                 {DEFAULT_MIN_RESULTS} is used"
            ),
            Self::BadFreshnessInterval { value } => write!(
                f,
                "`freshness.interval` is {value}; expected seconds between 0 and one day, so \
                 {DEFAULT_FRESHNESS_INTERVAL_SECS} is used"
            ),
            Self::EmptyWriteKey { scope, key } => write!(
                f,
                "{scope} holds an empty entry ({key:?}); it matches no key and was dropped"
            ),
            Self::WriteSettingIgnored => write!(
                f,
                "`[mcp] allow_write` is ignored; a server serves writes only when it is started \
                 with --allow-write, so remove the key"
            ),
        }
    }
}

// ──────────────────────────── file representation ───────────────────────────

/// The parsed TOML, before resolution. Private: callers only ever see [`Config`].
///
/// Every field is optional and every table has `#[serde(default)]`, so a
/// minimal M0-era `index_dir = ".janus"` still deserializes (and always will).
/// `deny_unknown_fields` is deliberately absent.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawConfig {
    corpus_id: Option<String>,
    index_dir: Option<String>,
    frontmatter: RawAliases,
    defaults: RawDefaults,
    types: BTreeMap<String, String>,
    authority: BTreeMap<String, f64>,
    decay: RawDecay,
    paths: BTreeMap<String, String>,
    index: RawIndex,
    chunking: RawChunking,
    scoring: RawScoring,
    search: RawSearch,
    embedding: RawEmbedding,
    links: RawLinks,
    mcp: RawMcp,
    freshness: RawFreshness,
    write: RawWrite,
    relations: BTreeMap<String, String>,
    shapes: Vec<RawShape>,
}

/// One `[[shapes]]` entry before resolution: a target type plus constraint
/// components. Only date and field presence (R26); a shape never names a
/// relation or edge.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawShape {
    name: Option<String>,
    #[serde(rename = "type")]
    r#type: Option<String>,
    must_have_date: bool,
    must_have: Vec<String>,
}

/// A resolved doc shape (R26): what a document of one target type must carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    /// Shape name, used in doctor reports. Defaults to the target type.
    pub name: String,
    /// Canonical target type (`document.type_name`). One shape per type.
    pub type_name: String,
    /// The document must carry a frontmatter date.
    pub must_have_date: bool,
    /// Frontmatter keys the document must carry with a non-null value.
    pub must_have: Vec<String>,
}

/// `[frontmatter]`. `None` means "not specified, use the default list"; `Some`
/// — even `Some(vec![])` — means "this is the list".
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawAliases {
    id: Option<Vec<String>>,
    title: Option<Vec<String>>,
    author: Option<Vec<String>>,
    #[serde(rename = "type")]
    r#type: Option<Vec<String>>,
    status: Option<Vec<String>>,
    date: Option<Vec<String>>,
    effective_from: Option<Vec<String>>,
    effective_to: Option<Vec<String>>,
    supersedes: Option<Vec<String>>,
    superseded_by: Option<Vec<String>>,
    tags: Option<Vec<String>>,
    version: Option<Vec<String>>,
    scope: Option<Vec<String>>,
    shared_with: Option<Vec<String>>,
}

impl RawAliases {
    fn declared(&self, field: Field) -> Option<&Vec<String>> {
        let list = match field {
            Field::Id => &self.id,
            Field::Title => &self.title,
            Field::Author => &self.author,
            Field::Type => &self.r#type,
            Field::Status => &self.status,
            Field::Date => &self.date,
            Field::EffectiveFrom => &self.effective_from,
            Field::EffectiveTo => &self.effective_to,
            Field::Supersedes => &self.supersedes,
            Field::SupersededBy => &self.superseded_by,
            Field::Tags => &self.tags,
            Field::Version => &self.version,
            Field::Scope => &self.scope,
            Field::SharedWith => &self.shared_with,
        };
        list.as_ref()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawDefaults {
    #[serde(rename = "type")]
    r#type: Option<String>,
    status: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawDecay {
    half_life_days: Option<f64>,
    undated: Option<String>,
    undated_age_days: Option<f64>,
    timeless_types: Option<Vec<String>>,
    by_type: BTreeMap<String, f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawIndex {
    exclude: Option<Vec<String>>,
    refresh: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawChunking {
    max_chars: Option<usize>,
    overlap: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawScoring {
    title_boost: Option<f64>,
    bm25_b: Option<f64>,
    bm25_k1: Option<f64>,
    aggregate: Option<String>,
    top_weight: Option<f64>,
    coverage_weight: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawSearch {
    require_terms: Option<String>,
    /// A signed value, so a negative number warns instead of failing the TOML
    /// parse. `-1` is a typo to report, not a reason to refuse to start.
    min_results: Option<toml::Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawEmbedding {
    enabled: Option<bool>,
    model: Option<String>,
    model_dir: Option<String>,
    batch_size: Option<usize>,
    alpha: Option<f64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawLinks {
    allow_disjoint_supersession: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawFreshness {
    enabled: Option<bool>,
    /// A signed value, so a negative interval warns instead of failing the TOML
    /// parse.
    interval: Option<toml::Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawMcp {
    allow_write: Option<bool>,
    max_chars: Option<usize>,
}

/// `[write]`. `allow` absent means every key is writable, as before the key
/// existed; present — even empty — means only the listed keys are.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawWrite {
    allow: Option<Vec<String>>,
    append_only: Vec<String>,
}

// ───────────────────────────────── defaults ────────────────────────────────

fn default_corpus_id() -> String {
    "main".to_owned()
}

/// Default aliases per field (§16.1). First match wins at read time.
fn default_aliases(field: Field) -> &'static [&'static str] {
    match field {
        Field::Id => &["id", "uid", "uuid", "zettel_id", "permalink"],
        Field::Title => &["title", "name"],
        Field::Author => &["author", "generated_by", "model"],
        Field::Type => &["type", "kind", "doc_type"],
        Field::Status => &["status", "state"],
        // `created` and `decided` are common spellings; a date parsed from any
        // of them is still reported as `date_source: frontmatter`.
        Field::Date => &["date", "created", "decided"],
        Field::EffectiveFrom => &["effective_from", "valid_from", "effective"],
        Field::EffectiveTo => &["effective_to", "valid_to", "expires"],
        Field::Supersedes => &["supersedes", "superseded"],
        Field::SupersededBy => &["superseded_by", "superseded-by"],
        Field::Tags => &["tags", "keywords"],
        Field::Version => &["doc_version", "version"],
        Field::Scope => &["scope", "org", "domain"],
        Field::SharedWith => &["shared_with", "shared", "shared-with"],
    }
}

/// Default alias → canonical mapping (§16.1).
fn default_type_aliases() -> BTreeMap<String, String> {
    let pairs = [
        ("adr", "decision"),
        ("rfc", "spec"),
        ("log", "journal"),
        ("research", "finding"),
        ("proposal", "idea"),
    ];
    pairs
        .iter()
        .map(|(alias, canonical)| ((*alias).to_owned(), (*canonical).to_owned()))
        .collect()
}

/// Resolves the two BM25 constants, warning on the value a corpus typed.
///
/// A constant is a tuning knob, not a boundary: a bad value is one warning and
/// the shipped default, never a refusal to start. `b` outside `[0, 1]` and `k1`
/// outside `(0, 3]` are both values no ranking can want — `b > 1` rewards length,
/// and `k1 <= 0` divides by a chunk length that can be zero.
fn resolve_bm25(raw: &RawScoring, warnings: &mut Vec<ConfigWarning>) -> (f64, f64) {
    let mut resolve =
        |field: &str, configured: Option<f64>, default: f64, usable: fn(f64) -> bool| {
            let Some(value) = configured else {
                return default;
            };
            if value.is_nan() || !usable(value) {
                warnings.push(ConfigWarning::Bm25OutOfRange {
                    field: field.to_owned(),
                    value,
                });
                return default;
            }
            value
        };
    let b = resolve("bm25_b", raw.bm25_b, DEFAULT_BM25_B, |value| {
        (0.0..=1.0).contains(&value)
    });
    let k1 = resolve("bm25_k1", raw.bm25_k1, DEFAULT_BM25_K1, |value| {
        value > 0.0 && value <= MAX_BM25_K1
    });
    (b, k1)
}

/// Default canonical type → authority weight (§6.6).
///
/// A narrow, monotone table. `authority` multiplies relevance, so a wide spread
/// lets a type out-vote a large content win: on the 2026-11-28 run a `journal`
/// entry with the highest raw lexical score of every candidate (0.5601) lost to a
/// `spec` digest that restated its rule (0.4870), because 1.35 beat 1.00 by more
/// than 15.01%. At 1.12 the entry wins by 2.6% (v2 §3).
///
/// The order is unchanged and monotone, so every ordering that reads the weight
/// directly — `facts` does — is preserved. Status is a separate factor, so the
/// R4 B layer cannot move by construction, and decay follows the type name, not
/// the weight.
///
/// `goal` sits at 1.15: a committed goal binds like a decision but is a target,
/// not a ruling, so it ranks under `decision` and over `spec`. A corpus that
/// treats goals as binding sets its own `[authority] goal`.
fn default_authority() -> BTreeMap<String, f64> {
    let pairs = [
        ("decision", 1.30),
        ("goal", 1.15),
        ("spec", 1.12),
        ("principle", 1.10),
        ("finding", 1.05),
        ("journal", 1.00),
        ("note", 0.95),
        ("idea", 0.90),
    ];
    pairs
        .iter()
        .map(|(type_name, weight)| ((*type_name).to_owned(), *weight))
        .collect()
}

/// Default per-type half-life overrides (§6.6). Evidence ages slower than
/// commentary; an unexplored idea ages fastest.
fn default_decay_by_type() -> BTreeMap<String, f64> {
    let pairs = [("finding", 365.0), ("journal", 180.0), ("idea", 90.0)];
    pairs
        .iter()
        .map(|(type_name, days)| ((*type_name).to_owned(), *days))
        .collect()
}

/// Types that never decay by default: a committed choice does not go stale.
fn default_timeless_types() -> BTreeSet<String> {
    ["decision", "spec", "principle"]
        .iter()
        .map(|name| (*name).to_owned())
        .collect()
}

// ───────────────────────────────── helpers ─────────────────────────────────

/// Drops a leading UTF-8 BOM.
///
/// Editors on Windows and some generators write one; TOML does not allow it, and
/// "your config is invalid" is an unhelpful response to an invisible character.
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Reports every type name that sits on an alias cycle.
fn report_alias_cycles(types: &BTreeMap<String, String>, warnings: &mut Vec<ConfigWarning>) {
    let mut cyclic = BTreeSet::new();
    for start in types.keys() {
        if let Some(node) = find_cycle(types, start) {
            cyclic.insert(node);
        }
    }
    for alias in cyclic {
        warnings.push(ConfigWarning::AliasCycle { alias });
    }
}

/// Walks the alias chain from `start`, returning a node if the chain revisits
/// itself or exceeds [`MAX_ALIAS_HOPS`].
fn find_cycle(types: &BTreeMap<String, String>, start: &str) -> Option<String> {
    let mut seen: [&str; MAX_ALIAS_HOPS] = [""; MAX_ALIAS_HOPS];
    seen[0] = start;
    let mut hops = 1;
    let mut current = start;

    while let Some(next) = types.get(current) {
        let next = next.as_str();
        if hops == MAX_ALIAS_HOPS || seen[..hops].contains(&next) {
            return Some(next.to_owned());
        }
        seen[hops] = next;
        hops += 1;
        current = next;
    }

    None
}

/// Warns when a declared corpus id would break identity namespacing or
/// qualified links.
fn validate_corpus_id(value: &str, warnings: &mut Vec<ConfigWarning>) {
    let invalid = value.is_empty()
        || value
            .chars()
            .any(|c| c == ':' || c == '/' || c == '\\' || c.is_whitespace());
    if invalid {
        warnings.push(ConfigWarning::InvalidCorpusId {
            value: value.to_owned(),
        });
    }
}

/// Resolves `[index] refresh`, warning on a value it does not know (D-4).
///
/// An unknown value is a typo, not a reason to refuse to start: warn once and
/// keep the default, which refreshes.
/// Resolves `[decay] undated` and `[decay] undated_age_days`.
///
/// An unknown mode is a typo, not a reason to refuse to start: warn once and
/// keep `median`. An unusable age warns too, and the `age` mode falls back to
/// `median` because the mode has no age to give. The age key never changes
/// `none`: that mode reads no age at all.
fn resolve_undated(
    value: Option<&str>,
    age_days: Option<f64>,
    warnings: &mut Vec<ConfigWarning>,
) -> (UndatedDecay, f64) {
    let mut undated = match value {
        None => UndatedDecay::default(),
        Some(raw) => UndatedDecay::parse(raw).unwrap_or_else(|| {
            warnings.push(ConfigWarning::UnknownUndatedDecay {
                value: raw.to_owned(),
            });
            UndatedDecay::default()
        }),
    };

    let configured = age_days.unwrap_or(DEFAULT_UNDATED_AGE_DAYS);
    let usable = configured.is_finite() && configured > 0.0;
    if !usable {
        warnings.push(ConfigWarning::NonPositiveUndatedAge { days: configured });
        if undated == UndatedDecay::Age {
            undated = UndatedDecay::Median;
        }
    }
    let undated_age_days = if usable {
        configured
    } else {
        DEFAULT_UNDATED_AGE_DAYS
    };
    (undated, undated_age_days)
}

/// Resolves `[search] require_terms`, warning on a mode it does not know.
///
/// An unknown value is a typo, not a reason to refuse to start: warn once and
/// keep `off`, because a typo must never switch a filter on that the user did
/// not ask for. An absent key takes the shipped default, `document` (R3-2,
/// §2.3).
fn resolve_require_terms(value: Option<&str>, warnings: &mut Vec<ConfigWarning>) -> RequireTerms {
    match value {
        None => RequireTerms::default(),
        Some(raw) => RequireTerms::parse(raw).unwrap_or_else(|| {
            warnings.push(ConfigWarning::UnknownRequireTerms {
                value: raw.to_owned(),
            });
            // The fallback is `off`, not the default: an unreadable value must
            // not turn the filter on.
            RequireTerms::Off
        }),
    }
}

/// Resolves `[freshness] interval` in seconds, warning on a value it cannot
/// use.
///
/// The raw value is signed on purpose, exactly as [`resolve_min_results`]: a
/// `-1` must warn and fall back, never refuse to start. A value that is not a
/// number, is not finite, is not positive, or passes one day is a typo.
fn resolve_freshness_interval(
    value: Option<&toml::Value>,
    warnings: &mut Vec<ConfigWarning>,
) -> u64 {
    let Some(value) = value else {
        return DEFAULT_FRESHNESS_INTERVAL_SECS;
    };
    // TOML keeps integers and floats apart, and `5` is the natural way to
    // write an interval, so both shapes resolve.
    let seconds = value
        .as_integer()
        .map(|n| n as f64)
        .or_else(|| value.as_float());
    let usable = seconds.filter(|seconds| {
        seconds.is_finite() && *seconds > 0.0 && *seconds <= MAX_FRESHNESS_INTERVAL_SECS
    });
    usable.map(|seconds| seconds as u64).unwrap_or_else(|| {
        warnings.push(ConfigWarning::BadFreshnessInterval {
            value: value.to_string(),
        });
        DEFAULT_FRESHNESS_INTERVAL_SECS
    })
}

/// Resolves `[search] min_results`, warning on a value it cannot count with.
///
/// The raw value is signed on purpose: `-1` in a `usize` field would fail the
/// TOML parse, and a typo must warn and fall back, never refuse to start.
fn resolve_min_results(value: Option<&toml::Value>, warnings: &mut Vec<ConfigWarning>) -> usize {
    let Some(value) = value else {
        return DEFAULT_MIN_RESULTS;
    };
    let resolved = value
        .as_integer()
        .filter(|count| *count > 0)
        .and_then(|count| usize::try_from(count).ok());
    resolved.unwrap_or_else(|| {
        warnings.push(ConfigWarning::InvalidMinResults {
            value: value.to_string(),
        });
        DEFAULT_MIN_RESULTS
    })
}

/// Resolves `[write]`: the key allowlist and the append-only directories.
///
/// Both lists replace the built-in state (absent) rather than merge with it,
/// so an empty `allow` genuinely refuses every key. Entries are trimmed; an
/// entry that is then empty is dropped with a warning that names the list it
/// sat in, one warning per list, and the append-only prefixes lose their
/// slashes, the same way a `[paths]` hint does, so `journals` and `journals/`
/// are one entry.
fn resolve_write(raw: RawWrite, warnings: &mut Vec<ConfigWarning>) -> WriteConfig {
    let allow = raw.allow.map(|entries| {
        entries
            .into_iter()
            .map(|entry| entry.trim().to_owned())
            .filter(|entry| {
                if entry.is_empty() {
                    warnings.push(ConfigWarning::EmptyWriteKey {
                        scope: "write.allow".to_owned(),
                        key: entry.clone(),
                    });
                    false
                } else {
                    true
                }
            })
            .collect::<BTreeSet<_>>()
    });
    let append_only = raw
        .append_only
        .into_iter()
        .map(|entry| entry.trim().trim_matches('/').trim_matches('\\').to_owned())
        .filter(|entry| {
            if entry.is_empty() {
                warnings.push(ConfigWarning::EmptyWriteKey {
                    scope: "write.append_only".to_owned(),
                    key: entry.clone(),
                });
                false
            } else {
                true
            }
        })
        .collect();

    WriteConfig { allow, append_only }
}

/// Resolves `[scoring] aggregate`, warning on a mode it does not know.
///
/// An unknown value is a typo, not a reason to refuse to start: warn once and
/// keep `max`, which reproduces the argmax rule every earlier release used.
fn resolve_aggregate(value: Option<&str>, warnings: &mut Vec<ConfigWarning>) -> Aggregate {
    match value {
        None => Aggregate::default(),
        Some(raw) => Aggregate::parse(raw).unwrap_or_else(|| {
            warnings.push(ConfigWarning::UnknownAggregate {
                value: raw.to_owned(),
            });
            Aggregate::default()
        }),
    }
}

fn resolve_refresh(value: Option<&str>, warnings: &mut Vec<ConfigWarning>) -> Refresh {
    match value {
        None | Some("auto") => Refresh::Auto,
        Some("manual") => Refresh::Manual,
        Some(other) => {
            warnings.push(ConfigWarning::UnknownRefresh {
                value: other.to_owned(),
            });
            Refresh::Auto
        }
    }
}

/// Whether `rel_path` is `prefix` itself or lies below it on a whole-segment
/// boundary.
///
/// The same rule as [`Prune::holds`], for the `[write] append_only` prefixes a
/// corpus declares for itself: `decisions` holds `decisions` and
/// `decisions/a.md`, but not `decisions-archive/a.md`.
fn path_is_under(rel_path: &str, prefix: &str) -> bool {
    if prefix.is_empty() {
        return false;
    }
    rel_path == prefix
        || rel_path
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Compiles `[paths]` into matchers, most specific first.
fn build_path_hints(
    raw: BTreeMap<String, String>,
    warnings: &mut Vec<ConfigWarning>,
) -> Vec<PathHint> {
    let mut hints = Vec::with_capacity(raw.len());

    for (pattern, type_name) in raw {
        let is_glob = pattern.contains('*') || pattern.contains('?') || pattern.contains('[');
        let (pattern, matcher) = if is_glob {
            match Glob::new(&pattern) {
                Ok(glob) => (pattern, HintMatcher::Glob(glob.compile_matcher())),
                Err(error) => {
                    warnings.push(ConfigWarning::InvalidGlob {
                        pattern: pattern.clone(),
                        message: error.to_string(),
                    });
                    continue;
                }
            }
        } else {
            let trimmed = pattern.trim_matches('/').trim_matches('\\');
            if trimmed.is_empty() {
                warnings.push(ConfigWarning::InvalidGlob {
                    pattern: pattern.clone(),
                    message: "path hint is empty".to_owned(),
                });
                continue;
            }
            // The matcher reads the trimmed form, so the hint records it too:
            // `docs/` and `docs` are one hint, and the config hash must not
            // tell them apart (M7-1).
            (
                trimmed.to_owned(),
                HintMatcher::Directory(trimmed.to_owned()),
            )
        };

        hints.push(PathHint {
            pattern,
            type_name: type_name.trim().to_owned(),
            matcher,
        });
    }

    // Longest pattern first, so `decisions/drafts` beats `decisions`;
    // lexicographic as a tiebreak keeps the order deterministic for equal
    // lengths (`BTreeMap` alone would put `decisions` first and shadow the
    // nested hint).
    hints.sort_by(|a, b| {
        b.pattern
            .len()
            .cmp(&a.pattern.len())
            .then_with(|| a.pattern.cmp(&b.pattern))
    });

    hints
}

/// Compiles `[index] exclude` into one matcher. Invalid patterns are reported
/// and skipped: one bad glob must not make the whole vault unscannable.
fn build_excludes(patterns: &[String], warnings: &mut Vec<ConfigWarning>) -> GlobSet {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        match Glob::new(pattern.trim()) {
            Ok(glob) => {
                builder.add(glob);
            }
            Err(error) => warnings.push(ConfigWarning::InvalidGlob {
                pattern: pattern.clone(),
                message: error.to_string(),
            }),
        }
    }

    builder.build().unwrap_or_default()
}

/// True when `rel_path` contains `needle` as a run of whole path segments.
///
/// Allocation-free and byte-safe: every index tested sits on a `/` boundary,
/// which is always a UTF-8 character boundary. `decisions` matches
/// `decisions/a.md` and `q4/decisions/a.md`, but not `decisions-archive/a.md`.
fn contains_path_segments(rel_path: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }

    let needle_len = needle.len();
    let bytes = rel_path.as_bytes();
    let mut start = 0;

    loop {
        let end = start + needle_len;
        if end <= rel_path.len()
            && rel_path[start..].starts_with(needle)
            && (start == 0 || bytes[start - 1] == b'/')
            && (end == rel_path.len() || bytes[end] == b'/')
        {
            return true;
        }

        match rel_path[start..].find('/') {
            Some(offset) => start += offset + 1,
            None => return false,
        }
    }
}

/// Whether a directory name is excluded unconditionally by the walk.
///
/// Takes an [`OsStr`] because the walk sees directory names before it can build
/// a `String`; a non-UTF-8 name can never equal one of these ASCII names anyway.
#[must_use]
pub fn is_always_excluded_dir(name: &OsStr) -> bool {
    ALWAYS_EXCLUDED_DIRS
        .iter()
        .any(|excluded| name == OsStr::new(excluded))
}

/// Whether a path component belongs to janus-mem's sidecar or to git.
///
/// Used by path confinement: a resolved path containing one of these is a
/// refusal, not a skip.
#[must_use]
pub fn is_forbidden_dir(name: &OsStr) -> bool {
    FORBIDDEN_DIRS
        .iter()
        .any(|forbidden| name == OsStr::new(forbidden))
}

/// The index location resolved against a corpus root.
///
/// `index_dir` is normally relative (`.janus`), but a read-only corpus can point
/// it at a writable cache directory (§6.11), so absolute paths must pass
/// through untouched.
#[must_use]
pub fn resolve_index_dir(root: &Path, index_dir: &Path) -> PathBuf {
    if index_dir.is_absolute() {
        index_dir.to_path_buf()
    } else {
        root.join(index_dir)
    }
}

/// The vault root is the directory that contains `janus.toml`, so it is not
/// repeated inside the config itself.
///
/// Resolves the corpus root from an explicit path, else the current directory.
/// Ancestor discovery is deliberately *not* here yet: it arrives with
/// `--vault`/`JANUS_VAULT` precedence in phase 2 (§6.1).
///
/// # Errors
///
/// [`JanusError::VaultResolve`] when the path cannot be canonicalized,
/// [`JanusError::VaultNotDirectory`] when it exists but is not a directory.
pub fn resolve_vault(explicit: Option<PathBuf>) -> Result<PathBuf, JanusError> {
    let requested = match explicit {
        Some(path) => path,
        None => std::env::current_dir()?,
    };

    let resolved = requested
        .canonicalize()
        .map_err(|source| JanusError::VaultResolve {
            path: requested,
            source,
        })?;

    if !resolved.is_dir() {
        return Err(JanusError::VaultNotDirectory { path: resolved });
    }

    Ok(resolved)
}

/// Initializes a new janus vault at the root path.
///
/// Never overwrites an existing `janus.toml`: the file is created with
/// `create_new`, which fails atomically instead of truncating.
///
/// # Errors
///
/// [`JanusError::ConfigExists`] when a config is already present,
/// [`JanusError::CreateDir`] / [`JanusError::Write`] for IO failures.
pub fn init_vault(root: &Path) -> Result<PathBuf, JanusError> {
    let config_path = root.join(CONFIG_FILE);
    let index_dir = root.join(JANUS_DIR);

    fs::create_dir_all(&index_dir).map_err(|source| JanusError::CreateDir {
        path: index_dir,
        source,
    })?;

    let mut file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&config_path)
    {
        Ok(file) => file,
        Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
            return Err(JanusError::ConfigExists { path: config_path });
        }
        Err(source) => {
            return Err(JanusError::Write {
                path: config_path,
                source,
            });
        }
    };

    if let Err(source) = file.write_all(DEFAULT_CONFIG.as_bytes()) {
        // Leave no half-written config behind, then surface the real cause.
        // The file must be closed first: Windows cannot remove an open file.
        drop(file);
        let _ = fs::remove_file(&config_path);
        return Err(JanusError::Write {
            path: config_path,
            source,
        });
    }

    warn_if_not_ignored(root);

    Ok(config_path)
}

/// Prints a hint when the index directory would otherwise be committed.
/// This only reports; it never edits `.gitignore` (SPEC §8.6, rule 3).
fn warn_if_not_ignored(root: &Path) {
    let gitignore = root.join(".gitignore");

    if !gitignore.exists() {
        tracing::info!("no .gitignore found; consider adding one that ignores `.janus/`");
        return;
    }

    match fs::read_to_string(&gitignore) {
        Ok(contents) if gitignore_ignores_janus(&contents) => {}
        Ok(_) => tracing::warn!(
            path = %gitignore.display(),
            "index directory is not git-ignored; add this line: .janus/"
        ),
        Err(error) => tracing::warn!(
            path = %gitignore.display(),
            %error,
            "could not read .gitignore; make sure it ignores `.janus/`"
        ),
    }
}

/// True when some non-comment line ignores the `.janus` directory.
/// Accepts `.janus`, `.janus/`, `/.janus`, and `/.janus/`.
fn gitignore_ignores_janus(contents: &str) -> bool {
    contents.lines().any(|line| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return false;
        }
        line.trim_start_matches('/').trim_end_matches('/') == JANUS_DIR
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Parses config text with a fake origin, for tests that need no filesystem.
    fn parse(text: &str) -> Config {
        Config::from_toml(text, Path::new("<test>")).expect("config should parse")
    }

    /// Parses and returns the warnings, for tests about diagnostics.
    fn parse_warnings(text: &str) -> Vec<ConfigWarning> {
        parse(text).warnings
    }

    // ─────────────────────────── file → config ───────────────────────────

    #[test]
    fn shapes_resolve_first_per_target_type() {
        let config = parse(
            "[[shapes]]\nname = \"decision-shape\"\ntype = \"decision\"\nmust_have_date = true\nmust_have = [\" author \", \"author\", \"\"]\n\n[[shapes]]\nname = \"duplicate\"\ntype = \"decision\"\nmust_have = [\"status\"]\n",
        );

        assert_eq!(config.shapes.len(), 1);
        assert_eq!(config.shapes[0].name, "decision-shape");
        assert_eq!(config.shapes[0].type_name, "decision");
        assert!(config.shapes[0].must_have_date);
        assert_eq!(config.shapes[0].must_have, vec!["author".to_owned()]);
    }

    #[test]
    fn no_shapes_section_is_an_empty_registry() {
        assert!(parse("index_dir = \".janus\"\n").shapes.is_empty());
    }

    #[test]
    fn minimal_m0_config_still_parses() {
        let config = parse("index_dir = \".janus\"\n");

        assert_eq!(config.index_dir, PathBuf::from(".janus"));
        assert_eq!(config.corpus_id, "main");
        assert_eq!(config.defaults.type_name, "note");
        assert_eq!(config.defaults.status, Status::Active);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn shipped_example_parses_cleanly() {
        let config = Config::shipped_example().expect("shipped janus.toml must be valid");

        assert!(
            config.warnings.is_empty(),
            "shipped example should not warn: {:?}",
            config.warnings
        );
        assert_eq!(config.corpus_id, "main");
        assert_eq!(config.aliases(Field::Id).len(), 5);
        assert_eq!(config.decay.half_life_for("finding"), 365.0);
        assert_eq!(config.decay.half_life_for("note"), 180.0);
    }

    // ─────────────────────── the config hash (M7-1) ───────────────────────

    /// A config that spells out the four sections the index caches.
    fn cached_sections() -> &'static str {
        r#"
        index_dir = ".janus"
        corpus_id = "main"

        [frontmatter]
        type = ["type", "kind"]

        [defaults]
        type = "note"
        status = "active"

        [types]
        adr = "decision"

        [paths]
        "docs/" = "spec"
        "SPEC.md" = "spec"
        "#
    }

    #[test]
    fn the_config_hash_is_the_same_for_two_parses_of_the_same_text() {
        let one = parse(cached_sections());
        let two = parse(cached_sections());

        assert_eq!(one.config_hash(), two.config_hash());
        assert_eq!(one.config_hash().len(), 64, "blake3 hex is 64 characters");
    }

    #[test]
    fn the_config_hash_ignores_comments_blank_lines_and_key_order() {
        // The same resolved values, spelled differently: the hash reads the
        // values and never the file's bytes.
        let plain = parse(cached_sections());
        let noisy = parse(
            r#"
            # a comment that carries nothing
            corpus_id = "main"
            index_dir = ".janus"

            [paths]
            "SPEC.md" = "spec"

            "docs/" = "spec"

            [types]
            adr = "decision"

            [defaults]
            status = "active"
            type = "note"

            [frontmatter]
            type = ["type", "kind"]
            "#,
        );

        assert_eq!(plain.config_hash(), noisy.config_hash());
    }

    #[test]
    fn an_edit_to_a_cached_section_changes_the_config_hash() {
        let base = parse(cached_sections()).config_hash();
        for edit in [
            cached_sections().replace(r#""docs/" = "spec""#, r#""docs/" = "principle""#),
            cached_sections().replace("type = \"note\"", "type = \"idea\""),
            cached_sections().replace("adr = \"decision\"", "adr = \"finding\""),
            cached_sections().replace("status = \"active\"", "status = \"draft\""),
            cached_sections().replace(r#"type = ["type", "kind"]"#, r#"type = ["kind"]"#),
        ] {
            assert_ne!(base, parse(&edit).config_hash(), "{edit}");
        }
    }

    #[test]
    fn a_trailing_slash_does_not_change_the_config_hash() {
        // The matcher trims `docs/` to `docs`, so the two match the same files.
        // Hashing the raw text would make the index stale for nothing.
        let slashed = parse("index_dir = \".janus\"\n\n[paths]\n\"docs/\" = \"spec\"\n");
        let bare = parse("index_dir = \".janus\"\n\n[paths]\n\"docs\" = \"spec\"\n");

        assert_eq!(slashed.config_hash(), bare.config_hash());
        assert_eq!(slashed.path_type_hint("docs/a.md"), Some("spec"));
        assert_eq!(bare.path_type_hint("docs/a.md"), Some("spec"));
    }

    #[test]
    fn an_edit_to_a_query_time_section_leaves_the_config_hash_alone() {
        let base = parse(cached_sections()).config_hash();
        for extra in [
            "[authority]\nspec = 1.9\n",
            "[decay]\nhalf_life_days = 30\n",
            "[scoring]\ntitle_boost = 0.0\n",
            "[links]\nallow_disjoint_supersession = true\n",
            "[chunking]\nmax_chars = 900\n",
            "[index]\nexclude = [\"drafts/**\"]\n",
            "[mcp]\nmax_chars = 100\n",
        ] {
            let edited = parse(&format!("{}{extra}", cached_sections())).config_hash();
            assert_eq!(base, edited, "{extra}");
        }
    }

    // ─────────────────────────── refresh policy ──────────────────────────

    #[test]
    fn the_refresh_key_defaults_to_auto() {
        let config = parse("index_dir = \".janus\"\n");

        assert_eq!(config.refresh, Refresh::Auto);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn refresh_manual_is_parsed() {
        let config = parse("index_dir = \".janus\"\n\n[index]\nrefresh = \"manual\"\n");

        assert_eq!(config.refresh, Refresh::Manual);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn an_unknown_refresh_value_warns_and_uses_auto() {
        let config = parse("index_dir = \".janus\"\n\n[index]\nrefresh = \"sometimes\"\n");

        assert_eq!(config.refresh, Refresh::Auto);
        assert_eq!(
            config.warnings,
            vec![ConfigWarning::UnknownRefresh {
                value: "sometimes".to_owned()
            }]
        );
    }

    #[test]
    fn case_5_5_the_links_table_is_known_and_defaults_to_off() {
        // The default: a disjoint supersession is inert (§3.5).
        let config = parse("index_dir = \".janus\"\n");
        assert!(!config.links.allow_disjoint_supersession);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);

        // Set, with a sibling key this version does not know: the flag is read
        // and the unknown key is tolerated, as every config table is (§16.1).
        let config = parse(
            "index_dir = \".janus\"\n\n[links]\nallow_disjoint_supersession = true\nfuture_key = 1\n",
        );
        assert!(config.links.allow_disjoint_supersession);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn unknown_keys_are_tolerated() {
        let config = parse(
            r#"
            index_dir = ".janus"
            future_setting = 42

            [future_table]
            nested = { deeply = true }

            [mcp]
            allow_write = false
            not_a_real_key = "ignore me"
            "#,
        );

        // `allow_write = false` is the only value the release obeys, so it earns
        // no line; the key is tolerated like every unknown key (§16.1).
        assert_eq!(config.mcp.max_chars, 4000);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn case_4_6_the_ignored_write_key_warns_once_and_decides_nothing() {
        let ignored = parse("[mcp]\nallow_write = true\n");
        assert_eq!(
            ignored
                .warnings
                .iter()
                .filter(|warning| matches!(warning, ConfigWarning::WriteSettingIgnored))
                .count(),
            1,
            "{:?}",
            ignored.warnings
        );
        // The value leaves no trace in the resolved config, because there is no
        // field to carry it: a later phase cannot read a setting that decides
        // nothing (M7-36).
        assert_eq!(ignored.mcp.max_chars, 4000);
        // `false` is not worth a line: it is the only value the release obeys.
        assert!(parse("[mcp]\nallow_write = false\n").warnings.is_empty());
    }

    #[test]
    fn a_leading_bom_is_ignored() {
        let config = parse("\u{feff}index_dir = \".janus\"\n");
        assert_eq!(config.index_dir, PathBuf::from(".janus"));
    }

    // ─────────────────────────────── [write] ───────────────────────────────

    #[test]
    fn an_absent_write_table_keeps_every_key_writable() {
        let config = parse("index_dir = \".janus\"\n");

        assert_eq!(config.write.allow, None);
        assert!(config.write.append_only.is_empty());
        assert!(config.write_allows("any-key"));
        assert!(!config.write_append_only("notes/one.md"));
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn a_declared_allowlist_restricts_the_keys_a_write_may_touch() {
        let config = parse("[write]\nallow = [\"status\", \"date\"]\n");

        assert!(config.write_allows("status"));
        assert!(config.write_allows("date"));
        assert!(!config.write_allows("owner"));
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn an_alias_resolves_to_the_field_the_allowlist_lists() {
        let config = parse("[write]\nallow = [\"status\"]\n");

        // `state` is the default alias of the status field, so a vault that
        // writes its documents as `state` keeps writing them under a list that
        // names `status`.
        assert!(config.write_allows("state"));
        assert!(!config.write_allows("owner"));
    }

    #[test]
    fn an_empty_allowlist_refuses_every_key() {
        let config = parse("[write]\nallow = []\n");

        assert_eq!(config.write.allow.as_ref().map(BTreeSet::len), Some(0));
        assert!(!config.write_allows("status"));
    }

    #[test]
    fn a_blank_allow_entry_warns_and_is_dropped() {
        let config = parse("[write]\nallow = [\" \", \"status\"]\n");

        assert_eq!(config.write.allow.as_ref().map(BTreeSet::len), Some(1));
        assert_eq!(
            config.warnings,
            vec![ConfigWarning::EmptyWriteKey {
                scope: "write.allow".to_owned(),
                key: String::new(),
            }]
        );
    }

    #[test]
    fn append_only_matches_whole_segments_and_drops_the_trailing_slash() {
        let config = parse("[write]\nappend_only = [\"journals/\"]\n");

        assert!(config.write_append_only("journals/2026-11-21.md"));
        assert!(config.write_append_only("journals"));
        assert!(!config.write_append_only("journals-notes/one.md"));
        assert!(!config.write_append_only("notes/one.md"));

        // The trailing slash is trimmed at parse, so both spellings are one.
        let bare = parse("[write]\nappend_only = [\"journals\"]\n");
        assert!(bare.write_append_only("journals/2026-11-21.md"));
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn a_blank_append_only_entry_warns_and_is_dropped() {
        let config = parse("[write]\nappend_only = [\"/\"]\n");

        assert!(config.write.append_only.is_empty());
        assert_eq!(
            config.warnings,
            vec![ConfigWarning::EmptyWriteKey {
                scope: "write.append_only".to_owned(),
                key: String::new(),
            }]
        );
    }

    #[test]
    fn a_write_edit_leaves_the_config_hash_alone() {
        // `[write]` shapes the writer, never the index, so the sections the
        // index caches do not move: a guard change must not reindex a corpus.
        let base = parse(cached_sections()).config_hash();
        let edited = parse(&format!(
            "{}\n[write]\nallow = [\"status\"]\nappend_only = [\"journals/\"]\n",
            cached_sections()
        ))
        .config_hash();
        assert_eq!(base, edited);
    }

    #[test]
    fn invalid_toml_is_a_parse_error_naming_the_origin() {
        let error = Config::from_toml("index_dir = ", Path::new("/vault/janus.toml"))
            .expect_err("truncated TOML must fail");

        assert!(matches!(error, JanusError::ConfigParse { .. }));
        assert!(error.to_string().contains("janus.toml"), "{error}");
        assert_eq!(error.exit_code(), 1);
    }

    #[test]
    fn wrong_type_for_a_known_key_is_a_parse_error() {
        let error = Config::from_toml("index_dir = 12\n", Path::new("<test>"))
            .expect_err("a number is not a directory");
        assert!(matches!(error, JanusError::ConfigParse { .. }));
    }

    #[test]
    fn missing_config_names_the_path_and_suggests_init() {
        let dir = tempfile::tempdir().unwrap();
        let error = Config::load(dir.path()).expect_err("no config means no scan");

        assert!(matches!(error, JanusError::ConfigMissing { .. }));
        assert!(
            error.to_string().contains("janus.toml"),
            "error must name the file: {error}"
        );
    }

    // ────────────────────────────── aliases ──────────────────────────────

    #[test]
    fn every_field_has_a_non_empty_default_alias_list() {
        let config = parse("");
        for field in Field::ALL {
            assert!(
                !config.aliases(field).is_empty(),
                "{} has no default aliases",
                field.as_str()
            );
        }
    }

    #[test]
    fn a_declared_alias_list_replaces_the_default() {
        let config = parse("[frontmatter]\ntags = [\"kw\", \"topics\"]\n");

        assert_eq!(
            config.aliases(Field::Tags),
            ["kw".to_owned(), "topics".to_owned()]
        );
        // Untouched fields keep their defaults.
        assert!(config.aliases(Field::Title).contains(&"title".to_owned()));
    }

    #[test]
    fn an_empty_alias_list_disables_the_field() {
        let config = parse("[frontmatter]\ntags = []\n");
        assert!(config.aliases(Field::Tags).is_empty());
    }

    #[test]
    fn alias_whitespace_is_trimmed_and_blanks_dropped() {
        let config = parse("[frontmatter]\ntitle = [\" name \", \"\"]\n");
        assert_eq!(config.aliases(Field::Title), ["name".to_owned()]);
    }

    #[test]
    fn field_of_is_the_reverse_of_the_alias_lists() {
        let config = parse("");
        assert_eq!(config.field_of("status"), Some(Field::Status));
        assert_eq!(config.field_of("state"), Some(Field::Status));
        assert_eq!(config.field_of("doc_version"), Some(Field::Version));
        assert_eq!(config.field_of("owner"), None, "a key the reader ignores");
        assert_eq!(config.field_of("Status"), None, "a key is case-sensitive");
    }

    // ──────────────────────────── type registry ───────────────────────────

    #[test]
    fn alias_chains_resolve_to_the_canonical_type() {
        let config = parse("[types]\nadr = \"decision\"\nrfc = \"spec\"\n");

        let resolved = config.resolve_type("adr");
        assert_eq!(resolved.name, "decision");
        assert!(resolved.known);
        assert!((resolved.spec.authority - 1.30).abs() < f64::EPSILON);
        assert!(resolved.spec.timeless, "decisions are timeless by default");

        assert_eq!(config.resolve_type("rfc").name, "spec");
    }

    #[test]
    fn canonical_names_resolve_to_themselves() {
        let config = parse("");
        let resolved = config.resolve_type("principle");
        assert_eq!(resolved.name, "principle");
        assert!(resolved.known);
    }

    #[test]
    fn a_user_alias_can_point_at_another_vocabulary_word() {
        let config = parse("[types]\nadr = \"proposal\"\n");
        // adr -> proposal -> idea, two hops.
        assert_eq!(config.resolve_type("adr").name, "idea");
    }

    #[test]
    fn unknown_types_keep_their_name_and_get_the_fallback_weight() {
        let config = parse("");
        let resolved = config.resolve_type("runbook");

        assert_eq!(resolved.name, "runbook");
        assert!(!resolved.known);
        assert!((resolved.spec.authority - UNKNOWN_TYPE_AUTHORITY).abs() < f64::EPSILON);
        assert!(!resolved.spec.decays() || resolved.spec.half_life_days > 0.0);
    }

    #[test]
    fn type_names_are_trimmed_but_not_case_folded() {
        let config = parse("");
        assert_eq!(config.resolve_type("  decision  ").name, "decision");
        // Types are an open registry, not a case-insensitive enum: an unlisted
        // spelling is a distinct (unknown) type, matching §6.6.1's "keeps its
        // name".
        assert!(!config.resolve_type("Decision").known);
    }

    #[test]
    fn an_alias_cycle_warns_and_still_terminates() {
        let config = parse("[types]\na = \"b\"\nb = \"a\"\n");

        assert!(
            config
                .warnings
                .iter()
                .any(|w| matches!(w, ConfigWarning::AliasCycle { .. })),
            "{:?}",
            config.warnings
        );

        // Resolution must not hang, and must land on a name rather than panic.
        let resolved = config.resolve_type("a");
        assert!(!resolved.name.is_empty());
    }

    #[test]
    fn a_self_alias_is_a_cycle() {
        let config = parse("[types]\nloop = \"loop\"\n");
        assert!(
            config
                .warnings
                .iter()
                .any(|w| matches!(w, ConfigWarning::AliasCycle { .. }))
        );
    }

    // ────────────────────────────── authority ─────────────────────────────

    #[test]
    fn authority_overrides_merge_with_defaults() {
        let config = parse("[authority]\nreport = 1.05\n");

        assert_eq!(config.resolve_type("report").spec.authority, 1.05);
        // The other defaults survive the merge.
        assert_eq!(config.resolve_type("decision").spec.authority, 1.30);
        assert_eq!(
            config.type_aliases().get("adr").map(String::as_str),
            Some("decision")
        );
    }

    #[test]
    fn goal_is_weighted_below_decision_and_above_spec() {
        // A committed goal ranks under a decision and over a spec. The value
        // lives in `[authority]`, so a corpus can move it without a release.
        let config = parse("");
        let goal = config.resolve_type("goal").spec.authority;
        assert!((goal - 1.15).abs() < f64::EPSILON, "goal is {goal}");
        assert!(goal < config.resolve_type("decision").spec.authority);
        assert!(goal > config.resolve_type("spec").spec.authority);
    }

    #[test]
    fn a_zero_or_negative_authority_warns() {
        for weight in ["0.0", "-1.5"] {
            let warnings = parse_warnings(&format!("[authority]\nweird = {weight}\n"));
            assert!(
                warnings
                    .iter()
                    .any(|w| matches!(w, ConfigWarning::NonPositiveAuthority { .. })),
                "weight {weight} should warn: {warnings:?}"
            );
        }
    }

    #[test]
    fn default_type_is_configurable() {
        let config = parse("[defaults]\ntype = \"journal\"\nstatus = \"draft\"\n");

        assert_eq!(config.defaults.type_name, "journal");
        assert_eq!(config.defaults.status, Status::Draft);
        assert_eq!(config.default_type().name, "journal");
    }

    #[test]
    fn an_unknown_default_status_falls_back_to_unknown() {
        let config = parse("[defaults]\nstatus = \"archived\"\n");
        assert_eq!(config.defaults.status, Status::Unknown);
    }

    // ──────────────────────────────── decay ──────────────────────────────

    #[test]
    fn per_type_half_life_overrides_the_global_default() {
        let config = parse("[decay]\nhalf_life_days = 30\n");
        assert_eq!(config.decay.half_life_for("note"), 30.0);
        // Merged defaults still apply where configured.
        assert_eq!(config.decay.half_life_for("finding"), 365.0);
    }

    #[test]
    fn an_explicit_by_type_override_beats_the_global_value() {
        let config = parse("[decay]\nhalf_life_days = 30\n\n[decay.by_type]\nnote = 7\n");
        assert_eq!(config.decay.half_life_for("note"), 7.0);
        assert_eq!(config.decay.half_life_for("journal"), 180.0);
    }

    #[test]
    fn a_custom_timeless_list_replaces_the_default_set() {
        let config = parse("[decay]\ntimeless_types = [\"principle\"]\n");

        assert!(config.resolve_type("principle").spec.timeless);
        assert!(
            !config.resolve_type("decision").spec.timeless,
            "replacing the list must remove the default entries"
        );
    }

    #[test]
    fn the_undated_rule_defaults_to_median_and_parses_none() {
        // `median` is the measured winner (R1-2), so it is the default.
        assert_eq!(parse("").decay.undated, UndatedDecay::Median);
        let config = parse("[decay]\nundated = \"none\"\n");
        assert_eq!(config.decay.undated, UndatedDecay::None);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn an_unknown_undated_rule_warns_and_keeps_the_default() {
        let config = parse("[decay]\nundated = \"always\"\n");

        assert_eq!(config.decay.undated, UndatedDecay::Median);
        assert_eq!(
            config.warnings,
            vec![ConfigWarning::UnknownUndatedDecay {
                value: "always".to_owned()
            }]
        );
    }

    #[test]
    fn the_undated_rule_spellings_round_trip() {
        for rule in UndatedDecay::ALL {
            assert_eq!(UndatedDecay::parse(rule.as_str()), Some(rule));
        }
        assert_eq!(UndatedDecay::parse(" median "), Some(UndatedDecay::Median));
        assert_eq!(UndatedDecay::parse("median "), Some(UndatedDecay::Median));
        assert_eq!(UndatedDecay::parse("age"), Some(UndatedDecay::Age));
        assert_eq!(UndatedDecay::parse("None"), None);
    }

    #[test]
    fn the_undated_age_defaults_to_365_and_is_read_only_by_age() {
        // `median` is the shipped default, so the age changes no score today.
        let default = parse("");
        assert_eq!(default.decay.undated, UndatedDecay::Median);
        assert_eq!(default.decay.undated_age_days, 365.0);
        assert!(default.warnings.is_empty(), "{:?}", default.warnings);

        let age = parse("[decay]\nundated = \"age\"\nundated_age_days = 30\n");
        assert_eq!(age.decay.undated, UndatedDecay::Age);
        assert_eq!(age.decay.undated_age_days, 30.0);
        assert!(age.warnings.is_empty(), "{:?}", age.warnings);
    }

    #[test]
    fn a_zero_or_negative_undated_age_warns_and_age_falls_back_to_median() {
        for (text, days) in [("0", 0.0), ("-1", -1.0)] {
            let config = parse(&format!(
                "[decay]\nundated = \"age\"\nundated_age_days = {text}\n"
            ));

            assert_eq!(config.decay.undated, UndatedDecay::Median, "{text}");
            assert_eq!(config.decay.undated_age_days, 365.0, "{text}");
            assert_eq!(
                config.warnings,
                vec![ConfigWarning::NonPositiveUndatedAge { days }],
                "{text}"
            );
        }

        let config = parse("[decay]\nundated = \"age\"\nundated_age_days = nan\n");
        assert_eq!(config.decay.undated, UndatedDecay::Median);
        assert_eq!(config.decay.undated_age_days, 365.0);
        assert!(
            matches!(
                config.warnings.as_slice(),
                [ConfigWarning::NonPositiveUndatedAge { days }] if days.is_nan()
            ),
            "{:?}",
            config.warnings
        );
    }

    #[test]
    fn an_unusable_undated_age_leaves_the_none_rule_alone() {
        // `none` reads no age, so a bad age must not switch the mode.
        let config = parse("[decay]\nundated = \"none\"\nundated_age_days = 0\n");

        assert_eq!(config.decay.undated, UndatedDecay::None);
        assert_eq!(config.decay.undated_age_days, 365.0);
        assert_eq!(
            config.warnings,
            vec![ConfigWarning::NonPositiveUndatedAge { days: 0.0 }]
        );
    }

    // ─────────────────────────────── scoring ─────────────────────────────

    #[test]
    fn case_2_6_an_unknown_aggregate_warns_and_keeps_max() {
        let config = parse("[scoring]\naggregate = \"median\"\n");

        assert_eq!(config.scoring.aggregate, Aggregate::Max);
        assert_eq!(
            config.warnings,
            vec![ConfigWarning::UnknownAggregate {
                value: "median".to_owned()
            }]
        );
    }

    #[test]
    fn the_aggregate_defaults_to_max_and_the_weights_to_their_plan_values() {
        let config = parse("");
        assert_eq!(config.scoring.aggregate, Aggregate::Max);
        assert_eq!(config.scoring.top_weight, DEFAULT_TOP_WEIGHT);
        assert_eq!(config.scoring.coverage_weight, DEFAULT_COVERAGE_WEIGHT);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);

        let config = parse(
            "[scoring]\naggregate = \"coverage\"\ntop_weight = 0.25\ncoverage_weight = 0.05\n",
        );
        assert_eq!(config.scoring.aggregate, Aggregate::Coverage);
        assert_eq!(config.scoring.top_weight, 0.25);
        assert_eq!(config.scoring.coverage_weight, 0.05);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn a_zero_half_life_disables_decay_without_warning() {
        let config = parse("[decay]\nhalf_life_days = 0\n");
        assert_eq!(config.decay.half_life_days, 0.0);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn a_negative_half_life_warns_and_falls_back() {
        let config = parse("[decay]\nhalf_life_days = -5\n");

        assert_eq!(config.decay.half_life_days, DEFAULT_HALF_LIFE_DAYS);
        assert!(
            config
                .warnings
                .iter()
                .any(|w| matches!(w, ConfigWarning::NegativeHalfLife { .. }))
        );
    }

    // ───────────────────────────── path hints ────────────────────────────

    #[test]
    fn directory_hints_match_root_and_nested_paths() {
        let config = parse("[paths]\n\"decisions/\" = \"decision\"\n");

        assert_eq!(config.path_type_hint("decisions/a.md"), Some("decision"));
        assert_eq!(config.path_type_hint("q4/decisions/a.md"), Some("decision"));
        assert_eq!(config.path_type_hint("notes/a.md"), None);
        // A shared prefix is not a segment match.
        assert_eq!(config.path_type_hint("decisions-archive/a.md"), None);
    }

    #[test]
    fn glob_hints_are_matched_as_globs() {
        let config = parse("[paths]\n\"**/adr/*.md\" = \"decision\"\n");

        assert_eq!(config.path_type_hint("adr/0001.md"), Some("decision"));
        assert_eq!(config.path_type_hint("q4/adr/0001.md"), Some("decision"));
        assert_eq!(config.path_type_hint("adr/0001.txt"), None);
    }

    #[test]
    fn the_most_specific_path_hint_wins() {
        let config =
            parse("[paths]\n\"decisions/\" = \"decision\"\n\"decisions/drafts/\" = \"idea\"\n");

        assert_eq!(config.path_type_hint("decisions/a.md"), Some("decision"));
        assert_eq!(
            config.path_type_hint("decisions/drafts/a.md"),
            Some("idea"),
            "the nested hint must not be shadowed by the broader one"
        );
    }

    #[test]
    fn containing_segments_is_byte_safe() {
        assert!(contains_path_segments("decisions/a.md", "decisions"));
        assert!(contains_path_segments("a/decisions/b/c.md", "decisions"));
        assert!(contains_path_segments("a/decisions", "decisions"));
        assert!(!contains_path_segments("decisionsx/a.md", "decisions"));
        assert!(!contains_path_segments("a.md", "decisions"));
        assert!(!contains_path_segments("a/decisions/b.md", ""));

        // Multi-byte content around the match must not panic or mis-slice.
        assert!(contains_path_segments(
            "日本語/decisions/メモ.md",
            "decisions"
        ));
        assert!(!contains_path_segments("日本語/メモ.md", "decisions"));
    }

    // ────────────────────────────── excludes ─────────────────────────────

    #[test]
    fn exclude_globs_hide_matching_paths() {
        let config = parse("[index]\nexclude = [\"archive/private/**\", \"**/*.draft.md\"]\n");

        assert!(config.is_excluded("archive/private/secret.md"));
        assert!(config.is_excluded("notes/wip.draft.md"));
        assert!(!config.is_excluded("archive/public/ok.md"));
        assert!(!config.is_excluded("notes/wip.md"));
    }

    #[test]
    fn no_exclude_table_excludes_nothing() {
        let config = parse("");
        assert!(!config.is_excluded("archive/private/secret.md"));
    }

    #[test]
    fn an_invalid_exclude_glob_warns_and_is_skipped() {
        let config = parse("[index]\nexclude = [\"[unclosed\", \"ok/**\"]\n");

        assert!(
            config
                .warnings
                .iter()
                .any(|w| matches!(w, ConfigWarning::InvalidGlob { .. }))
        );
        // The valid pattern still works.
        assert!(config.is_excluded("ok/file.md"));
    }

    #[test]
    fn a_pruned_tree_hides_its_directory_and_everything_below_it() {
        let mut config = parse("");
        let prune = Prune {
            prefix: "archive".to_owned(),
            owner: "context".to_owned(),
        };
        config.prune_tree(prune.clone());
        config.prune_tree(prune);

        assert!(config.is_excluded("archive") && config.is_excluded("archive/deep/old.md"));
        assert_eq!(config.prune_owner("archive/old.md"), Some("context"));
        // A name that merely starts with the same characters is another tree.
        assert!(!config.is_excluded("archive-notes/old.md"));
        assert_eq!(config.prune_owner("notes/old.md"), None);
        // The same prune twice is one entry, so a message names it once.
        assert_eq!(config.pruned.len(), 1);
    }

    // ────────────────────────────── embedding alpha ──────────────────────

    #[test]
    fn alpha_defaults_to_the_spec_value() {
        let config = parse("");
        assert_eq!(config.embedding.alpha, 0.5);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn alpha_is_read_from_the_embedding_table() {
        let config = parse("[embedding]\nalpha = 0.35\n");
        assert_eq!(config.embedding.alpha, 0.35);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn an_out_of_range_alpha_warns_and_is_clamped() {
        for (text, expected) in [("-0.5", 0.0), ("1.5", 1.0)] {
            let config = parse(&format!("[embedding]\nalpha = {text}\n"));
            assert_eq!(config.embedding.alpha, expected, "alpha {text}");
            assert!(
                config
                    .warnings
                    .iter()
                    .any(|w| matches!(w, ConfigWarning::AlphaOutOfRange { .. })),
                "alpha {text} should warn: {:?}",
                config.warnings
            );
        }
    }

    #[test]
    fn a_nan_alpha_warns_and_uses_the_default() {
        let config = parse("[embedding]\nalpha = nan\n");
        assert_eq!(config.embedding.alpha, 0.5);
        assert!(
            config
                .warnings
                .iter()
                .any(|w| matches!(w, ConfigWarning::AlphaOutOfRange { .. })),
            "{:?}",
            config.warnings
        );
    }

    // ────────────────────────────── title boost ──────────────────────────

    #[test]
    fn the_title_boost_defaults_to_zero() {
        let config = parse("");
        assert_eq!(config.scoring.title_boost, 0.0);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn the_title_boost_is_read_from_the_scoring_table() {
        let config = parse("[scoring]\ntitle_boost = 1.0\n");
        assert_eq!(config.scoring.title_boost, 1.0);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn a_configured_title_boost_outside_the_range_warns_before_it_is_clamped() {
        for (text, expected) in [("-0.5", 0.0), ("1.5", 1.0), ("7", 1.0)] {
            let config = parse(&format!("[scoring]\ntitle_boost = {text}\n"));
            assert_eq!(config.scoring.title_boost, expected, "title_boost {text}");
            let wanted = format!("`scoring.title_boost` is {text}; expected a number in [0, 1]");
            assert!(
                config.warnings.iter().any(|w| w.to_string() == wanted),
                "title_boost {text} should warn with the configured value: {:?}",
                config.warnings
            );
        }
    }

    #[test]
    fn a_nan_title_boost_warns_and_uses_the_default() {
        let config = parse("[scoring]\ntitle_boost = nan\n");
        assert_eq!(config.scoring.title_boost, 0.0);
        assert!(
            config
                .warnings
                .iter()
                .any(|w| matches!(w, ConfigWarning::TitleBoostOutOfRange { .. })),
            "{:?}",
            config.warnings
        );
    }

    #[test]
    fn an_empty_scoring_table_keeps_the_zero_default() {
        let config = parse("[scoring]\nmin_results = 3\n");
        assert_eq!(config.scoring.title_boost, 0.0);
    }

    // ───────────────────────────── BM25 constants ────────────────────────

    #[test]
    fn the_bm25_constants_default_to_the_shipped_values() {
        let config = parse("");
        assert_eq!(config.scoring.bm25_b, 0.75);
        assert_eq!(config.scoring.bm25_k1, 1.2);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn the_bm25_constants_are_read_from_the_scoring_table() {
        let config = parse("[scoring]\nbm25_b = 0.25\nbm25_k1 = 0.9\n");
        assert_eq!(config.scoring.bm25_b, 0.25);
        assert_eq!(config.scoring.bm25_k1, 0.9);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    #[test]
    fn a_bm25_constant_outside_its_range_warns_and_falls_back() {
        // `b > 1` rewards length and `k1 <= 0` divides by a chunk length that
        // can be zero, so neither is a ranking any corpus can want.
        for (table, b, k1) in [
            ("bm25_b = 1.5", 0.75, 1.2),
            ("bm25_b = -0.1", 0.75, 1.2),
            ("bm25_k1 = 0.0", 0.75, 1.2),
            ("bm25_k1 = 9", 0.75, 1.2),
        ] {
            let config = parse(&format!("[scoring]\n{table}\n"));
            assert_eq!(config.scoring.bm25_b, b, "{table}");
            assert_eq!(config.scoring.bm25_k1, k1, "{table}");
            assert!(
                config
                    .warnings
                    .iter()
                    .any(|w| matches!(w, ConfigWarning::Bm25OutOfRange { .. })),
                "{table} should warn: {:?}",
                config.warnings
            );
        }
    }

    #[test]
    fn the_bm25_boundaries_are_usable() {
        // The ends of each documented range are values, not typos.
        let config = parse("[scoring]\nbm25_b = 0.0\nbm25_k1 = 3.0\n");
        assert_eq!(config.scoring.bm25_b, 0.0);
        assert_eq!(config.scoring.bm25_k1, 3.0);
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    // ───────────────────────────── corpus id ─────────────────────────────

    #[test]
    fn a_corpus_id_that_breaks_link_syntax_warns() {
        for value in ["\"\"", "\"with space\"", "\"has:colon\"", "\"dir/name\""] {
            let config = parse(&format!("corpus_id = {value}\n"));
            assert!(
                config
                    .warnings
                    .iter()
                    .any(|w| matches!(w, ConfigWarning::InvalidCorpusId { .. })),
                "corpus_id {value} should warn"
            );
        }
    }

    #[test]
    fn a_plain_corpus_id_is_accepted() {
        let config = parse("corpus_id = \"third-brain\"\n");
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
    }

    // ─────────────────────────────── helpers ─────────────────────────────

    #[test]
    fn always_excluded_dirs_cover_index_and_git() {
        assert!(is_always_excluded_dir(OsStr::new(".janus")));
        assert!(is_always_excluded_dir(OsStr::new(".git")));
        assert!(is_always_excluded_dir(OsStr::new("node_modules")));
        assert!(!is_always_excluded_dir(OsStr::new("notes")));
    }

    #[test]
    fn always_excluded_dirs_cover_non_dot_tool_caches() {
        for name in [
            "__pycache__",
            "venv",
            "System Volume Information",
            "$RECYCLE.BIN",
        ] {
            assert!(
                is_always_excluded_dir(OsStr::new(name)),
                "{name} can hold no Markdown and can be large"
            );
        }
    }

    #[test]
    fn plausible_document_folders_are_not_hardcoded_as_excluded() {
        // These are usually generated, but a vault may keep notes there, and
        // silently hiding a document is worse than walking a directory. They
        // belong in `[index] exclude`, where the owner can see them.
        for name in ["build", "dist", "vendor", "Pods", "docs", "notes"] {
            assert!(
                !is_always_excluded_dir(OsStr::new(name)),
                "{name} must stay configurable, not hardcoded"
            );
        }
    }

    #[test]
    fn dot_directories_need_no_entry_in_the_exclusion_list() {
        // `.venv`, `.next`, `.tox` and friends are pruned by the hidden-file
        // rule; listing them here would imply the list is what protects them.
        for name in [".venv", ".next", ".tox", ".mypy_cache", ".gradle"] {
            assert!(
                !is_always_excluded_dir(OsStr::new(name)),
                "{name} is already covered by the hidden rule; do not duplicate it"
            );
        }
    }

    #[test]
    fn index_dir_resolves_relative_to_the_root_but_passes_absolute_paths() {
        let root = Path::new("/vault");

        assert_eq!(
            resolve_index_dir(root, Path::new(".janus")),
            PathBuf::from("/vault/.janus")
        );
        assert_eq!(
            resolve_index_dir(root, Path::new("/cache/context")),
            PathBuf::from("/cache/context"),
            "a read-only corpus may point its index elsewhere (§6.11)"
        );
    }

    // ──────────────────────── M0 behaviour, unchanged ─────────────────────

    #[test]
    fn test_resolve_vault_explicit() {
        let temp_dir = tempfile::tempdir().unwrap();
        let path = temp_dir.path().to_path_buf();

        let resolved = resolve_vault(Some(path.clone())).unwrap();
        assert_eq!(resolved, path.canonicalize().unwrap());
    }

    #[test]
    fn test_resolve_vault_rejects_file() {
        let temp_dir = tempfile::tempdir().unwrap();
        let file = temp_dir.path().join("not-a-vault.md");
        fs::write(&file, "hello").unwrap();

        let result = resolve_vault(Some(file));
        assert!(matches!(result, Err(JanusError::VaultNotDirectory { .. })));
    }

    #[test]
    fn test_resolve_vault_missing_path_names_the_path() {
        let temp_dir = tempfile::tempdir().unwrap();
        let missing = temp_dir.path().join("does-not-exist");

        let err = resolve_vault(Some(missing.clone())).unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains(&missing.display().to_string()),
            "{message}"
        );
    }

    #[test]
    fn test_init_vault_success() {
        let temp_dir = tempfile::tempdir().unwrap();
        let root = temp_dir.path();

        let config_path = init_vault(root).unwrap();

        assert!(config_path.exists());
        assert!(root.join(".janus").is_dir());

        let content = fs::read_to_string(&config_path).unwrap();
        assert!(content.contains("index_dir = \".janus\""));
    }

    #[test]
    fn init_writes_a_config_that_loads() {
        let temp_dir = tempfile::tempdir().unwrap();
        let root = temp_dir.path();

        init_vault(root).unwrap();
        let config = Config::load(root).expect("the config init writes must be loadable");

        assert_eq!(config.corpus_id, "main");
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
        // The example documents the real defaults, so a fresh vault is explicit.
        assert_eq!(config.resolve_type("adr").name, "decision");
    }

    #[test]
    fn test_init_vault_twice_fails() {
        let temp_dir = tempfile::tempdir().unwrap();
        let root = temp_dir.path();

        init_vault(root).unwrap();
        let result = init_vault(root);
        assert!(matches!(result, Err(JanusError::ConfigExists { .. })));
    }

    #[test]
    fn test_init_vault_never_overwrites_config() {
        let temp_dir = tempfile::tempdir().unwrap();
        let root = temp_dir.path();

        init_vault(root).unwrap();
        let config_path = root.join(CONFIG_FILE);
        fs::write(&config_path, "sentinel = true\n").unwrap();

        let result = init_vault(root);

        assert!(matches!(result, Err(JanusError::ConfigExists { .. })));
        assert_eq!(
            fs::read_to_string(&config_path).unwrap(),
            "sentinel = true\n",
            "existing config must be byte-identical after a refused init"
        );
    }

    #[test]
    fn gitignore_recognizes_janus_variants() {
        for contents in [
            ".janus",
            ".janus/",
            "/.janus",
            "/.janus/",
            "target\n.janus\n",
        ] {
            assert!(
                gitignore_ignores_janus(contents),
                "should match: {contents:?}"
            );
        }
    }

    #[test]
    fn gitignore_ignores_noise() {
        for contents in [
            "",
            "# .janus is intentionally committed\n",
            ".janus-old\n",
            "subdir/.janus\n",
        ] {
            assert!(
                !gitignore_ignores_janus(contents),
                "should not match: {contents:?}"
            );
        }
    }
}
