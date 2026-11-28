# Why janus-mem exists

janus-mem answers questions about a folder of Markdown you already keep in git.
This page holds the values behind that design, and the trade each one buys.
The how lives in [architecture.md](architecture.md) and [runtime.md](runtime.md);
the try-it steps live in [getting-started.md](getting-started.md).

## Files are truth

Your vault is the source of truth. janus writes an index into `.janus/`, and
that index is a cache: delete it and the next command rebuilds it from your
files. A change to the index layout triggers a rebuild with a warning, and
janus never rewrites your files to match its storage. Your storage is git.

## Nothing is generated

janus answers from documents that exist. It adds no knowledge and removes
none: every claim it returns has a path, a date, a status, and a git diff
behind it. It never decides that a sentence is worth remembering. A tool that
generates memory is a tool that can lose it, and it can lose it silently. janus
answers questions about files you chose to keep, whoever typed them. A spec an
agent drafted from your prompt, saved into the vault, and visible in `git log`
is durable knowledge on the same terms as anything you wrote by hand.

## Authority is declared

You say what outranks what. Frontmatter carries `type` and `status`, your
`janus.toml` carries the weights, and scoring applies both. A decision
outranks a journal because you said so, even when the journal matches the
question more closely. A document you marked `superseded` stays out of current
answers, and its successor takes its place. Nothing is inferred that you did
not declare.

## Time is part of every answer

Every document carries a date, so every answer can carry one. `search`
answers with what is true now. `search --as-of 2025-06-30` answers with what
was true then, through valid-time windows, and old documents weigh less
because truth fades. A document with no date and no declared window holds at
every date: it is doctrine, and doctrine answers historical questions too. A
document with a declared window answers only inside it.

## Reads are safe, writes are surgical

The five read tools answer without touching a byte of your Markdown. The four
write tools change a value in frontmatter, and each needs the etag of a read
you made: if the file changed since you read it, the write is refused and the
file keeps its bytes. A write that would splice a shape the writer cannot
understand is refused too, with the key and the reason. git is the undo.

## Boring on purpose

One binary. No server to run, no database to install, no background model
calls. No network at query time. The same vault, index and query always
produce the same ranked list. Four read tools and four write tools, because
every extra tool is a cost to maintain and a cost to an agent's attention.

## What that buys, and what it costs

janus indexes documents and the document-level links their frontmatter
declares. It answers: what do we believe about X, what replaced what, and what
was true on a date. It does not extract people, organizations or relations
between them, so a question like "which decisions touch team A" needs a system
built for entity graphs. That is the trade: document lineage stays strong,
entity reasoning stays outside.

An agent-memory platform stores what a model extracted from conversations.
janus indexes the artifacts you keep in git. The two run side by side, and
they answer different questions: ephemeral state lives in one, durable and
auditable documents live in the other.

## The success test

For a month, stop grepping your vault and stop letting agents grep it. If you
do not miss the grep, janus did its job.
