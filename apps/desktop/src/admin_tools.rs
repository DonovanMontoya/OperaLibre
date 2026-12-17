use crate::{
    admin_api::{self, auth_delete_ok, auth_get, auth_post_json, auth_put_json},
    admin_models::{
        AdminUser, AudibleLogin, JobStatus, LibroCatalogBook, NotesRule, Schedule,
        ServerUpdateInfo, SweepStatus,
    },
    api::Session,
    models::{Book, BookTag},
    state::{AppState, update_for_session},
    theme::{Palette, ty},
    views::secondary_button,
};
use rune::{El, TextEdit, col, row, text, text_input};
use serde_json::{Value, json};
use urlencoding::encode;

const NOTES: &str = "/api/experimental-features/chapter-notes";
const NOTES_RULE: &str = "/api/experimental-features/chapter-notes/schedule";
const ADDON: &str = "/api/experimental-features/readalong-sync";
const ACCOUNTS: &str = "/api/libation/accounts";

#[derive(Default)]
pub struct Tools {
    pub book: Option<String>,
    pub upload_progress: Option<String>,
    pub download_access: Option<String>,
    lifetime: std::sync::Arc<()>,
    confirmation: String,
    schedules: Vec<Schedule>,
    schedule: TextEdit,
    language: TextEdit,
    frontend: Option<ServerUpdateInfo>,
    backup: Option<std::path::PathBuf>,
    notes: Option<NotesRule>,
    notes_time: TextEdit,
    notes_zone: TextEdit,
    notes_count: TextEdit,
    sweep_time: TextEdit,
    sweep_zone: TextEdit,
    sweep_count: TextEdit,
    label: TextEdit,
    account: TextEdit,
    locale: TextEdit,
    callback: TextEdit,
    login: Option<AudibleLogin>,
    nickname: TextEdit,
    purchase: Option<(String, String)>,
    coverage: Option<(String, String)>,
}
impl Tools {
    pub fn seed_sweep(&mut self, s: &SweepStatus) {
        self.sweep_time = TextEdit::new(s.local_time.clone());
        self.sweep_zone = TextEdit::new(s.time_zone.clone());
        self.sweep_count = TextEdit::new(s.books_per_night.to_string());
    }
    fn seed_notes(&mut self, s: NotesRule) {
        self.notes_time = TextEdit::new(s.local_time.clone());
        self.notes_zone = TextEdit::new(s.time_zone.clone());
        self.notes_count = TextEdit::new(s.books_per_run.to_string());
        self.notes = Some(s);
    }
}
fn panel(p: &Palette, label: &str) -> El {
    col()
        .w_full()
        .padding(16.)
        .gap(10.)
        .radius(12.)
        .fill(p.card_bg)
        .border(1., p.hairline)
        .child(text(label).font(ty::body_medium()).color(p.primary))
}
fn line() -> El {
    row().w_full().gap(8.).center_y().flex_wrap()
}
fn hint(p: &Palette, label: impl Into<String>) -> El {
    text(label.into())
        .font(ty::caption())
        .color(p.secondary)
        .wrap()
}
fn button(
    key: impl Into<String>,
    label: impl Into<String>,
    p: &Palette,
    f: impl Fn(&mut AppState) + 'static,
) -> El {
    secondary_button(key, label, None, false, p, f)
        .h(30.)
        .px(10.)
}
fn confirm(
    s: &AppState,
    key: impl Into<String>,
    label: &str,
    p: &Palette,
    f: impl Fn(&mut AppState) + 'static,
) -> El {
    let key = key.into();
    let armed = s.admin.tools.confirmation == key;
    button(
        key.clone(),
        if armed {
            format!("Confirm · {label}")
        } else {
            label.to_owned()
        },
        p,
        move |s| {
            if s.admin.tools.confirmation == key {
                s.admin.tools.confirmation.clear();
                f(s)
            } else {
                s.admin.tools.confirmation = key.clone()
            }
        },
    )
}
fn field(
    s: &AppState,
    p: &Palette,
    key: &'static str,
    label: &'static str,
    read: fn(&Tools) -> &TextEdit,
    edit: fn(&mut Tools) -> &mut TextEdit,
) -> El {
    let input = text_input(read(&s.admin.tools), ty::caption())
        .key(key)
        .label(label)
        .placeholder(label, p.muted)
        .color(p.primary)
        .min_w(155.)
        .grow(1.)
        .h(34.)
        .px(10.)
        .py(7.)
        .radius(7.)
        .fill(p.input_bg)
        .border(1., p.hairline_strong)
        .on_edit(move |s: &mut AppState| edit(&mut s.admin.tools));
    if key == "callback" {
        input.secure()
    } else {
        input
    }
}
macro_rules! input {
    ($s:expr,$p:expr,$field:ident,$label:literal) => {
        field(
            $s,
            $p,
            stringify!($field),
            $label,
            |t| &t.$field,
            |t| &mut t.$field,
        )
    };
}

