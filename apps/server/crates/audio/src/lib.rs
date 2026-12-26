//! MP4 layout, conversion and packet streaming for audiobook files.
use std::path::PathBuf;

pub mod faststart;
pub mod fragmented_audio;
pub mod packet_audio;
pub mod storage;

pub const FFMPEG_TRACK_INPUT_OPTIONS: [&str; 4] = [
    "-protocol_whitelist",
    "file",
    "-format_whitelist",
    "aac,aiff,flac,mov,mp3,ogg,wav",
];

/// The first of `candidates` found in a `PATH` directory, searched in order.
pub fn find_on_path(candidates: &[&str]) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        for candidate in candidates {
            let path = dir.join(candidate);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}
