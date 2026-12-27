use super::*;
use std::path::{Path, PathBuf};

/// A tone that never repeats, so a cut in the wrong place cannot match.
const SWEEP: &str = "0.3*sin(2*PI*(200*t+9*t*t))+0.2*sin(2*PI*(900*t-3*t*t))";

fn ffmpeg_tools() -> Option<faststart::Tools> {
    let tools = faststart::discover_tools(None, None).filter(|tools| tools.ffprobe.is_some());
    if tools.is_none() {
        eprintln!("skipping: ffmpeg and ffprobe are not installed");
    }
    tools
}

fn ffmpeg(tools: &faststart::Tools, args: &[&str], output: &Path) {
    let done = std::process::Command::new(&tools.ffmpeg)
        .args(["-nostdin", "-v", "error", "-y"])
        .args(args)
        .arg(output)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&done.stderr)
    );
}

/// Thirty seconds of the sweep in the codec the arguments ask for.
fn recording(
    tools: &faststart::Tools,
    dir: &Path,
    name: &str,
    rate: u32,
    args: &[&str],
) -> PathBuf {
    let path = dir.join(name);
    let input = format!("aevalsrc={SWEEP}:d=30:s={rate}");
    let mut all = vec!["-f", "lavfi", "-i", &input];
    all.extend(args);
    ffmpeg(tools, &all, &path);
    path
}

/// Noise substitution is random, so sample comparisons go without it.
const AAC: &[&str] = &["-ac", "2", "-c:a", "aac", "-aac_pns", "0", "-b:a", "96k"];

fn samples(tools: &faststart::Tools, path: &Path) -> Vec<i16> {
    let done = std::process::Command::new(&tools.ffmpeg)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:a:0", "-f", "s16le", "-"])
        .output()
        .unwrap();
    assert!(done.status.success() && done.stderr.is_empty());
    done.stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|bytes| i16::from_le_bytes(*bytes))
        .collect()
}

fn part(offset_seconds: f64, duration_seconds: f64) -> ClipSegment {
    ClipSegment {
        track_id: "track".into(),
        offset_seconds,
        duration_seconds,
    }
}

fn clip_tags() -> Vec<(&'static str, String)> {
    vec![
        ("title", "A \"quoted\" title".into()),
        ("album", "Book".into()),
    ]
}

fn stated(tools: &faststart::Tools, path: &Path, entries: &str) -> String {
    let done = std::process::Command::new(tools.ffprobe.as_ref().unwrap())
        .args(["-v", "error", "-of", "csv=p=0", "-show_entries", entries])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&done.stdout).trim().to_string()
}

fn exact_clip() -> CopiedClip {
    serde_json::from_value(serde_json::json!({
        "streams": [{
            "codec_name": "aac", "profile": "LC", "sample_rate": "48000",
            "channels": 2, "time_base": "1/48000",
        }],
        "packets": (0..49)
            .map(|index| serde_json::json!({
                "pts": index * 1024 - 1536,
                "duration": if index == 48 { 384 } else { 1024 },
            }))
            .collect::<Vec<_>>(),
    }))
    .unwrap()
}

#[test]
fn only_unbroken_plain_aac_of_the_right_length_is_shared_as_a_copy() {
    assert!(copied_clip_is_exact(&exact_clip(), 1.0));
    let mut joined = exact_clip();
    for packet in &mut joined.packets[20..] {
        packet.pts += 1;
    }
    assert!(
        copied_clip_is_exact(&joined, 1.0),
        "a clean join was refused"
    );
    type Change = fn(&mut CopiedClip);
    let refused: [(&str, Change); 15] = [
        ("another codec", |clip| {
            clip.streams[0].codec_name = "mp3".into()
        }),
        ("HE-AAC", |clip| {
            clip.streams[0].profile = Some("HE-AAC".into())
        }),
        ("no profile", |clip| clip.streams[0].profile = None),
        ("an odd rate", |clip| {
            clip.streams[0].sample_rate = "47999".into();
            clip.streams[0].time_base = "1/47999".into();
        }),
        ("another clock", |clip| {
            clip.streams[0].time_base = "1/1000".into();
        }),
        ("surround", |clip| clip.streams[0].channels = 6),
        ("no audio", |clip| clip.streams.clear()),
        ("a second stream", |clip| {
            clip.streams.push(clip.streams[0].clone());
        }),
        ("no packets", |clip| clip.packets.clear()),
        ("no lead", |clip| {
            clip.packets.remove(0);
        }),
        ("a start that is too early", |clip| {
            for index in 1..4 {
                clip.packets.insert(
                    0,
                    CopiedPacket {
                        pts: -1536 - index * 1024,
                        duration: 1024,
                    },
                );
            }
        }),
        ("a gap", |clip| {
            clip.packets.remove(20);
        }),
        ("a splice", |clip| clip.packets[20].pts += 100),
        ("a missing end", |clip| {
            clip.packets.pop();
        }),
        ("an end that is too late", |clip| {
            clip.packets.last_mut().unwrap().duration = 1024;
        }),
    ];
    for (name, change) in refused {
        let mut clip = exact_clip();
        change(&mut clip);
        assert!(!copied_clip_is_exact(&clip, 1.0), "{name} was accepted");
    }
}