impl AppState {
    fn admin_request<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Session) -> Result<T, String> + Send + 'static,
        apply: impl FnOnce(&mut AppState, T) + Send + 'static,
    ) {
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            self.show_toast("Connect to an OperaLibre server to use this action", false);
            return;
        };
        let _ = rune::task::spawn("operalibre administration", move || {
            let result = work(&session);
            update_for_session(&handle, session, move |s, _| match result {
                Ok(data) => apply(s, data),
                Err(e) => s.show_toast(e, true),
            });
        });
    }
    pub fn load_admin_extras(&mut self) {
        self.admin_request(
            |se| auth_get(se, "/api/sync-schedules", 15),
            |s, items| s.admin.tools.schedules = items,
        );
    }
    pub fn load_notes_rule(&mut self) {
        self.admin_request(
            |se| auth_get(se, NOTES_RULE, 15),
            |s, rule| s.admin.tools.seed_notes(rule),
        );
    }
    fn post_command(&mut self, path: String, data: Value) {
        self.admin_request(
            move |se| auth_post_json::<_, Value>(se, &path, &data, 600),
            |s, reply| {
                if let Some(id) = reply.get("jobId").and_then(Value::as_str) {
                    s.watch_store_job(id.into());
                }
                s.show_toast("Request accepted", false);
                s.load_admin_data(false)
            },
        );
    }
    fn delete_command(&mut self, path: String) {
        self.admin_request(
            move |se| auth_delete_ok(se, &path, 120),
            |s, _| {
                s.show_toast("Removed", false);
                s.load_admin_data(false)
            },
        );
    }
    pub fn watch_store_job(&mut self, id: String) {
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let active = std::sync::Arc::downgrade(&self.admin.tools.lifetime);
        let _ = rune::task::spawn("operalibre store job", move || {
            for i in 0..360 {
                std::thread::sleep(std::time::Duration::from_secs(if i < 10 { 2 } else { 10 }));
                if active.upgrade().is_none() {
                    return;
                }
                let result =
                    auth_get::<JobStatus>(&session, &format!("/api/jobs/{}", encode(&id)), 12);
                match result {
                    Ok(job) if matches!(job.status.as_str(), "queued" | "running" | "paused") => {
                        continue;
                    }
                    done => {
                        update_for_session(&handle, session, move |s, _| {
                            match done {
                                Ok(job) if job.status == "completed" => {
                                    s.show_toast("Job completed", false)
                                }
                                Ok(job) => s.show_toast(job.error.unwrap_or(job.status), true),
                                Err(e) => s.show_toast(e, true),
                            }
                            s.load_get_books();
                            s.refresh_library();
                            if s.admin.loaded_once {
                                s.load_admin_data(false);
                            }
                        });
                        return;
                    }
                }
            }
        });
    }
}

fn role(se: &Session, id: &str, owner: bool) -> Result<AdminUser, String> {
    auth_put_json(
        se,
        &format!("/api/users/{}/role", encode(id)),
        &json!({"isAdmin":true,"isOwner":owner}),
        15,
    )
}
fn approval(se: &Session, id: &str, allowed: bool) -> Result<AdminUser, String> {
    auth_put_json(
        se,
        &format!("/api/users/{}/libation-approval", encode(id)),
        &json!({"canApproveLibationRequests":allowed}),
        15,
    )
}
fn replace_user(s: &mut AppState, user: AdminUser) {
    if let Some(current) = s.admin.users.iter_mut().find(|v| v.id == user.id) {
        *current = user;
    }
}
pub fn permissions(s: &AppState, p: &Palette, u: &AdminUser) -> El {
    let mut bar = line().child(hint(p, &u.username));
    if !s
        .user
        .as_ref()
        .is_some_and(|me| me.is_owner && me.id != u.id)
    {
        return bar;
    }
    let grant = !u.is_owner;
    let id = u.id.clone();
    bar = bar.child(confirm(
        s,
        format!("owner-{id}"),
        if grant {
            "Make owner"
        } else {
            "Change owner to admin"
        },
        p,
        move |s| {
            let target = id.clone();
            if s.demo_mode {
                if let Some(u) = s.admin.users.iter_mut().find(|u| u.id == target) {
                    u.is_admin = true;
                    u.is_owner = grant;
                }
                return;
            }
            s.admin_request(move |se| role(se, &target, grant), replace_user);
        },
    ));
    if !u.is_owner && u.is_admin {
        let id = u.id.clone();
        let grant = !u.can_approve_libation_requests;
        bar = bar.child(confirm(
            s,
            format!("approve-{id}"),
            if grant {
                "Allow Audible approvals"
            } else {
                "Revoke Audible approvals"
            },
            p,
            move |s| {
                let target = id.clone();
                if s.demo_mode {
                    if let Some(u) = s.admin.users.iter_mut().find(|u| u.id == target) {
                        u.can_approve_libation_requests = grant;
                    }
                    return;
                }
                s.admin_request(move |se| approval(se, &target, grant), replace_user);
            },
        ));
    }
    bar
}

