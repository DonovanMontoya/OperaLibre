use rune::{Color, El, col, el, icon, row, text, text_input};
use rune_kit::Switch;

use crate::admin_actions::tools;
use crate::admin_models::format_bytes;
use crate::admin_state::AdminTab;
use crate::covers::cover_art;
use crate::icons;
use crate::models::format_duration_human;
use crate::state::AppState;
use crate::theme::{Palette, ty};

use super::{page_gutter, primary_button, secondary_button};

pub fn view(s: &AppState, p: &Palette, width: f32) -> El {
    let is_owner = s.user.as_ref().is_some_and(|u| u.is_owner);
    let is_admin = s.user.as_ref().is_some_and(|u| u.is_admin || u.is_owner);

    if !is_admin {
        return col()
            .w_full()
            .px(page_gutter(width))
            .py(32.0)
            .gap(12.0)
            .child(
                text("Administration")
                    .font(ty::page_title())
                    .color(p.primary),
            )
            .child(
                text("Administrator access is required to manage this server")
                    .font(ty::body())
                    .color(p.secondary),
            );
    }

    let tabs = [
        (AdminTab::Overview, "Overview", &icons::SERVER),
        (AdminTab::Users, "Users", &icons::USERS),
        (AdminTab::Books, "Books & sync", &icons::LIBRARY),
        (AdminTab::Experiments, "Experiments", &icons::BEAKER),
        (AdminTab::Imports, "Imports", &icons::DOWNLOAD),
    ];

    let mut tab_strip = row()
        .padding(4.0)
        .gap(4.0)
        .radius(10.0)
        .fill(p.raised_bg)
        .border(1.0, p.hairline)
        .flex_wrap();
    for (tab, label, ic) in tabs {
        if tab == AdminTab::Experiments && !is_owner {
            continue;
        }
        let active = s.admin.tab == tab;
        tab_strip = tab_strip.child(
            row()
                .key(format!("admin-tab-{label}"))
                .role("tab")
                .label(label)
                .h(30.0)
                .px(12.0)
                .gap(6.0)
                .center_y()
                .radius(7.0)
                .fill(if active {
                    p.card_bg
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    1.0,
                    if active {
                        p.hairline
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover(if active { p.card_bg } else { p.hover_bg })
                .focusable(true)
                .on_press(move |s: &mut AppState| s.set_admin_tab(tab))
                .child(icon(ic, 14.0).color(if active { p.accent } else { p.muted }))
                .child(text(label).font(ty::caption()).color(if active {
                    p.primary
                } else {
                    p.secondary
                })),
        );
    }

    let header = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(16.0)
        .flex_wrap()
        .child(
            col()
                .gap(4.0)
                .child(
                    text("Server administration")
                        .font(ty::page_title())
                        .color(p.primary),
                )
                .child(
                    text(if s.demo_mode {
                        "Previewing server controls with sample library data"
                    } else {
                        "Manage readers, catalogue health, updates, and optional add-ons"
                    })
                    .font(ty::caption())
                    .color(p.muted),
                ),
        )
        .child(
            secondary_button(
                "admin-refresh-all",
                if s.admin.loading {
                    "Refreshing…"
                } else {
                    "Refresh"
                },
                Some(&icons::REFRESH),
                false,
                p,
                |s: &mut AppState| s.load_admin_data(true),
            )
            .h(32.0)
            .px(12.0),
        );

    let body = match s.admin.tab {
        AdminTab::Overview => overview_tab(s, p).key("admin-body-overview"),
        AdminTab::Users => users_tab(s, p).key("admin-body-users"),
        AdminTab::Books => books_tab(s, p).key("admin-body-books"),
        AdminTab::Experiments => experiments_tab(s, p).key("admin-body-experiments"),
        AdminTab::Imports => imports_tab(s, p).key("admin-body-imports"),
    };

    col()
        .key("admin-screen")
        .w_full()
        .px(page_gutter(width))
        .py(28.0)
        .gap(20.0)
        .max_w(1120.0)
        .child(header)
        .child(tab_strip)
        .child(body)
}

fn card(p: &Palette) -> El {
    col()
        .w_full()
        .padding(20.0)
        .gap(16.0)
        .radius(12.0)
        .fill(p.card_bg)
        .border(1.0, p.hairline)
}

fn badge(label: impl Into<String>, fg: Color, bg: Color) -> El {
    el().px(8.0)
        .py(3.0)
        .radius(6.0)
        .fill(bg)
        .child(text(label.into()).font(ty::meta()).color(fg))
}

// ── 1. Overview Tab ─────────────────────────────────────────────────────────

fn overview_tab(s: &AppState, p: &Palette) -> El {
    let mut out = col().w_full().gap(20.0);

    // KPI strip
    let m = s.admin.metrics.as_ref();
    let kpis = [
        (
            "Books",
            m.map_or_else(|| s.books.len().to_string(), |m| m.books.to_string()),
            m.map_or_else(
                || "In catalogue".to_owned(),
                |m| format!("{} audio tracks", m.tracks),
            ),
        ),
        (
            "Readers",
            m.map_or_else(|| s.admin.users.len().to_string(), |m| m.users.to_string()),
            m.map_or_else(
                || "Accounts".to_owned(),
                |m| format!("{} active sessions", m.active_sessions),
            ),
        ),
        (
            "Listening now",
            m.map_or_else(|| "0".into(), |m| m.listening_now.to_string()),
            m.map_or_else(
                || "Active in last 5 min".into(),
                |m| format!("{} running jobs", m.running_jobs),
            ),
        ),
        (
            "Server storage",
            m.map_or_else(
                || "—".into(),
                |m| format_bytes(m.database_bytes + m.covers_bytes),
            ),
            m.map_or_else(
                || "Database & covers".into(),
                |m| {
                    format!(
                        "{} db · {} covers",
                        format_bytes(m.database_bytes),
                        format_bytes(m.covers_bytes)
                    )
                },
            ),
        ),
    ];

    let mut kpi_row = row().w_full().gap(12.0).flex_wrap();
    for (label, value, sub) in kpis {
        kpi_row = kpi_row.child(
            col()
                .grow(1.0)
                .min_w(200.0)
                .padding(18.0)
                .gap(6.0)
                .radius(12.0)
                .fill(p.card_bg)
                .border(1.0, p.hairline)
                .child(text(label).font(ty::meta()).color(p.muted))
                .child(text(value).font(ty::stat_number()).color(p.primary))
                .child(text(sub).font(ty::caption()).color(p.secondary)),
        );
    }
    out = out.child(kpi_row);

    // Server updates card
    let upd = s.admin.update_info.as_ref();
    let current_ver = upd
        .map(|u| u.current_version.as_str())
        .or_else(|| m.map(|m| m.version.as_str()))
        .unwrap_or("—");
    let channel = upd.map(|u| u.channel.as_str()).unwrap_or("stable");

    let channel_picker = row()
        .padding(4.0)
        .gap(4.0)
        .radius(8.0)
        .fill(p.raised_bg)
        .border(1.0, p.hairline)
        .child(channel_seg("stable", "Stable", channel == "stable", p))
        .child(channel_seg("nightly", "Nightly", channel == "nightly", p));

    let mut update_card = card(p).child(
        row()
            .w_full()
            .justify_between()
            .center_y()
            .gap(12.0)
            .flex_wrap()
            .child(
                col()
                    .gap(4.0)
                    .child(
                        text("Server version & updates")
                            .font(ty::section_title())
                            .color(p.primary),
                    )
                    .child(
                        text(format!(
                            "Running v{current_ver} · {} channel{}",
                            channel,
                            m.map(|m| format!(" · {}", m.deployment_mode))
                                .unwrap_or_default()
                        ))
                        .font(ty::mono())
                        .color(p.secondary),
                    ),
            )
            .child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(channel_picker)
                    .child(secondary_button(
                        "admin-check-update",
                        "Check now",
                        Some(&icons::REFRESH),
                        false,
                        p,
                        |s: &mut AppState| s.admin_check_server_update(),
                    )),
            ),
    );

    if let Some(u) = upd
        && u.update_available
    {
        update_card = update_card.child(
            row()
                .w_full()
                .padding(14.0)
                .justify_between()
                .center_y()
                .gap(12.0)
                .flex_wrap()
                .radius(10.0)
                .fill(p.raised_bg)
                .border(1.0, p.accent.alpha(0.35))
                .child(
                    col()
                        .gap(4.0)
                        .grow(1.0)
                        .child(
                            text(format!("Server v{} is available", u.latest_version))
                                .font(ty::body_medium())
                                .color(p.primary),
                        )
                        .child(
                            text(u.notes.as_deref().unwrap_or("New release ready to install"))
                                .font(ty::caption())
                                .color(p.secondary)
                                .wrap_anywhere(),
                        ),
                )
                .child(primary_button(
                    "admin-install-update",
                    if u.can_auto_update {
                        "Install update"
                    } else {
                        "Update server"
                    },
                    Some(&icons::DOWNLOAD),
                    p,
                    |s: &mut AppState| s.admin_install_server_update(),
                )),
        );
    }
    out = out.child(update_card);

    // Library maintenance & Faststart + Backup
    let fs = s.admin.faststart.as_ref();
    let fs_summary = match fs {
        Some(f) if f.pending_files > 0 => format!(
            "{} of {} M4B/MP4 files ready · {} pending ({})",
            f.optimized_files,
            f.mp4_files,
            f.pending_files,
            format_bytes(f.pending_bytes)
        ),
        Some(f) => format!(
            "All {} M4B/MP4 files optimized for instant seeking",
            f.mp4_files
        ),
        None => "Check whether M4B files can seek without buffering".into(),
    };

    let mut maint_card = card(p)
        .child(
            text("Library maintenance")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(16.0)
                .flex_wrap()
                .pb(12.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], p.hairline)
                .child(
                    col()
                        .gap(4.0)
                        .child(text("Library folder").font(ty::body_medium()).color(p.primary))
                        .child(
                            text(
                                m.map(|m| m.library_root.as_str())
                                    .unwrap_or("Configured audiobook directory"),
                            )
                            .font(ty::mono())
                            .color(p.muted),
                        ),
                )
                .child(secondary_button(
                    "admin-rescan-btn",
                    if s.rescanning {
                        "Rescanning…"
                    } else {
                        "Rescan library"
                    },
                    Some(&icons::REFRESH),
                    false,
                    p,
                    |s: &mut AppState| s.rescan_library(),
                )),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(16.0)
                .flex_wrap()
                .pb(12.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], p.hairline)
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("Faststart MP4 optimization")
                                .font(ty::body_medium())
                                .color(p.primary),
                        )
                        .child(text(fs_summary).font(ty::caption()).color(p.secondary)),
                )
                .child(secondary_button(
                    "admin-faststart-btn",
                    if fs.is_some_and(|f| f.active_job_id.is_some()) {
                        "Optimizing…"
                    } else {
                        "Optimize pending files"
                    },
                    Some(&icons::CHECK),
                    false,
                    p,
                    |s: &mut AppState| s.admin_run_faststart(),
                )),
        )
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(16.0)
                .flex_wrap()
                .child(
                    col()
                        .gap(4.0)
                        .child(text("Server backup").font(ty::body_medium()).color(p.primary))
                        .child(
                            text("Exports users, listening progress, clips, and metadata overrides to ~/Downloads")
                                .font(ty::caption())
                                .color(p.secondary),
                        ),
                )
                .child(secondary_button(
                    "admin-backup-btn",
                    "Export backup archive",
                    Some(&icons::DOWNLOAD),
                    false,
                    p,
                    |s: &mut AppState| s.admin_export_backup(),
                )),
        );

    if let Some(f) = fs
        && !f.books.is_empty()
    {
        let names = f
            .books
            .iter()
            .take(4)
            .map(|b| format!("{} ({})", b.title, format_bytes(b.pending_bytes)))
            .collect::<Vec<_>>()
            .join(" · ");
        maint_card = maint_card.child(
            text(format!("Pending faststart: {names}"))
                .font(ty::meta())
                .color(p.muted)
                .wrap_anywhere(),
        );
    }

    // Verified library folder move card
    let mig = s.admin.library_migration.as_ref();
    let mig_status = match mig.map(|m| m.state.as_str()) {
        Some("moving") => format!(
            "Moving library to {}…",
            mig.and_then(|m| m.destination.as_deref())
                .unwrap_or("destination")
        ),
        Some("complete") => format!(
            "Relocated to {}",
            mig.and_then(|m| m.destination.as_deref())
                .unwrap_or("new folder")
        ),
        Some("failed") => mig
            .and_then(|m| m.message.clone())
            .unwrap_or_else(|| "Previous move failed".into()),
        _ => "Relocate your audiobook folder with full byte-for-byte verification before switching"
            .into(),
    };
    let mut move_card = card(p)
        .child(
            text("Move library folder")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(text(mig_status).font(ty::caption()).color(p.secondary))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text_input(&s.admin.migration_dest_input, ty::mono())
                        .key("admin-mig-dest")
                        .label("Destination folder")
                        .placeholder("/Volumes/NewDrive/Audiobooks", p.muted)
                        .color(p.primary)
                        .grow(1.0)
                        .min_w(260.0)
                        .h(34.0)
                        .px(12.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .on_edit(|s: &mut AppState| &mut s.admin.migration_dest_input),
                )
                .child(secondary_button(
                    "admin-mig-validate",
                    "Validate path",
                    None,
                    false,
                    p,
                    |s: &mut AppState| s.admin_validate_migration(),
                ))
                .children(s.admin.migration_validated.is_some().then(|| {
                    primary_button(
                        "admin-mig-start",
                        "Move library",
                        Some(&icons::CHECK),
                        p,
                        |s: &mut AppState| s.admin_start_migration(),
                    )
                })),
        );
    if let Some(m) = mig
        && m.state == "moving"
        && let (Some(done), Some(total)) = (m.completed_bytes, m.total_bytes)
        && total > 0
    {
        let frac = (done as f32 / total as f32).clamp(0.0, 1.0);
        move_card = move_card.child(
            el().w_full()
                .h(4.0)
                .radius(2.0)
                .fill(p.rail_bg)
                .child(el().w_frac(frac).h_full().radius(2.0).fill(p.accent)),
        );
    }

    out.child(maint_card)
        .child(tools::server_controls(s, p))
        .child(move_card)
}