#[tokio::test]
async fn a_copied_clip_is_the_recording_sample_for_sample() {
    let Some(tools) = ffmpeg_tools() else { return };
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let mono: &[&str] = &["-ac", "1", "-c:a", "aac", "-aac_pns", "0", "-b:a", "48k"];
    let stereo = recording(&tools, dir, "stereo.m4b", 44_100, AAC);
    let plain = stereo.to_str().unwrap();
    let no_edit_list = dir.join("no-edit-list.mp4");
    ffmpeg(
        &tools,
        &["-i", plain, "-c", "copy", "-use_editlist", "0"],
        &no_edit_list,
    );
    // Its edit list starts in the middle of a packet.
    let clip_of_a_clip = dir.join("clip.m4a");
    assert!(copy_clip_audio(&tools, &stereo, &part(2.345, 25.0), &[], &clip_of_a_clip).await);

    let cases = [
        (
            stereo.clone(),
            44_100.0,
            2,
            vec![
                (0.0, 1.0),
                (0.01, 1.0),
                (0.047, 1.0),
                (12.345, 1.0),
                (7.891, 20.123),
                (28.9, 1.1),
            ],
        ),
        (
            recording(&tools, dir, "mono.m4b", 22_050, mono),
            22_050.0,
            1,
            vec![(0.0, 1.0), (12.345, 5.0), (28.9, 1.1)],
        ),
        (
            recording(&tools, dir, "wide.m4b", 48_000, AAC),
            48_000.0,
            2,
            vec![(12.345, 5.0)],
        ),
        (no_edit_list, 44_100.0, 2, vec![(12.345, 5.0)]),
        (clip_of_a_clip, 44_100.0, 2, vec![(0.0, 1.0), (12.345, 5.0)]),
    ];
    for (source, rate, channels, spans) in cases {
        let whole = samples(&tools, &source);
        for (start, length) in spans {
            let name = format!("{} from {start} for {length}", source.display());
            let output = dir.join("output.m4a");
            let segment = part(start, length);
            assert!(
                copy_clip_audio(&tools, &source, &segment, &clip_tags(), &output).await,
                "{name} was not copied"
            );
            let heard = samples(&tools, &output);
            // Times are kept to the millisecond, so a start may round either way.
            let nearest = (start * rate).round() as usize;
            let matched = (nearest.saturating_sub(1)..=nearest + 1).any(|first| {
                let expected = &whole[first * channels..];
                let length = heard.len().min(expected.len());
                heard[..length] == expected[..length]
            });
            assert!(matched, "{name} differs from the recording");
            let extra = heard.len() as f64 / channels as f64 / rate - length;
            assert!(
                (-0.001..0.0475).contains(&extra),
                "{name} plays {extra} over"
            );

            let duration: f64 = stated(&tools, &output, "format=duration").parse().unwrap();
            assert!((duration - length).abs() < 0.002, "{name} says {duration}");
            assert_eq!(
                stated(&tools, &output, "format_tags=title,album"),
                "\"A \"\"quoted\"\" title\",Book"
            );
        }
    }
}

