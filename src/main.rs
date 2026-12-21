//! Process entry point: argument parsing, tracing, exit codes.
//!
//! Everything here is wiring. Deliberately no behaviour lives in this file, so
//! the same operations can be exposed over MCP and JSON-RPC without duplicating
//! decisions (§9.5).

use std::io::{IsTerminal as _, Read as _, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use janus_mem::api::{Call, Failure, Tool, Writes};
use janus_mem::binary_owner::{self, Verdict};
use janus_mem::cli::{Cli, Command, Progress};
use janus_mem::clock::SystemClock;
use janus_mem::config::{self, Config};
use janus_mem::engine::{Engine, Fleet};
use janus_mem::error::JanusError;
use janus_mem::freshness;
use janus_mem::index::embed::{self, Embedder, ModelDirs, Resolved};
use janus_mem::link::Corpora;
use janus_mem::search::federate;
use janus_mem::{
    chunk, doctor, graph_cmd, ids, index, lineage, mcp, moves, read, rpc, scan, search, status,
    suggest, vault, workspace,
};
use tracing_subscriber::EnvFilter;

/// The directories a model may be read from, highest precedence first (V-25).
///
/// Built here, at the edge, so nothing below `main` reads `std::env`. The cache
/// is the same well-known location the model download of a later phase writes,
/// and it is never opened by `resolve` unless the configured name needs it.
fn model_dirs(config: &Config) -> ModelDirs {
    ModelDirs {
        config: config.embedding.model_dir.clone(),
        env: std::env::var_os("JANUS_MODEL_DIR").map(PathBuf::from),
        cache: model_cache(),
    }
}

/// The platform's model cache, without a dependency just to find it (§3.2).
fn model_cache() -> PathBuf {
    let base = match std::env::var_os("XDG_CACHE_HOME")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
    {
        Some(base) => base,
        None => std::env::temp_dir(),
    };
    base.join("fastembed")
}

/// The platform config directory for janus (§6.11): `$XDG_CONFIG_HOME/janus`,
/// `%APPDATA%\janus`, else `~/.config/janus`. Read here, once.
fn workspace_config_dir() -> PathBuf {
    let env = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let base = env("XDG_CONFIG_HOME")
        .or_else(|| env("APPDATA"))
        .map_or_else(
            || {
                env("HOME")
                    .map_or_else(std::env::temp_dir, PathBuf::from)
                    .join(".config")
            },
            PathBuf::from,
        );
    base.join("janus")
}

/// Resolves config × feature × model availability once, at the edge (§3.2).
///
/// Resolution itself is silent; each caller decides what to say. `janus index`
/// announces a degraded resolution (§3.6 row 1), a read leaves it to P2's
/// `degraded` field, and `--no-embeddings` is an explicit choice that earns no
/// line at all.
fn resolve_embedder(config: &Config) -> Resolved {
    embed::resolve(config, &model_dirs(config))
}

/// Resolves the embedder for a read, keeping the reason for `degraded`.
///
/// A read stays silent about a degraded resolution: the response's `degraded`
/// field is where that reason belongs, and printing it twice would make the
/// response and stderr disagree about the same fact. `--no-embeddings` resolves
/// nothing at all, so a machine without the model can still run it (V-14).
fn read_embedder(
    config: &Config,
    no_embeddings: bool,
) -> (Option<Box<dyn Embedder>>, Option<String>) {
    if no_embeddings {
        return (None, None);
    }
    match resolve_embedder(config) {
        Resolved::Ready(embedder) => (Some(embedder), None),
        Resolved::Degraded(reason, detail) => (None, Some(degraded_reason(reason, &detail))),
    }
}

/// The §3.6 row-1 wording for a reason `resolve` returned.
fn degraded_reason(reason: &str, detail: &str) -> String {
    match reason {
        "disabled" => "embeddings disabled in janus.toml; lexical only".to_owned(),
        "not compiled" => "embeddings not compiled; lexical only".to_owned(),
        other => format!("{other}: {detail}; lexical only"),
    }
}

/// The embedder a freshness pass embeds with: the corpus's own resolution.
///
/// The loop resolves per pass, so a model that appears or disappears between
/// passes changes the next pass, and a pass that cannot resolve one publishes
/// a lexical generation. Resolution never errors: a missing model degrades to
/// lexical, it does not fail a pass.
fn loop_embedder(config: &Config) -> Option<Box<dyn Embedder>> {
    match resolve_embedder(config) {
        Resolved::Ready(embedder) => Some(embedder),
        Resolved::Degraded(..) => None,
    }
}

/// Resolves `--progress` once, at the edge (M4D §3.6).
///
/// `auto` asks the terminal; every other value is a plain answer. This is the
/// only place that reads the terminal, so a captured stderr is silent on any
/// machine and no library path depends on whether a test runs in a TTY.
fn progress_enabled(mode: Progress) -> bool {
    match mode {
        Progress::Always => true,
        Progress::Never => false,
        Progress::Auto => std::io::stderr().is_terminal(),
    }
}

fn init_tracing() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("janus=info")),
        )
        // stderr, never stdout: stdout is the results stream, and later the MCP
        // protocol stream, which must not be polluted by log lines (§8.2).
        .with_writer(std::io::stderr)
        .init();
}

