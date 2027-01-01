# Connect an agent to janus-mem

janus-mem answers over the Model Context Protocol (MCP) on stdio. The controller
starts `janus mcp` and the two processes exchange JSON-RPC 2.0 messages, one per
line. The server opens no port, needs no network and keeps no state between
processes.

Two paths appear in the snippets below. Replace both with your own: the binary,
which `command -v janus` prints, and the vault root, which is the folder that
holds `janus.toml`.

## Claude Desktop

Open the config file:

- macOS: `~/Library/Application Support/Claude/claude_desktop_config.json`
- Windows: `%APPDATA%\Claude\claude_desktop_config.json`

Add one entry to `mcpServers` and restart the app:

```json
{
  "mcpServers": {
    "janus-mem": {
      "command": "/Users/me/.cargo/bin/janus",
      "args": ["mcp", "--vault", "/Users/me/vault"],
      "env": { "RUST_LOG": "warn" }
    }
  }
}
```

`RUST_LOG=warn` keeps the server quiet on stderr. The answers travel on stdout,
so a diagnostic level cannot corrupt the protocol.

## Hermes

Hermes takes the same two facts: the command and its arguments. Point its MCP
server list at

```console
/Users/me/.cargo/bin/janus mcp --vault /Users/me/vault
```

A build that reads a JSON server map takes the block above unchanged; only the
name of the entry matters, and `janus-mem` is a good one.

## Claude Code

Register it once, from a shell:

```console
claude mcp add janus-mem -- /Users/me/.cargo/bin/janus mcp --vault /Users/me/vault
```

Or drop the same block into `.mcp.json` at the project root, or
`~/.claude.json` for every project:

```json
{
  "mcpServers": {
    "janus-mem": {
      "command": "/Users/me/.cargo/bin/janus",
      "args": ["mcp", "--vault", "/Users/me/vault"],
      "env": { "RUST_LOG": "warn" }
    }
  }
}
```

Put the first-turn recipe (below) in `CLAUDE.md` at the project root.

## Codex

Add the entry to `~/.codex/config.toml`:

```toml
[mcp_servers.janus-mem]
command = "/Users/me/.cargo/bin/janus"
args = ["mcp", "--vault", "/Users/me/vault"]
env = { RUST_LOG = "warn" }
```

Or register it from a shell:

```console
codex mcp add janus-mem -- /Users/me/.cargo/bin/janus mcp --vault /Users/me/vault
```

Put the first-turn recipe (below) in `AGENTS.md` at the project root.

## Cursor

Add the block to `~/.cursor/mcp.json` for every project, or
`.cursor/mcp.json` for one project. It is the `mcpServers` block from Claude
Desktop, unchanged:

```json
{
  "mcpServers": {
    "janus-mem": {
      "command": "/Users/me/.cargo/bin/janus",
      "args": ["mcp", "--vault", "/Users/me/vault"],
      "env": { "RUST_LOG": "warn" }
    }
  }
}
```

Put the first-turn recipe (below) in `.cursor/rules/janus.md`.

## OpenCode

OpenCode reads `opencode.json` and takes the command as one array, not a
`command` plus `args` pair. Add the entry to `opencode.json` at the project
root, or `~/.config/opencode/opencode.json` for every project:

```json
{
  "mcp": {
    "janus-mem": {
      "type": "local",
      "command": ["/Users/me/.cargo/bin/janus", "mcp", "--vault", "/Users/me/vault"],
      "enabled": true
    }
  }
}
```

Put the first-turn recipe (below) in `AGENTS.md` at the project root.

## First turn: a recipe, not a default

Use this only before answering a question about the project's current state:
a decision, a spec, a status, or what was done before. Do not fire it on
every turn. Small talk and self-contained coding tasks do not need the vault.

1. Call `janus_status` once, at the start of the session. If the index is
   stale, say so before you answer from it.
2. Call `get_authoritative_facts`. It returns only active decisions, specs,
   principles and goals inside their validity window.
3. Call `search` with the task's topic. It returns ranked spans and scores,
   never the full text.
4. Call `read_document` only for the rows you will rely on.
5. Answer from those rows, and cite the path of each document you used.

Copy the block into the client file named in each section above. The block
belongs to the client, not to janus: janus returns ranked, sourced evidence
and stops there.

```markdown
## janus-mem

Before answering a question about this project's current state, a decision,
a spec, or a status:

1. Call `janus_status` once, at the start of the session. If the index is stale, say so before you answer from it.
2. Call `get_authoritative_facts` for the active principles and decisions.
3. Call `search` with the question's topic.
4. Call `read_document` for the rows you will rely on.
5. Cite the path of each document you used.

Do not run this on every turn. Skip it for questions the vault cannot answer.
```

## What the agent can then do

The agent gets five read tools: `search` for ranked evidence with the declared
and effective status of each row, `get_lineage` for the chain that replaced a
decision, `get_authoritative_facts` for the active principles and decisions
inside their validity window, `read_document` for the text of one document, and
`janus_status` for index freshness before it asks anything. Every answer carries
`api`, `ok` and a stable `code`, so a controller branches on data and not on a
message.

Four write tools appear only when the server starts with `--allow-write`:
`update_frontmatter`, `write_document`, `supersede_document` and
`promote_document`. Without the flag every write name is refused. Add the flag
to the `args` in any snippet above, for example
`["mcp", "--vault", "/Users/me/vault", "--allow-write"]`. The default
`[mcp] max_chars` of 4000, when `janus.toml` does not set it, caps one
`read_document` answer; a truncated body is a preview, not a write base.

## Try it without a controller

`janus rpc` is the same tools on one JSON object per line, with no protocol
layer: the five read tools, plus the four write tools with `--allow-write`. It is the shortest way to check that a vault answers before you register
it:

```bash
printf '{"id":1,"tool":"janus_status"}\n' | janus --vault /Users/me/vault rpc
```
