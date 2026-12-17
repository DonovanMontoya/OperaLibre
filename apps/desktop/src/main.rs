#![deny(unsafe_code)]

mod account_actions;
mod account_cache;
mod admin_actions;
mod admin_api;
mod admin_models;
mod admin_state;
mod api;
mod audio;
#[cfg(target_os = "macos")]
#[expect(
    unsafe_code,
    reason = "AVFoundation calls; rune::Player can't play louder than the recording"
)]
mod boost_player;
mod covers;
mod demo;
mod downloads;
mod games;
mod gifts;
mod history;
mod icons;
mod listening;
mod models;
mod offline;
mod progress_queue;
mod reader;
mod sources;
mod state;
mod storage;
mod theme;
mod updates;
mod views;
mod window_modes;

use rune::{App, AppSpec, Chrome, ColorScheme, Key, KeyEvent, MediaKey, MenuItem, Tx};

use crate::state::{AppState, DetailTab, OpenPopover, Screen};

fn on_key(s: &mut AppState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.game_key(ev) {
        return true;
    }
    if s.admin.gift_modal_book_id.is_some() && ev.key == Key::Escape {
        s.close_gift_modal();
        return true;
    }
    if s.admin.metadata_editor_open && ev.key == Key::Escape {
        s.admin.metadata_editor_open = false;
        return true;
    }
    if s.show_updates && ev.key == Key::Escape {
        s.show_updates = false;
        return true;
    }
    if !s.is_authenticated() {
        return false;
    }

    // Hardware media keys work even when a search field is focused.
    match &ev.key {
        Key::Escape if s.window_modes.desk => {
            s.toggle_desk();
            return true;
        }
        Key::Media(MediaKey::PlayPause) => {
            s.toggle_playback();
            return true;
        }
        Key::Media(MediaKey::Play) => {
            if !s.audio.is_playing() && s.listening.resume.is_none() {
                s.toggle_playback();
            }
            return true;
        }
        Key::Media(MediaKey::Pause) => {
            s.window_modes.cancel_resume();
            s.listening.resume = None;
            if s.audio.is_playing() {
                s.toggle_playback();
            }
            return true;
        }
        Key::Media(MediaKey::Next) => {
            s.jump_chapter_delta(1);
            return true;
        }
        Key::Media(MediaKey::Previous) => {
            s.jump_chapter_delta(-1);
            return true;
        }
        Key::Media(MediaKey::FastForward) => {
            s.skip_active(30.0);
            return true;
        }
        Key::Media(MediaKey::Rewind) => {
            s.skip_active(-15.0);
            return true;
        }
        Key::Escape if s.popover != OpenPopover::None => {
            s.popover = OpenPopover::None;
            return true;
        }
        Key::Escape if s.screen == Screen::Reader => {
            if let Some(reader) = &mut s.reader {
                if reader.typography_open {
                    reader.typography_open = false;
                } else if reader.contents_open {
                    reader.contents_open = false;
                } else if reader.notes_open {
                    reader.notes_open = false;
                } else {
                    s.go_back();
                }
            } else {
                s.go_back();
            }
            return true;
        }
        _ => {}
    }

    // Command shortcuts
    if ev.mods.cmd {
        match &ev.key {
            Key::Text(t) if t == "1" => {
                s.navigate(Screen::ListenNow);
                return true;
            }
            Key::Text(t) if t == "2" => {
                s.navigate(Screen::Library);
                return true;
            }
            Key::Text(t) if t == "3" => {
                s.navigate(Screen::Series);
                return true;
            }
            Key::Text(t) if t == "4" => {
                s.navigate(Screen::Stats);
                return true;
            }
            Key::Text(t) if t == "5" => {
                if s.user.as_ref().is_some_and(|u| u.is_admin || u.is_owner) {
                    s.navigate(Screen::Admin);
                }
                return true;
            }
            Key::Text(t) if t == "6" => {
                s.navigate(Screen::GetBooks);
                return true;
            }
            Key::Text(t) if t == "," => {
                s.navigate(Screen::Settings);
                return true;
            }
            Key::Text(t) if t == "\\" => {
                s.sidebar_open = !s.sidebar_open;
                return true;
            }
            Key::Text(t) if (t == "i" || t == "I") && ev.mods.alt => {
                if s.audio.has_book() {
                    s.inspector_open = !s.inspector_open;
                }
                return true;
            }
            Key::Text(t) if t == "r" || t == "R" => {
                s.refresh_library();
                return true;
            }
            Key::Text(t) if t == "[" => {
                s.jump_chapter_delta(-1);
                return true;
            }
            Key::Text(t) if t == "]" => {
                s.jump_chapter_delta(1);
                return true;
            }
            Key::Left => {
                s.skip_active(-15.0);
                return true;
            }
            Key::Right => {
                s.skip_active(30.0);
                return true;
            }
            _ => {}
        }
    }

    // Plain Space toggles playback when not typing into a field.
    if !tx.text_focused() && matches!(&ev.key, Key::Text(t) if t == " ") {
        s.toggle_playback();
        return true;
    }

    false
}

