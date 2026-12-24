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

This is a single-repository flow. Development, the version bump, and the tag
all land in `genuai/janus-mem`. Pushing the tag runs `release.yml` in this
repo and publishes the GitHub release. There is no mirror or snapshot step.
The root `RELEASE.md` is the short version of this page.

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

## Installing a tag

```bash
scripts/install.sh              # release, locked, embeddings on, then verified
```

The script fails unless the installed binary reports `embeddings.available: true`.
`cargo install --path . --locked` alone builds the default feature set, which is
lexical only, and a graded number from that binary is not a number about the
product. It is the reason R3's first embeddings measurement was worthless.

To install a published version instead of the checkout, download the
`.tar.gz` for your target from the GitHub release for the tag, verify it
against the release's `SHA256SUMS`, and unpack it. `release.yml` publishes
those files; nothing publishes a crate to a registry, so there is no
`cargo install janus-mem --version` step.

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
