# Releasing janus

The release artifact is the `janus` binary. This page says how a batch is built,
tagged and rolled back. It is short on purpose: every step is one command, and a
step a reader can skip is a step that will be skipped.

## What a version means

`janus --version` prints two things: the crate version and the index format the
build reads.

```
janus 0.2.1+format-8
       ^^^^^ ^^^^^^^^
       crate | index format_version
```

- **The crate version is the tag.** `v1.0.0` must equal the `version` in
  `Cargo.toml`. The tag is cut from the commit that was tested, never from a
  later rebase.
- **The format suffix is not semver.** It names `FORMAT_VERSION` (SPEC §8.3) so a
  report can say which index a number came from. A format bump under the same
  crate version is legal and rebuilds every index once.
- **After 1.0, `api` is the promise.** Exit codes, error codes and the JSON
  envelopes are public (SPEC §9.5). An additive field is fine; a renamed or
  retyped field bumps the API version.

## Before your first push

Copy the committed hooks into the one place git reads them:

```bash
cp scripts/git-hooks/* .git/hooks/
```

`pre-push` refuses a push whose new commits carry a real address. The content leak
gate reads what a commit says; nothing read who made it, and three merges in one
hour carried the account's real email. `scripts/identity.sh BASE..HEAD` is the
same check by hand, and the `identity` workflow is the backstop once Actions
billing is restored. A GitHub merge commit's *committer* is `noreply@github.com`,
so that one address is allowed beside the `users.noreply.github.com` authors.

## Cutting a tag

1. All gates green on the commit, both feature sets:

   ```bash
   cargo fmt --all --check
   cargo clippy --all-targets -- -D warnings
   cargo clippy --all-targets --features embeddings -- -D warnings
   cargo test --all-targets
   cargo test --all-targets --features embeddings
   cargo doc --no-deps
   scripts/pr-size.sh
   cargo check --target aarch64-pc-windows-msvc --all-targets --features blake3/pure
   ```

2. The measured numbers are recorded with their corpus and the commit they were
   run against. A number without both is not evidence.
3. `docs/CHANGELOG.md` gains a section for the version, and `Unreleased` is empty.
4. Tag and push: `git tag -a vX.Y.Z -m "janus X.Y.Z"` then `git push origin vX.Y.Z`.
   The PR that ships the batch names the intended tag in its description, so a
   reader can see which tag a change belongs to before it lands.

## Manual release when Actions cannot run

When GitHub Actions cannot run (for example when Actions credits are
out), use the committed fallback:

```bash
scripts/release-local.sh vX.Y.Z
```

The script replicates `release.yml` exactly: it refuses a tag that does
not name the crate version in `Cargo.toml`, runs the preflight gates
first (fmt, clippy, test, and doc for the default feature set, then
`cargo check` and `cargo clippy` for `embeddings`), builds all four
targets (`aarch64-apple-darwin`, `x86_64-apple-darwin`,
`x86_64-unknown-linux-gnu`, and `x86_64-pc-windows-msvc`), stages and
packages each target, writes `SHA256SUMS`, and creates the GitHub
release with generated notes. It requires an authenticated `gh`: `gh
auth status` is verified before the release is created, and the script
fails loudly if `gh` is not authenticated. A partial set is never published: if any target
fails to build, the script names the missing target, reports the
release as not published, and exits non-zero without creating the
release. A stale `dist/` directory is refused, not cleaned. One host
must build all four targets, so a macOS-only host will fail the
linux and windows targets loudly by design; use a host that can build
every target.

## Leak gate first, CI scans as backstop

The local leak gate is the primary gate. Install it and run it before
pushing. CI scans are a backstop only. A CI scan must never echo
secrets or matched personal content: it reports paths, line numbers,
and counts only. If a scan ever prints a matched line or an address,
that is a bug in the scan, not a finding to paste into a log.

## Installing a tag

```bash
scripts/install.sh              # release, locked, embeddings on, then verified
```

The script fails unless the installed binary reports `embeddings.available: true`.
`cargo install --path . --locked` alone builds the default feature set, which is
lexical only, and a graded number from that binary is not a number about the
product. It is the reason R3's first embeddings measurement was worthless.

To install a published version instead of the checkout:

```bash
cargo install janus-mem --version X.Y.Z --features embeddings
```

## Rolling back

A regression rolls back to the prior tag, not to a patch on the current one.

```bash
git checkout vX.Y.(Z-1)
scripts/install.sh
```

The index is a cache. A rollback across a `format_version` boundary rebuilds it
once with a warning, and no document is touched (SPEC §8.3). Say in the rollback
note which format each side reads, because the rebuild is the only visible cost.

## What 1.0.0 waits for

Two things, and neither is a benchmark alone (SPEC §2.1, §2.3):

- **G1:** the top three hold the active authoritative document on at least 90% of
  a hand-labelled eval set, graded by readers, on a stated corpus.
- **The success test:** the author stops grepping the vault and stops letting
  agents `grep -r` in it, for a month. This is the real bar. A release that meets
  a benchmark and loses the month has failed.

A tag is cut when both are met, and not before. A milestone that is green and
unused is the failure this page exists to prevent.
