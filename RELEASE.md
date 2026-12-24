# Releasing janus-mem

Single repository: `genuai/janus-mem`. Development, pull requests, version
bumps, and tags all land here. There is no second repository, no mirror, and
no snapshot step.

The full gate list and rollback notes live in [`docs/releasing.md`](docs/releasing.md).
This page lists only steps that exist in `scripts/` and `.github/workflows/`.

## Cut a release

1. Run the gates in `docs/releasing.md` on the commit to release.
2. Bump `version` in `Cargo.toml` on that commit through a merged pull request.
3. Add a `docs/CHANGELOG.md` section for the version.
4. Tag the tested commit and push the tag:

   ```bash
   git tag -a vX.Y.Z -m "janus X.Y.Z"
   git push origin vX.Y.Z
   ```

   The tag must name the crate version in `Cargo.toml`. `release.yml` rejects
   any other tag.

## What CI does on the tag

`.github/workflows/release.yml` runs on pushes of tags matching `v*`. It:

- Builds `cargo build --release --locked` for
  `aarch64-apple-darwin`, `x86_64-apple-darwin`,
  `x86_64-unknown-linux-gnu`, and `x86_64-pc-windows-msvc`.
- Packs each binary with `README.md` and `LICENSE` into a `.tar.gz`.
- Writes `SHA256SUMS` and publishes a GitHub release with the tarballs,
  `SHA256SUMS`, and generated release notes.

CI runs `privacy-scan.yml` on every push to `main` and every pull request,
and `identity.yml` on pull requests and pushes to `main`.

## Install

From a checkout of the released commit:

```bash
scripts/install.sh
```

The script installs with `--features embeddings` and fails unless the
installed binary reports `embeddings.available: true`. Do not use a bare
`cargo install --path . --locked`: it builds lexical only.

A published GitHub release carries `.tar.gz` files. Download one, verify it
against `SHA256SUMS`, and unpack it.

## Roll back

Roll back to the prior tag, not to a patch on the current one:

```bash
git checkout vX.Y.(Z-1)
scripts/install.sh
```

The index is a cache. A rollback across a `format_version` boundary rebuilds
it once with a warning; no document is touched.
