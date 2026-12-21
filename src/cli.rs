//! Command-line surface: argument parsing and exit-code wiring (SPEC §9.1).
//!
//! This module only describes *what the user asked for*. It contains no
//! behaviour: `main` matches on [`Command`] and calls into the library. That
//! keeps the CLI a thin adapter, so the same operations can be exposed later
//! over MCP and JSON-RPC without duplicating a single decision (§9.5).

use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// The parsed command line.
///
/// Every subcommand accepts `--vault` because a corpus root is ambient
/// configuration, not an argument: requiring it on each invocation would make
/// the tool useless from an agent host that spawns a fresh process per turn.
/// `--workspace` is global for the same reason, so a user places both flags in
/// the same position. A command that reads one corpus and cannot federate
/// refuses it in `main`, where the command list lives (M6b-24).
#[derive(Debug, Parser)]
#[command(
    name = "janus",
    about = "Manage a janus knowledge vault",
    long_about = None,
)]
// The version is not declared here: it is answered in `main` before parsing,
// from the crate version and the index format (`crate::version`), because a
// format bump must move it and clap derives a compile-time version.
pub struct Cli {
    /// Corpus root. Falls back to `JANUS_VAULT`, then the current directory.
    #[arg(long, global = true, env = "JANUS_VAULT", value_name = "PATH")]
    pub vault: Option<PathBuf>,

    /// Workspace file. Falls back to `JANUS_WORKSPACE`, then the platform
    /// config directory
    #[arg(long, global = true, value_name = "PATH")]
    pub workspace: Option<PathBuf>,

    /// The operation to perform.
    #[command(subcommand)]
    pub command: Command,
}

/// When a long build prints its progress (M4D §3.6).
///
/// `auto` asks the terminal, once, at the edge. Nothing below `main` reads the
/// terminal, so a captured stderr — a test, CI, a pipe — is silent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Progress {
    /// Print only when stderr is a terminal.
    #[default]
    Auto,
    /// Print even when stderr is a file or a pipe.
    Always,
    /// Print nothing.
    Never,
}