fn run(cli: Cli) -> Result<ExitCode, JanusError> {
    // One flag for every command, so a command that reads one corpus must refuse
    // it here, before any work, rather than parse it and ignore it.
    let workspace = cli.workspace;
    refuse_workspace(&cli.command, workspace.as_deref())?;

    let result: Result<(), JanusError> = match cli.command {
        // `init` creates a corpus, so it must *not* search for an existing one:
        // running it in a subdirectory of a vault should not silently adopt the
        // parent. It uses the M0 rule — explicit path, else the working
        // directory.
        Command::Init => {
            let root = config::resolve_vault(cli.vault)?;
            tracing::info!(vault = %root.display(), "vault resolved");

            let config_path = config::init_vault(&root)?;
            println!("Initialized empty Janus vault in {}", config_path.display());
            println!("Hint: Edit janus.toml to customize vault settings.");
            Ok(())
        }

        // Read commands discover the corpus upwards, so `janus scan` works from
        // anywhere inside a vault (§6.1).
        Command::Scan { json, verbose } => {
            let (root, config) = corpus_config(workspace, cli.vault)?;
            scan::run(
                &root,
                &config,
                &SystemClock,
                scan::Options { json, verbose },
            )
        }

        // A diagnostic reads the walk and the published generation. It takes
        // no lock, builds nothing and writes nothing (M5 §3.10, M5-12). It reads
        // the workspace for the one fact its graph half needs: which corpora a
        // qualified link may reach (M7-37).
        Command::Doctor { json } => {
            let (root, config, found) = corpus_and_workspace(workspace, cli.vault)?;
            tracing::info!(vault = %root.display(), "corpus resolved");

            return doctor::run(
                &root,
                &config,
                &SystemClock,
                doctor::Options { json },
                found.as_ref(),
            );
        }

        // Declared relations are a read like `ids`: one walk, one ladder, and
        // the recorded alias table when a generation exists (§8.9).
        Command::Graph {
            path,
            rel,
            as_of,
            json,
        } => {
            let root = vault::resolve_corpus(cli.vault)?;
            tracing::info!(vault = %root.display(), "corpus resolved");

            let config = Config::load(&root)?;
            let as_of = as_of.as_deref().map(search::parse_as_of).transpose()?;
            graph_cmd::run(
                &root,
                &config,
                &SystemClock,
                graph_cmd::Options {
                    path,
                    rels: rel,
                    as_of,
                    json,
                },
            )
        }

        // Identity is a read like `scan`: it answers from the last published
        // generation and never builds one (M5 §3.1).
        Command::Ids { paths, json } => {
            let root = vault::resolve_corpus(cli.vault)?;
            tracing::info!(vault = %root.display(), "corpus resolved");

            let config = Config::load(&root)?;
            ids::run(&root, &config, &SystemClock, ids::Options { json, paths })
        }

        // Moves are a read like `ids`: the published generation already holds
        // the path history and the hints, so nothing is built or refreshed.
        Command::Moves { since, json } => {
            let root = vault::resolve_corpus(cli.vault)?;
            tracing::info!(vault = %root.display(), "corpus resolved");

            let since = since.as_deref().map(moves::parse_since).transpose()?;
            let config = Config::load(&root)?;
            moves::run(&root, &config, &SystemClock, moves::Options { json, since })
        }

        // Suggestions are a read: the pairs are scored from the published rows,
        // so nothing is built, refreshed or written (M5 §3.12).
        Command::SuggestLinks {
            threshold,
            no_embeddings,
            json,
        } => {
            let root = vault::resolve_corpus(cli.vault)?;
            tracing::info!(vault = %root.display(), "corpus resolved");

            let threshold = threshold
                .as_deref()
                .map_or(Ok(suggest::DEFAULT_THRESHOLD), suggest::parse_threshold)?;
            let config = Config::load(&root)?;
            let (embedder, _reason) = read_embedder(&config, no_embeddings);
            suggest::run(
                &root,
                &config,
                &SystemClock,
                embedder.as_deref(),
                suggest::Options { threshold, json },
            )
        }

        // The chain is a read like `search`: it refreshes, never builds under
        // `--no-rebuild`, and never writes a vault file (M5 §3.9).
        Command::Lineage {
            path,
            topic,
            no_rebuild,
            no_embeddings,
            progress,
            json,
        } => {
            let root = vault::resolve_corpus(cli.vault)?;
            tracing::info!(vault = %root.display(), "corpus resolved");

            let config = Config::load(&root)?;
            let progress = progress_enabled(progress);
            // A read passes the embedder so a rebuild it triggers still
            // produces the generation this process would build (V-21 row 5).
            let (embedder, _reason) = read_embedder(&config, no_embeddings);
            lineage::run(
                &root,
                &config,
                &SystemClock,
                embedder.as_deref(),
                lineage::Options {
                    path,
                    topic,
                    json,
                    no_rebuild,
                    no_embeddings,
                    progress,
                },
                // `janus lineage` reads one corpus: a chain that crosses into
                // another one is served by `get_lineage` (M7-37).
                &Corpora::none(),
            )
        }

        // A read answers through the fleet, so the CLI tests the function the
        // rpc loop and the MCP server call (§3.3).
        Command::Read { path, corpus, json } => {
            let fleet = resolve_fleet(workspace, cli.vault, false, Writes::off("janus read"))?;
            let mut params = serde_json::json!({ "path": path.to_string_lossy() });
            if let Some(corpus) = corpus {
                params["corpus"] = serde_json::Value::String(corpus);
            }
            call_tool(&fleet, Tool::ReadDocument, params, json, read::render)
        }

        // A status call answers from the manifest and one walk. It builds
        // nothing and takes no lock, so it works while a writer holds the index.
        // In a workspace it also lists every corpus the workspace names.
        Command::Status { json } => {
            let fleet = status_fleet(workspace, cli.vault, Writes::off("janus status"))?;
            // `status` is the command a person runs to ask "can this write?", so
            // a config warning belongs here too, once, on stderr (case 4.6).
            print_config_warnings(&fleet);
            call_tool(
                &fleet,
                Tool::Status,
                serde_json::json!({}),
                json,
                status::render,
            )
        }

        // The first CLI write. Typing the command is the consent, so it needs
        // no `--allow-write`: that flag gates the two server surfaces (M7-15).
        // A path names its corpus with a `corpus:path` qualifier, and a bare
        // path is the primary's (M7-38).
        Command::Set {
            path,
            expect_hash,
            key,
            key_flow,
            create_frontmatter,
            dry_run,
            json,
        } => {
            let fleet = resolve_fleet(
                workspace,
                cli.vault,
                false,
                Writes::new("janus set", true, false),
            )?;
            let params = serde_json::json!({
                "path": path.to_string_lossy(),
                "patch": patch(&key, &key_flow)?,
                "expected_hash": expect_hash,
                "create_frontmatter": create_frontmatter,
                "dry_run": dry_run,
            });
            let answer = fleet.answer(&Call::new(Tool::UpdateFrontmatter, params))?;
            if json {
                // The receipt is the shape a consumer reads (§2.3, §9.4).
                emit_json(&answer);
            } else {
                // A closed pipe is not a command failure (`janus set … | head`).
                let _ = render_receipt(&answer, &mut std::io::stdout().lock());
            }
            Ok(())
        }

        // A whole-file write. Like `set`, it is a typed command, so it needs no
        // `--allow-write` (M7-15), and it reads a workspace (M7-38).
        Command::Write {
            path,
            frontmatter,
            body,
            create,
            overwrite,
            expect_hash,
            force,
            dry_run,
            json,
        } => {
            let fleet = resolve_fleet(
                workspace,
                cli.vault,
                false,
                Writes::new("janus write", true, false),
            )?;
            let mode = if create && !overwrite {
                "create"
            } else {
                "overwrite"
            };
            let params = serde_json::json!({
                "path": path.to_string_lossy(),
                "frontmatter": frontmatter_object(&frontmatter)?,
                "body": body_text(&body)?,
                "mode": mode,
                "expected_hash": expect_hash,
                "force": force,
                "dry_run": dry_run,
            });
            let answer = fleet.answer(&Call::new(Tool::WriteDocument, params))?;
            if json {
                emit_json(&answer);
            } else {
                let _ = render_receipt(&answer, &mut std::io::stdout().lock());
            }
            Ok(())
        }

        // The two-file write. Like `set` and `write`, a typed command is the
        // consent, so it needs no `--allow-write` (M7-15), and it reads a
        // workspace (M7-38). `--expect-hash` is required (M7-51).
        Command::Supersede {
            old,
            new,
            expect_hash,
            append_only,
            dry_run,
            json,
        } => {
            let fleet = resolve_fleet(
                workspace,
                cli.vault,
                false,
                Writes::new("janus supersede", true, false),
            )?;
            let params = serde_json::json!({
                "old_path": old.to_string_lossy(),
                "expected_hash": expect_hash,
                "new_path": new.to_string_lossy(),
                "append_only": append_only,
                "dry_run": dry_run,
            });
            let answer = fleet.answer(&Call::new(Tool::SupersedeDocument, params))?;
            if json {
                emit_json(&answer);
            } else {
                let _ = render_receipt(&answer, &mut std::io::stdout().lock());
            }
            Ok(())
        }

        // The cross-corpus write. A typed command is the consent, so it needs
        // no `--allow-write` (M7-15), and it reads a workspace: the source lives
        // in another corpus and the policy that resolves the written link lives
        // in the file (M7-38, M7-37).
        Command::Promote {
            source,
            link_from,
            adopt,
            target_path,
            expect_hash,
            dry_run,
            json,
        } => {
            let fleet = resolve_fleet(
                workspace,
                cli.vault,
                false,
                Writes::new("janus promote", true, false),
            )?;
            // One flag per mode names the file the call writes: the document
            // that gains the link, or the path of the copy.
            let target = if adopt { target_path } else { link_from };
            let params = serde_json::json!({
                "source": source,
                "target_path": target.map(|path| path.to_string_lossy().into_owned()),
                "mode": if adopt { "adopt" } else { "link" },
                "expected_hash": expect_hash,
                "dry_run": dry_run,
            });
            let answer = fleet.answer(&Call::new(Tool::PromoteDocument, params))?;
            if json {
                emit_json(&answer);
            } else {
                let _ = render_receipt(&answer, &mut std::io::stdout().lock());
            }
            Ok(())
        }

        // The first command that reads a workspace. Resolution happens here,
        // at the edge, and arrives below as a value (§5.1 of SPEC, §6.11).
        Command::Corpora { json } => {
            let path = workspace::resolve(
                workspace,
                std::env::var_os("JANUS_WORKSPACE").map(PathBuf::from),
                &workspace_config_dir(),
            )?;
            tracing::info!(workspace = %path.display(), "workspace resolved");

            let resolved = workspace::Workspace::load(&path)?;
            workspace::run(&resolved, workspace::Options { json })
        }

        // The rpc loop answers tool calls over stdin and stdout (§3.5). A
        // startup failure exits before the loop starts; every failure after
        // that is a response line, so a caller never loses its session. The
        // flag becomes the fleet's write switch, and it is read here once
        // (M7-15, M7-36).
        Command::Rpc { allow_write } => {
            let fleet = resolve_fleet(
                workspace,
                cli.vault,
                false,
                Writes::new("janus rpc", allow_write, false),
            )?;
            rpc::run(
                &fleet,
                &mut std::io::stdin().lock(),
                &mut std::io::stdout().lock(),
            );
            Ok(())
        }

        // The MCP server is the same corpora behind a second protocol. A startup
        // failure exits before the loop starts; every failure after that is an
        // answer, so a client never loses its session (§3.6).
        Command::Mcp { allow_write } => {
            let fleet = resolve_fleet(
                workspace,
                cli.vault,
                false,
                Writes::new("janus mcp", allow_write, false),
            )?;
            // A server states its config warnings when a read builds a
            // generation, which is where `search::prepare` prints them. Printing
            // them here too would say the same line twice in one session.
            mcp::run(
                &fleet,
                &mut std::io::stdin().lock(),
                &mut std::io::stdout().lock(),
            );
            Ok(())
        }

        // Chunking is a read command too: it shares the discovery, resolution and
        // identity pipeline with `scan` and stops one step later (M2 phase 3).
        Command::Chunks {
            json,
            text,
            limit,
            paths,
        } => {
            let root = vault::resolve_corpus(cli.vault)?;
            tracing::info!(vault = %root.display(), "corpus resolved");

            let config = Config::load(&root)?;
            chunk::dump::run(
                &root,
                &config,
                &SystemClock,
                chunk::dump::Options {
                    json,
                    text,
                    limit,
                    paths,
                },
            )
        }

        // The only command that writes the cache. Discovery matches `scan`
        // exactly, so the index cannot disagree with the report (§3.4).
        Command::Index {
            rebuild,
            no_embeddings,
            dry_run,
            json,
            progress,
            paths,
        } => {
            // The config carries the workspace's prune, so the walk that counts
            // is the walk that publishes: one config, one file list, one number
            // (M6b-26, M6b-30).
            let (root, config) = corpus_config(workspace, cli.vault)?;
            let progress = progress_enabled(progress);
            // `--no-embeddings` is a statement about the generation, so it skips
            // resolution entirely: no model is loaded for a lexical build, and
            // the flag is an explicit choice, so it prints nothing.
            let embedder = if no_embeddings {
                None
            } else {
                match resolve_embedder(&config) {
                    Resolved::Ready(embedder) => Some(embedder),
                    Resolved::Degraded(reason, detail) => {
                        tracing::warn!("embeddings unavailable ({reason}): {detail}; lexical only");
                        None
                    }
                }
            };
            index::cmd::run(
                &root,
                &config,
                &SystemClock,
                embedder.as_deref(),
                &index::cmd::Options {
                    rebuild,
                    dry_run,
                    json,
                    progress,
                    paths,
                },
            )
        }

        // One measure-decide-act pass, then the exit code (R4, SPEC §8.4).
        // A disabled loop says so and exits: the config is the switch, and an
        // explicit pass on a disabled corpus is a documented state, not an error.
        Command::Watch { no_embeddings } => {
            let (root, config) = corpus_config(workspace, cli.vault)?;
            for warning in &config.warnings {
                eprintln!("warning: {warning}");
            }
            if !config.freshness.enabled {
                eprintln!(
                    "freshness: disabled; set [freshness] enabled = true in janus.toml \
                     to keep the index updated"
                );
                return Ok(ExitCode::SUCCESS);
            }
            let factory: freshness::Factory = if no_embeddings {
                Box::new(|_config: &Config| None)
            } else {
                Box::new(loop_embedder)
            };
            let index_dir = config::resolve_index_dir(&root, &config.index_dir);
            let mut loop_ =
                freshness::Loop::new(root.clone(), index_dir, factory, Arc::new(SystemClock));
            match loop_.tick()? {
                freshness::TickOutcome::Disabled => eprintln!("freshness: disabled"),
                freshness::TickOutcome::Unchanged => {
                    eprintln!("freshness: the index is current")
                }
                freshness::TickOutcome::Updated {
                    full,
                    reason,
                    stats,
                } => eprintln!(
                    "freshness: {} ({reason}): {} documents rebuilt",
                    if full { "rebuilt" } else { "refreshed" },
                    stats.rebuilt
                ),
            }
            Ok(())
        }

        // Reads load or rebuild a validated generation and print at most one
        // stale diagnostic; the ranking decisions all live in `search` (§9.5).
        Command::Search {
            query,
            intent,
            scope,
            scope_only,
            limit,
            types,
            statuses,
            tags,
            decay_half_life,
            include_superseded,
            as_of,
            corpus,
            no_rebuild,
            no_embeddings,
            progress,
            explain,
            json,
        } => {
            // The default binary path is owned by scripts/install.sh. A bare
            // `cargo install --path .` lands there with the default feature
            // set and answers with silently degraded ranking (2026-11-24,
            // third occurrence), so a binary that lost its path refuses to
            // serve. The override is read here, at the edge.
            let ignore_owner =
                std::env::var_os("JANUS_IGNORE_BINARY_OWNER").is_some_and(|value| value == "1");
            if !ignore_owner
                && let Verdict::Replaced { path, installer } = binary_owner::self_verdict()
            {
                return Err(JanusError::BinaryReplaced { path, installer });
            }

            // Parsed and expanded at the edge, so the answer already holds the
            // first day of a short form and the echo cannot disagree (§3.8).
            let as_of = as_of.as_deref().map(search::parse_as_of).transpose()?;
            let progress = progress_enabled(progress);
            let options = |embedding_reason: Option<String>| search::Options {
                query: query.clone(),
                intent: intent.clone(),
                scopes: scope.clone(),
                scope_only,
                limit,
                types: types.clone(),
                statuses: statuses.clone(),
                tags: tags.clone(),
                decay_half_life,
                include_superseded,
                as_of,
                no_rebuild,
                no_embeddings,
                embedding_reason,
                progress,
                explain,
                json,
            };
            let choice = federate::Choice::parse(corpus.as_deref());
            match query_workspace(workspace, cli.vault.is_some())? {
                Some(found) => {
                    let fleet =
                        workspace_fleet(&found, no_embeddings, Writes::off("janus search"))?;
                    let (targets, notes) = fleet.scope(&choice)?;
                    federate::run_search(&targets, &SystemClock, options(None), notes)
                }
                None => {
                    choice.require_single()?;
                    let root = vault::resolve_corpus(cli.vault)?;
                    tracing::info!(vault = %root.display(), "corpus resolved");

                    let config = Config::load(&root)?;
                    // A read passes the embedder so a rebuild it triggers still
                    // produces the generation this process would build (V-21
                    // row 5); whether it asks for the rows is `search`'s
                    // decision from α.
                    let (embedder, embedding_reason) = read_embedder(&config, no_embeddings);
                    search::run(
                        &root,
                        &config,
                        &SystemClock,
                        embedder.as_deref(),
                        options(embedding_reason),
                    )
                }
            }
        }

        Command::Facts {
            query,
            tags,
            types,
            scope,
            scope_only,
            limit,
            corpus,
            no_rebuild,
            no_embeddings,
            progress,
            json,
        } => {
            let progress = progress_enabled(progress);
            let options = |embedding_reason: Option<String>| search::facts::Options {
                query: query.clone(),
                tags: tags.clone(),
                types: types.clone(),
                scopes: scope.clone(),
                scope_only,
                limit,
                no_rebuild,
                no_embeddings,
                embedding_reason,
                progress,
                json,
            };
            let choice = federate::Choice::parse(corpus.as_deref());
            match query_workspace(workspace, cli.vault.is_some())? {
                Some(found) => {
                    let fleet = workspace_fleet(&found, no_embeddings, Writes::off("janus facts"))?;
                    let (targets, notes) = fleet.scope(&choice)?;
                    federate::run_facts(&targets, &SystemClock, &options(None), notes)
                }
                None => {
                    choice.require_single()?;
                    let root = vault::resolve_corpus(cli.vault)?;
                    tracing::info!(vault = %root.display(), "corpus resolved");

                    let config = Config::load(&root)?;
                    let (embedder, embedding_reason) = read_embedder(&config, no_embeddings);
                    search::facts::run(
                        &root,
                        &config,
                        &SystemClock,
                        embedder.as_deref(),
                        &options(embedding_reason),
                    )
                }
            }
        }
    };
    result.map(|()| ExitCode::SUCCESS)
}

