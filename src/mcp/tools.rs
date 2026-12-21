//! The read tool descriptors, the write descriptors, and the `tools/call`
//! dispatch (M6 §3.7, M7-4, M7-5).
//!
//! A schema is written by hand, here, and nothing is generated at run time. The
//! schema and the parameter struct of [`crate::api::dto`] must describe the same
//! fields, so one test compares them: a field that moves in either place fails
//! that test instead of becoming a silent default (§11).
//!
//! `tools/call` checks the arguments against the schema it just published, so an
//! unknown or mistyped parameter is `-32602` rather than a value the engine
//! ignores (M6-8, case 7.6). A legal shape with a bad combination stays a tool
//! result with `ok: false`, because the caller must read `code`, not the
//! transport error.
//!
//! The write tools are listed only when the server was started with
//! `--allow-write` (M7-4, M7-49). A client that discovers no write tool cannot
//! call one it was not offered, and a server without the flag refuses the name
//! anyway.

use serde_json::{Map, Value, json};

use crate::api::{Call, Failure, Tool, Writes, write_refusal};
use crate::engine::Fleet;
use crate::mcp::protocol::{self, Error, INTERNAL_ERROR, INVALID_PARAMS};

/// The order `tools/list` reports, and the only tools this release lists.
///
/// It is the order of SPEC §9.2, which differs from [`Tool::ALL`]: no surface may
/// invent a name, and this list decides the order a client reads (§3.6 case 6.7).
const LISTED: [Tool; 5] = [
    Tool::Search,
    Tool::Lineage,
    Tool::AuthoritativeFacts,
    Tool::ReadDocument,
    Tool::Status,
];

/// The answer to one `tools/list` request.
///
/// The write tools join the five read tools only when the surface serves writes
/// **to the primary corpus**, which is the corpus an unqualified write names
/// (M7-49). `enabled` is the rule, not the flag: a read-only primary would make
/// every call to an advertised tool answer `read_only_corpus`. A client that
/// discovers no write tool cannot call one it was not offered, and a list that
/// advertises a refused name teaches a model to ignore the list.
#[must_use]
pub fn descriptors(writes: Writes) -> Value {
    let mut listed: Vec<Tool> = LISTED.to_vec();
    if writes.enabled() {
        listed.push(Tool::UpdateFrontmatter);
        listed.push(Tool::WriteDocument);
        listed.push(Tool::SupersedeDocument);
        listed.push(Tool::PromoteDocument);
    }
    let tools: Vec<Value> = listed.iter().map(|tool| descriptor(*tool)).collect();
    json!({ "tools": tools })
}

/// Answers one `tools/call` request.
///
/// A write tool name is refused through [`crate::api::write_refusal`], before the
/// tool table is consulted, so MCP and rpc answer the same name alike (§3.8).
///
/// # Errors
///
/// [`INVALID_PARAMS`] when the request has no legal shape: a missing tool name,
/// an `arguments` value that is not an object, a name this server does not serve,
/// or an argument the tool's schema does not accept.
pub fn call(fleet: &Fleet, params: &Value, writes: Writes) -> Result<Value, Error> {
    let fields = params.as_object().ok_or_else(|| {
        Error::new(
            INVALID_PARAMS,
            "params must be an object with a tool name and its arguments",
        )
    })?;
    let name = fields.get("name").and_then(Value::as_str).ok_or_else(|| {
        Error::new(
            INVALID_PARAMS,
            "name must be a string naming one tool of tools/list",
        )
    })?;
    let arguments = match fields.get("arguments") {
        None => Value::Object(Map::new()),
        Some(value) if value.is_object() => value.clone(),
        Some(other) => {
            return Err(Error::new(
                INVALID_PARAMS,
                format!("arguments must be an object; got {}", protocol::kind(other)),
            ));
        }
    };
    // The name is legal and this surface is not: every write name is refused
    // without `--allow-write`, and a name whose phase has not landed is refused
    // in both modes (M6-7, M7-4).
    if let Some(failure) = write_refusal(name, writes) {
        return Ok(tool_result(&encode(failure)?));
    }
    let tool = Tool::parse(name).map_err(|error| Error::new(INVALID_PARAMS, error.to_string()))?;
    validate(tool, &arguments)?;
    let response = fleet.call(&Call::new(tool, arguments));
    Ok(tool_result(&response.json))
}

