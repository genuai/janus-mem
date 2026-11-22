//! The write policy of `[write]`: the key allowlist and the append-only
//! directories, enforced where every write passes (SPEC §9.3, the 2026-11-21
//! write decision).
//!
//! The decision: frontmatter only. A key-patch never writes a body byte, and
//! a whole-file write takes the body the caller gave, byte for byte. So the
//! guard has one subject, the frontmatter keys a write would store, and two
//! refusals:
//!
//! 1. **Allowlist.** `[write] allow` absent: every key passes, as before the
//!    key existed. Present: a key passes on its own spelling, or through the
//!    field its alias resolves to. Any other key refuses, and the error names
//!    the key the request wrote, so a caller that retried would get the same
//!    answer.
//! 2. **Append-only.** A directory listed in `[write] append_only` admits a
//!    new document but never a change to one that exists. A patch to an
//!    existing document under it refuses, and so does a whole-file overwrite;
//!    a create under it passes, because a new document is the append.
//!
//! The guard reads the path the caller named, corpus-relative. A write through
//! a corpus-internal symlink is therefore checked under the name it was given,
//! not the link's target: the path is the address a vault owner writes in
//! config, and a config that lists a target directory does not reach a link
//! whose name it does not.
//!
//! Order: an existing document under an append-only directory refuses before
//! any key is read, because the document is the subject of the refusal. The
//! allowlist then decides key by key, so a `KeyNotAllowed` names a key on a
//! document the corpus does let change.

use std::path::Path;

use crate::config::Config;

use super::PatchError;

/// Applies the corpus's `[write]` policy to one write, or refuses.
///
/// `path` is the name the caller gave, corpus-relative. `keys` are the
/// frontmatter keys the write would store, in whatever order. `mutates` says
/// whether the document already exists: a patch always does, a whole-file
/// write does when it overwrites.
///
/// # Errors
///
/// [`PatchError::AppendOnly`] when `mutates` and the path sits under an
/// append-only directory, and [`PatchError::KeyNotAllowed`] for the first key
/// the allowlist does not hold. A refusal returns no bytes, so the file keeps
/// its bytes (I3).
pub fn guard(config: &Config, path: &Path, keys: &[&str], mutates: bool) -> Result<(), PatchError> {
    if mutates && config.write_append_only(&relative(path)) {
        return Err(PatchError::AppendOnly);
    }
    for key in keys {
        if !config.write_allows(key) {
            return Err(PatchError::KeyNotAllowed {
                key: (*key).to_owned(),
                allowed: config.write.allow_listed(),
            });
        }
    }
    Ok(())
}