/// Answers one tool call as the CLI does: the envelope as JSON, or the human
/// form. A failure comes back as an error, so `main` maps it to an exit code.
///
/// The fleet is built here, at the edge, with the clock and the embedders this
/// process resolved, so a rebuild a call triggers publishes this process's
/// generation (V-21 row 5).
fn call_tool(
    fleet: &Fleet,
    tool: Tool,
    params: serde_json::Value,
    json: bool,
    render: fn(&serde_json::Value, &mut dyn Write) -> std::io::Result<()>,
) -> Result<(), JanusError> {
    let answer = fleet.answer(&Call::new(tool, params))?;
    if json {
        emit_json(&answer);
        return Ok(());
    }
    // A closed pipe is not a failure (`janus read | head`).
    let _ = render(&answer, &mut std::io::stdout().lock());
    Ok(())
}

/// The corpora one command answers from (§6.11).
///
/// One resolution path for every surface: a workspace when one names the
/// command, otherwise the one corpus the command already read.
fn resolve_fleet(
    explicit: Option<PathBuf>,
    root: Option<PathBuf>,
    no_embeddings: bool,
    writes: Writes,
) -> Result<Fleet, JanusError> {
    match query_workspace(explicit, root.is_some())? {
        Some(found) => workspace_fleet(&found, no_embeddings, writes),
        None => {
            let root = vault::resolve_corpus(root)?;
            tracing::info!(vault = %root.display(), "corpus resolved");

            let config = Config::load(&root)?;
            Ok(single_fleet(root, config, no_embeddings, writes))
        }
    }
}

