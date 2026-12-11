//! An AVPlayer that can play louder than the recording, for books whose volume gain is above 1.
//!
//! `rune::Player` clamps volume to 0..=1 and doesn't expose its `AVPlayerItem`, so it can't
//! amplify. AVFoundation can: an `AVAudioMix` input volume above 1 scales the samples (a quiet
//! 440 Hz tone read through a mix at 2.5 measured exactly 2.5 times louder). This is the same
//! route the iOS app's `AudiobookPlayer.applyBoost` takes. Player volume carries the master
//! volume; the mix carries the book's gain.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use std::time::{Duration, Instant};

use objc2_av_foundation::{
    AVAudioMixInputParameters, AVMediaTypeAudio, AVMutableAudioMix,
    AVMutableAudioMixInputParameters, AVPlayer, AVPlayerActionAtItemEnd, AVPlayerItem,
    AVPlayerItemStatus, AVPlayerTimeControlStatus, AVURLAsset,
};
use objc2_core_media::{CMTime, CMTimeFlags};
use objc2_foundation::{NSArray, NSDictionary, NSString, NSURL};
use rune::PlayerState;

/// Extensions AVFoundation can't open; rune decodes these to WAV itself, so they stay on
/// `rune::Player`.
const FOREIGN_EXTENSIONS: &[&str] = &["ogg", "oga", "opus", "webm", "mka", "mkv"];

/// Whether AVFoundation can play a track, judged by its file name's extension (server stream
/// URLs have none).
pub fn can_play(file_name: &str) -> bool {
    let ext = file_name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    !FOREIGN_EXTENSIONS.contains(&ext.as_str())
}

/// Where a boosted track plays from.
pub enum Source<'a> {
    /// A downloaded track on disk.
    File(&'a str),
    /// A server stream and the headers its requests need.
    Remote {
        url: &'a str,
        headers: &'a [(&'a str, String)],
    },
}

pub struct BoostPlayer {
    player: Retained<AVPlayer>,
    item: Retained<AVPlayerItem>,
    /// Whether `play` is in effect, as `rune::Player::is_playing` reports it.
    wants_play: bool,
    rate: f32,
    gain: f32,
    /// The gain the item's current audio mix applies, once its tracks have loaded.
    applied_gain: Option<f32>,
    /// Latched once the item plays to its end, until the next `play` or `seek`.
    ended: bool,
    /// A seek that hasn't landed yet, and when it was asked for. Until it lands the player can
    /// still report the old position (possibly the end), so no end is declared meanwhile.
    seeking: Option<(f64, Instant)>,
}