fn setup_demo_scene(s: &mut AppState) {
    s.enter_demo_mode();
}

fn scene_listen_now_dark(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
}

fn scene_listen_now_light(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Light;
}

fn scene_library(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::Library;
}

fn scene_folio(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::BookDetail("piranesi".into());
    s.detail_tab = DetailTab::Chapters;
    s.inspector_open = true;
}

fn scene_folio_notes(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Light;
    s.screen = Screen::BookDetail("piranesi".into());
    s.detail_tab = DetailTab::Notes;
}

fn scene_reader(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Light;
    s.open_reader("piranesi", false);
}

fn scene_follow_along(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.open_reader("piranesi", true);
}

fn scene_follow_along_light(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Light;
    s.open_reader("piranesi", true);
    if let Some(r) = &mut s.reader {
        r.contents_open = true;
        r.notes_open = true;
    }
}

fn scene_admin_overview(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::Admin;
    s.admin.tab = crate::admin_state::AdminTab::Overview;
}

fn scene_admin_users(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::Admin;
    s.admin.tab = crate::admin_state::AdminTab::Users;
}

fn scene_admin_books(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::Admin;
    s.admin.tab = crate::admin_state::AdminTab::Books;
}

fn scene_admin_experiments(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::Admin;
    s.admin.tab = crate::admin_state::AdminTab::Experiments;
}

fn scene_admin_imports(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Light;
    s.screen = Screen::Admin;
    s.admin.tab = crate::admin_state::AdminTab::Imports;
}

fn scene_metadata_editor(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::BookDetail("piranesi".into());
    s.open_metadata_editor("piranesi");
}

fn scene_get_books(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::GetBooks;
}

fn scene_gift_modal(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::BookDetail("piranesi".into());
    s.open_gift_modal("piranesi");
    s.create_gift_link();
}

fn scene_admin_users_access(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::Admin;
    s.admin.tab = crate::admin_state::AdminTab::Users;
    s.open_book_access_editor("u-theo");
}

fn scene_settings(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::Settings;
}

fn scene_stats(s: &mut AppState) {
    setup_demo_scene(s);
    s.appearance = ColorScheme::Dark;
    s.screen = Screen::Stats;
}

fn scene_auth(s: &mut AppState) {
    s.demo_mode = false;
    s.session = None;
    s.user = None;
    s.appearance = ColorScheme::Dark;
}