fn channel_seg(id: &'static str, label: &'static str, active: bool, p: &Palette) -> El {
    el().key(format!("admin-channel-{id}"))
        .role("button")
        .label(label)
        .h(26.0)
        .px(10.0)
        .center()
        .radius(6.0)
        .fill(if active {
            p.card_bg
        } else {
            Color::TRANSPARENT
        })
        .on_press(move |s: &mut AppState| s.admin_set_update_channel(id))
        .child(
            text(label)
                .font(ty::meta())
                .color(if active { p.primary } else { p.secondary }),
        )
}

// ── 2. Users Tab ────────────────────────────────────────────────────────────

fn users_tab(s: &AppState, p: &Palette) -> El {
    let kit = p.kit();
    let create_card = card(p)
        .child(
            text("Add reader")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(
            row()
                .w_full()
                .gap(12.0)
                .center_y()
                .flex_wrap()
                .child(
                    text_input(&s.admin.new_username, ty::body())
                        .key("admin-new-user")
                        .label("Username")
                        .placeholder("Username", p.muted)
                        .color(p.primary)
                        .w(200.0)
                        .h(34.0)
                        .px(12.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .on_edit(|s: &mut AppState| &mut s.admin.new_username),
                )
                .child(
                    text_input(&s.admin.new_password, ty::body())
                        .key("admin-new-pw")
                        .label("Temporary password")
                        .placeholder("Temporary password", p.muted)
                        .color(p.primary)
                        .w(200.0)
                        .h(34.0)
                        .px(12.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .secure()
                        .on_edit(|s: &mut AppState| &mut s.admin.new_password),
                )
                .child(
                    Switch::new(s.admin.new_is_admin)
                        .label("Administrator")
                        .on_toggle(|s: &mut AppState| {
                            s.admin.new_is_admin = !s.admin.new_is_admin;
                        })
                        .build(&kit),
                )
                .child(primary_button(
                    "admin-create-user-btn",
                    "Create account",
                    Some(&icons::PLUS),
                    p,
                    |s: &mut AppState| s.admin_create_user(),
                )),
        );

    let mut list_card = card(p).child(
        row()
            .w_full()
            .justify_between()
            .center_y()
            .child(
                text(format!("Accounts ({})", s.admin.users.len()))
                    .font(ty::section_title())
                    .color(p.primary),
            )
            .child(
                text("Click role or Audible badges to update permissions")
                    .font(ty::meta())
                    .color(p.muted),
            ),
    );

    if s.admin.users.is_empty() {
        list_card = list_card.child(
            text("No user accounts loaded")
                .font(ty::caption())
                .color(p.muted),
        );
    } else {
        for u in &s.admin.users {
            let uid = u.id.clone();
            let uid_role = u.id.clone();
            let uid_lib = u.id.clone();
            let uid_pw = u.id.clone();
            let uid_del = u.id.clone();
            let next_admin = !u.is_admin;
            let next_lib = match u.libation_access.as_str() {
                "none" => "approval",
                "approval" => "direct",
                _ => "none",
            };

            let role_label = if u.is_owner {
                "Owner"
            } else if u.is_admin {
                "Admin"
            } else {
                "Reader"
            };
            let role_fg = if u.is_owner || u.is_admin {
                p.accent
            } else {
                p.secondary
            };
            let role_bg = if u.is_owner || u.is_admin {
                p.accent.alpha(0.14)
            } else {
                p.raised_bg
            };

            let access_summary = match &u.allowed_book_ids {
                None => "All books".to_owned(),
                Some(ids) => format!("{} books", ids.len()),
            };

            let initial = u
                .username
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase().to_string())
                .unwrap_or_else(|| "?".into());

            let uid_access = u.id.clone();
            let mut actions = row().gap(6.0).center_y().flex_wrap();
            if !u.is_owner {
                actions = actions
                    .child(
                        el().key(format!("user-access-{uid_access}"))
                            .role("button")
                            .label("Edit book access")
                            .px(10.0)
                            .py(5.0)
                            .radius(6.0)
                            .fill(
                                if s.admin.book_access_user_id.as_deref() == Some(uid.as_str()) {
                                    p.active_bg
                                } else {
                                    p.raised_bg
                                },
                            )
                            .border(1.0, p.hairline)
                            .hover(p.hover_bg)
                            .on_press(move |s: &mut AppState| {
                                s.open_book_access_editor(&uid_access)
                            })
                            .child(text("Book access").font(ty::meta()).color(p.secondary)),
                    )
                    .child(
                        el().key(format!("user-role-{uid_role}"))
                            .role("button")
                            .label("Toggle role")
                            .px(10.0)
                            .py(5.0)
                            .radius(6.0)
                            .fill(p.raised_bg)
                            .border(1.0, p.hairline)
                            .hover(p.hover_bg)
                            .on_press(move |s: &mut AppState| {
                                s.admin_set_user_role(&uid_role, next_admin)
                            })
                            .child(
                                text(if u.is_admin {
                                    "Make reader"
                                } else {
                                    "Make admin"
                                })
                                .font(ty::meta())
                                .color(p.secondary),
                            ),
                    )
                    .child(
                        el().key(format!("user-libation-{uid_lib}"))
                            .role("button")
                            .label("Cycle Audible access")
                            .px(10.0)
                            .py(5.0)
                            .radius(6.0)
                            .fill(p.raised_bg)
                            .border(1.0, p.hairline)
                            .hover(p.hover_bg)
                            .on_press(move |s: &mut AppState| {
                                s.admin_set_user_libation(&uid_lib, next_lib)
                            })
                            .child(
                                text(format!("Audible: {}", u.libation_access))
                                    .font(ty::meta())
                                    .color(p.secondary),
                            ),
                    );
            }
            actions = actions.child(
                el().key(format!("user-pw-btn-{uid_pw}"))
                    .role("button")
                    .label("Reset password")
                    .px(10.0)
                    .py(5.0)
                    .radius(6.0)
                    .fill(p.raised_bg)
                    .border(1.0, p.hairline)
                    .hover(p.hover_bg)
                    .on_press(move |s: &mut AppState| {
                        if s.admin.reset_pw_user_id.as_deref() == Some(uid_pw.as_str()) {
                            s.admin.reset_pw_user_id = None;
                        } else {
                            s.admin.reset_pw_user_id = Some(uid_pw.clone());
                            s.admin.reset_pw_input = rune::TextEdit::new("");
                        }
                    })
                    .child(text("Reset password").font(ty::meta()).color(p.secondary)),
            );

            if !u.is_owner {
                let confirming = s.admin.confirm_delete_user_id.as_deref() == Some(uid.as_str());
                actions = actions.child(
                    el().key(format!("user-del-{uid_del}"))
                        .role("button")
                        .label(if confirming {
                            "Confirm delete"
                        } else {
                            "Remove"
                        })
                        .px(10.0)
                        .py(5.0)
                        .radius(6.0)
                        .fill(if confirming {
                            p.negative
                        } else {
                            p.negative.alpha(0.10)
                        })
                        .on_press(move |s: &mut AppState| {
                            if s.admin.confirm_delete_user_id.as_deref() == Some(uid_del.as_str()) {
                                s.admin_delete_user(&uid_del);
                            } else {
                                s.admin.confirm_delete_user_id = Some(uid_del.clone());
                            }
                        })
                        .child(
                            text(if confirming {
                                "Confirm remove"
                            } else {
                                "Remove"
                            })
                            .font(ty::meta())
                            .color(if confirming {
                                p.accent_ink
                            } else {
                                p.negative
                            }),
                        ),
                );
            }

            let mut user_row = col()
                .w_full()
                .py(12.0)
                .gap(10.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .gap(12.0)
                        .flex_wrap()
                        .child(
                            row()
                                .gap(12.0)
                                .center_y()
                                .child(
                                    el().size(34.0, 34.0)
                                        .radius(17.0)
                                        .center()
                                        .fill(p.raised_bg)
                                        .border(1.0, p.hairline_strong)
                                        .child(
                                            text(initial).font(ty::body_medium()).color(p.primary),
                                        ),
                                )
                                .child(
                                    col()
                                        .gap(2.0)
                                        .child(
                                            row()
                                                .gap(8.0)
                                                .center_y()
                                                .child(
                                                    text(&u.username)
                                                        .font(ty::body_medium())
                                                        .color(p.primary),
                                                )
                                                .child(badge(role_label, role_fg, role_bg)),
                                        )
                                        .child(
                                            text(format!(
                                                "{access_summary} · {}",
                                                if u.share_progress {
                                                    "Sharing progress"
                                                } else {
                                                    "Private progress"
                                                }
                                            ))
                                            .font(ty::meta())
                                            .color(p.muted),
                                        ),
                                ),
                        )
                        .child(actions),
                );

            if s.admin.book_access_user_id.as_deref() == Some(uid.as_str()) {
                let mut chips = row().w_full().gap(6.0).flex_wrap();
                for book in &s.books {
                    let selected =
                        s.admin.book_access_all || s.admin.book_access_selected.contains(&book.id);
                    let bid = book.id.clone();
                    chips = chips.child(
                        el().key(format!("uacc-book-{}", book.id))
                            .role("button")
                            .label(book.title.clone())
                            .px(10.0)
                            .py(5.0)
                            .radius(6.0)
                            .fill(if selected {
                                p.accent.alpha(0.16)
                            } else {
                                p.card_bg
                            })
                            .border(1.0, if selected { p.accent } else { p.hairline })
                            .on_press(move |s: &mut AppState| {
                                if s.admin.book_access_all {
                                    s.admin.book_access_all = false;
                                    s.admin.book_access_selected = s
                                        .books
                                        .iter()
                                        .filter(|b| b.id != bid)
                                        .map(|b| b.id.clone())
                                        .collect();
                                } else {
                                    s.toggle_book_access_id(&bid);
                                }
                            })
                            .child(text(&book.title).font(ty::meta()).color(if selected {
                                p.primary
                            } else {
                                p.muted
                            })),
                    );
                }
                user_row = user_row.child(
                    el().w_full().pl(46.0).child(
                        col()
                            .w_full()
                            .padding(14.0)
                            .gap(12.0)
                            .radius(10.0)
                            .fill(p.raised_bg)
                            .border(1.0, p.hairline)
                            .child(
                                row()
                                    .w_full()
                                    .justify_between()
                                    .center_y()
                                    .child(
                                        Switch::new(s.admin.book_access_all)
                                            .label("Access to entire library")
                                            .on_toggle(|s: &mut AppState| {
                                                s.admin.book_access_all = !s.admin.book_access_all;
                                            })
                                            .build(&kit),
                                    )
                                    .child(primary_button(
                                        "admin-save-book-access",
                                        "Save access",
                                        Some(&icons::CHECK),
                                        p,
                                        |s: &mut AppState| s.save_book_access(),
                                    )),
                            )
                            .child(chips),
                    ),
                );
            }

            if s.admin.reset_pw_user_id.as_deref() == Some(uid.as_str()) {
                let target_id = uid.clone();
                user_row = user_row.child(
                    row()
                        .w_full()
                        .pl(46.0)
                        .gap(8.0)
                        .center_y()
                        .child(
                            text_input(&s.admin.reset_pw_input, ty::caption())
                                .key("admin-reset-pw-field")
                                .label("New password")
                                .placeholder("New password", p.muted)
                                .color(p.primary)
                                .w(220.0)
                                .h(32.0)
                                .px(10.0)
                                .py(6.0)
                                .radius(8.0)
                                .fill(p.input_bg)
                                .border(1.0, p.hairline_strong)
                                .secure()
                                .on_edit(|s: &mut AppState| &mut s.admin.reset_pw_input),
                        )
                        .child(primary_button(
                            "admin-reset-pw-save",
                            "Save password",
                            None,
                            p,
                            move |s: &mut AppState| s.admin_reset_user_password(&target_id),
                        )),
                );
            }

            list_card = list_card.child(user_row);
        }
    }

    let mut out = col().w_full().gap(20.0).child(create_card).child(list_card);
    if s.user.as_ref().is_some_and(|u| u.is_owner) {
        let mut roles = card(p).child(
            text("Owner access and Audible approvals")
                .font(ty::section_title())
                .color(p.primary),
        );
        for user in s
            .admin
            .users
            .iter()
            .filter(|u| u.is_admin && s.user.as_ref().is_none_or(|me| me.id != u.id))
        {
            roles = roles.child(tools::permissions(s, p, user));
        }
        out = out.child(roles);
    }
    out
}

// ── 3. Books & Sync Tab ─────────────────────────────────────────────────────

fn books_tab(s: &AppState, p: &Palette) -> El {
    let q = s.admin.book_filter.text.trim().to_lowercase();
    let filtered: Vec<_> = s
        .books
        .iter()
        .filter(|b| {
            q.is_empty()
                || b.title.to_lowercase().contains(&q)
                || b.author
                    .as_deref()
                    .is_some_and(|a| a.to_lowercase().contains(&q))
        })
        .collect();

    let mut books_card = card(p).child(
        row()
            .w_full()
            .justify_between()
            .center_y()
            .gap(12.0)
            .flex_wrap()
            .child(
                text(format!("Catalogue ({} books)", filtered.len()))
                    .font(ty::section_title())
                    .color(p.primary),
            )
            .child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(
                        text_input(&s.admin.book_filter, ty::caption())
                            .key("admin-book-filter")
                            .label("Filter books")
                            .placeholder("Filter by title or author…", p.muted)
                            .color(p.primary)
                            .w(220.0)
                            .h(32.0)
                            .px(12.0)
                            .py(6.0)
                            .radius(8.0)
                            .fill(p.input_bg)
                            .border(1.0, p.hairline_strong)
                            .on_edit(|s: &mut AppState| &mut s.admin.book_filter),
                    )
                    .child(
                        primary_button(
                            "admin-upload-book",
                            if s.admin.uploading {
                                "Uploading…"
                            } else {
                                "Upload audiobook"
                            },
                            Some(&icons::PLUS),
                            p,
                            |_| {},
                        )
                        .h(32.0)
                        .px(12.0)
                        .on_press_tx(|s: &mut AppState, tx| s.pick_and_upload_audiobook(tx)),
                    ),
            ),
    );

    if let Some(progress) = &s.admin.tools.upload_progress {
        books_card = books_card.child(text(progress).font(ty::caption()).color(p.primary));
    }
    for book in filtered {
        let id_edit = book.id.clone();
        let id_sync = book.id.clone();
        let id_report = book.id.clone();
        let has_ebook = book.reading_file.is_some();
        let grade_badge = match book.sync_file.as_ref().and_then(|sf| sf.quality.as_ref()) {
            Some(q) => {
                let (fg, bg) = match q.grade.as_str() {
                    "good" => (p.positive, p.positive.alpha(0.14)),
                    "review" => (p.accent, p.accent.alpha(0.14)),
                    _ => (p.negative, p.negative.alpha(0.14)),
                };
                badge(format!("Sync: {}", q.grade), fg, bg)
            }
            None if book.sync_file.is_some() => badge("Synced", p.positive, p.positive.alpha(0.14)),
            None if has_ebook => badge("Ebook ready", p.secondary, p.raised_bg),
            None => badge("Audio only", p.muted, p.raised_bg),
        };

        let mut row_actions = row().gap(6.0).center_y().flex_wrap().child(
            secondary_button(
                format!("admin-meta-{}", book.id),
                "Edit metadata",
                Some(&icons::EDIT),
                false,
                p,
                move |s: &mut AppState| s.open_metadata_editor(&id_edit),
            )
            .h(28.0)
            .px(10.0),
        );
        row_actions = row_actions.child(tools::book_button(s, p, &book.id));
        if book.sync_file.is_some() {
            row_actions = row_actions.child(
                secondary_button(
                    format!("admin-report-{}", book.id),
                    "Sync report",
                    None,
                    s.admin
                        .active_sync_report
                        .as_ref()
                        .is_some_and(|(bid, _)| bid == &book.id),
                    p,
                    move |s: &mut AppState| s.admin_load_sync_report(&id_report),
                )
                .h(28.0)
                .px(10.0),
            );
        }
        if has_ebook {
            row_actions = row_actions.child(
                secondary_button(
                    format!("admin-gensync-{}", book.id),
                    if book.sync_file.is_some() {
                        "Re-sync"
                    } else {
                        "Generate sync"
                    },
                    None,
                    false,
                    p,
                    move |s: &mut AppState| s.admin_generate_sync(&id_sync),
                )
                .h(28.0)
                .px(10.0),
            );
        } else {
            let id_epub = book.id.clone();
            row_actions = row_actions.child(
                secondary_button(
                    format!("admin-epub-{}", book.id),
                    "Pair EPUB",
                    Some(&icons::BOOK_OPEN),
                    false,
                    p,
                    |_| {},
                )
                .h(28.0)
                .px(10.0)
                .on_press_tx(move |s: &mut AppState, tx| {
                    s.pick_and_upload_ebook(id_epub.clone(), tx)
                }),
            );
        }

        let mut item = col()
            .w_full()
            .py(12.0)
            .gap(10.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .center_y()
                    .gap(12.0)
                    .flex_wrap()
                    .child(
                        row()
                            .gap(12.0)
                            .center_y()
                            .grow(1.0)
                            .min_w(260.0)
                            .child(cover_art(book, &s.covers, 38.0, 6.0))
                            .child(
                                col()
                                    .gap(2.0)
                                    .grow(1.0)
                                    .shrink()
                                    .child(
                                        row()
                                            .gap(8.0)
                                            .center_y()
                                            .flex_wrap()
                                            .child(
                                                text(&book.title)
                                                    .font(ty::body_medium())
                                                    .color(p.primary),
                                            )
                                            .child(grade_badge),
                                    )
                                    .child(
                                        text(format!(
                                            "{} · {} · {} {}",
                                            book.author.as_deref().unwrap_or("Unknown author"),
                                            format_duration_human(book.total_duration()),
                                            book.tracks.len(),
                                            if book.tracks.len() == 1 {
                                                "track"
                                            } else {
                                                "tracks"
                                            }
                                        ))
                                        .font(ty::meta())
                                        .color(p.muted),
                                    ),
                            ),
                    )
                    .child(row_actions),
            );

        // Inline sync quality report breakdown if expanded for this book
        if let Some((bid, report)) = &s.admin.active_sync_report
            && bid == &book.id
        {
            let mut rep_box = col()
                .w_full()
                .padding(14.0)
                .gap(8.0)
                .radius(10.0)
                .fill(p.raised_bg)
                .border(1.0, p.hairline)
                .child(
                    row()
                        .w_full()
                        .justify_between()
                        .child(
                            text(format!(
                                "Chapter sync report ({} · {} chapters)",
                                report.graded,
                                report.chapters.len()
                            ))
                            .font(ty::caption())
                            .color(p.primary),
                        )
                        .child(
                            el().key("admin-close-report")
                                .role("button")
                                .label("Close report")
                                .on_press(|s: &mut AppState| s.admin.active_sync_report = None)
                                .child(text("Dismiss").font(ty::meta()).color(p.muted)),
                        ),
                );
            for ch in &report.chapters {
                let g = ch.grade.as_deref().unwrap_or(ch.status.as_str());
                let g_color = match g {
                    "good" => p.positive,
                    "review" => p.accent,
                    "failed" | "poor" => p.negative,
                    _ => p.muted,
                };
                let cov = ch
                    .coverage
                    .map(|c| format!("{:.1}% matched", c * 100.0))
                    .unwrap_or_else(|| ch.status.clone());
                rep_box = rep_box.child(
                    row()
                        .w_full()
                        .justify_between()
                        .center_y()
                        .gap(12.0)
                        .child(
                            text(format!("{}. {}", ch.index + 1, ch.label))
                                .font(ty::caption())
                                .color(p.secondary)
                                .truncate()
                                .grow(1.0),
                        )
                        .child(text(cov).font(ty::mono()).color(p.muted))
                        .child(badge(g, g_color, g_color.alpha(0.14)))
                        .child(tools::retry(s, p, bid, ch.index)),
                );
            }
            item = item.child(el().w_full().pl(50.0).child(rep_box));
        }

        if s.admin.tools.book.as_deref() == Some(&book.id) {
            item = item.child(tools::book_controls(s, p, book));
        }
        books_card = books_card.child(item);
    }

    // Works & Editions linker card
    let mut works_card = card(p)
        .child(
            text("Works & edition matching")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(
            text("Link alternate editions of the same audiobook so progress and notes travel between them")
                .font(ty::caption())
                .color(p.muted),
        );

    if s.admin.works.suggestions.is_empty() {
        works_card = works_card.child(
            text("No pending edition suggestions")
                .font(ty::caption())
                .color(p.secondary),
        );
    } else {
        for sug in &s.admin.works.suggestions {
            let b1 = sug.book_id.clone();
            let w1 = sug.work_id.clone();
            let b2 = sug.book_id.clone();
            let w2 = sug.work_id.clone();
            works_card = works_card.child(
                row()
                    .w_full()
                    .padding(12.0)
                    .justify_between()
                    .center_y()
                    .gap(12.0)
                    .flex_wrap()
                    .radius(10.0)
                    .fill(p.raised_bg)
                    .border(1.0, p.hairline)
                    .child(
                        col()
                            .gap(2.0)
                            .grow(1.0)
                            .child(
                                text(format!("{} ↔ {}", sug.book_title, sug.work_title))
                                    .font(ty::body_medium())
                                    .color(p.primary),
                            )
                            .child(text(&sug.reason).font(ty::meta()).color(p.muted)),
                    )
                    .child(
                        row()
                            .gap(6.0)
                            .child(primary_button(
                                format!("work-link-{}", sug.book_id),
                                "Link editions",
                                None,
                                p,
                                move |s: &mut AppState| s.admin_link_work(&b1, &w1),
                            ))
                            .child(secondary_button(
                                format!("work-reject-{}", sug.book_id),
                                "Dismiss",
                                None,
                                false,
                                p,
                                move |s: &mut AppState| s.admin_reject_work(&b2, &w2),
                            )),
                    ),
            );
        }
    }

    col().w_full().gap(20.0).child(books_card).child(works_card)
}

// ── 4. Experiments Tab ──────────────────────────────────────────────────────

fn experiments_tab(s: &AppState, p: &Palette) -> El {
    let kit = p.kit();
    let mut out = col().w_full().gap(20.0);

    // 1. Follow-along sync add-on + GPU + Nightly sweep + Sync jobs queue
    let addon = s.admin.sync_addon.as_ref();
    let gpu = s.admin.recognition_gpu.as_ref();
    let sweep = s.admin.sync_sweep.as_ref();

    let mut sync_card = card(p)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(12.0)
                .flex_wrap()
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("Follow-along sync add-on")
                                .font(ty::section_title())
                                .color(p.primary),
                        )
                        .child(
                            text(match addon {
                                Some(a) if a.installed => format!(
                                    "Installed v{} · generates word & sentence timing maps for EPUB companions",
                                    a.installed_version.as_deref().unwrap_or("local")
                                ),
                                _ => "Optional add-on for aligning audiobooks with EPUB companions".into(),
                            })
                            .font(ty::caption())
                            .color(p.secondary),
                        ),
                )
                .child(
                    Switch::new(addon.is_some_and(|a| a.enabled))
                        .label("Enabled")
                        .on_toggle(|s: &mut AppState| {
                            let next = !s.admin.sync_addon.as_ref().is_some_and(|a| a.enabled);
                            s.admin_toggle_sync_addon(next);
                        })
                        .build(&kit),
                ),
        );

    if let Some(g) = gpu
        && g.supported
    {
        sync_card = sync_card.child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .pt(12.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                .child(
                    col()
                        .gap(2.0)
                        .child(
                            text("GPU speech recognition")
                                .font(ty::body_medium())
                                .color(p.primary),
                        )
                        .child(
                            text("Use Metal or CUDA hardware acceleration during alignment")
                                .font(ty::meta())
                                .color(p.muted),
                        ),
                )
                .child(
                    Switch::new(g.enabled)
                        .label("Use GPU")
                        .on_toggle(|s: &mut AppState| {
                            let next = !s.admin.recognition_gpu.as_ref().is_some_and(|g| g.enabled);
                            s.admin_toggle_gpu(next);
                        })
                        .build(&kit),
                ),
        );
    }

    // Cloud speech recognition (OpenAI Whisper)
    let cloud_on = s
        .admin
        .cloud_recognition
        .as_ref()
        .is_some_and(|c| c.enabled);
    sync_card = sync_card.child(
        col()
            .w_full()
            .pt(12.0)
            .gap(10.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
            .child(
                row()
                    .w_full()
                    .justify_between()
                    .center_y()
                    .child(
                        col()
                            .gap(2.0)
                            .child(
                                text("Cloud speech recognition (OpenAI Whisper)")
                                    .font(ty::body_medium())
                                    .color(p.primary),
                            )
                            .child(
                                text(if cloud_on {
                                    "Active · recognition windows transcribe via OpenAI instead of local whisper"
                                } else {
                                    "Optional · sends short audio windows to OpenAI for faster alignment"
                                })
                                .font(ty::meta())
                                .color(p.muted),
                            ),
                    )
                    .children(cloud_on.then(|| {
                        secondary_button(
                            "admin-cloud-disable",
                            "Use on-device",
                            None,
                            false,
                            p,
                            |s: &mut AppState| s.admin_disable_cloud_recognition(),
                        )
                    })),
            )
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .center_y()
                    .flex_wrap()
                    .child(
                        text_input(&s.admin.cloud_api_key_input, ty::caption())
                            .key("admin-cloud-key")
                            .label("OpenAI API key")
                            .placeholder("sk-… (OpenAI API key)", p.muted)
                            .color(p.primary)
                            .w(230.0)
                            .h(32.0)
                            .px(10.0)
                            .py(6.0)
                            .radius(8.0)
                            .fill(p.input_bg)
                            .border(1.0, p.hairline_strong)
                            .secure()
                            .on_edit(|s: &mut AppState| &mut s.admin.cloud_api_key_input),
                    )
                    .child(
                        Switch::new(s.admin.cloud_ack_privacy)
                            .label("Allow sending audio windows to OpenAI")
                            .on_toggle(|s: &mut AppState| {
                                s.admin.cloud_ack_privacy = !s.admin.cloud_ack_privacy;
                            })
                            .build(&kit),
                    )
                    .child(secondary_button(
                        "admin-cloud-save",
                        "Save key",
                        Some(&icons::CHECK),
                        false,
                        p,
                        |s: &mut AppState| s.admin_save_cloud_recognition(),
                    )),
            ),
    );

    if let Some(sw) = sweep {
        sync_card = sync_card.child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(12.0)
                .flex_wrap()
                .pt(12.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                .child(
                    col()
                        .gap(2.0)
                        .child(
                            text("Nightly library sync sweep")
                                .font(ty::body_medium())
                                .color(p.primary),
                        )
                        .child(
                            text(format!(
                                "{} books/night at {} ({}) · {} pending of {} eligible",
                                sw.books_per_night,
                                if sw.local_time.is_empty() {
                                    "02:00"
                                } else {
                                    &sw.local_time
                                },
                                if sw.time_zone.is_empty() {
                                    "Local"
                                } else {
                                    &sw.time_zone
                                },
                                sw.pending_count,
                                sw.eligible_count
                            ))
                            .font(ty::caption())
                            .color(p.secondary),
                        ),
                )
                .child(
                    row()
                        .gap(10.0)
                        .center_y()
                        .child(
                            Switch::new(sw.enabled)
                                .label("Scheduled")
                                .on_toggle(|s: &mut AppState| {
                                    let next =
                                        !s.admin.sync_sweep.as_ref().is_some_and(|x| x.enabled);
                                    s.admin_toggle_sync_sweep(next);
                                })
                                .build(&kit),
                        )
                        .child(secondary_button(
                            "admin-run-sweep",
                            "Run sweep now",
                            None,
                            false,
                            p,
                            |s: &mut AppState| s.admin_run_sweep_now(),
                        )),
                ),
        );
    }

    // Active & queued sync jobs
    if !s.admin.jobs.is_empty() {
        let mut jobs_col = col()
            .w_full()
            .pt(12.0)
            .gap(8.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
            .child(
                text(format!("Background jobs ({})", s.admin.jobs.len()))
                    .font(ty::meta())
                    .color(p.muted),
            );
        for job in &s.admin.jobs {
            let book_label = job
                .target_id
                .as_deref()
                .and_then(|id| s.book_by_id(id).map(|b| b.title.as_str()))
                .or(job.target_id.as_deref())
                .unwrap_or(&job.kind);
            let frac = job
                .progress
                .as_ref()
                .and_then(|pr| pr.fraction)
                .unwrap_or(0.0) as f32;
            let step_text = job
                .progress
                .as_ref()
                .map(|pr| format!("{} · {}", job.status, pr.step))
                .unwrap_or_else(|| format!("{} · waiting for worker", job.status));

            let jid_pause = job.id.clone();
            let jid_dismiss = job.id.clone();
            let is_running = job.status == "running";

            jobs_col = jobs_col.child(
                col()
                    .w_full()
                    .padding(12.0)
                    .gap(8.0)
                    .radius(10.0)
                    .fill(p.raised_bg)
                    .border(1.0, p.hairline)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .center_y()
                            .gap(10.0)
                            .child(
                                col()
                                    .gap(2.0)
                                    .child(
                                        text(book_label).font(ty::body_medium()).color(p.primary),
                                    )
                                    .child(text(step_text).font(ty::meta()).color(p.secondary)),
                            )
                            .child(
                                row()
                                    .gap(6.0)
                                    .child(secondary_button(
                                        format!("job-ctrl-{}", job.id),
                                        if is_running { "Pause" } else { "Resume" },
                                        None,
                                        false,
                                        p,
                                        move |s: &mut AppState| {
                                            s.admin_control_job(
                                                &jid_pause,
                                                if is_running { "pause" } else { "resume" },
                                            )
                                        },
                                    ))
                                    .child(secondary_button(
                                        format!("job-del-{}", job.id),
                                        "Dismiss",
                                        None,
                                        false,
                                        p,
                                        move |s: &mut AppState| s.admin_dismiss_job(&jid_dismiss),
                                    )),
                            ),
                    )
                    .child(
                        el().w_full().h(3.0).radius(2.0).fill(p.rail_bg).child(
                            el().w_frac(frac.clamp(0.0, 1.0))
                                .h_full()
                                .radius(2.0)
                                .fill(p.accent),
                        ),
                    ),
            );
        }
        sync_card = sync_card.child(jobs_col);
    }
    out = out.child(sync_card).child(tools::schedules(s, p));

    // 2. AI Assistants + Book Gifts row
    let agent_on = s.admin.agent_access.as_ref().is_some_and(|a| a.enabled);
    let agent_sub = s.admin.agent_access.as_ref().map_or_else(
        || "Let readers connect Claude or ChatGPT via read-only MCP tokens".into(),
        |a| {
            format!(
                "{} connected assistants across {} listeners",
                a.assistants, a.listeners
            )
        },
    );
    let gifts_on = s.admin.book_gifts.as_ref().is_some_and(|g| g.enabled);
    let gifts_sub = match s.admin.book_gifts.as_ref() {
        Some(g) if g.configured => "Relay broker configured · ready to send gifts",
        Some(_) => "Turn on to configure a book gift relay broker",
        None => "Allow sharing temporary direct-stream gift links",
    };

    out = out.child(
        row()
            .w_full()
            .gap(16.0)
            .flex_wrap()
            .child(
                col()
                    .grow(1.0)
                    .min_w(320.0)
                    .padding(20.0)
                    .gap(12.0)
                    .radius(12.0)
                    .fill(p.card_bg)
                    .border(1.0, p.hairline)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .center_y()
                            .child(
                                text("AI assistants (MCP)")
                                    .font(ty::section_title())
                                    .color(p.primary),
                            )
                            .child(
                                Switch::new(agent_on)
                                    .label("Enabled")
                                    .on_toggle(|s: &mut AppState| {
                                        let next = !s
                                            .admin
                                            .agent_access
                                            .as_ref()
                                            .is_some_and(|a| a.enabled);
                                        s.admin_toggle_agent_access(next);
                                    })
                                    .build(&kit),
                            ),
                    )
                    .child(text(agent_sub).font(ty::caption()).color(p.secondary)),
            )
            .child(
                col()
                    .grow(1.0)
                    .min_w(320.0)
                    .padding(20.0)
                    .gap(12.0)
                    .radius(12.0)
                    .fill(p.card_bg)
                    .border(1.0, p.hairline)
                    .child(
                        row()
                            .w_full()
                            .justify_between()
                            .center_y()
                            .child(
                                text("Book gifts")
                                    .font(ty::section_title())
                                    .color(p.primary),
                            )
                            .child(
                                Switch::new(gifts_on)
                                    .label("Enabled")
                                    .on_toggle(|s: &mut AppState| {
                                        let next =
                                            !s.admin.book_gifts.as_ref().is_some_and(|g| g.enabled);
                                        s.admin_toggle_book_gifts(next);
                                    })
                                    .build(&kit),
                            ),
                    )
                    .child(text(gifts_sub).font(ty::caption()).color(p.secondary))
                    .child(
                        col()
                            .w_full()
                            .pt(8.0)
                            .gap(8.0)
                            .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                            .child(
                                row()
                                    .w_full()
                                    .gap(8.0)
                                    .flex_wrap()
                                    .child(
                                        text_input(&s.admin.gift_broker_input, ty::caption())
                                            .key("admin-gift-broker")
                                            .label("Broker origin")
                                            .placeholder("https://gifts.example.com", p.muted)
                                            .color(p.primary)
                                            .grow(1.0)
                                            .min_w(180.0)
                                            .h(32.0)
                                            .px(10.0)
                                            .py(6.0)
                                            .radius(8.0)
                                            .fill(p.input_bg)
                                            .border(1.0, p.hairline_strong)
                                            .on_edit(|s: &mut AppState| {
                                                &mut s.admin.gift_broker_input
                                            }),
                                    )
                                    .child(
                                        text_input(&s.admin.gift_secret_input, ty::caption())
                                            .key("admin-gift-secret")
                                            .label("Owner secret")
                                            .placeholder("Broker secret (32+ chars)", p.muted)
                                            .color(p.primary)
                                            .w(170.0)
                                            .h(32.0)
                                            .px(10.0)
                                            .py(6.0)
                                            .radius(8.0)
                                            .fill(p.input_bg)
                                            .border(1.0, p.hairline_strong)
                                            .secure()
                                            .on_edit(|s: &mut AppState| {
                                                &mut s.admin.gift_secret_input
                                            }),
                                    ),
                            )
                            .child(
                                row()
                                    .w_full()
                                    .justify_between()
                                    .center_y()
                                    .child(
                                        Switch::new(s.admin.gift_allow_readers)
                                            .label("Allow readers to send gifts")
                                            .on_toggle(|s: &mut AppState| {
                                                s.admin.gift_allow_readers =
                                                    !s.admin.gift_allow_readers;
                                            })
                                            .build(&kit),
                                    )
                                    .child(secondary_button(
                                        "admin-gift-save",
                                        "Save relay",
                                        None,
                                        false,
                                        p,
                                        |s: &mut AppState| s.admin_save_gift_config(),
                                    )),
                            ),
                    ),
            ),
    );

    // 3. Chapter Notes LLM provider card
    let cn_on = s.admin.chapter_notes.as_ref().is_some_and(|c| c.enabled);
    let cn_card = card(p)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("Chapter notes")
                                .font(ty::section_title())
                                .color(p.primary),
                        )
                        .child(
                            text(
                                "Spoiler-safe per-chapter recaps written by your configured model",
                            )
                            .font(ty::caption())
                            .color(p.secondary),
                        ),
                )
                .child(
                    Switch::new(cn_on)
                        .label("Enabled")
                        .on_toggle(|s: &mut AppState| {
                            let next = !s.admin.chapter_notes.as_ref().is_some_and(|c| c.enabled);
                            s.admin_toggle_chapter_notes(next);
                        })
                        .build(&kit),
                ),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .flex_wrap()
                .center_y()
                .child(
                    row()
                        .padding(4.0)
                        .gap(4.0)
                        .radius(8.0)
                        .fill(p.raised_bg)
                        .border(1.0, p.hairline)
                        .child(provider_seg(
                            "anthropic",
                            "Anthropic",
                            s.admin.notes_provider_kind == "anthropic",
                            p,
                        ))
                        .child(provider_seg(
                            "openai",
                            "OpenAI-compatible",
                            s.admin.notes_provider_kind == "openai",
                            p,
                        )),
                )
                .child(
                    text_input(&s.admin.notes_model_input, ty::caption())
                        .key("admin-notes-model")
                        .label("Model ID")
                        .placeholder("Model ID", p.muted)
                        .color(p.primary)
                        .w(210.0)
                        .h(34.0)
                        .px(10.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .on_edit(|s: &mut AppState| &mut s.admin.notes_model_input),
                )
                .child(
                    text_input(&s.admin.notes_api_key_input, ty::caption())
                        .key("admin-notes-key")
                        .label("API key")
                        .placeholder("API key (leave blank to keep)", p.muted)
                        .color(p.primary)
                        .w(200.0)
                        .h(34.0)
                        .px(10.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .secure()
                        .on_edit(|s: &mut AppState| &mut s.admin.notes_api_key_input),
                )
                .child(secondary_button(
                    "admin-save-provider",
                    "Save provider",
                    Some(&icons::CHECK),
                    false,
                    p,
                    |s: &mut AppState| s.admin_save_notes_provider(),
                )),
        );

    out.child(cn_card)
}

