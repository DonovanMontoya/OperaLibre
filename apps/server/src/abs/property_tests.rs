use super::*;
use crate::unit_tests::property_tests::property_config;
use proptest::prelude::*;

proptest! {
    #![proptest_config(property_config())]

    // 2fedd89a: an author id is safe as one URL path segment, and still
    // names exactly one author.
    #[test]
    fn an_author_id_is_one_safe_path_segment(
        name in prop_oneof![
            "\\PC{0,12}",
            "[~./%?#\\\\a-zA-Z0-9_-]{0,8}",
            "[\\x00-\\x1f/a-z]{1,6}",
        ],
    ) {
        let id = author_id(&name);
        prop_assert!(!id.is_empty() && id != "." && id != "..");
        prop_assert!(
            !id.chars().any(|c| c.is_control() || "/%?#\\".contains(c)),
            "{id:?} is not a path segment"
        );
        prop_assert!(author_matches(&name, &id));
        // An id that had to be encoded must not also be some other author's
        // plain name, or two authors would share a page.
        if id != name {
            prop_assert_ne!(author_id(&id), id);
        }
    }
}