/// One tool result: the envelope as text and as structured content.
///
/// An older client that reads only `content` still gets the whole answer, and a
/// tool failure adds `isError` (case 7.5).
fn tool_result(envelope: &Value) -> Value {
    let mut result = Map::new();
    result.insert(
        "content".to_owned(),
        json!([{ "type": "text", "text": envelope.to_string() }]),
    );
    result.insert("structuredContent".to_owned(), envelope.clone());
    if envelope["ok"] == Value::Bool(false) {
        result.insert("isError".to_owned(), Value::Bool(true));
    }
    Value::Object(result)
}

/// One refusal as the object the caller reads.
fn encode(failure: Failure) -> Result<Value, Error> {
    serde_json::to_value(failure).map_err(|error| {
        Error::new(
            INTERNAL_ERROR,
            format!("cannot encode the refusal: {error}"),
        )
    })
}

/// Checks one arguments object against the tool's own schema.
///
/// The schema is the single source: an argument is legal when it names a
/// property, and its value is legal when it fits that property's `type`. A
/// missing property named in `required` is illegal too.
fn validate(tool: Tool, arguments: &Value) -> Result<(), Error> {
    let schema = schema(tool);
    let properties = &schema["properties"];
    for (field, value) in arguments.as_object().into_iter().flatten() {
        let Some(spec) = properties.get(field) else {
            return Err(invalid(tool, &format!("unknown parameter {field:?}")));
        };
        if !fits(spec, value) {
            return Err(invalid(
                tool,
                &format!("{field:?} must be {}", type_name(spec)),
            ));
        }
    }
    for field in schema["required"].as_array().into_iter().flatten() {
        let Some(field) = field.as_str() else {
            continue;
        };
        if arguments.get(field).is_none() {
            return Err(invalid(tool, &format!("{field:?} is required")));
        }
    }
    Ok(())
}

/// One `-32602` that names the tool and the field.
fn invalid(tool: Tool, detail: &str) -> Error {
    Error::new(INVALID_PARAMS, format!("{}: {detail}", tool.wire_name()))
}

/// True when `value` fits the JSON type one property spec states.
fn fits(spec: &Value, value: &Value) -> bool {
    match spec["type"].as_str() {
        Some("string") => value.is_string(),
        // `as_u64` rejects a negative number and a fraction, so a count cannot
        // arrive as `-1` or `1.5` and reach the engine as a cast.
        Some("integer") => value.as_u64().is_some(),
        Some("number") => value.is_number(),
        Some("boolean") => value.is_boolean(),
        Some("array") => value
            .as_array()
            .is_some_and(|items| items.iter().all(|item| fits(&spec["items"], item))),
        Some("object") => value.is_object(),
        _ => true,
    }
}

/// The JSON type one property spec states, for an error message.
fn type_name(spec: &Value) -> &str {
    spec["type"].as_str().unwrap_or("a valid value")
}

/// One tool descriptor: its wire name, its sentence, and its schema.
fn descriptor(tool: Tool) -> Value {
    json!({
        "name": tool.wire_name(),
        "description": describe(tool),
        "inputSchema": schema(tool),
    })
}

