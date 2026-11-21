//! Cases 2.6 and 2.7 of the R3 plan §3.2: the two `[search]` config keys.
//!
//! The filter and the fill are R3-2's second half. These cases cover the keys
//! alone, so a typo warns and falls back rather than refusing to start.

use janus_mem::config::{Config, ConfigWarning, RequireTerms};
use std::path::Path;

fn parse(text: &str) -> Config {
    Config::from_toml(text, Path::new("<test>")).expect("config parses")
}

#[test]
fn case_2_6_an_unknown_require_terms_warns_and_falls_back_to_off() {
    let defaults = parse("");
    assert_eq!(defaults.search.require_terms, RequireTerms::Off);
    assert_eq!(defaults.search.min_results, 3);
    assert!(defaults.warnings.is_empty(), "{:?}", defaults.warnings);

    let config = parse("[search]\nrequire_terms = \"chunk\"\n");
    assert_eq!(config.search.require_terms, RequireTerms::Off);
    assert_eq!(
        config.warnings,
        [ConfigWarning::UnknownRequireTerms {
            value: "chunk".to_owned()
        }]
    );
    assert_eq!(
        config.warnings[0].to_string(),
        "`search.require_terms` is `chunk`; expected `off` or `document`, so `off` is used"
    );
}

#[test]
fn case_2_7_a_min_results_below_one_warns_and_falls_back_to_three() {
    for text in [
        "[search]\nmin_results = 0\n",
        "[search]\nmin_results = -1\n",
    ] {
        let config = parse(text);
        assert_eq!(config.search.min_results, 3, "{text}");
        assert_eq!(config.warnings.len(), 1, "{text}");
        assert!(
            matches!(config.warnings[0], ConfigWarning::InvalidMinResults { .. }),
            "{text}: {:?}",
            config.warnings
        );
        assert_eq!(
            config.warnings[0].to_string(),
            format!(
                "`search.min_results` is {}; expected a whole number greater than zero, so 3 is used",
                text.trim().rsplit('=').next().unwrap().trim()
            ),
            "{text}"
        );
    }

    let config = parse("[search]\nmin_results = \"three\"\n");
    assert_eq!(config.search.min_results, 3);
    assert_eq!(
        config.warnings,
        [ConfigWarning::InvalidMinResults {
            value: "\"three\"".to_owned()
        }]
    );
}
