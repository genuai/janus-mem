//! One tokenizer for documents and queries (S-1, S-2, §3.7).
//!
//! Lexical retrieval has two sides — indexing a chunk and scoring a query — and
//! they only agree if both call the same function. This module is that
//! definition: [`Tokenizer::tokenize`] is the only way the rest of the engine
//! turns text into terms.
//!
//! # The order (R3-1, R3 §2.1)
//!
//! Every term passes these four steps in this order, at index time and at query
//! time, because both sides call this one type:
//!
//! 1. **Fold.** The term becomes lowercase, and **every** character an
//!    expansion produces is kept.
//! 2. **Drop stopwords.** This engine has no stoplist — the idf weighting in
//!    SPEC §3.1 already discounts a common word — so this step keeps every
//!    term. It is named here because the position matters: a stoplist added
//!    later sits before the length check and before the stem.
//! 3. **Drop a long term.** A folded term longer than [`MAX_TERM_BYTES`] (64)
//!    bytes is dropped and counted in [`Tokens::dropped`].
//! 4. **Stem.** The selected [`Stemmer`] rule: [`Stemmer::Snowball`] is Snowball
//!    English and [`Stemmer::None`] keeps the folded word. A stem longer than
//!    [`MAX_TERM_BYTES`] is dropped by the same rule and counted the same way.
//!
//! A term the stemmer returns unchanged is still the folded word.
//!
//! # Ownership
//!
//! [`Tokens`] **owns** two buffers and lends terms as slices of the second one.
//! `folded` holds the single term being folded; `stems` holds every kept term,
//! concatenated, and `ranges` slices `stems`. A stem changes a term's length, so
//! a range into the folded text would not survive, and this keeps the contract
//! [`Tokens::iter`] `-> &str` borrowed from `&Tokens` with no lifetime parameter,
//! no `unsafe` and no self-referential struct.
//!
//! [`Tokens`] is reusable through [`Tokenizer::tokenize_into`], so an index
//! build keeps its buffers for every chunk instead of allocating per chunk. The
//! stemmer allocates only for a term it shortens; a term it returns unchanged is
//! borrowed, so the steady state costs no allocation.
//!
//! # Rules (S-1)
//!
//! * Text is lowercased with [`char::to_lowercase`], and **every** character an
//!   expansion produces is kept. `İ` becomes `i` followed by a combining dot,
//!   not a bare `i`.
//! * Unicode alphanumerics and `_` are term characters; every other character
//!   separates terms. Digits are term characters, so `blake3` stays one term
//!   and `m1-scan-parse` becomes `m1`, `scan`, `parse`.
//! * Digits, punctuation and a lone stopword are not stemmed into something
//!   else: a term holds a letter only if it held one before (case 1.6).
//!
//! # Known limitation (phase 1)
//!
//! A run of CJK characters is **one term**, because this milestone has no
//! language-specific segmenter. `東京タワー` is a single term rather than
//! `東京` + `タワー`; recall on spaced Japanese is fine, recall on unspaced
//! Japanese is not. A real segmenter is not part of M3 and changing this rule
//! changes the tokenizer fingerprint.
//!
//! # Passing the fingerprint on (S-2a)
//!
//! [`Tokenizer::fingerprint`] is `Copy + Eq` and names both the tokenization
//! algorithm (`"v1"`) and the stemmer ([`Stemmer`]). The manifest stores it and
//! the document reuse key hashes it, so a stemmer change is a deliberate
//! fingerprint change that forces a rebuild rather than a silent mismatch
//! between old postings and new query terms.
//!
//! # Example
//!
//! The terms borrow from `tokens`, so no lifetime annotation is needed:
//!
//! ```
//! use janus_mem::tokenize::Tokenizer;
//!
//! let tokenizer = Tokenizer::new();
//! let tokens = tokenizer.tokenize("JANUS_WRITE m1-scan-parse");
//! let terms: Vec<&str> = tokens.iter().collect();
//! assert_eq!(terms, ["janus_write", "m1", "scan", "parse"]);
//! ```

use std::borrow::Cow;
use std::ops::Range;

use rust_stemmers::{Algorithm, Stemmer as SnowballStemmer};

/// Longest term kept, in folded UTF-8 bytes.
///
/// 64 bytes is long enough for SHA-256-sized hex identifiers and short enough
/// that a pathologically long alphanumeric run cannot dominate the index.
pub const MAX_TERM_BYTES: usize = 64;