impl BoostPlayer {
    /// Opens a track. Returns `None` off the main thread, where AVPlayer can't be used, or for
    /// a URL NSURL can't parse; the caller then falls back to `rune::Player`.
    pub fn open(source: Source<'_>, gain: f32) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let (ns_url, headers) = match source {
            Source::File(path) => (NSURL::fileURLWithPath(&NSString::from_str(path)), &[][..]),
            Source::Remote { url, headers } => {
                (NSURL::URLWithString(&NSString::from_str(url))?, headers)
            }
        };
        let asset = if headers.is_empty() {
            // SAFETY: `ns_url` is a live NSURL and the options may be nil.
            unsafe { AVURLAsset::URLAssetWithURL_options(&ns_url, None) }
        } else {
            let names: Vec<_> = headers.iter().map(|(n, _)| NSString::from_str(n)).collect();
            let values: Vec<_> = headers.iter().map(|(_, v)| NSString::from_str(v)).collect();
            let fields = NSDictionary::from_slices(
                &names.iter().map(|n| &**n).collect::<Vec<_>>(),
                &values.iter().map(|v| &**v).collect::<Vec<_>>(),
            );
            // Not in AVFoundation's headers, but long supported; rune passes headers the same way.
            let key = NSString::from_str("AVURLAssetHTTPHeaderFieldsKey");
            let fields: &AnyObject = &fields;
            let options = NSDictionary::<NSString, AnyObject>::from_slices(&[&*key], &[fields]);
            // SAFETY: `ns_url` is a live NSURL and `options` a live dictionary of asset options.
            unsafe { AVURLAsset::URLAssetWithURL_options(&ns_url, Some(&options)) }
        };
        // SAFETY: `asset` is a live AVURLAsset and `mtm` proves this runs on the main thread.
        let item = unsafe { AVPlayerItem::playerItemWithAsset(&asset, mtm) };
        // SAFETY: `item` is a live AVPlayerItem; the player is created on the main thread.
        let player = unsafe { AVPlayer::playerWithPlayerItem(Some(&item), mtm) };
        // SAFETY: setting a documented enum property on a live player.
        unsafe { player.setActionAtItemEnd(AVPlayerActionAtItemEnd::Pause) };
        Some(Self {
            player,
            item,
            wants_play: false,
            rate: 1.0,
            gain,
            applied_gain: None,
            ended: false,
            seeking: None,
        })
    }

    pub fn play(&mut self) {
        if self.ended {
            self.seek(0.0);
        }
        self.wants_play = true;
        // SAFETY: `setRate` with a positive rate starts playback on a live player.
        unsafe { self.player.setRate(self.rate) };
    }

    pub fn pause(&mut self) {
        self.wants_play = false;
        // SAFETY: pausing a live player.
        unsafe { self.player.pause() };
    }

    /// AVPlayer's `rate` also starts playback, so a paused player only stores it for `play`.
    pub fn set_rate(&mut self, rate: f32) {
        self.rate = rate;
        if self.wants_play {
            // SAFETY: setting a positive rate on a live player that is meant to be playing.
            unsafe { self.player.setRate(rate) };
        }
    }

    pub fn set_volume(&self, volume: f32) {
        // SAFETY: setting the volume of a live player.
        unsafe { self.player.setVolume(volume.clamp(0.0, 1.0)) };
    }

    pub fn set_muted(&self, muted: bool) {
        // SAFETY: setting mute on a live player.
        unsafe { self.player.setMuted(muted) };
    }

    pub fn set_gain(&mut self, gain: f32) {
        self.gain = gain;
        if self.applied_gain.is_some() && self.applied_gain != Some(gain) {
            self.apply_gain();
        }
    }

    pub fn seek(&mut self, seconds: f64) {
        self.ended = false;
        self.seeking = Some((seconds.max(0.0), Instant::now()));
        let zero = CMTime {
            value: 0,
            timescale: 1,
            flags: CMTimeFlags::Valid,
            epoch: 0,
        };
        // SAFETY: `CMTimeMakeWithSeconds` accepts any f64 and a positive timescale.
        let at = unsafe { CMTime::with_seconds(seconds.max(0.0), 600_000) };
        // SAFETY: an exact seek on a live player.
        unsafe {
            self.player
                .seekToTime_toleranceBefore_toleranceAfter(at, zero, zero)
        };
    }

    pub fn is_playing(&self) -> bool {
        self.wants_play
    }

    /// Whether a seek is still on its way. `state` clears it once the clock lands.
    pub fn is_seeking(&self) -> bool {
        self.seeking.is_some()
    }

    /// The playback time, or the seek target while a seek is in flight, so the old clock never
    /// replaces the position the listener picked.
    pub fn time(&self) -> f64 {
        self.seeking
            .map_or_else(|| self.clock(), |(target, _)| target)
    }

    fn clock(&self) -> f64 {
        // SAFETY: reading the current time of a live player.
        seconds(unsafe { self.player.currentTime() })
    }

    pub fn duration(&self) -> Option<f64> {
        // SAFETY: reading the duration of a live item.
        let d = seconds(unsafe { self.item.duration() });
        (d > 0.0).then_some(d)
    }

    /// Called every poll: applies the audio mix once the item's tracks load, and reports the
    /// state the way `rune::Player::state` does.
    pub fn state(&mut self) -> PlayerState {
        // SAFETY: reading the status of a live item.
        let status = unsafe { self.item.status() };
        if status == AVPlayerItemStatus::Failed {
            // SAFETY: reading the error of a failed item.
            let message = unsafe { self.item.error() }.map_or_else(
                || "Playback failed".to_owned(),
                |e| e.localizedDescription().to_string(),
            );
            return PlayerState::Failed(message);
        }
        if status != AVPlayerItemStatus::ReadyToPlay {
            return PlayerState::Loading;
        }
        if self.applied_gain != Some(self.gain) {
            self.apply_gain();
        }
        // SAFETY: reading the time control status and rate of a live player.
        let (control, rate) = unsafe { (self.player.timeControlStatus(), self.player.rate()) };
        let time = self.clock();
        if let Some((target, since)) = self.seeking
            && ((time - target).abs() < SEEK_LANDED_SECONDS || since.elapsed() > SEEK_GIVE_UP)
        {
            self.seeking = None;
        }
        // As rune does: playback was asked for, no seek is in flight, and either the clock reached
        // the item's end or AVPlayer dropped its rate to 0 (`actionAtItemEnd` pauses it at the
        // end). The rate test covers files whose duration is only an estimate.
        let at_end = self.seeking.is_none()
            && (rate == 0.0 || self.duration().is_some_and(|d| time >= d - 1e-3));
        if self.wants_play && at_end {
            self.wants_play = false;
            self.ended = true;
        }
        if self.ended {
            PlayerState::Ended
        } else if control == AVPlayerTimeControlStatus::WaitingToPlayAtSpecifiedRate {
            PlayerState::Loading
        } else if self.wants_play {
            PlayerState::Playing
        } else {
            PlayerState::Ready
        }
    }

    /// Sets an audio mix with the book's gain on every audio track the item has loaded. Chapter
    /// text and cover art tracks in an M4B are left out.
    fn apply_gain(&mut self) {
        // SAFETY: an immutable AVFoundation constant.
        let Some(audio) = (unsafe { AVMediaTypeAudio }) else {
            return;
        };
        // SAFETY: reading the loaded tracks of a live item.
        let tracks = unsafe { self.item.tracks() };
        let mut inputs: Vec<Retained<AVAudioMixInputParameters>> = Vec::new();
        for track in (0..tracks.count()).map(|i| tracks.objectAtIndex(i)) {
            // SAFETY: `track` is a live AVPlayerItemTrack.
            let Some(asset_track) = (unsafe { track.assetTrack() }) else {
                continue;
            };
            // SAFETY: reading the media type of a live asset track.
            if !unsafe { asset_track.mediaType() }.isEqualToString(audio) {
                continue;
            }
            // SAFETY: building mix parameters for a live asset track, with a volume at time 0.
            let params = unsafe {
                let params = AVMutableAudioMixInputParameters::audioMixInputParametersWithTrack(
                    Some(&asset_track),
                );
                params.setVolume_atTime(self.gain, CMTime::with_seconds(0.0, 600_000));
                params
            };
            inputs.push(Retained::into_super(params));
        }
        if inputs.is_empty() {
            return;
        }
        // SAFETY: creating a mix and setting its input parameters, then assigning it to the item.
        unsafe {
            let mix = AVMutableAudioMix::audioMix();
            mix.setInputParameters(&NSArray::from_retained_slice(&inputs));
            self.item.setAudioMix(Some(&mix));
        }
        self.applied_gain = Some(self.gain);
    }
}

impl Drop for BoostPlayer {
    fn drop(&mut self) {
        // SAFETY: pausing a live player so it stops before it is released.
        unsafe { self.player.pause() };
    }
}

/// How close the clock must be to a seek's target for the seek to count as landed.
const SEEK_LANDED_SECONDS: f64 = 0.25;
/// When to stop waiting for a seek that never reports landing.
const SEEK_GIVE_UP: Duration = Duration::from_secs(2);

fn seconds(t: CMTime) -> f64 {
    // SAFETY: `CMTimeGetSeconds` accepts any CMTime and returns non-finite for invalid ones.
    let s = unsafe { t.seconds() };
    if s.is_finite() { s.max(0.0) } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_avfoundation_formats_and_leaves_ogg_to_rune() {
        assert!(can_play("01 - Opening.m4b"));
        assert!(can_play("chapter.mp3"));
        assert!(can_play("no-extension"));
        assert!(!can_play("01.opus"));
        assert!(!can_play("Part 1.OGG"));
        assert!(!can_play("clip.webm"));
    }
}