/// What one tool answers, in one sentence.
fn describe(tool: Tool) -> &'static str {
    match tool {
        Tool::Search => {
            "Ranked documents for one query: scores, spans and status, never text. \
             Use read_document for the text."
        }
        Tool::Lineage => {
            "The supersession chain that holds one document, root first, with its \
             terminal state. Name the document with path or with topic, exactly one."
        }
        Tool::AuthoritativeFacts => {
            "Active decisions, specs, principles and goals only: canonical type, \
             effective status active, inside the validity window."
        }
        Tool::ReadDocument => {
            "One document's frontmatter and body, or one chunk's span. The only tool \
             that returns text. A truncated answer carries truncated and total_chars: a truncated body is a preview, not a write base."
        }
        Tool::Status => {
            "Index freshness and the control loop behind it: the stale flag, the loop's \
             state (idle, updating or error) with its pending count, the embedder this \
             process resolved, and the cache counters. Builds nothing and takes no lock."
        }
        Tool::UpdateFrontmatter => {
            "Write frontmatter keys and return a receipt. Needs expected_hash: the \
             content_hash a read returned. A shape the writer cannot splice is refused."
        }
        Tool::WriteDocument => {
            "Write one whole file and return a receipt: a frontmatter block, then \
             the body. mode create refuses an existing path; mode overwrite needs \
             expected_hash, the content_hash a read returned. A body that is a strict prefix of the file on disk is refused as a truncated read written back; force overwrites on purpose."
        }
        Tool::SupersedeDocument => {
            "Retire one document and record its successor in one call, and return both \
             receipts and the chain. Needs expected_hash for the old document; new_path \
             must not exist. A failure puts both files back."
        }
        Tool::PromoteDocument => {
            "Declare a document in another corpus as lineage for one of this corpus, and \
             return a receipt. mode link patches target_path and needs its expected_hash; \
             mode adopt creates target_path. The source is read and never changed."
        }
    }
}