/// The tokenization algorithm name, part of every fingerprint.
const ALGORITHM: &str = "v1";

/// Upper bound on the folded term and on the term buffer, because ranges are
/// stored as `u32`.
///
/// A folded term would have to exceed 4 GiB to reach this; documents are chunks
/// of a few thousand characters. When the bound is reached, folding stops
/// rather than panicking or emitting a range that does not fit.
const MAX_FOLDED_BYTES: usize = u32::MAX as usize;

/// The folded text and the ranges of its terms (S-1, §3.7).
///
/// Terms are slices of the owned `folded` string; nothing borrows from the
/// input or from the [`Tokenizer`]. Construct one with
/// [`Tokenizer::tokenize`], or reuse one with [`Tokenizer::tokenize_into`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Tokens {
    /// The term being folded, lowercased, cleared at each new term.
    folded: String,
    /// Every kept term, stemmed and concatenated; `ranges` slices this.
    stems: String,
    /// Half-open term ranges into `stems`, in text order and non-overlapping.
    ranges: Vec<Range<u32>>,
    /// Terms over [`MAX_TERM_BYTES`], counted for diagnostics.
    dropped: u32,
}

impl Tokens {
    /// Iterates over the terms, borrowing them from this value.
    ///
    /// The iterator's lifetime is tied to `&self`, so `tokens` must outlive the
    /// terms. Copy a term into the caller's storage if it must be kept.
    ///
    /// The `unwrap_or_default` fallback is unreachable: `commit` only stores
    /// char-boundary offsets into `stems`, so it keeps the function total rather
    /// than handling a real invalid range.
    pub fn iter(&self) -> impl Iterator<Item = &str> + '_ {
        self.ranges.iter().map(|range| {
            self.stems
                .get(range.start as usize..range.end as usize)
                .unwrap_or_default()
        })
    }

    /// Number of kept terms. Dropped terms are not counted; see
    /// [`Tokens::dropped`].
    #[must_use]
    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    /// True when no term was kept, including for empty or separator-only input.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// Number of terms over [`MAX_TERM_BYTES`] that were discarded.
    #[must_use]
    pub fn dropped(&self) -> u32 {
        self.dropped
    }

    /// Empties the buffers while keeping their allocations for reuse.
    fn clear(&mut self) {
        self.folded.clear();
        self.stems.clear();
        self.ranges.clear();
        self.dropped = 0;
    }

    /// Records the folded term in `folded` as one stemmed term.
    ///
    /// The order is the module's: the length check on the folded term, then the
    /// stem, then the same length check on the stem. A term either check refuses
    /// is counted in [`Tokens::dropped`] and never reaches `stems`.
    fn commit(&mut self, stemmer: Stemmer) {
        if self.folded.len() > MAX_TERM_BYTES {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        let stem = stemmer.apply(&self.folded);
        // Snowball English keeps the first three bytes of every word it touches,
        // so an empty stem is unreachable today. Keeping the folded word instead
        // costs a rare term rather than an empty range.
        let stem = if stem.is_empty() {
            Cow::Borrowed(self.folded.as_str())
        } else {
            stem
        };
        if stem.len() > MAX_TERM_BYTES {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        let start = self.stems.len();
        let Some(end) = start.checked_add(stem.len()) else {
            return;
        };
        let (Ok(start), Ok(end)) = (u32::try_from(start), u32::try_from(end)) else {
            // Unreachable while `MAX_FOLDED_BYTES` bounds `stems`; refusing the
            // term keeps the iterator panic-free if that invariant ever breaks.
            return;
        };
        self.stems.push_str(&stem);
        self.ranges.push(start..end);
    }
}

/// Which stemming rule the tokenizer applies (S-2, S-2a, R3-2).
///
/// Part of [`TokenizerFingerprint`], so a change of rule cannot silently reuse an
/// index built with another one. [`Stemmer::None`] keeps the folded word and is
/// what an index at `format_version` 7 was written with; [`Stemmer::Snowball`]
/// is Snowball English, which the manifest reader also accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stemmer {
    /// No stemming: terms are the folded words themselves.
    None,
    /// Snowball English (`rust-stemmers`), the rule this engine builds with.
    Snowball,
}

