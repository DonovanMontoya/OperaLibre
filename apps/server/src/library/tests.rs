mod mapping_revision_tests {
    use super::super::*;

    #[test]
    fn revisions_flag_legacy_generated_maps_without_expiring_external_maps() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("book.sync.json");
        for (generator, revision, generated, expected) in [
            (None, 0, true, true),
            (Some("echogarden"), 0, false, true),
            (Some("other"), 0, false, false),
            (None, 0, false, false),
            (Some("echogarden"), alignment::MAPPING_REVISION, true, false),
            (
                Some("echogarden"),
                alignment::MAPPING_REVISION + 1,
                true,
                false,
            ),
        ] {
            std::fs::write(
                &path,
                serde_json::to_vec(&serde_json::json!({
                    "version": 2, "generator": generator, "mappingRevision": revision,
                    "precision": "sentence", "fragments": [],
                }))
                .unwrap(),
            )
            .unwrap();
            assert_eq!(
                probe_sync_map(&path, generated).map(|probe| probe.outdated),
                Some(expected)
            );
        }
        std::fs::write(&path, r#"{"precision":"estimated"}"#).unwrap();
        assert!(probe_sync_map(&path, true).is_none());
        std::fs::write(&path, "invalid").unwrap();
        assert!(probe_sync_map(&path, true).is_none());
    }

    #[test]
    fn remapping_an_outdated_sidecar_serves_the_current_generated_replacement() {
        let root = tempfile::tempdir().unwrap();
        let audio = root.path().join("book.mp3");
        let sidecar = root.path().join("book.sync.json");
        let generated_dir = root.path().join("sync");
        std::fs::create_dir(&generated_dir).unwrap();
        std::fs::write(&audio, []).unwrap();
        std::fs::write(&sidecar, r#"{"generator":"echogarden","fragments":[]}"#).unwrap();
        let generated = generated_dir.join("abc.sync.json");
        std::fs::write(&generated, serde_json::to_vec(&serde_json::json!({
            "generator": "echogarden", "mappingRevision": alignment::MAPPING_REVISION, "fragments": [],
        })).unwrap()).unwrap();
        let found = find_sync_file(
            "abc",
            &audio,
            std::slice::from_ref(&audio),
            "book",
            &generated_dir,
            &mut DirectoryFiles::default(),
        )
        .unwrap();
        assert_eq!(found.path, generated);
        assert!(!found.file.outdated);
    }

    #[test]
    fn a_scan_reports_the_grade_only_while_the_report_matches_the_map() {
        let root = tempfile::tempdir().unwrap();
        let audio = root.path().join("book.mp3");
        let sync_dir = root.path().join("sync");
        std::fs::create_dir(&sync_dir).unwrap();
        std::fs::write(&audio, []).unwrap();
        let map = sync_dir.join("abc.sync.json");
        let find = || {
            find_sync_file(
                "abc",
                &audio,
                std::slice::from_ref(&audio),
                "book",
                &sync_dir,
                &mut DirectoryFiles::default(),
            )
            .unwrap()
            .file
        };
        std::fs::write(&map, r#"{"generatedAt":"1","fragments":[]}"#).unwrap();
        assert!(!find().report_current);
        let report = serde_json::json!({
            "mapGeneratedAt": "1", "mapSize": std::fs::metadata(&map).unwrap().len(),
            "mapDigest": probe_sync_map(&map, true).unwrap().identity.map_digest,
            "graded": "run", "chapters": [{
                "index": 0, "label": "One", "startSeconds": 0.0, "endSeconds": 100.0,
                "textCoverage": 0.9, "gapSeconds": 0.0, "skippedText": 0, "status": "aligned",
            }],
        });
        std::fs::write(
            sync_dir.join("abc.report.json"),
            serde_json::to_vec(&report).unwrap(),
        )
        .unwrap();
        let file = find();
        assert!(file.report_current);
        assert_eq!(
            file.quality,
            Some(sync_report::SyncQuality {
                grade: sync_report::Grade::Review,
                flagged: 1
            })
        );
        std::fs::write(&map, r#"{"generatedAt":"2","fragments":[]}"#).unwrap();
        let file = find();
        assert!(!file.report_current);
        assert_eq!(file.quality, None);
    }
}

#[cfg(unix)]
mod scan_boundary_tests {
    use super::super::*;
    #[test]
    fn bounded_metadata_keeps_the_opened_track_after_path_substitution() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let path = root.path().join("book.wav");
        let samples = vec![0u8; 16_000];
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + samples.len() as u32).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(8_000u32.to_le_bytes());
        wav.extend(16_000u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend((samples.len() as u32).to_le_bytes());
        wav.extend(samples);
        std::fs::write(&path, wav).unwrap();
        let scan = ScanRoot::new(root.path()).unwrap();
        let (opened, _) = scan.open(&path).unwrap();
        let replacement = outside.path().join("oversized.wav");
        std::fs::write(&replacement, b"ID3\x04\0\0\x7f\x7f\x7f\x7f").unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&replacement, &path).unwrap();
        let metadata = read_track_metadata_file(opened, &path, &mut NormalizedCovers::default());
        assert_eq!(metadata.duration_seconds, Some(1.0));
        assert!(read_track_metadata_in(&scan, &path).is_err());
        assert!(read_track_cover_art_in(&scan, &path).is_none());
    }
    #[test]
    fn replaced_track_cannot_supply_fingerprint_tags_cover_or_sync_metadata() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let path = root.path().join("book.mp3");
        std::fs::write(&path, b"inside").unwrap();
        let scan = ScanRoot::new(root.path()).unwrap();
        let (first, cache) = fingerprint_tracks_in(
            &scan,
            root.path(),
            std::slice::from_ref(&path),
            BTreeMap::new(),
            |mut scanned| {
                let mut bytes = Vec::new();
                scanned.file.read_to_end(&mut bytes)?;
                assert_eq!(bytes, b"inside");
                Ok(())
            },
        )
        .unwrap();
        assert!(!first[&path].starts_with("path:"));
        let secret = outside.path().join("secret.mp3");
        std::fs::write(&secret, b"outside").unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&secret, &path).unwrap();
        assert!(
            fingerprint_tracks_in(
                &scan,
                root.path(),
                std::slice::from_ref(&path),
                cache,
                |_| panic!("symlink reached metadata parser")
            )
            .is_err()
        );
        assert!(read_track_metadata_in(&scan, &path).is_err());
        assert!(read_track_cover_art_in(&scan, &path).is_none());
        let sync = root.path().join("book.sync.json");
        std::os::unix::fs::symlink(&secret, &sync).unwrap();
        assert!(scan.open(&sync).is_err());
    }
}

#[cfg(all(test, unix))]
mod sync_probe_boundary_tests {
    use super::super::*;
    #[test]
    fn report_probe_never_uses_a_replaced_maps_parent_as_its_root() {
        let library = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let directory = library.path().join("Book");
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("Book.sync.json");
        std::fs::write(&path, r#"{"precision":"sentence","generatedAt":"inside"}"#).unwrap();
        let roots = [library.path().to_path_buf()];
        assert!(probe_sync_map_in(&path, false, &roots).is_some());
        std::fs::write(
            outside.path().join("Book.sync.json"),
            r#"{"precision":"sentence","generatedAt":"outside-secret"}"#,
        )
        .unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&directory).unwrap();
        std::os::unix::fs::symlink(outside.path(), &directory).unwrap();
        assert!(probe_sync_map_in(&path, false, &roots).is_none());
    }
}
