use rune::{Player, PlayerState};
use std::{f32::consts::TAU, fs, io, path::Path};

pub(super) struct Soundtrack {
    player: Player,
    _directory: tempfile::TempDir,
}

impl Soundtrack {
    pub fn new() -> io::Result<Self> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("story.wav");
        write_score(&file)?;
        let player = Player::audio(file);
        player.set_looping(true);
        Ok(Self {
            player,
            _directory: directory,
        })
    }

    pub fn play(&self, playing: bool) {
        if playing {
            self.player.play();
        } else {
            self.player.pause();
        }
    }

    pub fn failed(&self) -> bool {
        matches!(self.player.state(), PlayerState::Failed(_))
    }
}

// Four bars of soft, overlapping plucked notes. Wrap the release of the last
// notes into the first bar so the same score loops in the player and the clip.
pub(super) fn write_score(path: &Path) -> io::Result<()> {
    const RATE: u32 = 24_000;
    const BEAT: usize = RATE as usize * 3 / 4;
    let mut samples = vec![0_f32; BEAT * 16];
    let len = samples.len();
    for (bar, chord) in [
        [50, 57, 64, 66],
        [47, 54, 62, 69],
        [43, 50, 59, 66],
        [45, 52, 59, 64],
    ]
    .iter()
    .enumerate()
    {
        for (step, &note) in chord.iter().enumerate() {
            let start = (bar * 4 + step) * BEAT;
            let freq = 440. * 2_f32.powf((note - 69) as f32 / 12.);
            for i in 0..BEAT * 4 {
                let t = i as f32 / RATE as f32;
                let phase = TAU * freq * t;
                let envelope = (t * 35.).min(1.) * (1. - t / 3.).powi(3);
                samples[(start + i) % len] += envelope * (phase.sin() + 0.16 * (phase * 2.).sin());
            }
        }
    }
    let bytes = len as u32 * 2;
    let mut wav = Vec::with_capacity(44 + bytes as usize);
    wav.extend(b"RIFF");
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend(1_u16.to_le_bytes()); // PCM
    wav.extend(1_u16.to_le_bytes()); // mono
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(2_u16.to_le_bytes());
    wav.extend(16_u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    for sample in samples {
        wav.extend(((sample * 4700.) as i16).to_le_bytes());
    }
    fs::write(path, wav)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_score_is_audible_pcm_with_a_complete_twelve_second_loop() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("music.wav");
        write_score(&path).unwrap();
        let wav = fs::read(path).unwrap();
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(wav.len(), 44 + 24_000 * 12 * 2);
        for bar in wav[44..].chunks(24_000 * 3 * 2) {
            let peak = bar
                .as_chunks::<2>()
                .0
                .iter()
                .map(|v| i16::from_le_bytes(*v).unsigned_abs())
                .max()
                .unwrap();
            assert!((1000..16000).contains(&peak));
        }
    }
}