/// The operations `janus` currently supports.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create janus.toml and .janus/ for a vault
    Init,

    /// Report which Markdown files the corpus contains and what was skipped
    Scan {
        /// Emit one JSON object on stdout instead of a table
        #[arg(long)]
        json: bool,

        /// Include the per-entry skip list, not just per-rule counts
        #[arg(long)]
        verbose: bool,
    },

    /// Aggregate every visible corpus problem into one report (§3.10)
    Doctor {
        /// Emit one JSON object on stdout instead of one line per check
        #[arg(long)]
        json: bool,
    },

    /// Report the declared relations that touch one document (§8.9)
    Graph {
        /// The corpus path of the document whose relations to report
        #[arg(value_name = "PATH")]
        path: PathBuf,

        /// Keep only this verb; repeat for several
        #[arg(long = "rel", value_name = "VERB")]
        rel: Vec<String>,

        /// Keep edges that began on or before this date: YYYY-MM-DD, YYYY-MM or YYYY
        #[arg(long, value_name = "DATE")]
        as_of: Option<String>,

        /// Emit one JSON object on stdout instead of the table
        #[arg(long)]
        json: bool,
    },

    /// Report each document's id, the rung behind it, and its match keys
    Ids {
        /// Restrict the report to these corpus paths
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,

        /// Emit one JSON object on stdout instead of the table
        #[arg(long)]
        json: bool,
    },

    /// Report confirmed path changes and display-only continuation hints
    Moves {
        /// Keep rows whose last-seen date is on or after this date: YYYY-MM-DD, YYYY-MM or YYYY
        #[arg(long, value_name = "DATE")]
        since: Option<String>,

        /// Emit one JSON object on stdout instead of the table
        #[arg(long)]
        json: bool,
    },

    /// Report unlinked pairs of similar documents (§3.12)
    SuggestLinks {
        /// Report pairs at or above this cosine: a number from 0 to 1
        #[arg(long, value_name = "X")]
        threshold: Option<String>,

        /// Read without resolving or loading an embedding model
        #[arg(long)]
        no_embeddings: bool,

        /// Emit one JSON object on stdout instead of the table
        #[arg(long)]
        json: bool,
    },

    /// Render the supersession chain that contains one document (§3.9)
    Lineage {
        /// The corpus path of the document whose chain to render
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,

        /// Render the chain of the top current search result for this query
        #[arg(long, value_name = "QUERY")]
        topic: Option<String>,

        /// Refuse instead of building or rebuilding; a read stays a read
        #[arg(long)]
        no_rebuild: bool,

        /// Read without resolving or loading an embedding model
        #[arg(long)]
        no_embeddings: bool,

        /// Report embedding progress: auto, always or never
        #[arg(long, value_name = "WHEN", value_enum, default_value = "auto")]
        progress: Progress,

        /// Emit one JSON object on stdout instead of the table
        #[arg(long)]
        json: bool,
    },

    /// Print one document's text (§9.2)
    Read {
        /// The corpus path of the document to print
        #[arg(value_name = "PATH")]
        path: PathBuf,

        /// Read one corpus of a workspace: primary (default), or a corpus id
        #[arg(long, value_name = "CORPUS")]
        corpus: Option<String>,

        /// Emit one JSON object on stdout instead of the text
        #[arg(long)]
        json: bool,
    },

    /// Report index freshness, the embedder and the cache (§2.6)
    Status {
        /// Emit one JSON object on stdout instead of the summary
        #[arg(long)]
        json: bool,
    },

    /// Change frontmatter keys of one document (§9.3)
    Set {
        /// The corpus path of the document to change
        #[arg(value_name = "PATH")]
        path: PathBuf,

        /// The content_hash a read returned
        #[arg(long, value_name = "H")]
        expect_hash: String,

        /// A key to write: `--key k=v`, or `--key k` to write `null`
        #[arg(long, value_name = "K[=V]", required_unless_present = "key_flow")]
        key: Vec<String>,

        /// A key whose value is a list: `--key-flow k=a,b` writes `[a, b]`.
        /// Repeat for each key. An empty value writes `[]`.
        #[arg(long, value_name = "K=V,V")]
        key_flow: Vec<String>,

        /// Insert a frontmatter block when the document has none
        #[arg(long)]
        create_frontmatter: bool,

        /// Report what would change and write nothing
        #[arg(long)]
        dry_run: bool,

        /// Emit the receipt as one JSON object on stdout, or the failure object
        #[arg(long)]
        json: bool,
    },

    /// Write one whole document: a frontmatter block, then the body (§9.3)
    #[command(group(
        clap::ArgGroup::new("mode").required(true).args(["create", "overwrite"])
    ))]
    Write {
        /// The corpus path of the document to write
        #[arg(value_name = "PATH")]
        path: PathBuf,

        /// A YAML file holding the frontmatter keys and their values
        #[arg(long, value_name = "FILE")]
        frontmatter: PathBuf,

        /// The body text: a file path, or `-` to read stdin
        #[arg(long, value_name = "FILE")]
        body: String,

        /// Write a path that does not exist; an existing path is refused
        #[arg(long)]
        create: bool,

        /// Replace a file the caller has read; needs --expect-hash
        #[arg(long, requires = "expect_hash")]
        overwrite: bool,

        /// The content_hash a read returned; required with --overwrite
        #[arg(long, value_name = "H")]
        expect_hash: Option<String>,

        /// Overwrite on purpose: skip the truncation guard (needs --overwrite)
        #[arg(long, requires = "overwrite")]
        force: bool,

        /// Report what would change and write nothing
        #[arg(long)]
        dry_run: bool,

        /// Emit the receipt as one JSON object on stdout, or the failure object
        #[arg(long)]
        json: bool,
    },

    /// Retire one document and record its successor in one call (§9.3)
    Supersede {
        /// The corpus path of the document to retire
        #[arg(value_name = "OLD")]
        old: PathBuf,

        /// The corpus path of the successor; it must not exist
        #[arg(value_name = "NEW")]
        new: PathBuf,

        /// The content_hash a read returned for the old document
        #[arg(long, value_name = "H")]
        expect_hash: String,

        /// Create the new document and leave the old one byte-identical
        #[arg(long)]
        append_only: bool,

        /// Report what would change and write nothing
        #[arg(long)]
        dry_run: bool,

        /// Emit the receipt as one JSON object on stdout, or the failure object
        #[arg(long)]
        json: bool,
    },

    /// Declare a document in another corpus as lineage for one of this corpus
    /// (§9.3)
    #[command(group(
        clap::ArgGroup::new("mode").required(true).args(["link_from", "adopt"])
    ))]
    Promote {
        /// The source document, as corpus:path
        #[arg(value_name = "SOURCE")]
        source: String,

        /// Link mode: the corpus path of the document that gains the link
        #[arg(long, value_name = "PATH", requires = "expect_hash", group = "mode")]
        link_from: Option<PathBuf>,

        /// Adopt mode: create a copy of the source in this corpus
        #[arg(long, group = "mode")]
        adopt: bool,

        /// The corpus path the copy is written at; defaults to the source's path
        #[arg(long, value_name = "PATH", requires = "adopt")]
        target_path: Option<PathBuf>,

        /// The content_hash a read returned; required with --link-from
        #[arg(long, value_name = "H")]
        expect_hash: Option<String>,

        /// Report what would change and write nothing
        #[arg(long)]
        dry_run: bool,

        /// Emit the receipt as one JSON object on stdout, or the failure object
        #[arg(long)]
        json: bool,
    },

    /// List the corpora a workspace names, with each index's freshness (§6.11)
    Corpora {
        /// Emit one JSON object on stdout instead of the table
        #[arg(long)]
        json: bool,
    },

    /// Answer tool calls as line-delimited JSON on stdin and stdout (§9.5)
    Rpc {
        /// Serve the write tools too, over the corpus a write names; without it
        /// every write name is refused
        #[arg(long)]
        allow_write: bool,
    },

    /// Serve the read tools over MCP, JSON-RPC 2.0 on stdin and stdout (§9.2)
    Mcp {
        /// Serve the write tools too, over the corpus a write names; without it
        /// every write name is refused
        #[arg(long)]
        allow_write: bool,
    },

    /// Report the chunks the corpus produces, without building an index
    Chunks {
        /// Emit one JSON object on stdout instead of the table
        #[arg(long)]
        json: bool,

        /// Append a truncated preview of each chunk's text
        #[arg(long)]
        text: bool,

        /// Cap the chunks reported per document
        #[arg(long, value_name = "N")]
        limit: Option<usize>,

        /// Restrict the report to these corpus paths
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
    },

    /// Build or refresh the lexical index (M3)
    Index {
        /// Re-tokenize every chunk instead of reusing tokens (§3.4)
        #[arg(long)]
        rebuild: bool,

        /// Index lexically and drop any vectors, even when a model resolves
        #[arg(long)]
        no_embeddings: bool,

        /// Report the receipt without writing anything
        #[arg(long)]
        dry_run: bool,

        /// Emit one JSON receipt on stdout instead of the summary
        #[arg(long)]
        json: bool,

        /// Report embedding progress: auto, always or never
        #[arg(long, value_name = "WHEN", value_enum, default_value = "auto")]
        progress: Progress,

        /// Re-tokenize these documents only; the index still covers the corpus
        #[arg(value_name = "PATH")]
        paths: Vec<PathBuf>,
    },

    /// Run one freshness pass and exit: the index as the corpus is now (R4)
    Watch {
        /// Index lexically and drop any vectors, even when a model resolves
        #[arg(long)]
        no_embeddings: bool,
    },

    /// Search the index: one result per document at its best chunk (§3.1)
    Search {
        /// The query text
        #[arg(value_name = "QUERY")]
        query: String,

        /// Ranking intent: current (default), history, evolution, exhaustive
        #[arg(long, value_name = "INTENT")]
        intent: Option<String>,

        /// Add a scope to the query set; may be repeated (§6.12)
        #[arg(long, value_name = "SCOPE")]
        scope: Vec<String>,

        /// Exclude global and shared-only matches; requires --scope (§9 gap 10)
        #[arg(long)]
        scope_only: bool,

        /// Maximum documents returned, after grouping
        #[arg(long, value_name = "N", default_value_t = crate::search::DEFAULT_LIMIT)]
        limit: usize,

        /// Restrict to these canonical types or configured aliases; repeatable
        #[arg(
            long = "type",
            visible_alias = "types",
            value_name = "TYPE",
            value_delimiter = ','
        )]
        types: Vec<String>,

        /// Restrict to these declared statuses; repeatable
        #[arg(long = "status", value_name = "STATUS", value_delimiter = ',')]
        statuses: Vec<String>,

        /// Restrict to documents carrying any of these tags
        #[arg(long, value_name = "T,..", value_delimiter = ',')]
        tags: Vec<String>,

        /// Override the per-type decay half-life in days (§9 gap 9)
        #[arg(long, value_name = "DAYS")]
        decay_half_life: Option<f64>,

        /// Include declared-superseded documents under intent=current (§3.2)
        #[arg(long)]
        include_superseded: bool,

        /// Select the valid-time window at this date: YYYY-MM-DD, YYYY-MM or YYYY
        #[arg(long, value_name = "DATE")]
        as_of: Option<String>,

        /// Corpora to read: primary (default), all, or a workspace id (§6.11)
        #[arg(long, value_name = "WHICH")]
        corpus: Option<String>,

        /// Refuse instead of building or rebuilding; a read stays a read
        #[arg(long)]
        no_rebuild: bool,

        /// Rank lexically without resolving or loading an embedding model
        #[arg(long)]
        no_embeddings: bool,

        /// Report embedding progress: auto, always or never
        #[arg(long, value_name = "WHEN", value_enum, default_value = "auto")]
        progress: Progress,

        /// Add the per-chunk diagnostic to the JSON rows: the three best chunk
        /// scores, the terms the document matches and its chunk counts
        #[arg(long)]
        explain: bool,

        /// Emit one JSON object on stdout instead of the table
        #[arg(long)]
        json: bool,
    },

    /// List authoritative facts: active decisions, specs, principles and goals (§3.6)
    Facts {
        /// Narrow the listing by relevance and report the score
        #[arg(long, value_name = "Q")]
        query: Option<String>,

        /// Restrict to documents carrying any of these tags
        #[arg(long, value_name = "T,..", value_delimiter = ',')]
        tags: Vec<String>,

        /// Restrict to these canonical types or configured aliases
        #[arg(long, value_name = "T,..", value_delimiter = ',')]
        types: Vec<String>,

        /// Add a scope to the query set; may be repeated (§6.12)
        #[arg(long, value_name = "SCOPE")]
        scope: Vec<String>,

        /// Exclude global and shared-only matches; requires --scope (§9 gap 10)
        #[arg(long)]
        scope_only: bool,

        /// Maximum facts returned
        #[arg(long, value_name = "N", default_value_t = crate::search::DEFAULT_LIMIT)]
        limit: usize,

        /// Corpora to read: primary (default), all, or a workspace id (§6.11)
        #[arg(long, value_name = "WHICH")]
        corpus: Option<String>,

        /// Refuse instead of building or rebuilding; a read stays a read
        #[arg(long)]
        no_rebuild: bool,

        /// List lexically without resolving or loading an embedding model
        #[arg(long)]
        no_embeddings: bool,

        /// Report embedding progress: auto, always or never
        #[arg(long, value_name = "WHEN", value_enum, default_value = "auto")]
        progress: Progress,

        /// Emit one JSON object on stdout instead of the table
        #[arg(long)]
        json: bool,
    },
}
