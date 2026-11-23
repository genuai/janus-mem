//! The function words the strict query does not require (R3 §2.2, v1 item 1).
//!
//! `require_terms = "document"` keeps only a document that holds **every** query
//! term. With no list, that includes `the`, `what` and `when`, and a question
//! that says `when` then requires `when` in the answer: canary `C1` asks for the
//! hard bans on drafting, its answering document holds every content word and no
//! `when`, and the filter dropped the document that ranked first
//! (`docs/r3-breakdown.md` §12, the five-miss table).
//!
//! The list is the one the 2026-11-19 trial used, so the filter measures the same
//! rule the trial measured. It is a property of English, not a knob: no value is
//! tuned, and a corpus cannot change it.
//!
//! **This list is not a stoplist for the index.** Nothing is removed from the term
//! table, no score changes, and no `format_version` moves. The query keeps its
//! function words for ranking; the filter just does not demand them.
//!
//! Terms arrive here already stemmed, so the list is stored stemmed:
//! `does` → `doe`, `only` → `onli`, `before` → `befor`. A test pins the stems
//! against the surface list through the real tokenizer.

/// Every function word, stemmed, sorted for a binary search.
///
/// Sorted because `is_stopword` is a binary search: a linear scan runs once per
/// query term, and the array is small enough that the pair is a wash, so the
/// order is pinned by the test rather than trusted.
const STOPWORDS: [&str; 96] = [
    "a", "about", "after", "all", "also", "am", "an", "and", "ani", "are", "as", "at", "be",
    "been", "befor", "both", "but", "by", "can", "could", "did", "do", "doe", "for", "from", "had",
    "has", "have", "he", "her", "here", "him", "his", "how", "i", "if", "in", "into", "is", "it",
    "just", "me", "more", "most", "my", "no", "not", "of", "on", "onli", "or", "other", "our",
    "out", "over", "s", "same", "she", "should", "so", "some", "such", "t", "than", "that", "the",
    "their", "them", "then", "there", "these", "they", "this", "those", "through", "to", "too",
    "under", "up", "us", "was", "we", "were", "what", "when", "where", "whi", "which", "while",
    "who", "whom", "will", "with", "would", "you", "your",
];

/// Whether a **stemmed** term is a function word the filter does not require.
///
/// A one-character term is always a function word for this purpose: the trial
/// dropped them, and `i`/`a`/`s`/`t` are on the list anyway, so a stray `x`
/// behaves the same way rather than making the filter depend on a single letter.
#[must_use]
pub fn is_stopword(stem: &str) -> bool {
    stem.chars().count() <= 1 || STOPWORDS.binary_search(&stem).is_ok()
}

#[cfg(test)]
mod tests {
    use super::{STOPWORDS, is_stopword};
    use crate::tokenize::Tokenizer;

    /// The surface list the 2026-11-19 trial used, verbatim.
    const SURFACE: &str = "a, about, after, all, also, am, an, and, any, are, as, at, be, been, \
before, both, but, by, can, could, did, do, does, doing, for, from, had, has, have, he, her, here, \
hers, him, his, how, i, if, in, into, is, it, its, just, me, more, most, my, no, not, of, on, only, \
or, other, our, ours, out, over, same, she, should, so, some, such, than, that, the, their, theirs, \
them, then, there, these, they, this, those, through, to, too, under, up, us, was, we, were, what, \
when, where, which, while, who, whom, why, will, with, would, you, your, yours, s, t";

    #[test]
    fn the_stored_list_is_the_trial_list_after_stemming() {
        // Every surface form must arrive at a stem the table holds. This is the
        // test that catches a stemmer change: the list would silently stop
        // matching and the filter would start requiring `when` again.
        let tokenizer = Tokenizer::new();
        for word in SURFACE.split(", ") {
            let tokens = tokenizer.tokenize(word);
            let stem = tokens.iter().next().unwrap_or_default();
            assert!(
                is_stopword(stem),
                "`{word}` stems to `{stem}`, which the list does not hold"
            );
        }
    }

    #[test]
    fn the_table_is_sorted_and_has_no_duplicates() {
        for pair in STOPWORDS.windows(2) {
            assert!(pair[0] < pair[1], "out of order: {pair:?}");
        }
        assert_eq!(STOPWORDS.len(), 96, "the list is pinned");
    }

    #[test]
    fn a_content_word_is_not_a_stopword() {
        for term in [
            "okr", "hard", "ban", "draft", "write",  "ledger", "runway", "etag",
        ] {
            assert!(!is_stopword(term), "`{term}` must be required");
        }
    }

    #[test]
    fn a_one_character_term_never_blocks_a_document() {
        assert!(is_stopword("x"));
        assert!(is_stopword("v"));
    }
}