type SceneEntry = (&'static str, fn(&mut AppState));

const SCENES: &[SceneEntry] = &[
    ("listen-now-dark", scene_listen_now_dark),
    ("listen-now-light", scene_listen_now_light),
    ("library", scene_library),
    ("folio", scene_folio),
    ("folio-notes", scene_folio_notes),
    ("reader", scene_reader),
    ("follow-along", scene_follow_along),
    ("follow-along-light", scene_follow_along_light),
    ("admin-overview", scene_admin_overview),
    ("admin-users", scene_admin_users),
    ("admin-books", scene_admin_books),
    ("admin-experiments", scene_admin_experiments),
    ("admin-imports", scene_admin_imports),
    ("admin-users-access", scene_admin_users_access),
    ("get-books", scene_get_books),
    ("gift-modal", scene_gift_modal),
    ("metadata-editor", scene_metadata_editor),
    ("settings", scene_settings),
    ("stats", scene_stats),
    ("auth", scene_auth),
];

fn main() {
    rune::prewarm_gpu();

    let mut spec = AppSpec::new(
        "OperaLibre",
        (1280.0, 820.0),
        AppState::default,
        views::root_view,
    );
    spec.min_size = Some((720.0, 480.0));
    spec.scenes = SCENES;
    spec.setup = Some(|s: &mut AppState, waker| s.set_waker(waker));
    spec.poll = Some(|s: &mut AppState, _, tx: &mut Tx| s.poll(tx));
    spec.on_key = Some(on_key);

    let app = App::new(spec);
    let handle = app.handle();
    let ready_handle = handle.clone();

    app.init(move || {
        let mut st = AppState {
            handle: Some(handle.clone()),
            ..AppState::default()
        };
        if rune::extra_args().iter().any(|a| a == "--demo") {
            st.enter_demo_mode();
        }
        st
    })
    .chrome(Chrome {
        full_size_content: true,
        traffic_lights: Some((18.0, 18.0)),
        drag_regions: true,
    })
    .menu_item(
        MenuItem::new("Check for Updates…", |s: &mut AppState, _| {
            s.check_for_updates()
        })
        .id("app-updates"),
    )
    .menu_item(
        MenuItem::new("Settings…", |s: &mut AppState, _| {
            if s.is_authenticated() {
                s.navigate(Screen::Settings);
            }
        })
        .id("app-settings")
        .keys_first(),
    )
    .menu_item(
        MenuItem::new("Play / Pause", |s: &mut AppState, _| s.toggle_playback())
            .id("play-pause")
            .menu("Playback"),
    )
    .menu_item(
        MenuItem::new("Skip Back 15 Seconds", |s: &mut AppState, _| {
            s.skip_active(-15.0)
        })
        .id("skip-back")
        .menu("Playback"),
    )
    .menu_item(
        MenuItem::new("Skip Forward 30 Seconds", |s: &mut AppState, _| {
            s.skip_active(30.0)
        })
        .id("skip-fwd")
        .menu("Playback"),
    )
    .menu_item(MenuItem::separator().menu("Playback"))
    .menu_item(
        MenuItem::new("Previous Chapter", |s: &mut AppState, _| {
            s.jump_chapter_delta(-1)
        })
        .id("prev-chapter")
        .menu("Playback"),
    )
    .menu_item(
        MenuItem::new("Next Chapter", |s: &mut AppState, _| {
            s.jump_chapter_delta(1)
        })
        .id("next-chapter")
        .menu("Playback"),
    )
    .menu_item(
        MenuItem::new("Listen Now", |s: &mut AppState, _| {
            if s.is_authenticated() {
                s.navigate(Screen::ListenNow);
            }
        })
        .id("view-listen-now")
        .menu("View"),
    )
    .menu_item(
        MenuItem::new("Library", |s: &mut AppState, _| {
            if s.is_authenticated() {
                s.navigate(Screen::Library);
            }
        })
        .id("view-library")
        .menu("View"),
    )
    .menu_item(
        MenuItem::new("Series & Genres", |s: &mut AppState, _| {
            if s.is_authenticated() {
                s.navigate(Screen::Series);
            }
        })
        .id("view-series")
        .menu("View"),
    )
    .menu_item(
        MenuItem::new("Listening Log", |s: &mut AppState, _| {
            if s.is_authenticated() {
                s.navigate(Screen::Stats);
            }
        })
        .id("view-stats")
        .menu("View"),
    )
    .menu_item(MenuItem::separator().menu("View"))
    .menu_item(
        MenuItem::new("Toggle Desk Mode", |s: &mut AppState, _| s.toggle_desk())
            .id("toggle-desk")
            .menu("View"),
    )
    .menu_item(
        MenuItem::new("Show Floating Player", AppState::open_player)
            .id("floating-player")
            .menu("View"),
    )
    .menu_item(
        MenuItem::new("Toggle Sidebar", |s: &mut AppState, _| {
            s.sidebar_open = !s.sidebar_open;
        })
        .id("toggle-sidebar")
        .menu("View"),
    )
    .menu_item(
        MenuItem::new("Toggle Chapters Drawer", |s: &mut AppState, _| {
            if s.audio.has_book() {
                s.inspector_open = !s.inspector_open;
            }
        })
        .id("toggle-inspector")
        .menu("View"),
    )
    .menu_item(
        MenuItem::new("Refresh Library", |s: &mut AppState, _| {
            s.refresh_library();
        })
        .id("server-refresh")
        .menu("Library"),
    )
    .menu_item(
        MenuItem::new("Rescan Server Folder", |s: &mut AppState, _| {
            s.rescan_library();
        })
        .id("server-rescan")
        .menu("Library"),
    )
    .on_open_url(|s, url, _| gifts::receive::open_url(s, url))
    .on_ready(move |_| {
        ready_handle.update(|s, tx| {
            tx.set_color_scheme(s.appearance);
            tx.instant();
            if !s.is_authenticated() {
                s.restore_saved_session();
            }
        });
    })
    .on_quit(|s: &mut AppState, _| {
        s.save_progress_for_quit();
        s.persist_prefs();
    })
    .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn auth_screen_enters_demo_mode_and_navigates_library() {
        let mut rt = Runtime::new(
            AppState::default(),
            views::root_view,
            (1280.0, 820.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        assert!(!rt.state.is_authenticated());
        let (x, y) = rt
            .find("enter-demo-btn")
            .expect("demo button on auth screen");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
        assert!(rt.state.demo_mode);
        assert!(rt.state.is_authenticated());
        assert!(!rt.state.books.is_empty());

        let (lx, ly) = rt.find("nav-library").expect("Library nav item");
        rt.pointer_down(lx, ly);
        rt.pointer_up(lx, ly);
        rt.frame(0.05);
        assert_eq!(rt.state.screen, Screen::Library);
    }

    #[test]
    fn series_stats_and_updates_are_reachable() {
        let mut state = AppState::default();
        state.enter_demo_mode();
        let mut rt = Runtime::new(
            state,
            views::root_view,
            (1280.0, 820.0),
            Env::new(true, 2.0),
        );
        rt.frame(0.0);
        for (nav, page) in [("nav-series", "series-page"), ("nav-stats", "stats-page")] {
            let (x, y) = rt.find(nav).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.05);
            assert!(rt.find(page).is_some());
        }
        rt.update(|s, _| s.check_for_updates());
        rt.frame(0.1);
        assert!(rt.find("update-dialog").is_some());
    }

    #[test]
    fn hero_playback_and_chapter_inspector_toggle() {
        let mut st = AppState::default();
        st.enter_demo_mode();
        let mut rt = Runtime::new(st, views::root_view, (1280.0, 820.0), Env::new(true, 2.0));
        rt.frame(0.0);

        assert!(!rt.state.audio.is_playing());
        let (px, py) = rt.find("dock-play-pause").expect("play/pause button");
        rt.pointer_down(px, py);
        rt.pointer_up(px, py);
        rt.frame(0.05);
        assert!(rt.state.audio.is_playing());

        let (ix, iy) = rt.find("toggle-inspector").expect("inspector toggle");
        rt.pointer_down(ix, iy);
        rt.pointer_up(ix, iy);
        rt.frame(0.05);
        assert!(rt.state.inspector_open);
        assert!(rt.find("chapters-inspector").is_some());
    }

    #[test]
    fn speed_popover_updates_playback_rate() {
        let mut st = AppState::default();
        st.enter_demo_mode();
        let mut rt = Runtime::new(st, views::root_view, (1280.0, 820.0), Env::new(true, 2.0));
        rt.frame(0.0);

        let (sx, sy) = rt.find("dock-speed-btn").expect("speed button");
        rt.pointer_down(sx, sy);
        rt.pointer_up(sx, sy);
        rt.frame(0.05);
        assert_eq!(rt.state.popover, OpenPopover::Speed);

        let (rx, ry) = rt.find("speed-1.5").expect("1.5x preset");
        rt.pointer_down(rx, ry);
        rt.pointer_up(rx, ry);
        rt.frame(0.05);
        assert!((rt.state.audio.speed - 1.5).abs() < 0.01);
    }

    #[test]
    fn resizing_reflows_the_library_and_keeps_transport_in_the_window() {
        let mut state = AppState::default();
        scene_library(&mut state);
        let mut rt = Runtime::new(
            state,
            views::root_view,
            (1920.0, 1080.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let first_row = ["book-card-piranesi", "book-card-dispossessed"];
        let row_y = |rt: &Runtime<AppState>, key| {
            rt.elements()
                .into_iter()
                .find(|el| el.key.as_deref() == Some(key))
                .unwrap()
                .rect[1]
        };
        assert_eq!(row_y(&rt, first_row[0]), row_y(&rt, first_row[1]));

        rt.set_viewport((720.0, 480.0), 1.0);
        rt.frame(0.05);
        assert!(row_y(&rt, first_row[1]) > row_y(&rt, first_row[0]));
        let elements = rt.elements();
        let rect = |key| {
            elements
                .iter()
                .find(|el| el.key.as_deref() == Some(key))
                .unwrap()
                .rect
        };
        let dock = rect("floating-dock");
        for key in ["dock-play-pause", "dock-extra-controls", "dock-transport"] {
            let [x, y, w, h] = rect(key);
            assert!(x >= dock[0] && x + w <= dock[0] + dock[2]);
            assert!(y >= dock[1] && y + h <= 480.0);
        }
        let (x, y) = rt.find("toggle-inspector").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert!(rt.find("close-chapters").is_some());
        rt.set_viewport((1600.0, 900.0), 1.0);
        rt.frame(0.15);
        assert!(rt.find("chapters-inspector").is_some());
        assert!(rt.find("close-chapters").is_none());
    }

    #[test]
    fn long_chapter_notes_mount_on_demand_and_keep_spoilers_hidden() {
        let mut state = AppState::default();
        scene_folio_notes(&mut state);
        let notes = state
            .notes_by_book
            .get_mut("piranesi")
            .unwrap()
            .cached
            .as_mut()
            .unwrap();
        let notes = std::sync::Arc::make_mut(notes);
        let template = notes.chapters[0].clone();
        notes.chapters = (0..180)
            .map(|index| crate::models::ChapterNote {
                index,
                title: format!("Chapter {}", index + 1),
                start_seconds: index as f64 * 120.0 + 40_000.0,
                summary: Some(format!("Summary for chapter {}", index + 1)),
                ..template.clone()
            })
            .collect();

        let mut rt = Runtime::new(
            state,
            views::root_view,
            (1280.0, 820.0),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("note-jump-0").is_some());
        assert!(rt.find("note-jump-170").is_none());
        rt.update(|_, tx| tx.scroll_key_to("note-170", 80.0));
        rt.frame(0.05);
        assert!(rt.find("note-jump-170").is_some());
        let summary = |rt: &Runtime<AppState>| {
            rt.elements()
                .iter()
                .any(|el| el.text.as_deref() == Some("Summary for chapter 171"))
        };
        assert!(!summary(&rt));
        rt.update(|s, _| s.show_spoilers = true);
        rt.frame(0.1);
        assert!(summary(&rt));
    }

    #[test]
    fn reader_browsing_does_not_seek_and_follow_uses_the_existing_audio_position() {
        let mut state = AppState::default();
        scene_folio(&mut state);
        let mut rt = Runtime::new(
            state,
            views::root_view,
            (1100.0, 820.0),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);

        let press = |rt: &mut Runtime<AppState>, key, time| {
            let (x, y) = rt.find(key).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(time);
        };
        let position = rt.state.audio.book_position;
        press(&mut rt, "close-chapters", 0.02);
        press(&mut rt, "folio-read", 0.05);
        assert_eq!(rt.state.screen, Screen::Reader);
        assert!(rt.state.reader.as_ref().unwrap().active.is_none());
        press(&mut rt, "reader-contents-toggle", 0.1);
        press(&mut rt, "reader-chapter-1", 0.15);
        assert_eq!(rt.state.reader.as_ref().unwrap().chapter, 1);
        assert_eq!(rt.state.audio.book_position, position);
        press(&mut rt, "reader-follow", 0.2);
        assert_eq!(rt.state.reader.as_ref().unwrap().chapter, 0);
        assert!(rt.state.reader.as_ref().unwrap().active.is_some());

        rt.update(|s, tx| {
            s.seek_active(15_238.0);
            assert!(s.update_reader_position(tx));
        });
        rt.frame(0.25);
        assert_eq!(rt.state.reader.as_ref().unwrap().chapter, 1);
        press(&mut rt, "back-button", 0.3);
        assert_eq!(rt.state.screen, Screen::BookDetail("piranesi".into()));
        assert!(rt.state.audio.has_book());
    }

    #[test]
    fn reader_dock_uses_chapter_time_and_seeks_with_the_book_offset() {
        let mut state = AppState::default();
        scene_follow_along(&mut state);
        let mut rt = Runtime::new(
            state,
            views::root_view,
            (1280.0, 820.0),
            Env::new(false, 1.0),
        );
        rt.frame(0.0);

        let dock = rt.elements();
        for clock in ["20:50", "-36:50"] {
            assert!(
                dock.iter().any(|element| {
                    element.path.contains("floating-dock") && element.text.as_deref() == Some(clock)
                }),
                "missing chapter clock {clock}"
            );
        }
        let slider = dock
            .iter()
            .find(|element| element.key.as_deref() == Some("dock-scrubber"))
            .unwrap();
        let [x, y, width, height] = slider.rect;
        let (x, y) = (x + width * 0.5, y + height * 0.5);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
        assert!((rt.state.audio.book_position - 15_690.0).abs() <= 1.0);
    }

    #[test]
    fn quick_clip_saves_bookmark_in_demo_mode() {
        let mut st = AppState::default();
        st.enter_demo_mode();
        let before = st
            .clips_by_book
            .get("piranesi")
            .map_or(0, |c| c.clips.len());
        let mut rt = Runtime::new(st, views::root_view, (1280.0, 820.0), Env::new(true, 2.0));
        rt.frame(0.0);

        let (cx, cy) = rt.find("dock-quick-clip").expect("quick clip button");
        rt.pointer_down(cx, cy);
        rt.pointer_up(cx, cy);
        rt.frame(0.05);
        let after = rt
            .state
            .clips_by_book
            .get("piranesi")
            .map_or(0, |c| c.clips.len());
        assert_eq!(after, before + 1);
    }

    #[test]
    fn readalong_click_paragraph_seeks_and_word_highlight_tracks() {
        let mut st = AppState::default();
        scene_follow_along(&mut st);
        let mut rt = Runtime::new(st, views::root_view, (1280.0, 820.0), Env::new(true, 2.0));
        rt.frame(0.0);

        // Active passage at 15210s should be in paragraph 1 with an active spoken word.
        let active = rt
            .state
            .reader
            .as_ref()
            .and_then(|r| r.active.as_ref())
            .expect("active follow-along passage");
        assert_eq!(active.first_paragraph, 1);
        assert!(active.active_word.is_some());

        // Clicking paragraph 0 seeks back to 0s and keeps following.
        let (px, py) = rt.find("reader-paragraph-0").expect("paragraph 0");
        rt.pointer_down(px, py);
        rt.pointer_up(px, py);
        rt.frame(0.05);
        assert!(rt.state.audio.book_position < 5.0);
        assert!(rt.state.reader.as_ref().unwrap().following);
    }

    #[test]
    fn admin_tabs_metadata_editor_and_queue_work_headlessly() {
        let mut st = AppState::default();
        st.enter_demo_mode();
        let mut rt = Runtime::new(st, views::root_view, (1280.0, 820.0), Env::new(true, 2.0));
        rt.frame(0.0);

        let press = |rt: &mut Runtime<AppState>, key, t| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(t);
        };

        // Navigate to Administration and switch across tabs
        press(&mut rt, "nav-admin", 0.05);
        assert_eq!(rt.state.screen, Screen::Admin);
        press(&mut rt, "admin-tab-Users", 0.1);
        assert_eq!(rt.state.admin.tab, crate::admin_state::AdminTab::Users);
        press(&mut rt, "admin-tab-Books & sync", 0.15);
        assert_eq!(rt.state.admin.tab, crate::admin_state::AdminTab::Books);

        // Open Metadata Editor from Admin Books tab
        press(&mut rt, "admin-meta-piranesi", 0.2);
        assert!(rt.state.admin.metadata_editor_open);
        assert!(rt.find("meta-title").is_some());
        press(&mut rt, "meta-save", 0.25);
        assert!(!rt.state.admin.metadata_editor_open);

        // Verify Up Next queue tab in right inspector
        rt.update(|s, _| {
            s.inspector_open = true;
            s.inspector_tab = crate::state::InspectorTab::Queue;
        });
        rt.frame(0.3);
        assert!(rt.find("queue-play-left-hand").is_some());
    }

    #[test]
    fn get_books_offline_book_access_gift_and_color_vision_work_headlessly() {
        let mut st = AppState::default();
        st.enter_demo_mode();
        let mut rt = Runtime::new(st, views::root_view, (1280.0, 820.0), Env::new(true, 2.0));
        rt.frame(0.0);

        let press = |rt: &mut Runtime<AppState>, key, t| {
            let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(t);
        };

        // Navigate to Get Books and switch Audible -> Libro.fm
        press(&mut rt, "nav-get-books", 0.05);
        assert_eq!(rt.state.screen, Screen::GetBooks);
        assert!(rt.find("gb-dl-B07V48829S").is_some());
        press(&mut rt, "gb-tab-libro", 0.1);
        assert_eq!(
            rt.state.admin.get_books_tab,
            crate::admin_state::GetBooksTab::Libro
        );
        assert!(rt.find("gb-libro-imp-9781250868121").is_some());

        // Color vision & avatar in Settings
        press(&mut rt, "nav-settings", 0.15);
        press(&mut rt, "vision-red-green", 0.2);
        assert_eq!(rt.state.prefs.color_vision, "red-green");

        // Offline toggle & Gift modal on Book Folio
        rt.update(|s, _| s.open_book("left-hand".into()));
        rt.frame(0.25);
        assert!(!rt.state.offline.is_downloaded("left-hand"));
        press(&mut rt, "folio-offline", 0.3);
        assert!(rt.state.offline.is_downloaded("left-hand"));
        press(&mut rt, "folio-gift", 0.35);
        assert_eq!(
            rt.state.admin.gift_modal_book_id.as_deref(),
            Some("left-hand")
        );
        press(&mut rt, "gift-create-btn", 0.4);
        assert!(rt.state.admin.gift_generated_link.is_some());

        // Per-user book access checklist in Admin -> Users
        rt.update(|s, _| {
            s.close_gift_modal();
            s.navigate(Screen::Admin);
            s.set_admin_tab(crate::admin_state::AdminTab::Users);
        });
        rt.frame(0.45);
        press(&mut rt, "user-access-u-theo", 0.5);
        assert!(rt.find("admin-save-book-access").is_some());
        press(&mut rt, "admin-save-book-access", 0.55);
        assert!(rt.state.admin.book_access_user_id.is_none());
    }
}

#[cfg(test)]
mod server_contract;