/// Every corpus one workspace names, with the workspace's warnings printed.
///
/// The embedder stays unresolved until a corpus is read, so a query that names
/// the primary does not load a model for an archived corpus.
fn workspace_fleet(
    found: &workspace::Workspace,
    no_embeddings: bool,
    writes: Writes,
) -> Result<Fleet, JanusError> {
    for warning in &found.warnings {
        eprintln!("warning: {warning}");
    }
    Fleet::of(
        found,
        Arc::new(SystemClock),
        Arc::new(move |config: &Config| read_embedder(config, no_embeddings)),
        writes,
    )
}

/// One corpus, as every command read it before M6b.
fn single_fleet(root: PathBuf, config: Config, no_embeddings: bool, writes: Writes) -> Fleet {
    let (embedder, degraded) = read_embedder(&config, no_embeddings);
    Fleet::single(
        Engine::new(root, config, Box::new(SystemClock), embedder, degraded).with_writes(writes),
    )
}

/// The fleet a status call answers from (§6.11, M6b-20, M6b-30).
///
/// A named root is one corpus, and its config carries the workspace's prune of
/// it, so the digest status compares is the digest the build wrote. Without a
/// root the workspace names the corpora, as every other read reads it.
fn status_fleet(
    workspace: Option<PathBuf>,
    root: Option<PathBuf>,
    writes: Writes,
) -> Result<Fleet, JanusError> {
    match root {
        Some(root) => {
            let (root, config) = corpus_config(workspace, Some(root))?;
            Ok(single_fleet(root, config, false, writes))
        }
        None => resolve_fleet(workspace, None, false, writes),
    }
}