pub fn server_controls(s: &AppState, p: &Palette) -> El {
    let mut out = panel(p, "Server maintenance");
    if s.user.as_ref().is_some_and(|u| u.is_owner) {
        let mut bar = line().child(button("web-update-check", "Check web update", p, |s| {
            s.admin_request(
                |se| auth_get(se, "/api/frontend-update?refresh=true", 30),
                |s, info| s.admin.tools.frontend = Some(info),
            )
        }));
        if let Some(info) = &s.admin.tools.frontend {
            bar = bar.child(hint(
                p,
                format!(
                    "Web {} · Latest {} · {}",
                    info.current_version,
                    info.latest_version,
                    info.message.as_deref().unwrap_or_default()
                ),
            ));
            if info.update_available && info.can_auto_update {
                bar = bar.child(confirm(
                    s,
                    "web-update-install",
                    "Install web update",
                    p,
                    |s| s.post_command("/api/frontend-update/install".into(), json!({})),
                ));
            }
        }
        bar = bar.child(
            button("backup-open", "Choose backup", p, |_| {}).on_press_tx(
                |s: &mut AppState, tx| {
                    let source = s.session.clone();
                    tx.open_file(
                        rune::FileDialogOptions::default().filter("OperaLibre backup", &["json"]),
                        move |s: &mut AppState, r, _| {
                            if source == s.session {
                                s.admin.tools.backup = r.ok().flatten();
                                s.admin.tools.confirmation.clear();
                            }
                        },
                    );
                },
            ),
        );
        if let Some(path) = &s.admin.tools.backup {
            bar = bar
                .child(hint(
                    p,
                    format!(
                        "Replace server accounts and progress from {}?",
                        path.display()
                    ),
                ))
                .child(confirm(s, "restore-backup", "Restore backup", p, |s| {
                    let Some(path) = s.admin.tools.backup.take() else {
                        return;
                    };
                    s.admin_request(
                        move |se| admin_api::restore_backup(se, &path),
                        |s, _| {
                            s.audio.stop();
                            s.sign_out();
                            s.show_toast("Backup restored. Sign in again.", false);
                        },
                    );
                }))
                .child(button("cancel-restore", "Cancel", p, |s| {
                    s.admin.tools.backup = None
                }));
        }
        out = out.child(bar);
    }
    if let Some(fs) = &s.admin.faststart {
        for b in &fs.books {
            let id = b.book_id.clone();
            let active = b.in_use;
            out = out.child(
                line()
                    .child(hint(
                        p,
                        format!(
                            "{} · {} files · {}{}",
                            b.title,
                            b.pending_files,
                            crate::admin_models::format_bytes(b.pending_bytes),
                            if active { " · currently playing" } else { "" }
                        ),
                    ))
                    .child(confirm(
                        s,
                        format!("convert-{id}"),
                        if active {
                            "Convert in-use files"
                        } else {
                            "Convert book"
                        },
                        p,
                        move |s| {
                            s.post_command(
                                "/api/library/faststart".into(),
                                json!({"bookId":id,"includeActive":active}),
                            )
                        },
                    )),
            );
        }
    }
    out
}

