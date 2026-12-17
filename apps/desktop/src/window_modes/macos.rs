use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_app_kit::{
    NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSNotification, NSNumber, NSObjectProtocol, NSString,
};
use objc2_media_player::*;
use rune::AppHandle;

use super::{AppState, Command};
use crate::models::SPEED_PRESETS;

pub(super) struct Controls {
    book_id: String,
    epoch: u64,
    targets: Vec<(Retained<MPRemoteCommand>, Retained<AnyObject>)>,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
    published: Option<(u64, f32, bool, Option<usize>)>,
}

impl Controls {
    fn install(handle: &AppHandle<AppState>, book_id: String, epoch: u64) -> Self {
        let mut result = Self {
            book_id,
            epoch,
            targets: vec![],
            observers: vec![],
            published: None,
        };
        // Each callback copies only the command arguments. Rune applies them on its UI thread.
        unsafe {
            let center = MPRemoteCommandCenter::sharedCommandCenter();
            let back = center.skipBackwardCommand();
            let forward = center.skipForwardCommand();
            back.setPreferredIntervals(&NSArray::from_retained_slice(&[NSNumber::new_f64(15.0)]));
            forward
                .setPreferredIntervals(&NSArray::from_retained_slice(&[NSNumber::new_f64(30.0)]));
            let speed = center.changePlaybackRateCommand();
            speed.setSupportedPlaybackRates(&NSArray::from_retained_slice(
                &SPEED_PRESETS.map(NSNumber::new_f32),
            ));
            for (target, action) in [
                (center.playCommand(), Command::Play),
                (center.pauseCommand(), Command::Pause),
                (center.stopCommand(), Command::Pause),
                (center.togglePlayPauseCommand(), Command::Toggle),
                (center.previousTrackCommand(), Command::Chapter(-1)),
                (center.nextTrackCommand(), Command::Chapter(1)),
                (center.bookmarkCommand().into_super(), Command::Bookmark),
            ] {
                result.bind(handle, target, move |_| Some(action));
            }
            for (target, direction) in [(back, -1.0), (forward, 1.0)] {
                result.bind(handle, target.into_super(), move |event| {
                    let skip = event.downcast_ref::<MPSkipIntervalCommandEvent>()?;
                    Some(Command::Skip(direction * skip.interval()))
                });
            }
            result.bind(handle, speed.into_super(), |event| {
                Some(Command::Rate(
                    event
                        .downcast_ref::<MPChangePlaybackRateCommandEvent>()?
                        .playbackRate(),
                ))
            });
            result.bind(
                handle,
                center.changePlaybackPositionCommand().into_super(),
                |event| {
                    Some(Command::Seek(
                        event
                            .downcast_ref::<MPChangePlaybackPositionCommandEvent>()?
                            .positionTime(),
                    ))
                },
            );
            let notifications = NSWorkspace::sharedWorkspace().notificationCenter();
            for (name, action) in [
                (NSWorkspaceWillSleepNotification, Command::Sleep),
                (NSWorkspaceDidWakeNotification, Command::Wake),
            ] {
                let handle = handle.clone();
                let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                    handle.update(move |s, _| {
                        if s.auth_epoch == epoch {
                            s.media_command(action);
                        }
                    });
                });
                result
                    .observers
                    .push(notifications.addObserverForName_object_queue_usingBlock(
                        Some(name),
                        None,
                        None,
                        &block,
                    ));
            }
        }
        result
    }

    fn bind(
        &mut self,
        handle: &AppHandle<AppState>,
        target: Retained<MPRemoteCommand>,
        decode: impl Fn(&MPRemoteCommandEvent) -> Option<Command> + Send + Sync + 'static,
    ) {
        let handle = handle.clone();
        let epoch = self.epoch;
        let book = self.book_id.clone();
        let block = RcBlock::new(move |event: NonNull<MPRemoteCommandEvent>| {
            // MediaPlayer owns the event for the duration of this invocation.
            let Some(action) = decode(unsafe { event.as_ref() }) else {
                return MPRemoteCommandHandlerStatus::CommandFailed;
            };
            let id = book.clone();
            handle.update(move |s, _| {
                if s.auth_epoch == epoch && s.audio.active_book_id.as_ref() == Some(&id) {
                    s.media_command(action);
                }
            });
            MPRemoteCommandHandlerStatus::Success
        });
        unsafe {
            target.setEnabled(true);
            let token = target.addTargetWithHandler(&block);
            self.targets.push((target, token));
        }
    }
}

impl Drop for Controls {
    fn drop(&mut self) {
        // Remove only the tokens registered by this player.
        unsafe {
            for (command, token) in &self.targets {
                command.removeTarget(Some(token));
                command.setEnabled(false);
            }
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            for observer in &self.observers {
                center.removeObserver((**observer).as_ref());
            }
            let now = MPNowPlayingInfoCenter::defaultCenter();
            now.setPlaybackState(MPNowPlayingPlaybackState::Stopped);
            now.setNowPlayingInfo(None);
        }
    }
}

pub(super) fn sync(s: &mut AppState) {
    let (Some(handle), Some(id)) = (&s.handle, &s.audio.active_book_id) else {
        return;
    };
    let Some(book) = s.books.iter().find(|b| &b.id == id) else {
        return;
    };
    let controls = &mut s.window_modes.controls;
    if controls
        .as_ref()
        .is_some_and(|c| c.book_id != *id || c.epoch != s.auth_epoch)
    {
        *controls = None;
    }
    let playing = s.audio.is_playing();
    // Restoring a paused book at launch must not take over another app's media keys.
    if controls.is_none() && !playing {
        return;
    }
    let controls =
        controls.get_or_insert_with(|| Controls::install(handle, id.clone(), s.auth_epoch));
    let position = s.audio.book_position;
    let chapter = book.chapter_index_at(position);
    let stamp = (position as u64, s.audio.speed, playing, chapter);
    if controls.published == Some(stamp) {
        return;
    }
    controls.published = Some(stamp);
    let title = chapter
        .and_then(|index| book.chapters.get(index))
        .map_or(&book.title, |ch| &ch.title);
    let rate = if playing { s.audio.speed } else { 0.0 };
    let (start, end) = book
        .playback_range(chapter)
        .unwrap_or((0.0, book.total_duration().max(1.0)));
    let duration = end - start;
    let elapsed = (position - start).clamp(0.0, duration);
    unsafe {
        let info = NSDictionary::<NSString, AnyObject>::from_slices(
            &[
                MPMediaItemPropertyTitle,
                MPMediaItemPropertyAlbumTitle,
                MPMediaItemPropertyArtist,
                MPMediaItemPropertyPlaybackDuration,
                MPNowPlayingInfoPropertyElapsedPlaybackTime,
                MPNowPlayingInfoPropertyPlaybackRate,
                MPNowPlayingInfoPropertyDefaultPlaybackRate,
            ],
            &[
                &NSString::from_str(title),
                &NSString::from_str(&book.title),
                &NSString::from_str(book.display_author()),
                &NSNumber::new_f64(duration),
                &NSNumber::new_f64(elapsed),
                &NSNumber::new_f32(rate),
                &NSNumber::new_f32(s.audio.speed),
            ],
        );
        let now = MPNowPlayingInfoCenter::defaultCenter();
        now.setNowPlayingInfo(Some(&info));
        now.setPlaybackState(if playing {
            MPNowPlayingPlaybackState::Playing
        } else {
            MPNowPlayingPlaybackState::Paused
        });
    }
}