impl Stemmer {
    /// The term this rule produces, borrowing `term` when no rule applies.
    fn apply<'t>(self, term: &'t str) -> Cow<'t, str> {
        match self {
            Self::None => Cow::Borrowed(term),
            // Snowball assumes lowercase input, and folding ran first.
            Self::Snowball => SnowballStemmer::create(Algorithm::English).stem(term),
        }
    }

    /// The byte this rule contributes to a document reuse key (S-9).
    ///
    /// The one definition: a value that moves here re-lexes every document, so
    /// no reader may invent its own.
    #[must_use]
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Snowball => 1,
        }
    }

    /// The stable name this rule contributes to the manifest and its mismatch
    /// message (S-2a).
    #[must_use]
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Snowball => "snowball",
        }
    }
}

/// The stable identity of the tokenizer that produced an index (S-2a, §3.4).
///
/// `Copy + Eq` so it can be stored in the manifest and hashed into the reuse
/// key without cloning. The fields are the whole contract: an algorithm change
/// or a stemmer change must produce a different value, and therefore a rebuild.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenizerFingerprint {
    /// The tokenization rules, e.g. `"v1"`.
    pub algorithm: &'static str,
    /// The stemming rule applied after tokenization.
    pub stemmer: Stemmer,
}

/// Turns text into [`Tokens`] (S-1, §3.7).
///
/// The tokenizer is stateless apart from its [`Stemmer`], so one instance can
/// serve both the index build and every query.
#[derive(Debug, Clone, Copy)]
pub struct Tokenizer {
    stemmer: Stemmer,
}

impl Tokenizer {
    /// Creates the tokenizer this build indexes and queries with: algorithm
    /// `"v1"` and no stemmer.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stemmer: Stemmer::None,
        }
    }

    /// The tokenization algorithm reported by [`Tokenizer::fingerprint`].
    #[must_use]
    pub const fn algorithm(&self) -> &'static str {
        ALGORITHM
    }

    /// The value an index stores to detect a tokenizer change (S-2a).
    #[must_use]
    pub const fn fingerprint(&self) -> TokenizerFingerprint {
        TokenizerFingerprint {
            algorithm: ALGORITHM,
            stemmer: self.stemmer,
        }
    }

    /// Tokenizes `text` into a fresh [`Tokens`] that owns the folded bytes.
    ///
    /// The returned value does **not** borrow `self` or `text`, so it can
    /// outlive both; its terms are borrowed from the returned value itself.
    #[must_use]
    pub fn tokenize(&self, text: &str) -> Tokens {
        let mut tokens = Tokens::default();
        self.tokenize_into(text, &mut tokens);
        tokens
    }

    /// Tokenizes `text` into an existing [`Tokens`], reusing its allocations.
    ///
    /// Any previous contents are cleared. A buffer that has already held a
    /// string of the same size does not grow again on later calls. A term the
    /// stemmer shortens allocates inside the stemmer; nothing else here does.
    pub fn tokenize_into(&self, text: &str, out: &mut Tokens) {
        out.clear();
        let mut in_term = false;

        let bytes = text.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            // ASCII is the overwhelmingly common case. `to_ascii_lowercase` is
            // exactly `char::to_lowercase` for it (one char, no expansion), and
            // scanning bytes avoids decoding each one. The Unicode branch below
            // stays the definition for every non-ASCII character.
            if byte.is_ascii() {
                index += 1;
                if byte.is_ascii_alphanumeric() || byte == b'_' {
                    if !in_term {
                        in_term = true;
                        out.folded.clear();
                    }
                    if out.folded.len() >= MAX_FOLDED_BYTES {
                        return;
                    }
                    out.folded.push(char::from(byte.to_ascii_lowercase()));
                } else if in_term {
                    in_term = false;
                    out.commit(self.stemmer);
                }
                continue;
            }

            let Some(character) = text[index..].chars().next() else {
                return;
            };
            index += character.len_utf8();
            if is_term_char(character) {
                if !in_term {
                    in_term = true;
                    out.folded.clear();
                }
                for folded in character.to_lowercase() {
                    let Some(next) = out.folded.len().checked_add(folded.len_utf8()) else {
                        return;
                    };
                    if next > MAX_FOLDED_BYTES {
                        return;
                    }
                    out.folded.push(folded);
                }
            } else if in_term {
                in_term = false;
                out.commit(self.stemmer);
            }
        }

        if in_term {
            out.commit(self.stemmer);
        }
    }
}

impl Default for Tokenizer {
    fn default() -> Self {
        Self::new()
    }
}