fn future_ms(input: &str, now: i64) -> Result<i64, String> {
    let instant = chrono::NaiveDateTime::parse_from_str(input.trim(), "%Y-%m-%d %H:%M")
        .ok()
        .and_then(|d| d.and_local_timezone(chrono::Local).single())
        .map(|d| d.timestamp_millis());
    instant
        .filter(|t| *t > now)
        .ok_or_else(|| "Choose an unambiguous future local time, YYYY-MM-DD HH:MM".into())
}
fn sync_schedule(se: &Session, id: &str, at: i64) -> Result<Schedule, String> {
    auth_put_json(
        se,
        &format!("/api/sync-schedules/{}", encode(id)),
        &json!({"runAt":at}),
        15,
    )
}
pub fn book_button(s: &AppState, p: &Palette, id: &str) -> El {
    let id = id.to_owned();
    secondary_button(
        format!("tools-{id}"),
        "Notes & scheduling",
        None,
        s.admin.tools.book.as_ref() == Some(&id),
        p,
        move |s| {
            let t = &mut s.admin.tools;
            t.book = (t.book.as_ref() != Some(&id)).then(|| id.clone());
            t.schedule = TextEdit::new(
                (chrono::Local::now() + chrono::Duration::hours(1))
                    .format("%Y-%m-%d %H:%M")
                    .to_string(),
            );
            t.language = TextEdit::default();
            if t.book.is_some()
                && !s.demo_mode
                && s.admin.chapter_notes.as_ref().is_some_and(|v| v.enabled)
            {
                load_coverage(s, &id);
            }
        },
    )
    .h(28.)
    .px(10.)
}
fn load_coverage(s: &mut AppState, book: &str) {
    let id = book.to_owned();
    let path = format!("/api/books/{}/chapter-notes", encode(book));
    s.admin_request(
        move |se| auth_get::<Value>(se, &path, 20),
        move |s, data| {
            let chapters = data["chapters"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let generated = chapters
                .iter()
                .filter(|ch| ch["summary"].is_string() || ch["synopsis"].is_string())
                .count();
            let state = data["generation"]["step"].as_str().unwrap_or("");
            s.admin.tools.coverage = Some((
                id,
                format!(
                    "{generated} of {} chapters with notes · {state}",
                    chapters.len()
                ),
            ));
        },
    );
}
pub fn retry(s: &AppState, p: &Palette, id: &str, index: usize) -> El {
    let path = format!("/api/books/{}/sync/generate", encode(id));
    confirm(
        s,
        format!("retry-{id}-{index}"),
        "Retry chapter",
        p,
        move |s| s.post_command(path.clone(), json!({"chapters":[index]})),
    )
}
pub fn book_controls(s: &AppState, p: &Palette, book: &Book) -> El {
    let t = &s.admin.tools;
    let mut out = panel(p, "Book management");
    let id = book.id.clone();
    if let Some((bid, coverage)) = &t.coverage
        && bid == &id
    {
        out = out.child(hint(p, coverage));
    }
    let path = format!("/api/books/{}/chapter-notes", encode(&id));
    let mut bar = line().child(button("coverage", "Check coverage", p, move |s| {
        load_coverage(s, &id)
    }));
    for (mode, label) in [
        ("missing", "Generate missing"),
        ("regenerate", "Regenerate all"),
        ("delete", "Delete notes"),
    ] {
        let path = path.clone();
        let id = book.id.clone();
        bar = bar.child(confirm(
            s,
            format!("notes-{mode}-{}", book.id),
            label,
            p,
            move |s| {
                let id = id.clone();
                let path = path.clone();
                s.admin_request(
                    move |se| {
                        if mode == "delete" {
                            auth_delete_ok(se, &path, 30)
                        } else {
                            auth_post_json::<_, Value>(
                                se,
                                &format!("{path}/{mode}"),
                                &json!({}),
                                60,
                            )
                            .map(|_| ())
                        }
                    },
                    move |s, ()| {
                        s.notes_by_book.remove(&id);
                        s.admin.tools.coverage = None;
                        if mode != "delete" {
                            load_coverage(s, &id);
                        }
                        s.show_toast(
                            if mode == "delete" {
                                "Notes removed"
                            } else {
                                "Generation started"
                            },
                            false,
                        );
                    },
                );
            },
        ));
    }
    if s.admin.chapter_notes.as_ref().is_some_and(|n| n.enabled)
        || s.user.as_ref().is_some_and(|u| u.is_admin && !u.is_owner)
    {
        out = out.child(bar);
    } else {
        out = out.child(hint(
            p,
            "Turn on Chapter notes in Experiments to manage generated notes.",
        ));
    }
    if book.reading_file.is_none() {
        return out;
    }
    let id = book.id.clone();
    out = out
        .child(hint(
            p,
            "Recognition language code and next sync in local time",
        ))
        .child(
            line()
                .child(input!(s, p, language, "Language (en, es, de…)"))
                .child(button("set-language", "Save language", p, move |s| {
                    let path = format!("/api/books/{}/sync/language", encode(&id));
                    let language = s.admin.tools.language.text.trim().to_lowercase();
                    if language.is_empty() {
                        s.show_toast("Enter a language code", true);
                        return;
                    }
                    s.admin_request(
                        move |se| {
                            auth_put_json::<_, Value>(se, &path, &json!({"language":language}), 15)
                        },
                        |s, _| s.show_toast("Language saved", false),
                    );
                }))
                .child({
                    let path = format!("/api/books/{}/sync/language", encode(&book.id));
                    button("reset-language", "Use EPUB language", p, move |s| {
                        let path = path.clone();
                        s.admin_request(
                            move |se| {
                                auth_put_json::<_, Value>(se, &path, &json!({"language":null}), 15)
                            },
                            |s, _| {
                                s.admin.tools.language = TextEdit::default();
                                s.show_toast("Using EPUB language", false)
                            },
                        );
                    })
                }),
        );
    let id = book.id.clone();
    out = out.child(
        line()
            .child(input!(s, p, schedule, "YYYY-MM-DD HH:MM"))
            .child(button("schedule-book", "Schedule sync", p, move |s| {
                let id = id.clone();
                match future_ms(
                    &s.admin.tools.schedule.text,
                    chrono::Local::now().timestamp_millis(),
                ) {
                    Err(e) => s.show_toast(e, true),
                    Ok(at) => s.admin_request(
                        move |se| sync_schedule(se, &id, at),
                        |s, rule| {
                            s.admin
                                .tools
                                .schedules
                                .retain(|v| v.book_id != rule.book_id);
                            s.admin.tools.schedules.push(rule);
                        },
                    ),
                }
            })),
    );
    if let Some(rule) = t.schedules.iter().find(|r| r.book_id == book.id) {
        let path = format!("/api/sync-schedules/{}", encode(&book.id));
        let at = chrono::DateTime::from_timestamp_millis(rule.run_at)
            .map(|d| d.with_timezone(&chrono::Local).to_string())
            .unwrap_or_default();
        out = out.child(
            line()
                .child(hint(
                    p,
                    format!(
                        "{} · {at} {}",
                        rule.status,
                        rule.error.as_deref().unwrap_or_default()
                    ),
                ))
                .child(confirm(
                    s,
                    format!("cancel-{}", book.id),
                    "Cancel schedule",
                    p,
                    move |s| s.delete_command(path.clone()),
                )),
        );
    }
    out
}
pub fn schedules(s: &AppState, p: &Palette) -> El {
    let t = &s.admin.tools;
    if !s.user.as_ref().is_some_and(|u| u.is_owner) {
        return col();
    }
    let mut out = panel(p, "Follow Along installation and schedules");
    let addon = s.admin.sync_addon.as_ref();
    let mut bar = line().child(confirm(
        s,
        "addon-install",
        if addon.is_some_and(|a| a.installed) {
            "Update add-on"
        } else {
            "Install add-on"
        },
        p,
        |s| s.post_command(format!("{ADDON}/install"), json!({})),
    ));
    if addon.is_some_and(|a| a.installed && a.managed) {
        bar = bar.child(confirm(s, "addon-remove", "Remove add-on", p, |s| {
            s.delete_command(ADDON.into())
        }))
    }
    out = out.child(bar);
    if let Some(sw) = &s.admin.sync_sweep {
        let enabled = sw.enabled;
        out = out
            .child(hint(
                p,
                "Nightly sync · local time, time zone, books per night",
            ))
            .child(
                line()
                    .child(input!(s, p, sweep_time, "HH:MM"))
                    .child(input!(s, p, sweep_zone, "America/New_York"))
                    .child(input!(s, p, sweep_count, "Books"))
                    .child(button("save-sweep", "Save nightly rule", p, move |s| {
                        let t = &s.admin.tools;
                        let (time, zone) = (t.sweep_time.text.clone(), t.sweep_zone.text.clone());
                        let Ok(n) = t.sweep_count.text.parse() else {
                            s.show_toast("Enter a book count", true);
                            return;
                        };
                        s.admin_request(
                            move |se| admin_api::set_sync_sweep(se, enabled, n, &time, &zone),
                            |s, sw| {
                                s.admin.tools.seed_sweep(&sw);
                                s.admin.sync_sweep = Some(sw);
                                s.show_toast("Schedule saved", false)
                            },
                        );
                    })),
            );
    }
    if !s.admin.chapter_notes.as_ref().is_some_and(|n| n.enabled) {
        return out;
    }
    let active = t.notes.as_ref().is_some_and(|r| r.enabled);
    let mut rule = line()
        .child(input!(s, p, notes_time, "HH:MM"))
        .child(input!(s, p, notes_zone, "America/New_York"))
        .child(input!(s, p, notes_count, "Books"));
    for (enabled, label) in [(true, "Save and enable"), (false, "Disable schedule")] {
        if !enabled && !active {
            continue;
        }
        rule = rule.child(confirm(
            s,
            format!("notes-schedule-{enabled}"),
            label,
            p,
            move |s| {
                let t = &s.admin.tools;
                let Ok(n) = t.notes_count.text.parse() else {
                    s.show_toast("Enter a book count", true);
                    return;
                };
                let data = NotesRule {
                    enabled,
                    local_time: t.notes_time.text.clone(),
                    time_zone: t.notes_zone.text.clone(),
                    books_per_run: n,
                };
                s.admin_request(
                    move |se| auth_put_json(se, NOTES_RULE, &data, 15),
                    |s, r| {
                        s.admin.tools.seed_notes(r);
                        s.show_toast("Notes schedule saved", false)
                    },
                );
            },
        ));
    }
    out.child(hint(
        p,
        format!(
            "Chapter notes · {} · local time, time zone, books per run",
            if active { "on" } else { "off" }
        ),
    ))
    .child(rule)
    .child(confirm(
        s,
        "remove-provider",
        "Remove notes provider",
        p,
        |s| s.delete_command(format!("{NOTES}/provider")),
    ))
}

pub fn tags(s: &AppState, p: &Palette) -> El {
    let editor = &s.admin.metadata_editor;
    let mut out = line();
    for (i, tag) in editor.tags.iter().enumerate() {
        let label = match &tag.position {
            Some(n) => format!("{} #{n}", tag.name),
            None => tag.name.clone(),
        };
        out = out
            .child(button(
                format!("tag-edit-{i}"),
                format!("Edit {label}"),
                p,
                move |s| {
                    let ed = &mut s.admin.metadata_editor;
                    if let Some(t) = ed.tags.get(i) {
                        ed.tag = TextEdit::new(t.name.clone());
                        ed.tag_position = TextEdit::new(t.position.clone().unwrap_or_default());
                    }
                },
            ))
            .child(button(format!("tag-drop-{i}"), "Remove", p, move |s| {
                let ed = &mut s.admin.metadata_editor;
                if ed.tags.len() > i {
                    ed.tags.remove(i);
                }
            }));
    }
    out = out
        .child(
            text_input(&editor.tag, ty::caption())
                .key("tag-name")
                .label("Tag")
                .placeholder("Tag", p.muted)
                .color(p.primary)
                .w(175.)
                .h(34.)
                .px(10.)
                .fill(p.input_bg)
                .on_edit(|s: &mut AppState| &mut s.admin.metadata_editor.tag),
        )
        .child(
            text_input(&editor.tag_position, ty::caption())
                .key("tag-position")
                .label("Position")
                .placeholder("Position", p.muted)
                .color(p.primary)
                .w(100.)
                .h(34.)
                .px(10.)
                .fill(p.input_bg)
                .on_edit(|s: &mut AppState| &mut s.admin.metadata_editor.tag_position),
        )
        .child(button("apply-tag", "Add or update tag", p, |s| {
            let e = &mut s.admin.metadata_editor;
            let name = e.tag.text.trim().to_owned();
            if name.is_empty() {
                s.show_toast("Enter a tag", true);
                return;
            }
            let pos = e.tag_position.text.trim();
            let tag = BookTag {
                name,
                position: (!pos.is_empty()).then(|| pos.to_owned()),
            };
            if let Some(t) = e
                .tags
                .iter_mut()
                .find(|t| t.name.eq_ignore_ascii_case(&tag.name))
            {
                *t = tag;
            } else {
                e.tags.push(tag);
            }
            e.tag = TextEdit::default();
            e.tag_position = TextEdit::default();
        }));
    let series = editor.series.text.trim().to_lowercase();
    let matches = s
        .books
        .iter()
        .filter_map(Book::series_name)
        .filter(|name| {
            name.to_lowercase().contains(&series)
                && !name.eq_ignore_ascii_case(editor.series.text.trim())
        })
        .collect::<std::collections::BTreeSet<_>>();
    if !matches.is_empty() {
        let mut suggestions = line().child(hint(p, "Series"));
        for name in matches.into_iter().take(5) {
            let name = name.to_owned();
            suggestions = suggestions.child(button(
                format!("series-suggest-{name}"),
                name.clone(),
                p,
                move |s| s.admin.metadata_editor.series = TextEdit::new(name.clone()),
            ));
        }
        out = out.child(suggestions);
    }
    let q = editor.tag.text.trim().to_lowercase();
    let names = s
        .books
        .iter()
        .flat_map(|b| &b.tags)
        .map(|tag| &tag.name)
        .filter(|v| v.to_lowercase().contains(&q))
        .collect::<std::collections::BTreeSet<_>>();
    for name in names.into_iter().take(6) {
        let name = name.clone();
        out = out.child(button(
            format!("suggest-{name}"),
            name.clone(),
            p,
            move |s| s.admin.metadata_editor.tag = TextEdit::new(name.clone()),
        ));
    }
    out
}

fn allowed_store_url(url: &str) -> bool {
    let Ok(uri) = url.parse::<ureq::http::Uri>() else {
        return false;
    };
    let Some(authority) = uri.authority() else {
        return false;
    };
    if uri.scheme_str() != Some("https") || authority.as_str().contains('@') || uri.port().is_some()
    {
        return false;
    }
    let host = authority.host().to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    ["amazon", "audible"].iter().any(|brand| {
        [
            "com", "co.uk", "ca", "de", "fr", "com.au", "co.jp", "in", "es",
        ]
        .iter()
        .any(|suffix| host == format!("{brand}.{suffix}"))
    })
}
fn begin_login(s: &mut AppState, data: Value) {
    s.admin_request(
        move |se| auth_post_json(se, &format!("{ACCOUNTS}/login/start"), &data, 45),
        |s, login| s.admin.tools.login = Some(login),
    );
}
pub fn audible(s: &AppState, p: &Palette) -> El {
    let mut out = panel(p, "Manage Audible accounts");
    let t = &s.admin.tools;
    let status = s.admin.libation.as_ref();
    let pending = t
        .login
        .as_ref()
        .or_else(|| status.and_then(|v| v.pending_login.as_ref()));
    out = out.child(
        line()
            .child(input!(s, p, label, "Account label"))
            .child(input!(s, p, account, "Audible login"))
            .child(input!(s, p, locale, "Marketplace (us, uk…)")),
    );
    if let Some(login) = pending {
        let url = login.login_url.clone();
        let path = format!("{ACCOUNTS}/login/{}", encode(&login.session_id));
        let cancel = path.clone();
        out = out
            .child(hint(
                p,
                "Sign in at Amazon, then paste the complete address of the final page.",
            ))
            .child(
                line()
                    .child(
                        button("audible-open", "Open Amazon", p, |_| {}).on_press_tx(
                            move |s: &mut AppState, tx| {
                                if !allowed_store_url(&url) || tx.open_url(&url).is_err() {
                                    s.show_toast("Could not open the secure login page", true)
                                }
                            },
                        ),
                    )
                    .child(input!(s, p, callback, "Final sign-in address"))
                    .child(button("finish-audible", "Finish sign-in", p, move |s| {
                        let callback = std::mem::take(&mut s.admin.tools.callback.text);
                        s.admin.tools.callback = TextEdit::default();
                        let path = format!("{path}/complete");
                        s.admin_request(
                            move |se| {
                                auth_post_json(se, &path, &json!({"responseUrl":callback}), 100)
                            },
                            |s, status| {
                                s.admin.libation = Some(status);
                                s.admin.tools.login = None;
                                s.load_get_books();
                            },
                        );
                    }))
                    .child(button("cancel-audible", "Cancel", p, move |s| {
                        let path = cancel.clone();
                        s.admin_request(
                            move |se| auth_delete_ok(se, &path, 15),
                            |s, _| {
                                s.admin.tools.login = None;
                                s.admin.tools.callback = TextEdit::default();
                                if let Some(status) = &mut s.admin.libation {
                                    status.pending_login = None;
                                }
                            },
                        )
                    })),
            );
    } else {
        out=out.child(line().child(button("begin-audible","Connect Audible",p,|s|{
            let t=&s.admin.tools;
            let locale=t.locale.text.trim();
            begin_login(s,json!({"label":t.label.text.trim(),"accountId":t.account.text.trim(),"locale":if locale.is_empty(){"us"}else{locale}}));
        })).child(confirm(s,"bulk-audible","Download all eligible books",p,|s|s.post_command("/api/libation/liberate-all".into(),json!({})))));
    }
    if let Some(status) = status {
        for a in &status.accounts {
            if a.id == "legacy" {
                continue;
            }
            let path = format!("{ACCOUNTS}/{}", encode(&a.id));
            let auto = format!("{path}/auto-import");
            let drop = path.clone();
            let enabled = status.auto_import_account_ids.contains(&a.id);
            let mut bar = line()
                .child(hint(p, a.name.as_ref().unwrap_or(&a.account_id)))
                .child(button(
                    format!("auto-{}", a.id),
                    if enabled {
                        "Stop auto-import"
                    } else {
                        "Auto-import new purchases"
                    },
                    p,
                    move |s| {
                        let path = auto.clone();
                        s.admin_request(
                            move |se| auth_put_json(se, &path, &json!({"enabled":!enabled}), 30),
                            |s, data| s.admin.libation = Some(data),
                        );
                    },
                ));
            if a.managed {
                let data = json!({"profileId":a.id,"accountId":a.account_id,"label":a.name.as_ref().unwrap_or(&a.account_id),"locale":a.locale});
                if pending.is_none() {
                    bar = bar.child(button(
                        format!("signin-{}", a.id),
                        "Sign in again",
                        p,
                        move |s| begin_login(s, data.clone()),
                    ));
                }
                bar = bar
                    .child(button(
                        format!("rename-{}", a.id),
                        "Apply label",
                        p,
                        move |s| {
                            let path = path.clone();
                            let label = s.admin.tools.label.text.trim().to_owned();
                            s.admin_request(
                                move |se| auth_put_json(se, &path, &json!({"label":label}), 15),
                                |s, data| s.admin.libation = Some(data),
                            );
                        },
                    ))
                    .child(confirm(
                        s,
                        format!("remove-{}", a.id),
                        "Disconnect",
                        p,
                        move |s| s.delete_command(drop.clone()),
                    ));
            }
            out = out.child(bar);
        }
    }
    out
}
pub fn libro(s: &AppState, p: &Palette) -> El {
    let Some(info) = &s.admin.libro_account else {
        return col();
    };
    if info.accounts.is_empty() {
        return col();
    }
    let mut out = panel(p, "Manage Libro.fm accounts")
        .child(line().child(input!(s, p, nickname, "Nickname")));
    for a in &info.accounts {
        let email = a.email.clone();
        let disconnect = format!("/api/me/libro?email={}", encode(&email));
        out = out.child(
            line()
                .child(hint(p, format!("{} · {}", a.nickname, a.email)))
                .child(button(
                    format!("rename-libro-{email}"),
                    "Apply nickname",
                    p,
                    move |s| {
                        let email = email.clone();
                        let name = s.admin.tools.nickname.text.clone();
                        s.admin_request(
                            move |se| admin_api::rename_libro(se, &email, &name),
                            |s, _| s.load_get_books(),
                        );
                    },
                ))
                .child(confirm(
                    s,
                    format!("remove-libro-{}", a.email),
                    "Disconnect",
                    p,
                    move |s| {
                        let path = disconnect.clone();
                        s.admin_request(
                            move |se| auth_delete_ok(se, &path, 15),
                            |s, _| s.load_get_books(),
                        );
                    },
                )),
        );
    }
    out
}
pub fn purchase(s: &AppState, p: &Palette, b: &LibroCatalogBook) -> El {
    let key = (b.account_email.clone(), b.isbn.clone());
    let open = s.admin.tools.purchase.as_ref() == Some(&key);
    let mut view = col().gap(6.).child(button(
        format!("purchase-{}-{}", b.account_email, b.isbn),
        if open {
            "Hide details"
        } else {
            "Purchase details"
        },
        p,
        move |s| s.admin.tools.purchase = (!open).then(|| key.clone()),
    ));
    if open {
        view = view.w_full().child(hint(
            p,
            format!(
                "{} · {} · {}",
                b.publisher,
                b.audiobook_info.narrators.join(", "),
                b.description
            ),
        ))
    }
    view
}
#[cfg(test)]
pub fn verify_contract(se: &Session, id: &str) -> Result<(), String> {
    let _: Vec<Schedule> = auth_get(se, "/api/sync-schedules", 10)?;
    admin_api::set_chapter_notes_enabled(se, true)?;
    let mut rule: NotesRule = auth_get(se, NOTES_RULE, 10)?;
    rule.local_time = "03:15".into();
    rule.time_zone = "America/New_York".into();
    rule.books_per_run = 3;
    let stored: NotesRule = auth_put_json(se, NOTES_RULE, &rule, 10)?;
    assert_eq!(stored.books_per_run, 3);
    assert_eq!(stored.local_time, "03:15");
    admin_api::set_chapter_notes_enabled(se, false)?;
    let account = admin_api::create_user(
        se,
        "admincheck",
        &crate::server_contract::temporary_password(),
        true,
    )?;
    assert!(approval(se, &account.id, true)?.can_approve_libation_requests);
    assert!(role(se, &account.id, true)?.is_owner);
    assert!(!role(se, &account.id, false)?.is_owner);
    admin_api::delete_user(se, &account.id)?;
    let mut update = crate::admin_state::MetadataEditorState::from_book(
        &crate::api::get_books(se)?
            .into_iter()
            .find(|b| b.id == id)
            .unwrap(),
    );
    update.tags.push(BookTag {
        name: "Journey".into(),
        position: Some("2".into()),
    });
    let b = admin_api::update_book_metadata(se, id, &update.to_patch())?;
    assert!(
        b.tags
            .iter()
            .any(|tag| tag.name == "Journey" && tag.position.as_deref() == Some("2"))
    );
    Ok(())
}
#[cfg(test)]
pub fn verify_kobo_transfer(se: &Session, scratch: &std::path::Path) -> Result<(), String> {
    use std::{
        fs,
        io::{Cursor, Read, Write},
    };
    let dir = scratch.join("books/Kobo");
    fs::create_dir(&dir).unwrap();
    let audio = fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../web/public/demo/alice/alice-demo.mp3"),
    )
    .unwrap();
    fs::write(dir.join("Kobo.mp3"), &audio).unwrap();
    let mut package = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (file, xml) in [
        (
            "META-INF/container.xml",
            r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        ),
        (
            "book.opf",
            r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="book">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Transfer</dc:title><dc:identifier id="book">Kobo</dc:identifier><dc:language>en</dc:language></metadata>
          <manifest><item id="ch" media-type="application/xhtml+xml" href="chapter.xhtml"/></manifest><spine><itemref idref="ch"/></spine></package>"#,
        ),
        (
            "chapter.xhtml",
            r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>One</title></head><body><p>One sunny day.</p></body></html>"#,
        ),
    ] {
        package
            .start_file(file, zip::write::SimpleFileOptions::default())
            .unwrap();
        let xml = xml.replace(
            "</body>",
            &format!("<p>{}</p></body>", "The rest of the chapter. ".repeat(180)),
        );
        package.write_all(xml.as_bytes()).unwrap();
    }
    fs::write(
        dir.join("Kobo.epub"),
        package.finish().unwrap().into_inner(),
    )
    .unwrap();
    let map = json!({"version":1,"fragments":[{"href":"chapter.xhtml","text":"One sunny day.","startSeconds":0.0,"endSeconds":1.5}]});
    fs::write(dir.join("Kobo.sync.json"), map.to_string()).unwrap();
    let books = crate::api::rescan_library(se)?;
    let book = books
        .iter()
        .find(|b| b.sync_file.is_some())
        .ok_or("Missing synced book")?;
    let dest = scratch.join("Kobo.kepub.epub");
    admin_api::download_kobo_epub(se, &book.id, &dest)?;
    let mut archive = zip::ZipArchive::new(fs::File::open(dest).unwrap()).unwrap();
    let mut transferred = Vec::new();
    let name = archive
        .file_names()
        .flatten()
        .find(|n| n.ends_with(".mp3"))
        .unwrap()
        .into_owned();
    archive
        .by_name(&name)
        .unwrap()
        .read_to_end(&mut transferred)
        .unwrap();
    assert_eq!(transferred.len(), audio.len());
    assert!(transferred == audio);
    let backup = admin_api::download_backup_bytes(se)?;
    let backup_path = scratch.join("admin-backup.json");
    fs::write(&backup_path, backup).unwrap();
    let restored = admin_api::restore_backup(se, &backup_path)?;
    assert!(
        restored["accounts"]
            .as_u64()
            .is_some_and(|count| count >= 1)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn libro_purchase_details_use_the_selected_account_and_reset_on_sign_out() {
        use crate::admin_models::{LibroAccountStatus, LibroAccountSummary};
        use rune::{Env, Runtime};
        let mut state = AppState::default();
        state.enter_demo_mode();
        state.screen = crate::state::Screen::GetBooks;
        state.admin.get_books_tab = crate::admin_state::GetBooksTab::Libro;
        let email = "reader@example.invalid".to_owned();
        state.admin.libro_account = Some(LibroAccountStatus {
            connected: true,
            accounts: vec![LibroAccountSummary {
                email: email.clone(),
                ..Default::default()
            }],
            books: vec![LibroCatalogBook {
                title: "Example".into(),
                account_email: email.clone(),
                isbn: "123".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut rt = Runtime::new(
            state,
            crate::views::root_view,
            (1440., 1200.),
            Env::new(true, 2.),
        );
        rt.frame(0.);
        assert!(rt.find(&format!("rename-libro-{email}")).is_some());
        let (x, y) = rt.find(&format!("purchase-{email}-123")).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.05);
        assert_eq!(rt.state.admin.tools.purchase, Some((email, "123".into())));
        rt.state.clear_account_state();
        assert!(rt.state.admin.tools.purchase.is_none());
    }

    #[test]
    fn sign_in_only_opens_marketplace_links() {
        assert!(allowed_store_url("https://www.amazon.co.uk/ap/signin"));
        assert!(!allowed_store_url("http://amazon.com"));
        assert!(!allowed_store_url("https://www.amazon.com.invalid/login"));
        assert!(!allowed_store_url("https://amazon.com@other.example/login"));
    }
    #[test]
    fn schedule_rejects_past_or_invalid_instants() {
        assert!(future_ms("not a date", 0).is_err());
        assert!(future_ms("2001-02-03 04:05", chrono::Local::now().timestamp_millis()).is_err());
        assert!(future_ms("2045-02-03 04:05", 0).is_ok());
    }
    #[test]
    fn no_empty_token_permission_fallback() {
        let mut s = AppState::default();
        s.enter_demo_mode();
        let n = s.admin.agent_tokens.len();
        assert!(!s.admin.new_token_scopes.iter().any(|v| v == "getBooks"));
        s.admin.new_token_name = TextEdit::new("Test");
        s.admin.new_token_scopes.clear();
        s.create_agent_token();
        assert_eq!(s.admin.agent_tokens.len(), n);
        s.toggle_new_token_scope("getBooks");
        s.create_agent_token();
        assert_eq!(s.admin.agent_tokens.last().unwrap().scopes, ["getBooks"]);
    }
}
