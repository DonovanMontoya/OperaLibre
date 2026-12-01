use super::*;
use crate::unit_tests::property_tests::property_config;
use proptest::prelude::*;

proptest! {
    #![proptest_config(property_config())]

    // 20253248: every track gets its own entry in a download archive, even
    // when file names repeat or already look like a renamed duplicate.
    #[test]
    fn archive_entries_never_share_a_name(
        file_names in prop::collection::vec(
            prop_oneof![
                "[ab]{1,2}(\\.mp3)?",
                "[ab]{1,2} \\([2-4]\\)(\\.mp3)?",
                "/?[ab:*]{0,3}",
            ],
            1..12,
        ),
    ) {
        let mut used = HashSet::new();
        let mut entries = HashSet::new();
        for file_name in &file_names {
            let first_use = !used.contains(&sanitize_zip_entry(file_name));
            let entry = unique_download_entry_name(file_name, &mut used);
            prop_assert!(!entry.is_empty());
            if first_use {
                prop_assert_eq!(&entry, &sanitize_zip_entry(file_name));
            }
            prop_assert!(entries.insert(entry.clone()), "{entry:?} was used twice");
        }
    }
}