/// True for the characters that continue a term (S-1).
///
/// `is_alphanumeric` is Unicode-aware, so accented Latin, Greek, Cyrillic and
/// CJK characters all continue a term; punctuation, whitespace and emoji
/// separate it. `_` is explicit because identifiers are common in a developer
/// vault.
fn is_term_char(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::chunk_body;
    use crate::config::ChunkingConfig;
    use crate::id::DocId;
    use proptest::prelude::*;

    fn terms_of(text: &str) -> Vec<String> {
        terms_with(&Tokenizer::new(), text)
    }

    fn terms_with(tokenizer: &Tokenizer, text: &str) -> Vec<String> {
        let tokens = tokenizer.tokenize(text);
        tokens.iter().map(ToOwned::to_owned).collect()
    }

    /// The Snowball rule, which the index selects at `format_version` 8
    /// (SPEC §8.3). The same module builds it, so no second public constructor
    /// exists on the product path.
    fn snowball() -> Tokenizer {
        Tokenizer {
            stemmer: Stemmer::Snowball,
        }
    }

    /// The stems Snowball English produces for `text`.
    fn stems_of(text: &str) -> Vec<String> {
        terms_with(&snowball(), text)
    }

    #[test]
    fn splitting_table_covers_the_documented_rules() {
        let cases: &[(&str, &[&str])] = &[
            ("JANUS_WRITE", &["janus_write"]),
            ("m1-scan-parse", &["m1", "scan", "parse"]),
            ("v2.0", &["v2", "0"]),
            ("  foo, bar! (baz)?  ", &["foo", "bar", "baz"]),
            ("café", &["café"]),
            ("İ", &["i\u{307}"]),
            ("blake3", &["blake3"]),
            ("_", &["_"]),
        ];
        for (text, expected) in cases {
            assert_eq!(terms_of(text), *expected, "input {text:?}");
        }
    }

    // Case 1.1, the tokenizer half: three surface forms, one stem.
    #[test]
    fn case_1_1_okrs_okr_and_uppercase_okrs_produce_one_stem() {
        assert_eq!(stems_of("okrs okr OKRs"), ["okr", "okr", "okr"]);
    }

    // Case 1.6: a term with no stemmable suffix keeps its folded form, so
    // punctuation, digits and a lone stopword behave as they always have.
    #[test]
    fn case_1_6_digits_punctuation_and_a_stopword_are_not_stemmed() {
        assert_eq!(stems_of("2024 3.14 v2"), ["2024", "3", "14", "v2"]);
        assert_eq!(stems_of("!!! ... ,,, "), Vec::<String>::new());
        assert_eq!(stems_of("the"), ["the"]);
        assert_eq!(stems_of("is"), ["is"]);
    }

    #[test]
    fn empty_and_whitespace_only_input_yields_no_terms() {
        for text in ["", " ", "\n\t\r  ", "\u{2003}\u{2003}"] {
            let tokens = Tokenizer::new().tokenize(text);
            assert!(tokens.is_empty(), "input {text:?}");
            assert_eq!(tokens.len(), 0, "input {text:?}");
            assert_eq!(tokens.iter().count(), 0, "input {text:?}");
            assert_eq!(tokens.dropped(), 0, "input {text:?}");
        }
    }

    #[test]
    fn emoji_separates_terms_and_is_not_a_dropped_term() {
        let tokens = Tokenizer::new().tokenize("hello 🌍 world");
        assert_eq!(tokens.iter().collect::<Vec<_>>(), ["hello", "world"]);
        assert_eq!(tokens.dropped(), 0);

        let only_emoji = Tokenizer::new().tokenize("🌍🛰️");
        assert!(only_emoji.is_empty());
        assert_eq!(only_emoji.dropped(), 0);
    }

    #[test]
    fn a_cjk_run_is_one_term_known_limitation() {
        // Pinned as the documented phase-1 limitation: no segmenter, so pulling
        // 東京 and タワー apart is a fingerprint change, not a test tweak.
        let tokens = Tokenizer::new().tokenize("東京タワー");
        assert_eq!(tokens.iter().collect::<Vec<_>>(), ["東京タワー"]);

        let spaced = Tokenizer::new().tokenize("東京 タワー");
        assert_eq!(spaced.iter().collect::<Vec<_>>(), ["東京", "タワー"]);
    }

    #[test]
    fn terms_over_64_bytes_are_dropped_and_counted() {
        let kept = "a".repeat(MAX_TERM_BYTES);
        let long = "a".repeat(MAX_TERM_BYTES + 1);
        let tokens = Tokenizer::new().tokenize(&format!("{kept} {long} b"));

        assert_eq!(tokens.iter().collect::<Vec<_>>(), [kept.as_str(), "b"]);
        assert_eq!(tokens.len(), 2);
        assert_eq!(tokens.dropped(), 1, "the 65-byte term is counted");

        // The limit is bytes, not characters: 33 two-byte characters are 66.
        let unicode_long = "é".repeat(33);
        let unicode = Tokenizer::new().tokenize(&unicode_long);
        assert!(unicode.is_empty());
        assert_eq!(unicode.dropped(), 1);
    }

    #[test]
    fn tokenize_into_reuses_its_buffers() {
        let tokenizer = Tokenizer::new();
        let text = "applied ".repeat(512);
        let mut tokens = Tokens::default();

        tokenizer.tokenize_into(&text, &mut tokens);
        let folded_capacity = tokens.folded.capacity();
        let stems_capacity = tokens.stems.capacity();
        let ranges_capacity = tokens.ranges.capacity();
        assert_eq!(tokens.len(), 512);
        assert_eq!(tokens.stems, "applied".repeat(512));

        for _ in 0..16 {
            tokenizer.tokenize_into(&text, &mut tokens);
            assert_eq!(tokens.folded.capacity(), folded_capacity);
            assert_eq!(tokens.stems.capacity(), stems_capacity);
            assert_eq!(tokens.ranges.capacity(), ranges_capacity);
        }
    }

    #[test]
    fn document_and_query_paths_produce_identical_terms() {
        let tokenizer = Tokenizer::new();
        let config = ChunkingConfig {
            max_chars: 4096,
            overlap: 0.0,
        };
        let cases = [
            "JANUS_WRITE",
            "m1-scan-parse",
            "v2.0: punctuation, everywhere!",
            "café",
            "İSTANBUL",
            "東京タワー",
            "hello 🌍 world",
            "blake3_m1",
        ];

        for text in cases {
            // The document path sees `Chunk::embed_text`: an empty title here,
            // then two newlines, then the chunk body. The query path sees the
            // bare text. Separators do not change terms, so both must agree.
            let (chunks, _) = chunk_body(DocId::from_match_key(b"tokenize-shared"), text, &config);
            assert_eq!(chunks.len(), 1, "{text:?} should be one chunk");
            let document_text = chunks[0].embed_text(text, "");
            assert_eq!(
                terms_with(&tokenizer, &document_text),
                terms_with(&tokenizer, text),
                "document and query paths diverged for {text:?}"
            );
        }
    }

    #[test]
    fn fingerprint_names_the_algorithm_and_stemmer() {
        let tokenizer = Tokenizer::new();
        assert_eq!(tokenizer.algorithm(), "v1");
        let fingerprint = tokenizer.fingerprint();
        assert_eq!(
            fingerprint,
            TokenizerFingerprint {
                algorithm: "v1",
                stemmer: Stemmer::None,
            }
        );
        assert_eq!(fingerprint, tokenizer.fingerprint());
    }

    fn arbitrary_text() -> impl Strategy<Value = String> {
        prop::collection::vec(any::<char>(), 0..300)
            .prop_map(|characters| characters.into_iter().collect())
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

        #[test]
        fn arbitrary_text_yields_well_formed_tokens(text in arbitrary_text()) {
            let tokens = Tokenizer::new().tokenize(&text);
            let mut previous_end = 0usize;

            for range in &tokens.ranges {
                let start = range.start as usize;
                let end = range.end as usize;
                prop_assert!(start < end, "empty range {start}..{end}");
                prop_assert!(end <= tokens.stems.len(), "range past the stems");
                prop_assert!(tokens.stems.is_char_boundary(start));
                prop_assert!(tokens.stems.is_char_boundary(end));

                let term = &tokens.stems[start..end];
                prop_assert!(!term.is_empty());
                prop_assert!(term.len() <= MAX_TERM_BYTES);
                prop_assert!(start >= previous_end, "ranges overlap or go backwards");
                previous_end = end;
            }

            prop_assert_eq!(tokens.len(), tokens.ranges.len());
            prop_assert_eq!(tokens.iter().count(), tokens.len());
        }
    }
}