/// The name a path holds for the append-only rule: `/`-separated and stripped
/// of any leading `./` or `/`, so `./journals/x.md` and `/journals/x.md` are
/// the address `journals/x.md`.
fn relative(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let text = text.strip_prefix("./").unwrap_or(&text);
    text.strip_prefix('/').unwrap_or(text).to_owned()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::config::Config;

    fn parse(text: &str) -> Config {
        Config::from_toml(text, Path::new("<guard-test>")).expect("inline config parses")
    }

    fn none() -> Config {
        parse("")
    }

    #[test]
    fn a_patch_without_a_write_table_passes_every_key() {
        let config = none();

        guard(
            &config,
            Path::new("notes/one.md"),
            &["status", "owner", "anything"],
            true,
        )
        .expect("no allowlist means the pre-key behaviour");
    }

    #[test]
    fn a_key_outside_the_allowlist_refuses_and_names_it() {
        let config = parse("[write]\nallow = [\"status\", \"date\"]\n");

        let error = guard(
            &config,
            Path::new("notes/one.md"),
            &["status", "owner"],
            true,
        )
        .expect_err("owner is not listed");
        let PatchError::KeyNotAllowed { key, allowed } = &error else {
            panic!("the refusal must be the allowlist: {error:?}");
        };
        assert_eq!(
            key, "owner",
            "the error names the key as the request wrote it"
        );
        assert_eq!(allowed, "`date`, `status`");
    }

    #[test]
    fn a_key_on_the_allowlist_passes_and_so_does_its_alias() {
        let config = parse("[write]\nallow = [\"status\"]\n");

        guard(&config, Path::new("notes/one.md"), &["status"], true).expect("listed");
        guard(&config, Path::new("notes/one.md"), &["state"], true)
            .expect("`state` is the status field");
    }

    #[test]
    fn an_empty_allowlist_refuses_even_a_canonical_key() {
        let config = parse("[write]\nallow = []\n");

        let error = guard(&config, Path::new("notes/one.md"), &["status"], true)
            .expect_err("an empty list allows nothing");
        assert!(matches!(&error, PatchError::KeyNotAllowed { key, .. } if key == "status"));
    }

    #[test]
    fn the_first_unlisted_key_is_the_one_named() {
        let config = parse("[write]\nallow = [\"status\"]\n");

        // Both keys are refused; the error names the first the write would
        // store, in the order given, so a caller fixes one at a time.
        let error = guard(
            &config,
            Path::new("notes/one.md"),
            &["owner", "secret"],
            true,
        )
        .expect_err("two unlisted keys");
        assert!(
            matches!(&error, PatchError::KeyNotAllowed { key, .. } if key == "owner"),
            "{error:?}"
        );
    }

    #[test]
    fn a_change_to_an_existing_document_under_an_append_only_dir_refuses() {
        let config = parse("[write]\nappend_only = [\"journals/\"]\n");

        let error = guard(
            &config,
            Path::new("journals/2026-11-21.md"),
            &["status"],
            true,
        )
        .expect_err("an existing journal entry may not change");
        assert!(matches!(error, PatchError::AppendOnly), "{error:?}");
    }

    #[test]
    fn an_append_only_dir_admits_a_new_document() {
        let config = parse("[write]\nappend_only = [\"journals/\"]\n");

        // A create mutates nothing: the directory grows, which is the append.
        guard(
            &config,
            Path::new("journals/2026-11-22.md"),
            &["type"],
            false,
        )
        .expect("a new document is the append");
    }

    #[test]
    fn the_append_only_rule_and_the_allowlist_stack() {
        let config = parse("[write]\nallow = [\"type\"]\nappend_only = [\"journals\"]\n");

        // The path is outside the directory, so only the allowlist speaks.
        guard(&config, Path::new("notes/one.md"), &["type"], true).expect("listed, outside");
        // Inside the directory, the change refuses before the key is even read.
        let error = guard(&config, Path::new("journals/entry.md"), &["type"], true)
            .expect_err("append-only outranks the allowlist");
        assert!(matches!(error, PatchError::AppendOnly), "{error:?}");
    }

    #[test]
    fn the_append_only_match_needs_a_segment_boundary() {
        let config = parse("[write]\nappend_only = [\"journals\"]\n");

        guard(
            &config,
            Path::new("journals-notes/one.md"),
            &["status"],
            true,
        )
        .expect("a sibling name is another tree");
    }

    #[test]
    fn relative_normalizes_the_name_the_caller_gave() {
        let config = parse("[write]\nappend_only = [\"journals\"]\n");

        for name in [
            "journals/entry.md",
            "./journals/entry.md",
            "/journals/entry.md",
        ] {
            let error = guard(&config, Path::new(name), &["status"], true)
                .expect_err("the same address, three spellings");
            assert!(matches!(error, PatchError::AppendOnly), "{name}: {error:?}");
        }
    }

    #[test]
    fn outside_an_append_only_dir_an_unlisted_key_still_names_itself() {
        let config = parse("[write]\nallow = [\"status\"]\nappend_only = [\"journals\"]\n");

        let error = guard(&config, Path::new("notes/one.md"), &["owner"], true)
            .expect_err("outside the directory, the allowlist decides");
        assert!(
            matches!(&error, PatchError::KeyNotAllowed { key, .. } if key == "owner"),
            "{error:?}"
        );
    }
}
