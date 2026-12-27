use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt;

use crate::update_manifest::Manifest;

/// Strict SemVer 2.0.0 version (`MAJOR.MINOR.PATCH[-PRERELEASE][+BUILD]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: String,
    pub build: String,
}

impl Version {
    pub fn parse(input: &str) -> anyhow::Result<Self> {
        let (without_build, build) = match input.split_once('+') {
            Some((left, right)) => {
                validate_build(right)?;
                (left, right.to_string())
            }
            None => (input, String::new()),
        };
        let (core, pre) = match without_build.split_once('-') {
            Some((left, right)) => {
                validate_prerelease(right)?;
                (left, right.to_string())
            }
            None => (without_build, String::new()),
        };
        let mut parts = core.split('.');
        let major = parse_numeric_core(parts.next().context("Invalid semantic version.")?)?;
        let minor = parse_numeric_core(parts.next().context("Invalid semantic version.")?)?;
        let patch = parse_numeric_core(parts.next().context("Invalid semantic version.")?)?;
        if parts.next().is_some() {
            bail!("Invalid semantic version.");
        }
        Ok(Self {
            major,
            minor,
            patch,
            pre,
            build,
        })
    }
}

fn parse_numeric_core(part: &str) -> anyhow::Result<u64> {
    if part.is_empty()
        || !part.bytes().all(|b| b.is_ascii_digit())
        || (part.len() > 1 && part.starts_with('0'))
    {
        bail!("Invalid semantic version component.");
    }
    part.parse::<u64>()
        .context("Semantic version component out of range.")
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-'
}

fn validate_prerelease(pre: &str) -> anyhow::Result<()> {
    if pre.is_empty() {
        bail!("Empty prerelease in semantic version.");
    }
    for ident in pre.split('.') {
        if ident.is_empty() || !ident.bytes().all(is_ident_byte) {
            bail!("Invalid prerelease identifier.");
        }
        if ident.bytes().all(|b| b.is_ascii_digit()) && ident.len() > 1 && ident.starts_with('0') {
            bail!("Numeric prerelease identifier has leading zero.");
        }
    }
    Ok(())
}

fn validate_build(build: &str) -> anyhow::Result<()> {
    if build.is_empty() {
        bail!("Empty build metadata in semantic version.");
    }
    for ident in build.split('.') {
        if ident.is_empty() || !ident.bytes().all(is_ident_byte) {
            bail!("Invalid build metadata identifier.");
        }
    }
    Ok(())
}