/// The one corpus a command reads, and the config it reads it under (§6.11).
///
/// The config is the corpus's own file plus the prune the workspace derives for
/// it (M6b-26). One config produces one walk, so the count a receipt prints and
/// the digest a status compares come from the files the index publishes
/// (M6b-30).
///
/// `workspace` is `--workspace`. Without it, the variable and the platform file
/// still name a workspace, because the prune they derive decides what the walk
/// finds. A workspace named on the command line must name this corpus: a prune
/// the user asked for cannot be a silent no-op.
fn corpus_config(
    workspace: Option<PathBuf>,
    root: Option<PathBuf>,
) -> Result<(PathBuf, Config), JanusError> {
    let (root, config, _found) = corpus_and_workspace(workspace, root)?;
    Ok((root, config))
}

/// The one corpus a command reads, the config it reads it under, and the
/// workspace that holds it (§6.11, M7-37).
///
/// The workspace is `None` when no workspace names this corpus, so a caller can
/// tell "no workspace" from "a workspace that does not hold me". A command that
/// must reach another corpus — `doctor` resolving a qualified link — needs that
/// difference, and a command that reads one corpus ignores it.
fn corpus_and_workspace(
    workspace: Option<PathBuf>,
    root: Option<PathBuf>,
) -> Result<(PathBuf, Config, Option<workspace::Workspace>), JanusError> {
    let root = vault::resolve_corpus(root)?;
    tracing::info!(vault = %root.display(), "corpus resolved");

    let mut config = Config::load(&root)?;
    let named = workspace.is_some();
    let Some(found) = workspace_for_prune(workspace)? else {
        return Ok((root, config, None));
    };
    for warning in &found.warnings {
        eprintln!("warning: {warning}");
    }
    match found.corpora.iter().find(|corpus| corpus.root == root) {
        Some(corpus) => found.apply_prunes(&corpus.id, &mut config),
        None if named => {
            return Err(JanusError::Usage {
                message: format!(
                    "{}: no corpus has root {}; name a corpus the workspace lists, or drop \
                     --workspace",
                    found.path.display(),
                    root.display()
                ),
            });
        }
        // An ambient workspace that names no corpus here has nothing to prune,
        // and nothing to reach either.
        None => return Ok((root, config, None)),
    }
    Ok((root, config, Some(found)))
}

