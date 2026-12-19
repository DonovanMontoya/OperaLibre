use super::soundtrack::write_score;
use crate::state::AppState;
use rune::{FileDialogOptions, Tx};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn ffmpeg() -> PathBuf {
    #[cfg(target_os = "macos")]
    for path in ["/opt/homebrew/bin/ffmpeg", "/usr/local/bin/ffmpeg"] {
        if Path::new(path).is_file() {
            return path.into();
        }
    }
    "ffmpeg".into()
}

fn encode(dest: &Path, width: u32, height: u32, rgba: &[u8], music: bool) -> io::Result<()> {
    let dir = tempfile::tempdir_in(
        dest.parent()
            .ok_or_else(|| io::Error::other("Invalid destination"))?,
    )?;
    let scratch = tempfile::tempdir()?;
    let raw = scratch.path().join("card.rgba");
    let movie = dir.path().join("story.mp4");
    fs::write(&raw, rgba)?;
    let mut cmd = Command::new(ffmpeg());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .args([
            "-nostdin",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
            "-video_size",
            &format!("{width}x{height}"),
            "-i",
        ])
        .arg(raw);
    if music {
        let score = scratch.path().join("story.wav");
        write_score(&score)?;
        cmd.arg("-i").arg(score).args([
            "-af",
            "afade=t=in:d=0.3,afade=t=out:st=8:d=1",
            "-c:a",
            "aac",
        ]);
    }
    // Leave a safe margin throughout the nine-second camera move.
    let filter = concat!(
        "scale=1840:1840:force_original_aspect_ratio=decrease,",
        "pad=2160:2160:(ow-iw)/2:(oh-ih)/2:color=0x191310,",
        "zoompan=z='1+0.08*on/215':x='iw/2-iw/zoom/2':y='ih/2-ih/zoom/2':",
        "d=216:s=1080x1080:fps=24,fade=in:d=0.4,fade=out:st=8.5:d=0.5,format=yuv420p"
    );
    let status = cmd
        .args([
            "-vf",
            filter,
            "-t",
            "9",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-movflags",
            "+faststart",
        ])
        .arg(&movie)
        .status()?;
    if !status.success() {
        return Err(io::Error::other("Video encoding failed"));
    }
    fs::rename(movie, dest)
}

impl AppState {
    pub fn export_review(&mut self, tx: &mut Tx) {
        let Some(Ok(story)) = &self.history.review else {
            return;
        };
        let year = story.year;
        let music = story.music_on();
        let slide = self.history.slide;
        let epoch = self.auth_epoch;
        if story.playing() {
            self.history.toggle_story();
        }
        tx.settle();
        tx.capture_subtree("review-card", move |s: &mut AppState, result, tx| {
            if s.auth_epoch != epoch
                || s.history.slide != slide
                || !matches!(&s.history.review, Some(Ok(story)) if story.year == year)
            {
                return;
            }
            let Some(pixels) = result.ok() else {
                s.show_toast("Could not capture card", true);
                return;
            };
            let options = FileDialogOptions {
                title: "Save card video".into(),
                file_name: Some(format!("OperaLibre-{year}-{}.mp4", slide + 1)),
                ..Default::default()
            }
            .filter("MP4", &["mp4"]);
            tx.save_file(options, move |s: &mut AppState, result, _| {
                if s.auth_epoch != epoch {
                    return;
                }
                match result {
                    Ok(Some(dest)) => s.save_review_clip(dest, pixels, music),
                    Ok(None) => {}
                    Err(_) => s.show_toast("Could not choose a video destination", true),
                }
            });
        });
    }

    fn save_review_clip(&mut self, dest: PathBuf, pixels: rune::Pixels, music: bool) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let epoch = self.auth_epoch;
        self.show_toast("Preparing nine-second video…", false);
        if rune::task::spawn("save review video", move || {
            let result = pixels
                .with_rgba(|w, h, rgba| encode(&dest, w, h, rgba, music))
                .unwrap_or_else(|| Err(io::Error::other("Missing card pixels")));
            handle.update(move |s, _| {
                if s.auth_epoch != epoch {
                    return;
                }
                match result {
                    Ok(()) => s.show_toast("Card video saved", false),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        s.show_toast("Install FFmpeg to export video", true)
                    }
                    Err(_) => s.show_toast(
                        "Could not save video. Check the folder and FFmpeg H.264 support.",
                        true,
                    ),
                }
            });
        })
        .is_err()
        {
            self.show_toast("Could not start video export", true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires FFmpeg with libx264 and ffprobe in the desktop parity job"]
    fn exported_card_is_nine_seconds_with_optional_music() {
        let temp = tempfile::tempdir().unwrap();
        let output = temp.path().join("test card.mp4");
        for music in [true, false] {
            encode(
                &output,
                253,
                111,
                &[120, 90, 45, 255].repeat(253 * 111),
                music,
            )
            .unwrap();
            let probe = Command::new("ffprobe")
                .args(["-v", "error", "-show_streams", "-of", "json"])
                .arg(&output)
                .output()
                .unwrap();
            assert!(probe.status.success());
            let json: serde_json::Value = serde_json::from_slice(&probe.stdout).unwrap();
            let streams = json["streams"].as_array().unwrap();
            assert_eq!(streams.len(), 1 + usize::from(music));
            assert_eq!(streams[0]["codec_name"], "h264");
            assert_eq!(streams[0]["nb_frames"], "216");
            assert_eq!(streams[0]["duration"], "9.000000");
            if music {
                assert_eq!(streams[1]["codec_name"], "aac");
            }
        }
    }
}