fn cmp_prerelease(a: &str, b: &str) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            let mut ai = a.split('.');
            let mut bi = b.split('.');
            loop {
                match (ai.next(), bi.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(x), Some(y)) => {
                        let x_num = x.bytes().all(|byte| byte.is_ascii_digit());
                        let y_num = y.bytes().all(|byte| byte.is_ascii_digit());
                        let ord = match (x_num, y_num) {
                            (true, true) => x.len().cmp(&y.len()).then_with(|| x.cmp(y)),
                            (true, false) => Ordering::Less,
                            (false, true) => Ordering::Greater,
                            (false, false) => x.cmp(y),
                        };
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

fn cmp_build(a: &str, b: &str) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => {
            let mut ai = a.split('.');
            let mut bi = b.split('.');
            loop {
                match (ai.next(), bi.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(x), Some(y)) => {
                        let x_num = x.bytes().all(|byte| byte.is_ascii_digit());
                        let y_num = y.bytes().all(|byte| byte.is_ascii_digit());
                        let ord = match (x_num, y_num) {
                            (true, true) => {
                                // Match semver 1.0 BuildMetadata::cmp: 0 < 00 < 1 < 01 < 2 < 10.
                                let x_val = x.trim_start_matches('0');
                                let y_val = y.trim_start_matches('0');
                                x_val
                                    .len()
                                    .cmp(&y_val.len())
                                    .then_with(|| x_val.cmp(y_val))
                                    .then_with(|| x.len().cmp(&y.len()))
                            }
                            (true, false) => Ordering::Less,
                            (false, true) => Ordering::Greater,
                            (false, false) => x.cmp(y),
                        };
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| cmp_prerelease(&self.pre, &other.pre))
            .then_with(|| cmp_build(&self.build, &other.build))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-{}", self.pre)?;
        }
        if !self.build.is_empty() {
            write!(f, "+{}", self.build)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    Nightly,
}

impl UpdateChannel {
    pub fn for_version(version: &Version) -> Self {
        if version.pre.as_str().starts_with("nightly.") {
            Self::Nightly
        } else {
            Self::Stable
        }
    }

    pub fn manifest_url(self) -> &'static str {
        match self {
            Self::Stable => crate::update_manifest::MANIFEST_URL,
            Self::Nightly => {
                "https://github.com/DonovanMontoya/OperaLibre/releases/download/nightly/operalibre-manifest-v1.json"
            }
        }
    }
}

/// Equal values promise that both builds can read and write the same state.
/// Bump storageVersion for incompatible JSON, config, or data semantics even
/// when the SQLite schema is unchanged. Public nightlies must match stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataCompatibility {
    pub database_schema: i64,
    pub storage_version: u32,
}

impl DataCompatibility {
    pub fn current() -> Self {
        serde_json::from_str(include_str!("../../../release/data-compatibility.json"))
            .expect("valid built-in data compatibility")
    }
}

pub fn validate_target(
    current: &Version,
    target: &Version,
    channel: UpdateChannel,
    manifest: &Manifest,
) -> anyhow::Result<()> {
    if UpdateChannel::for_version(target) != channel
        || (channel == UpdateChannel::Stable && !target.pre.is_empty())
        || target.to_string() != manifest.version
    {
        bail!("The release does not belong to the selected update channel.");
    }
    if channel == UpdateChannel::Nightly || target < current {
        require_same_data(manifest)?;
        if channel == UpdateChannel::Nightly {
            let stable = manifest
                .stable_version
                .as_deref()
                .context("This nightly has no verified stable return version.")?;
            let stable = Version::parse(stable)?;
            if !stable.pre.is_empty() || stable >= *target {
                bail!("This nightly has an invalid stable return version.");
            }
        }
    }
    Ok(())
}

const STRANGE_DATA: &str = "This release cannot safely use this server's data. Stay on the current build until a compatible release is available.";

fn require_same_data(manifest: &Manifest) -> anyhow::Result<()> {
    if manifest.data_compatibility != Some(DataCompatibility::current()) {
        bail!(STRANGE_DATA);
    }
    Ok(())
}

/// Whether the other server may take over. It reads and writes the same live
/// data, and so must the one an owner goes back to, so this always needs the
/// signed promise that both can, also when the version stays the same. A newer
/// release may have raised the format: it brings the data up to it, as an
/// ordinary update does, and the server to go back to is that release's too.
pub fn validate_switch(
    current: &Version,
    target: &Version,
    channel: UpdateChannel,
    manifest: &Manifest,
) -> anyhow::Result<()> {
    let mine = DataCompatibility::current();
    let readable = manifest.data_compatibility.is_some_and(|theirs| {
        theirs == mine
            || (target > current
                && theirs.database_schema >= mine.database_schema
                && theirs.storage_version >= mine.storage_version)
    });
    if !readable {
        bail!(STRANGE_DATA);
    }
    validate_target(current, target, channel, manifest)
}

pub fn update_available(current: &Version, target: &Version, channel: UpdateChannel) -> bool {
    target > current || (UpdateChannel::for_version(current) != channel && target != current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compatibility_tracks_the_database_schema() {
        assert_eq!(
            DataCompatibility::current().database_schema,
            crate::db::SCHEMA_VERSION
        );
        assert!(DataCompatibility::current().storage_version > 0);
    }

    #[test]
    fn semver_parsing_display_and_ordering_follow_spec() {
        let ordered = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1-nightly.20260927.1",
            "1.0.1-nightly.20260927.2",
            "1.0.1-nightly.20260927.10",
            "1.0.1",
        ];
        let parsed: Vec<Version> = ordered.iter().map(|v| Version::parse(v).unwrap()).collect();
        for (raw, ver) in ordered.iter().zip(&parsed) {
            assert_eq!(ver.to_string(), *raw);
        }
        for pair in parsed.windows(2) {
            assert!(pair[0] < pair[1], "{} should be < {}", pair[0], pair[1]);
        }
        assert_eq!(
            Version::parse("1.2.3+build.4").unwrap().to_string(),
            "1.2.3+build.4"
        );
        // Build metadata ordering matches semver 1.0 (numeric identifiers compare numerically).
        let build_ordered = [
            "1.0.0",
            "1.0.0+0",
            "1.0.0+00",
            "1.0.0+1",
            "1.0.0+01",
            "1.0.0+2",
            "1.0.0+10",
            "1.0.0+a",
            "1.0.0+build.2",
            "1.0.0+build.10",
        ];
        let build_parsed: Vec<Version> = build_ordered
            .iter()
            .map(|v| Version::parse(v).unwrap())
            .collect();
        for pair in build_parsed.windows(2) {
            assert!(pair[0] < pair[1], "{} should be < {}", pair[0], pair[1]);
            assert!(pair[1] > pair[0], "{} should be > {}", pair[1], pair[0]);
        }
        for bad in [
            "",
            "1.0",
            "1.0.0.0",
            "01.0.0",
            "1.01.0",
            "1.0.0-",
            "1.0.0-01",
            "1.0.0-alpha..1",
            "1.0.0+",
            "v1.0.0",
        ] {
            assert!(Version::parse(bad).is_err(), "{bad} should fail");
        }
    }

    #[test]
    fn only_channel_switches_offer_older_versions() {
        let stable = Version::parse("1.0.0").unwrap();
        let nightly = Version::parse("1.0.1-nightly.20260927.1").unwrap();
        assert!(update_available(&nightly, &stable, UpdateChannel::Stable));
        assert!(update_available(&stable, &nightly, UpdateChannel::Nightly));
        assert!(!update_available(
            &Version::parse("1.0.2").unwrap(),
            &stable,
            UpdateChannel::Stable
        ));
        assert!(!update_available(
            &Version::parse("1.0.1-nightly.20260927.2").unwrap(),
            &nightly,
            UpdateChannel::Nightly
        ));
    }

    #[test]
    fn switches_require_compatible_signed_metadata() {
        let stable = Version::parse("1.0.0").unwrap();
        let nightly = Version::parse("1.0.1-nightly.20260927.1").unwrap();
        let mut manifest = crate::update_manifest::unsigned_manifest(
            r#"{"type":"manifest","schema":1,"version":"1.0.0","releaseUrl":"https://example.com","packages":[]}"#,
        );
        assert!(validate_target(&nightly, &stable, UpdateChannel::Stable, &manifest).is_err());
        manifest.data_compatibility = Some(DataCompatibility::current());
        assert!(validate_target(&nightly, &stable, UpdateChannel::Stable, &manifest).is_ok());
        manifest.version = nightly.to_string();
        assert!(validate_target(&stable, &nightly, UpdateChannel::Nightly, &manifest).is_err());
        manifest.stable_version = Some(stable.to_string());
        assert!(validate_target(&stable, &nightly, UpdateChannel::Nightly, &manifest).is_ok());
        assert!(validate_target(&stable, &nightly, UpdateChannel::Stable, &manifest).is_err());
        manifest
            .data_compatibility
            .as_mut()
            .unwrap()
            .storage_version += 1;
        assert!(validate_target(&stable, &nightly, UpdateChannel::Nightly, &manifest).is_err());
    }

    #[test]
    fn the_other_server_raises_the_data_format_only_with_a_newer_release() {
        let mine = DataCompatibility::current();
        let raised = DataCompatibility {
            database_schema: mine.database_schema + 1,
            storage_version: mine.storage_version + 1,
        };
        let lowered = DataCompatibility {
            database_schema: mine.database_schema - 1,
            storage_version: raised.storage_version,
        };
        let allowed = |current: &str, target: &str, data: Option<DataCompatibility>| {
            let target = Version::parse(target).unwrap();
            let channel = UpdateChannel::for_version(&target);
            let mut manifest = crate::update_manifest::unsigned_manifest(
                r#"{"type":"manifest","schema":1,"version":"1.0.0","releaseUrl":"https://example.com","packages":[]}"#,
            );
            manifest.version = target.to_string();
            manifest.stable_version = Some("1.0.0".into());
            manifest.data_compatibility = data;
            validate_switch(
                &Version::parse(current).unwrap(),
                &target,
                channel,
                &manifest,
            )
            .is_ok()
        };
        let nightly = "1.0.1-nightly.20260927.1";
        for (current, target, data, expected) in [
            ("1.0.0", "1.0.0", Some(mine), true),
            ("1.0.0", "1.0.0", Some(raised), false),
            ("1.0.0", "1.0.1", Some(raised), true),
            ("1.0.0", "1.0.1", Some(lowered), false),
            ("1.0.0", "1.0.1", None, false),
            ("1.0.1", "1.0.0", Some(mine), true),
            ("1.0.1", "1.0.0", Some(raised), false),
            ("1.0.0", nightly, Some(mine), true),
            // A nightly has to leave the way back to stable open.
            ("1.0.0", nightly, Some(raised), false),
        ] {
            assert_eq!(
                allowed(current, target, data),
                expected,
                "{current} to {target} with {data:?}"
            );
        }
    }
}