/// The schema of one tool's arguments, hand-written (§2.5, §9.2).
fn schema(tool: Tool) -> Value {
    match tool {
        Tool::Search => json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "The query text." },
                "limit": {
                    "type": "integer",
                    "description": "Maximum documents returned. Default 10."
                },
                "intent": {
                    "type": "string",
                    "description": "current, history, evolution or exhaustive. An unknown \
                                    value is a tool failure, not a schema error. Default current."
                },
                "as_of": {
                    "type": "string",
                    "description": "The valid-time date: YYYY-MM-DD, YYYY-MM or YYYY. \
                                    Default: no window."
                },
                "scope": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "A document matches any one of these scopes. Default: none."
                },
                "scope_only": {
                    "type": "boolean",
                    "description": "Exclude global and shared-only matches; requires scope. \
                                    Default false."
                },
                "types": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Canonical type names or configured aliases. \
                                    Default: no restriction."
                },
                "tags": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "A document matches any one of these tags. Default: none."
                },
                "include_superseded": {
                    "type": "boolean",
                    "description": "Admit declared-superseded documents under current. \
                                    Default false."
                },
                "decay_half_life_days": {
                    "type": "number",
                    "description": "Override the per-type decay half-life, in days. \
                                    Default: the corpus setting."
                },
                "corpus": {
                    "type": "string",
                    "description": "Corpora to read: primary, all, or a workspace corpus id. \
                                    Default primary."
                },
                "explain": {
                    "type": "boolean",
                    "description": "Report what each document carries: its three best chunk \
                                    scores, the terms it matches and its chunk counts. \
                                    Default false."
                }
            },
            "required": ["query"],
            "additionalProperties": false
        }),
        Tool::Lineage => json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "The corpus path of the document whose chain to report. \
                                    A corpus:path qualifier names the corpus it is read in."
                },
                "topic": {
                    "type": "string",
                    "description": "A current query; the chain of its top result is reported."
                },
                "corpus": {
                    "type": "string",
                    "description": "Corpora to read: primary (default), all, or a workspace \
                                    corpus id. A chain follows a qualified link into one of \
                                    the corpora this reads."
                }
            },
            "required": [],
            "additionalProperties": false
        }),
        Tool::AuthoritativeFacts => json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Narrows the listing by relevance and reports the score. \
                                    Default: listing order."
                },
                "tags": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "A fact matches any one of these tags. Default: none."
                },
                "types": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Canonical type names or configured aliases. \
                                    Default: decision, spec, principle and goal."
                },
                "scope": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "A fact matches any one of these scopes. Default: none."
                },
                "limit": {
                    "type": "integer",
                    "description": "Maximum facts returned. Default 10."
                },
                "corpus": {
                    "type": "string",
                    "description": "Corpora to read: primary, all, or a workspace corpus id. \
                                    Default primary."
                }
            },
            "required": [],
            "additionalProperties": false
        }),
        Tool::ReadDocument => json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "The corpus path of the document."
                },
                "max_chars": {
                    "type": "integer",
                    "description": "The text cap in characters; 0 means no limit. \
                                    Default: the [mcp] max_chars setting, 4000 when unset."
                },
                "chunk_id": {
                    "type": "string",
                    "description": "Return one chunk's span text instead of the whole body."
                },
                "corpus": {
                    "type": "string",
                    "description": "Corpus to read: primary (default), or a workspace corpus id. \
                                    A path may carry the same name as a corpus:path qualifier."
                }
            },
            "required": ["path"],
            "additionalProperties": false
        }),
        Tool::Status => json!({
            "type": "object",
            "properties": {},
            "required": [],
            "additionalProperties": false
        }),
        Tool::UpdateFrontmatter => json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "The corpus path of the document to change."
                },
                "patch": {
                    "type": "object",
                    "description": "Keys to write, mapped to a string, null, or a list of \
                                    strings. A list is written as a flow sequence, `tags: [db, rust]`. \
                                    A value of any other shape is a usage failure."
                },
                "expected_hash": {
                    "type": "string",
                    "description": "The content_hash a read returned. Required: without \
                                    it the call changes nothing."
                },
                "create_frontmatter": {
                    "type": "boolean",
                    "description": "Insert a block when the document has none. Default false."
                },
                "dry_run": {
                    "type": "boolean",
                    "description": "Report what would change and write nothing. Default false."
                }
            },
            "required": ["path", "patch"],
            "additionalProperties": false
        }),
        Tool::WriteDocument => json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "The corpus path of the document to write. It must \
                                    end in .md or .markdown."
                },
                "frontmatter": {
                    "type": "object",
                    "description": "Keys to write, mapped to a string, null, or a list of \
                                    strings. A list is written as a flow sequence. The block \
                                    is written one key per line."
                },
                "body": {
                    "type": "string",
                    "description": "The text written after the closing fence, byte for byte."
                },
                "mode": {
                    "type": "string",
                    "description": "create refuses an existing path; overwrite replaces a \
                                    file the caller has read."
                },
                "expected_hash": {
                    "type": "string",
                    "description": "The content_hash a read returned. Required for mode \
                                    overwrite without dry_run."
                },
                "dry_run": {
                    "type": "boolean",
                    "description": "Report what would change and write nothing. Default false."
                },
                "force": {
                    "type": "boolean",
                    "description": "Overwrite the truncation guard on purpose. Default false: a body that is a strict prefix of the file on disk, with content in the dropped tail, is refused as a truncated read written back. The etag check still applies."
                }
            },
            "required": ["path", "frontmatter", "body", "mode"],
            "additionalProperties": false
        }),
        Tool::SupersedeDocument => json!({
            "type": "object",
            "properties": {
                "old_path": {
                    "type": "string",
                    "description": "The corpus path of the document to retire."
                },
                "expected_hash": {
                    "type": "string",
                    "description": "The content_hash a read returned for the old document. \
                                    Required: without it the call changes nothing."
                },
                "new_path": {
                    "type": "string",
                    "description": "The corpus path of the successor. It must not exist."
                },
                "new_title": {
                    "type": "string",
                    "description": "The title written on the new document. Default: no title."
                },
                "append_only": {
                    "type": "boolean",
                    "description": "Create the new document and leave the old one untouched. \
                                    Default false."
                },
                "dry_run": {
                    "type": "boolean",
                    "description": "Report what would change and write nothing. Default false."
                }
            },
            "required": ["old_path", "new_path"],
            "additionalProperties": false
        }),
        Tool::PromoteDocument => json!({
            "type": "object",
            "properties": {
                "source": {
                    "type": "string",
                    "description": "The source document, as corpus:path. It is read and \
                                    never written."
                },
                "target_path": {
                    "type": "string",
                    "description": "The document this call writes: the one that gains the \
                                    link, or the path of the copy. Default for mode adopt: \
                                    the source path."
                },
                "mode": {
                    "type": "string",
                    "description": "link patches target_path's supersedes with the qualified \
                                    source and needs expected_hash; adopt creates \
                                    target_path as a copy of the source."
                },
                "expected_hash": {
                    "type": "string",
                    "description": "The content_hash a read returned for target_path. \
                                    Required for mode link without dry_run."
                },
                "dry_run": {
                    "type": "boolean",
                    "description": "Report what would change and write nothing. Default false."
                }
            },
            "required": ["source", "mode"],
            "additionalProperties": false
        }),
    }
}