/// The workspace a query reads, when one names it (§6.11).
///
/// `--workspace`, then `JANUS_WORKSPACE`, then the platform file. A corpus root
/// named by `--vault` or `JANUS_VAULT` is a more specific subject than the
/// platform file, so it selects single-corpus mode; naming a root and a
/// workspace together is a usage error, because one query cannot read both.
fn query_workspace(
    explicit: Option<PathBuf>,
    root_named: bool,
) -> Result<Option<workspace::Workspace>, JanusError> {
    let env = std::env::var_os("JANUS_WORKSPACE").map(PathBuf::from);
    if root_named {
        if explicit.is_some() || env.is_some() {
            return Err(JanusError::Usage {
                message: "a corpus root (--vault) and a workspace (--workspace) cannot both \
                          name this query; pass one"
                    .to_owned(),
            });
        }
        return Ok(None);
    }
    match workspace::resolve(explicit, env, &workspace_config_dir()) {
        Ok(path) => Ok(Some(workspace::Workspace::load(&path)?)),
        // A query that names no workspace reads one corpus, as it always has.
        Err(JanusError::Usage { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The workspace whose prune a one-corpus command reads (§6.11).
///
/// `--workspace`, then `JANUS_WORKSPACE`, then the platform file. A command that
/// reads one corpus still reads this workspace, because the prune decides what
/// its walk finds and therefore what its index holds (M6b-26, M6b-30).
fn workspace_for_prune(
    explicit: Option<PathBuf>,
) -> Result<Option<workspace::Workspace>, JanusError> {
    let env = std::env::var_os("JANUS_WORKSPACE").map(PathBuf::from);
    match workspace::resolve(explicit, env, &workspace_config_dir()) {
        Ok(path) => Ok(Some(workspace::Workspace::load(&path)?)),
        // No workspace anywhere is the documented single-corpus mode.
        Err(JanusError::Usage { .. }) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Refuses `--workspace` on a command that works on one corpus (§6.11).
///
/// The flag is global, so the parser accepts it everywhere. A command that
/// parsed it and ignored it would answer about one corpus while looking like it
/// read the workspace. The refusal is a `usage` failure, so the exit code is the
/// one a caller already knows (M6b-24).
///
/// The message says the command works on one corpus, and that is now true of
/// every command that reaches it: the three commands that read a workspace for
/// its prune — `index`, `scan` and `status` — accept the flag (M6b-30).
fn refuse_workspace(command: &Command, named: Option<&Path>) -> Result<(), JanusError> {
    let Some(path) = named.filter(|_| !reads_workspace(command)) else {
        return Ok(());
    };
    Err(JanusError::Usage {
        message: format!(
            "`janus {}` works on one corpus and cannot federate, so `--workspace` does not \
             apply to it; drop the flag (given {})",
            command_name(command),
            path.display()
        ),
    })
}

/// The commands that read a workspace (§6.11).
///
/// `search`, `facts`, `read`, `corpora`, `rpc` and `mcp` read its corpora.
/// `index`, `scan` and `status` read its prune for the one corpus they name
/// (M6b-30). `set` reads its corpora, because `read_only` and a corpus role live
/// only in a workspace (M7-38). `doctor` reads it for the corpora a qualified
/// link may reach (M7-37). The list names the commands that do read a
/// workspace, not the ones that do not: a command added later refuses the flag
/// until someone writes it to read one, so the default is the safe one.
///
/// Deliberately absent: `init`, `chunks`, `ids`, `moves`, `lineage` and
/// `suggest-links` work on one corpus and apply no prune, so the flag must stay
/// a refusal for them.
fn reads_workspace(command: &Command) -> bool {
    matches!(
        command,
        Command::Search { .. }
            | Command::Facts { .. }
            | Command::Read { .. }
            | Command::Status { .. }
            | Command::Scan { .. }
            | Command::Index { .. }
            | Command::Corpora { .. }
            | Command::Set { .. }
            | Command::Write { .. }
            | Command::Supersede { .. }
            | Command::Promote { .. }
            | Command::Doctor { .. }
            | Command::Rpc { .. }
            | Command::Mcp { .. }
    )
}

/// The word a user types to name a command that works on one corpus.
///
/// Only a refused command reaches a message, so this lists the refused ones.
fn command_name(command: &Command) -> &'static str {
    match command {
        Command::Init => "init",
        Command::Ids { .. } => "ids",
        Command::Moves { .. } => "moves",
        Command::SuggestLinks { .. } => "suggest-links",
        Command::Lineage { .. } => "lineage",
        Command::Graph { .. } => "graph",
        Command::Chunks { .. } => "chunks",
        _ => "command",
    }
}

/// Writes every config warning of this fleet to stderr, once each.
///
/// A command calls this at most once, so no warning is printed twice in one run,
/// and two corpora that carry the same warning do not repeat it. The lines are
/// diagnostics: stdout stays the report or the protocol (§3.10).
fn print_config_warnings(fleet: &Fleet) {
    let mut lines: Vec<String> = fleet
        .config_warnings()
        .iter()
        .map(ToString::to_string)
        .collect();
    lines.sort();
    lines.dedup();
    for line in lines {
        eprintln!("warning: {line}");
    }
}

/// The `--key` pairs as the patch object one call carries.
///
/// `--key k=v` writes the string `v`, and `--key k` writes `null`, which is how
/// a patch states a null value (M7-6). A key that is not a key is refused by
/// the writer, not here, so the refusal names the document.
///
/// # Errors
///
/// [`JanusError::Usage`] when one key is named twice, by either flag. A JSON
/// object cannot hold a key twice, so the writer's own duplicate check cannot
/// see this request; the repetition is a usage error wherever it is spelled
/// (case 1.16).
fn patch(
    keys: &[String],
    key_flow: &[String],
) -> Result<serde_json::Map<String, serde_json::Value>, JanusError> {
    let mut patch: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    for pair in keys {
        let (key, value) = match pair.split_once('=') {
            Some((key, value)) => (key, serde_json::Value::String(value.to_owned())),
            None => (pair.as_str(), serde_json::Value::Null),
        };
        if patch.contains_key(key) {
            return Err(JanusError::Usage {
                message: format!("the patch names `{key}` twice"),
            });
        }
        patch.insert(key.to_owned(), value);
    }
    for pair in key_flow {
        let (key, value) = pair.split_once('=').ok_or_else(|| JanusError::Usage {
            message: format!("--key-flow needs `k=v,v`; got `{pair}`"),
        })?;
        if patch.contains_key(key) {
            return Err(JanusError::Usage {
                message: format!("the patch names `{key}` twice"),
            });
        }
        // One key per comma. A quoted item is the caller's to write with
        // --key, which quotes for them; a flow list holds plain scalars.
        let items: Vec<serde_json::Value> = value
            .split(',')
            .map(|item| serde_json::Value::String(item.trim().to_owned()))
            .collect();
        patch.insert(key.to_owned(), serde_json::Value::Array(items));
    }
    Ok(patch)
}

/// The frontmatter file as the object one write request carries.
///
/// The file is one YAML mapping. A value is a string, `null`, or a flow
/// sequence of strings. Those are the three shapes the writer stores: the block
/// is written one `key: value` line at a time (M7-5), so a number, a bool, a
/// block sequence or a mapping has no line to be written on. A caller that
/// wants a number as text quotes it.
///
/// # Errors
///
/// [`JanusError::Usage`] when the file is not one mapping, a key is not a
/// string, a value is not one of the three shapes, or a sequence holds a value
/// that is not a string.
fn frontmatter_object(
    path: &Path,
) -> Result<serde_json::Map<String, serde_json::Value>, JanusError> {
    let text = std::fs::read_to_string(path).map_err(|source| JanusError::Write {
        path: path.to_path_buf(),
        source,
    })?;
    let parsed: oneyaml::Value = oneyaml::from_str(&text).map_err(|error| JanusError::Usage {
        message: format!("{}: {error}", path.display()),
    })?;
    let mapping = parsed.as_mapping().ok_or_else(|| JanusError::Usage {
        message: format!("{} must hold one mapping of keys to values", path.display()),
    })?;
    let mut out = serde_json::Map::new();
    for index in 0..mapping.len() {
        let Some((key, value)) = mapping.get_index(index) else {
            continue;
        };
        let Some(key) = key.as_str() else {
            return Err(JanusError::Usage {
                message: format!("{}: a frontmatter key must be a string", path.display()),
            });
        };
        let value = match value {
            oneyaml::Value::Null => serde_json::Value::Null,
            oneyaml::Value::String(text) => serde_json::Value::String(text.clone()),
            oneyaml::Value::Sequence(items) => {
                let mut out_items = Vec::with_capacity(items.len());
                for item in items.as_slice() {
                    let Some(text) = item.as_str() else {
                        return Err(JanusError::Usage {
                            message: format!(
                                "{}: every item of `{key}` must be a string",
                                path.display()
                            ),
                        });
                    };
                    out_items.push(serde_json::Value::String(text.to_owned()));
                }
                serde_json::Value::Array(out_items)
            }
            _ => {
                return Err(JanusError::Usage {
                    message: format!(
                        "{}: `{key}` must be a string, null or a list of strings; \
                         quote the value to write it as text",
                        path.display()
                    ),
                });
            }
        };
        out.insert(key.to_owned(), value);
    }
    Ok(out)
}

/// The body one write request carries: a file, or `-` for stdin.
///
/// The writer never invents bytes, so a body that is not UTF-8 is a usage error
/// (case 5.5).
///
/// # Errors
///
/// [`JanusError::Usage`] when the bytes are not UTF-8, and
/// [`JanusError::Write`] when the file cannot be read.
fn body_text(spec: &str) -> Result<String, JanusError> {
    let bytes = if spec == "-" {
        let mut bytes = Vec::new();
        std::io::stdin()
            .lock()
            .read_to_end(&mut bytes)
            .map_err(JanusError::Io)?;
        bytes
    } else {
        std::fs::read(spec).map_err(|source| JanusError::Write {
            path: PathBuf::from(spec),
            source,
        })?
    };
    String::from_utf8(bytes).map_err(|_| JanusError::Usage {
        message: "the body is not valid UTF-8; a write never invents bytes".to_owned(),
    })
}

/// Writes the human form of one receipt (§2.3).
///
/// The two hashes share one line: the new one is the `expected_hash` of the next
/// write, so a reader copies it from here (M7-18). A dry run says so once and
/// changes no file.
fn render_receipt(value: &serde_json::Value, out: &mut dyn Write) -> std::io::Result<()> {
    let dry_run = value["dry_run"].as_bool() == Some(true);
    let label = if dry_run { "would write" } else { "wrote" };
    writeln!(out, "{label:<12}{}", dash(&value["path"]))?;
    writeln!(out, "{:<12}{}", "changed", names(&value["changed_keys"]))?;
    writeln!(out, "{:<12}{}", "appended", names(&value["appended_keys"]))?;
    writeln!(
        out,
        "{:<12}{} -> {}",
        "hash",
        dash(&value["old_hash"]),
        dash(&value["new_hash"])
    )?;
    writeln!(
        out,
        "{:<12}{} -> {} bytes",
        "bytes", value["bytes_before"], value["bytes_after"]
    )?;
    if dry_run {
        writeln!(out, "{:<12}nothing was written", "dry run")?;
    }
    Ok(())
}

/// One optional string from an answer, or a dash.
fn dash(value: &serde_json::Value) -> &str {
    value.as_str().unwrap_or("-")
}

/// One receipt's key list as one line, or a dash when no key changed.
fn names(value: &serde_json::Value) -> String {
    let keys: Vec<&str> = value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect();
    if keys.is_empty() {
        "-".to_owned()
    } else {
        keys.join(", ")
    }
}

/// Writes one object to stdout as pretty JSON. A closed pipe is not a command
/// failure (`… --json | head`).
fn emit_json(value: &impl serde::Serialize) {
    let Ok(text) = serde_json::to_string_pretty(value) else {
        return;
    };
    let _ = writeln!(std::io::stdout().lock(), "{text}");
}

/// Whether a failure of this command carries the envelope on stdout.
///
/// Only the tool commands do (§2.7). A receipt such as `janus scan --json`
/// keeps its shape: one `error:` line on stderr and nothing on stdout, so a
/// caller can tell "no report" from "a report with no rows".
fn failure_envelope_wanted(cli: &Cli) -> bool {
    matches!(
        &cli.command,
        Command::Search { json: true, .. }
            | Command::Facts { json: true, .. }
            | Command::Lineage { json: true, .. }
            | Command::Read { json: true, .. }
            | Command::Status { json: true, .. }
            | Command::Set { json: true, .. }
            | Command::Write { json: true, .. }
            | Command::Supersede { json: true, .. }
            | Command::Promote { json: true, .. }
    )
}

fn print_failure(err: &JanusError) {
    emit_json(&Failure::from_error(err));
}

/// `--version` or `-V` as the first argument.
///
/// The version is a runtime value (the crate version plus the index format),
/// so it is answered here, at the edge, rather than through clap.
fn version_requested() -> bool {
    std::env::args_os()
        .nth(1)
        .map(|arg| {
            arg.to_str()
                .is_some_and(|text| text == "--version" || text == "-V")
        })
        .unwrap_or(false)
}

fn main() -> ExitCode {
    // `--version` is answered at the edge, before parsing: the reported
    // version is the crate version plus the index format as build metadata
    // (docs/notes/version-identity-2026-11-21.md), so two builds that
    // disagree on the format never print the same version.
    if version_requested() {
        println!("janus {}", janus_mem::version::reported_version());
        return ExitCode::SUCCESS;
    }

    init_tracing();

    let cli = Cli::parse();
    // Read before `run` takes ownership: the error type cannot know whether the
    // caller asked for JSON, and neither can a renderer that never ran.
    let json = failure_envelope_wanted(&cli);

    match run(cli) {
        Ok(code) => code,
        Err(err) => {
            if json {
                print_failure(&err);
            }
            eprintln!("error: {err}");
            ExitCode::from(err.exit_code())
        }
    }
}