fn provider_seg(id: &'static str, label: &'static str, active: bool, p: &Palette) -> El {
    el().key(format!("notes-prov-{id}"))
        .role("button")
        .label(label)
        .h(26.0)
        .px(10.0)
        .center()
        .radius(6.0)
        .fill(if active {
            p.card_bg
        } else {
            Color::TRANSPARENT
        })
        .on_press(move |s: &mut AppState| s.admin.notes_provider_kind = id.to_owned())
        .child(
            text(label)
                .font(ty::meta())
                .color(if active { p.primary } else { p.secondary }),
        )
}

// ── 5. Imports Tab (Libation / Audible & Libro.fm) ──────────────────────────

fn imports_tab(s: &AppState, p: &Palette) -> El {
    let mut out = col().w_full().gap(20.0);

    // Audible / Libation card
    let lib = s.admin.libation.as_ref();
    let mut libation_card = card(p).child(
        row()
            .w_full()
            .justify_between()
            .center_y()
            .gap(12.0)
            .flex_wrap()
            .child(
                col()
                    .gap(4.0)
                    .child(
                        text("Audible via Libation")
                            .font(ty::section_title())
                            .color(p.primary),
                    )
                    .child(
                        text(match lib {
                            Some(l) if l.enabled => {
                                let n = l.accounts.len();
                                format!(
                                    "{n} connected {}",
                                    if n == 1 { "account" } else { "accounts" }
                                )
                            }
                            _ => "Libation CLI is not configured on this server".into(),
                        })
                        .font(ty::caption())
                        .color(p.secondary),
                    ),
            )
            .child(secondary_button(
                "admin-libation-sync",
                "Sync Audible catalogue",
                Some(&icons::REFRESH),
                false,
                p,
                |s: &mut AppState| s.admin_sync_libation(),
            )),
    );

    if let Some(l) = lib {
        for acc in &l.accounts {
            libation_card = libation_card.child(
                row()
                    .w_full()
                    .padding(12.0)
                    .justify_between()
                    .center_y()
                    .radius(10.0)
                    .fill(p.raised_bg)
                    .border(1.0, p.hairline)
                    .child(
                        col()
                            .gap(2.0)
                            .child(
                                text(acc.name.as_deref().unwrap_or(&acc.account_id))
                                    .font(ty::body_medium())
                                    .color(p.primary),
                            )
                            .child(
                                text(format!(
                                    "{} · locale {} · last refresh {}",
                                    acc.account_id,
                                    acc.locale,
                                    acc.last_successful_refresh.as_deref().unwrap_or("never")
                                ))
                                .font(ty::meta())
                                .color(p.muted),
                            ),
                    )
                    .child(badge(
                        &acc.connection_state,
                        if acc.authenticated {
                            p.positive
                        } else {
                            p.negative
                        },
                        if acc.authenticated {
                            p.positive.alpha(0.14)
                        } else {
                            p.negative.alpha(0.14)
                        },
                    )),
            );
        }
    }

    // Download requests queue
    let pending: Vec<_> = s
        .admin
        .libation_requests
        .iter()
        .filter(|r| r.status == "pending")
        .collect();
    if !pending.is_empty() {
        let mut req_col = col()
            .w_full()
            .pt(12.0)
            .gap(8.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
            .child(
                text(format!("Reader download requests ({})", pending.len()))
                    .font(ty::meta())
                    .color(p.muted),
            );
        for req in pending {
            let rid_ok = req.id.clone();
            let rid_no = req.id.clone();
            req_col = req_col.child(
                row()
                    .w_full()
                    .padding(12.0)
                    .justify_between()
                    .center_y()
                    .gap(12.0)
                    .flex_wrap()
                    .radius(10.0)
                    .fill(p.raised_bg)
                    .border(1.0, p.hairline)
                    .child(
                        col()
                            .gap(2.0)
                            .child(text(&req.title).font(ty::body_medium()).color(p.primary))
                            .child(
                                text(format!(
                                    "{} · requested by {} · {}",
                                    req.authors.as_deref().unwrap_or("Unknown author"),
                                    req.username,
                                    req.created_at
                                ))
                                .font(ty::meta())
                                .color(p.muted),
                            ),
                    )
                    .child(
                        row()
                            .gap(6.0)
                            .child(primary_button(
                                format!("req-approve-{}", req.id),
                                "Approve",
                                Some(&icons::CHECK),
                                p,
                                move |s: &mut AppState| s.admin_decide_libation_req(&rid_ok, true),
                            ))
                            .child(secondary_button(
                                format!("req-reject-{}", req.id),
                                "Decline",
                                None,
                                false,
                                p,
                                move |s: &mut AppState| s.admin_decide_libation_req(&rid_no, false),
                            )),
                    ),
            );
        }
        libation_card = libation_card.child(req_col);
    }
    out = out.child(libation_card).child(tools::audible(s, p));

    // Libro.fm watched folder card
    let libro = s.admin.libro.as_ref();
    let mut libro_card = card(p)
        .child(
            text("Libro.fm folder import")
                .font(ty::section_title())
                .color(p.primary),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .flex_wrap()
                .child(
                    text_input(&s.admin.libro_folder_input, ty::mono())
                        .key("admin-libro-folder")
                        .label("Libro.fm folder")
                        .placeholder("/path/to/Libro.fm downloads", p.muted)
                        .color(p.primary)
                        .grow(1.0)
                        .min_w(260.0)
                        .h(34.0)
                        .px(12.0)
                        .py(7.0)
                        .radius(8.0)
                        .fill(p.input_bg)
                        .border(1.0, p.hairline_strong)
                        .on_edit(|s: &mut AppState| &mut s.admin.libro_folder_input),
                )
                .child(secondary_button(
                    "admin-libro-save",
                    "Save folder",
                    None,
                    false,
                    p,
                    |s: &mut AppState| s.admin_save_libro_folder(),
                ))
                .child(primary_button(
                    "admin-libro-scan",
                    "Scan now",
                    Some(&icons::REFRESH),
                    p,
                    |s: &mut AppState| s.admin_scan_libro(),
                )),
        );

    if let Some(lb) = libro
        && !lb.items.is_empty()
    {
        for item in lb.items.iter().take(6) {
            libro_card = libro_card.child(
                row()
                    .w_full()
                    .py(8.0)
                    .justify_between()
                    .center_y()
                    .border_sides([1.0, 0.0, 0.0, 0.0], p.hairline)
                    .child(
                        col()
                            .gap(2.0)
                            .child(text(&item.name).font(ty::caption()).color(p.primary))
                            .child(text(&item.detail).font(ty::meta()).color(p.muted)),
                    )
                    .child(badge(
                        &item.status,
                        if item.status == "imported" {
                            p.positive
                        } else {
                            p.secondary
                        },
                        if item.status == "imported" {
                            p.positive.alpha(0.14)
                        } else {
                            p.raised_bg
                        },
                    )),
            );
        }
    }

    out.child(libro_card)
}