#[tokio::test]
async fn a_clip_that_cannot_be_copied_is_encoded_as_before() {
    let Some(tools) = ffmpeg_tools() else { return };
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let stereo = recording(&tools, dir, "stereo.m4b", 44_100, AAC);
    // The moov comes last, so this lands in the middle of the audio.
    let mut bytes = std::fs::read(&stereo).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle..middle + 3000].fill(0x5a);
    let damaged = dir.join("damaged.m4b");
    std::io::Write::write_all(&mut std::fs::File::create(&damaged).unwrap(), &bytes).unwrap();
    let fragmented = dir.join("fragmented.m4a");
    ffmpeg(
        &tools,
        &[
            "-i",
            stereo.to_str().unwrap(),
            "-c",
            "copy",
            "-movflags",
            "frag_keyframe+empty_moov+delay_moov",
        ],
        &fragmented,
    );
    let paused = dir.join("paused.m4b");
    ffmpeg(
        &tools,
        &[
            "-i",
            stereo.to_str().unwrap(),
            "-c",
            "copy",
            "-bsf:a",
            "setts=ts=if(gte(N\\,600)\\,TS+22050\\,TS)",
        ],
        &paused,
    );
    let middle = part(12.345, 4.0);
    let make = |name: &str, rate, args: &[&str]| recording(&tools, dir, name, rate, args);
    let cases = [
        (
            "mp3",
            vec![(
                make("a.mp3", 44_100, &["-c:a", "libmp3lame"]),
                middle.clone(),
            )],
        ),
        (
            "mp3 in mp4",
            vec![(
                make("b.mp4", 44_100, &["-c:a", "libmp3lame"]),
                middle.clone(),
            )],
        ),
        (
            "flac",
            vec![(make("c.flac", 44_100, &["-c:a", "flac"]), middle.clone())],
        ),
        (
            "alac",
            vec![(make("d.m4a", 44_100, &["-c:a", "alac"]), middle.clone())],
        ),
        (
            "bare aac",
            vec![(make("e.aac", 44_100, AAC), middle.clone())],
        ),
        (
            "a low rate",
            vec![(make("f.m4b", 16_000, &["-c:a", "aac"]), middle.clone())],
        ),
        (
            "surround",
            vec![(
                make("g.m4b", 44_100, &["-ac", "6", "-c:a", "aac"]),
                middle.clone(),
            )],
        ),
        (
            "a high bitrate",
            vec![(
                make(
                    "h.m4b",
                    44_100,
                    &[
                        "-af",
                        "aeval=val(0)+0.4*(random(0)-0.5)|val(0)+0.4*(random(1)-0.5):c=stereo,aformat=channel_layouts=stereo",
                        "-c:a",
                        "aac",
                        "-b:a",
                        "320k",
                    ],
                ),
                part(2.0, 25.0),
            )],
        ),
        ("fragments", vec![(fragmented, middle.clone())]),
        ("a pause", vec![(paused, middle.clone())]),
        ("damage", vec![(damaged, part(13.0, 4.0))]),
        (
            "the end of the file",
            vec![(stereo.clone(), part(28.0, 9.0))],
        ),
        (
            "two tracks",
            vec![
                (stereo.clone(), part(28.0, 2.0)),
                (stereo.clone(), part(0.0, 2.0)),
            ],
        ),
    ];
    let limit = Duration::from_secs(60);
    let (exported, encoded) = (dir.join("exported.m4a"), dir.join("encoded.m4a"));
    let tags = clip_tags();
    for (name, inputs) in &cases {
        export_clip_audio(&tools, inputs, &tags, &exported)
            .await
            .unwrap();
        encode_clip_audio(&tools.ffmpeg, inputs, &tags, &encoded, limit)
            .await
            .unwrap();
        assert!(
            std::fs::read(&exported).unwrap() == std::fs::read(&encoded).unwrap(),
            "{name} was not encoded"
        );
    }

    // Without ffprobe there is no telling what a copy holds.
    let inputs = [(stereo, middle)];
    encode_clip_audio(&tools.ffmpeg, &inputs, &tags, &encoded, limit)
        .await
        .unwrap();
    export_clip_audio(&tools, &inputs, &tags, &exported)
        .await
        .unwrap();
    assert!(std::fs::read(&exported).unwrap() != std::fs::read(&encoded).unwrap());
    let alone = faststart::Tools {
        ffmpeg: tools.ffmpeg.clone(),
        ffprobe: None,
    };
    export_clip_audio(&alone, &inputs, &tags, &exported)
        .await
        .unwrap();
    assert!(std::fs::read(&exported).unwrap() == std::fs::read(&encoded).unwrap());
}

/// An ffmpeg that treats a copy and an encode as the test says.
#[cfg(unix)]
fn fake_tools(dir: &Path, copy: &str, encode: &str) -> faststart::Tools {
    let ffmpeg = dir.join("ffmpeg");
    write_fake_libation_cli(
        &ffmpeg,
        &format!(
            "#!/bin/sh\nfor last in \"$@\"; do :; done\ncase \" $* \" in *' copy '*) {copy};; *) {encode};; esac\n"
        ),
    );
    faststart::Tools {
        ffprobe: Some(ffmpeg.clone()),
        ffmpeg,
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_copy_leaves_the_encoded_clip() {
    let scratch = tempfile::tempdir().unwrap();
    let output = scratch.path().join("clip.m4a");
    let tools = fake_tools(
        scratch.path(),
        "printf broken > \"$last\"; exit 1",
        "printf encoded > \"$last\"",
    );
    let inputs = [(scratch.path().join("book.m4b"), part(5.0, 10.0))];
    export_clip_audio(&tools, &inputs, &[], &output)
        .await
        .unwrap();
    assert_eq!(std::fs::read(&output).unwrap(), b"encoded");
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn a_stuck_copy_and_encode_share_one_time_limit() {
    let scratch = tempfile::tempdir().unwrap();
    let output = scratch.path().join("clip.m4a");
    let tools = fake_tools(scratch.path(), "exec sleep 600", "exec sleep 600");
    let inputs = [(scratch.path().join("book.m4b"), part(5.0, 10.0))];
    let started = tokio::time::Instant::now();
    export_clip_audio(&tools, &inputs, &[], &output)
        .await
        .unwrap_err();
    let waited = started.elapsed();
    assert!(
        (74.0..76.0).contains(&waited.as_secs_f64()),
        "the export held its slot for {waited:?}"
    );
}
