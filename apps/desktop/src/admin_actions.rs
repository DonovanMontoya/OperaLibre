use crate::admin_api;
use crate::admin_models::{AdminUser, AgentTokenSummary, ChapterSyncReport, JobStatus, SyncReport};
use crate::admin_state::{AdminTab, MetadataEditorState};
use crate::state::{AppState, update_for_session};

impl AppState {
    pub fn set_admin_tab(&mut self, tab: AdminTab) {
        self.admin.tab = tab;
        if !self.demo_mode && !self.admin.loaded_once {
            self.load_admin_data(false);
        }
    }

    pub fn load_admin_data(&mut self, force_refresh: bool) {
        if self.demo_mode {
            if !self.admin.loaded_once || force_refresh {
                let prev_tab = self.admin.tab;
                self.admin = crate::admin_state::AdminState::demo();
                self.admin.tab = prev_tab;
            }
            return;
        }
        let is_admin = self.user.as_ref().is_some_and(|u| u.is_admin || u.is_owner);
        let is_owner = self.user.as_ref().is_some_and(|u| u.is_owner);
        if !is_admin {
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        if self.admin.loading && !force_refresh {
            return;
        }
        self.admin.loading = true;
        let _ = rune::task::spawn("operalibre admin load", move || {
            let metrics = if is_owner {
                admin_api::get_metrics(&session).ok()
            } else {
                None
            };
            let update_info = admin_api::get_update_status(&session, force_refresh).ok();
            let faststart = admin_api::get_faststart_status(&session).ok();
            let users = admin_api::list_users(&session).unwrap_or_default();
            let works = admin_api::list_works(&session).unwrap_or_default();
            let jobs = admin_api::list_jobs(&session).unwrap_or_default();
            let libation = admin_api::get_libation_status(&session).ok();
            let libation_requests = admin_api::list_libation_requests(&session).unwrap_or_default();
            let libro = admin_api::get_libro_status(&session).ok();
            let (sync_addon, gpu, cloud, sweep, agent, gifts, gift_cfg, mig, notes) = if is_owner {
                (
                    admin_api::get_sync_addon_status(&session).ok(),
                    admin_api::get_recognition_gpu(&session).ok(),
                    admin_api::get_cloud_recognition(&session).ok(),
                    admin_api::get_sync_sweep(&session).ok(),
                    admin_api::get_agent_access(&session).ok(),
                    admin_api::get_book_gifts(&session).ok(),
                    admin_api::get_gift_config(&session).ok(),
                    admin_api::get_library_migration(&session).ok(),
                    admin_api::get_chapter_notes_experiment(&session).ok(),
                )
            } else {
                (None, None, None, None, None, None, None, None, None)
            };

            update_for_session(&handle, session.clone(), move |s, _| {
                s.admin.loading = false;
                s.admin.loaded_once = true;
                if metrics.is_some() {
                    s.admin.metrics = metrics;
                }
                if update_info.is_some() {
                    s.admin.update_info = update_info;
                }
                if faststart.is_some() {
                    s.admin.faststart = faststart;
                }
                if !users.is_empty() {
                    s.admin.users = users;
                }
                s.admin.works = works;
                s.admin.jobs = jobs;
                if libation.is_some() {
                    s.admin.libation = libation;
                }
                s.admin.libation_requests = libation_requests;
                if let Some(lb) = libro {
                    if let Some(folder) = &lb.folder {
                        s.admin.libro_folder_input = rune::TextEdit::new(folder.clone());
                    }
                    s.admin.libro = Some(lb);
                }
                if sync_addon.is_some() {
                    s.admin.sync_addon = sync_addon;
                }
                if gpu.is_some() {
                    s.admin.recognition_gpu = gpu;
                }
                if cloud.is_some() {
                    s.admin.cloud_recognition = cloud;
                }
                if sweep.is_some() {
                    s.admin.sync_sweep = sweep;
                }
                if agent.is_some() {
                    s.admin.agent_access = agent;
                }
                if gifts.is_some() {
                    s.admin.book_gifts = gifts;
                }
                if let Some(cfg) = gift_cfg {
                    if let Some(origin) = &cfg.broker_origin {
                        s.admin.gift_broker_input = rune::TextEdit::new(origin.clone());
                    }
                    s.admin.gift_allow_readers = cfg.allow_readers;
                    s.admin.gift_config = Some(cfg);
                }
                if mig.is_some() {
                    s.admin.library_migration = mig;
                }
                if let Some(cn) = notes {
                    if let Some(prov) = &cn.provider {
                        s.admin.notes_provider_kind = prov.kind.clone();
                        s.admin.notes_model_input = rune::TextEdit::new(prov.model.clone());
                        s.admin.notes_base_url_input =
                            rune::TextEdit::new(prov.base_url.clone().unwrap_or_default());
                    }
                    s.admin.chapter_notes = Some(cn);
                }
            });
        });
    }

    // ── Server updates, faststart & backup ──────────────────────────────────

    pub fn admin_check_server_update(&mut self) {
        if self.demo_mode {
            self.show_toast("Checked server release channel", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre update check", move || {
            let res = admin_api::get_update_status(&session, true);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(info) => {
                    let msg = if info.update_available {
                        format!("Server v{} is available", info.latest_version)
                    } else {
                        format!("Server v{} is up to date", info.current_version)
                    };
                    s.admin.update_info = Some(info);
                    s.show_toast(msg, false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_set_update_channel(&mut self, channel: &str) {
        let ch = channel.to_owned();
        if self.demo_mode {
            if let Some(u) = &mut self.admin.update_info {
                u.channel = ch.clone();
            }
            self.show_toast(format!("Switched update channel to {ch}"), false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre update channel", move || {
            let res = admin_api::set_update_channel(&session, &ch)
                .and_then(|_| admin_api::get_update_status(&session, true));
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(info) => {
                    s.admin.update_info = Some(info);
                    s.show_toast(format!("Update channel set to {ch}"), false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_install_server_update(&mut self) {
        if self.demo_mode {
            if let Some(u) = &mut self.admin.update_info {
                u.current_version = u.latest_version.clone();
                u.update_available = false;
            }
            self.show_toast("Server updated in demo preview", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let channel = self.admin.update_info.as_ref().map(|u| u.channel.clone());
        let _ = rune::task::spawn("operalibre install update", move || {
            let res = admin_api::install_server_update(&session, channel.as_deref());
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => s.show_toast("Server update started — restarting shortly", false),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_run_faststart(&mut self) {
        if self.demo_mode {
            if let Some(f) = &mut self.admin.faststart {
                f.optimized_files = f.mp4_files;
                f.pending_files = 0;
                f.pending_bytes = 0;
                f.books.clear();
            }
            self.show_toast("All M4B files optimized for instant seeking", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre faststart", move || {
            let res = admin_api::start_faststart(&session)
                .and_then(|_| admin_api::get_faststart_status(&session));
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(fs) => {
                    s.admin.faststart = Some(fs);
                    s.show_toast("Faststart optimization started", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_export_backup(&mut self) {
        if self.demo_mode {
            self.show_toast("Backup export requires a connected server", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre backup", move || {
            let res = admin_api::download_backup_bytes(&session).and_then(|bytes| {
                let home = std::env::var_os("HOME")
                    .or_else(|| std::env::var_os("USERPROFILE"))
                    .ok_or_else(|| "Could not locate Downloads folder".to_owned())?;
                let dir = std::path::PathBuf::from(home).join("Downloads");
                let _ = std::fs::create_dir_all(&dir);
                let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
                let path = dir.join(format!("operalibre-backup-{stamp}.tar.gz"));
                std::fs::write(&path, &bytes).map_err(|e| format!("Could not save backup: {e}"))?;
                Ok(path.display().to_string())
            });
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(path) => s.show_toast(format!("Backup saved to {path}"), false),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    // ── User Management ─────────────────────────────────────────────────────

    pub fn admin_create_user(&mut self) {
        let username = self.admin.new_username.text.trim().to_owned();
        let password = self.admin.new_password.text.clone();
        let is_admin = self.admin.new_is_admin;
        if username.is_empty() || password.len() < 4 {
            self.show_toast(
                "Enter a username and password (at least 4 characters)",
                true,
            );
            return;
        }
        if self.demo_mode {
            self.admin.users.push(AdminUser {
                id: format!("u-{}", crate::api::now_unix_ms()),
                username: username.clone(),
                is_admin,
                is_owner: false,
                can_approve_libation_requests: is_admin,
                allowed_book_ids: None,
                libation_access: if is_admin { "direct" } else { "approval" }.into(),
                share_progress: true,
                announce_finishes: true,
                notify_finishes: true,
                avatar: None,
                created_at: chrono::Utc::now().to_rfc3339(),
            });
            self.admin.new_username = rune::TextEdit::new("");
            self.admin.new_password = rune::TextEdit::new("");
            self.admin.new_is_admin = false;
            self.show_toast(format!("Created account for {username}"), false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre create user", move || {
            let res = admin_api::create_user(&session, &username, &password, is_admin);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(user) => {
                    let name = user.username.clone();
                    s.admin.users.push(user);
                    s.admin.new_username = rune::TextEdit::new("");
                    s.admin.new_password = rune::TextEdit::new("");
                    s.admin.new_is_admin = false;
                    s.show_toast(format!("Created account for {name}"), false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_set_user_role(&mut self, user_id: &str, is_admin: bool) {
        if self.demo_mode {
            if let Some(u) = self.admin.users.iter_mut().find(|u| u.id == user_id) {
                u.is_admin = is_admin;
            }
            self.show_toast("Updated account role", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let uid = user_id.to_owned();
        let _ = rune::task::spawn("operalibre user role", move || {
            let res = admin_api::set_user_role(&session, &uid, is_admin);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(updated) => {
                    if let Some(slot) = s.admin.users.iter_mut().find(|u| u.id == updated.id) {
                        *slot = updated;
                    }
                    s.show_toast("Updated account role", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_set_user_libation(&mut self, user_id: &str, access: &str) {
        let acc = access.to_owned();
        if self.demo_mode {
            if let Some(u) = self.admin.users.iter_mut().find(|u| u.id == user_id) {
                u.libation_access = acc;
            }
            self.show_toast("Updated Audible download access", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let uid = user_id.to_owned();
        let _ = rune::task::spawn("operalibre user libation", move || {
            let res = admin_api::set_user_libation_access(&session, &uid, &acc);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(updated) => {
                    if let Some(slot) = s.admin.users.iter_mut().find(|u| u.id == updated.id) {
                        *slot = updated;
                    }
                    s.show_toast("Updated Audible download access", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_reset_user_password(&mut self, user_id: &str) {
        let pw = self.admin.reset_pw_input.text.clone();
        if pw.len() < 4 {
            self.show_toast("Password must be at least 4 characters", true);
            return;
        }
        if self.demo_mode {
            self.admin.reset_pw_user_id = None;
            self.admin.reset_pw_input = rune::TextEdit::new("");
            self.show_toast("Password updated", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let uid = user_id.to_owned();
        let _ = rune::task::spawn("operalibre reset pw", move || {
            let res = admin_api::reset_user_password(&session, &uid, &pw);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => {
                    s.admin.reset_pw_user_id = None;
                    s.admin.reset_pw_input = rune::TextEdit::new("");
                    s.show_toast("Password updated", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_delete_user(&mut self, user_id: &str) {
        if self.demo_mode {
            self.admin.users.retain(|u| u.id != user_id);
            self.admin.confirm_delete_user_id = None;
            self.show_toast("Account removed", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let uid = user_id.to_owned();
        let _ = rune::task::spawn("operalibre delete user", move || {
            let res = admin_api::delete_user(&session, &uid);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => {
                    s.admin.users.retain(|u| u.id != uid);
                    s.admin.confirm_delete_user_id = None;
                    s.show_toast("Account removed", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    // ── Metadata Editor, Sync Reports & Works ───────────────────────────────

    pub fn open_metadata_editor(&mut self, book_id: &str) {
        if let Some(book) = self.book_by_id(book_id) {
            self.admin.metadata_editor = MetadataEditorState::from_book(book);
            self.admin.metadata_editor_open = true;
        }
    }

    pub fn save_metadata_editor(&mut self) {
        if !self.admin.metadata_editor_open {
            return;
        }
        let patch = self.admin.metadata_editor.to_patch();
        if patch.title.is_empty() {
            self.show_toast("Title cannot be empty", true);
            return;
        }
        let book_id = self.admin.metadata_editor.book_id.clone();

        if self.demo_mode {
            if let Some(book) = self.books.iter_mut().find(|b| b.id == book_id) {
                book.title = patch.title;
                book.author = patch.author;
                book.narrator = patch.narrator;
                book.asin = patch.asin;
                book.metadata.series = patch.series;
                book.metadata.series_position = patch.series_position;
                book.metadata.genres = patch.genres;
                book.metadata.publisher = patch.publisher;
                book.metadata.published_date = patch.published_date;
                book.metadata.description = patch.description;
            }
            self.admin.metadata_editor_open = false;
            self.show_toast("Book metadata saved", false);
            return;
        }

        self.admin.metadata_editor.saving = true;
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre save metadata", move || {
            let res = admin_api::update_book_metadata(&session, &book_id, &patch);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(updated) => {
                    if let Some(slot) = s.books.iter_mut().find(|b| b.id == updated.id) {
                        *slot = updated;
                    }
                    s.admin.metadata_editor.saving = false;
                    s.admin.metadata_editor_open = false;
                    s.show_toast("Book metadata saved", false);
                }
                Err(e) => {
                    s.admin.metadata_editor.saving = false;
                    s.show_toast(e, true);
                }
            });
        });
    }

    pub fn admin_load_sync_report(&mut self, book_id: &str) {
        if self
            .admin
            .active_sync_report
            .as_ref()
            .is_some_and(|(id, _)| id == book_id)
        {
            self.admin.active_sync_report = None;
            return;
        }
        if self.demo_mode {
            let chapters = self
                .book_by_id(book_id)
                .map(|b| {
                    b.chapters
                        .iter()
                        .enumerate()
                        .take(5)
                        .map(|(i, c)| ChapterSyncReport {
                            index: i,
                            label: c.title.clone(),
                            status: "aligned".into(),
                            grade: Some(if i == 2 { "review" } else { "good" }.into()),
                            coverage: Some(if i == 2 { 0.89 } else { 0.98 }),
                            gap_share: Some(if i == 2 { 0.08 } else { 0.015 }),
                            duration_seconds: Some(2400.0),
                        })
                        .collect()
                })
                .unwrap_or_default();
            self.admin.active_sync_report = Some((
                book_id.to_owned(),
                SyncReport {
                    graded: "run".into(),
                    chapters,
                },
            ));
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let bid = book_id.to_owned();
        let _ = rune::task::spawn("operalibre sync report", move || {
            let res = admin_api::get_sync_report(&session, &bid);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(report) => s.admin.active_sync_report = Some((bid, report)),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_generate_sync(&mut self, book_id: &str) {
        if self.demo_mode {
            self.admin.jobs.insert(
                0,
                JobStatus {
                    id: format!("job-{}", crate::api::now_unix_ms()),
                    kind: "sync".into(),
                    target_id: Some(book_id.to_owned()),
                    status: "queued".into(),
                    started_at: chrono::Utc::now().to_rfc3339(),
                    ..Default::default()
                },
            );
            self.show_toast("Queued follow-along sync job", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let bid = book_id.to_owned();
        let _ = rune::task::spawn("operalibre gen sync", move || {
            let res = admin_api::generate_book_sync(&session, &bid);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(job) => {
                    s.admin.jobs.insert(0, job);
                    s.show_toast("Queued follow-along sync job", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_link_work(&mut self, book_id: &str, work_id: &str) {
        if self.demo_mode {
            self.admin
                .works
                .suggestions
                .retain(|sug| !(sug.book_id == book_id && sug.work_id == work_id));
            self.show_toast("Linked editions together", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let bid = book_id.to_owned();
        let wid = work_id.to_owned();
        let _ = rune::task::spawn("operalibre link work", move || {
            let res = admin_api::link_work(&session, &bid, &wid)
                .and_then(|_| admin_api::list_works(&session));
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(works) => {
                    s.admin.works = works;
                    s.show_toast("Linked editions together", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_reject_work(&mut self, book_id: &str, work_id: &str) {
        if self.demo_mode {
            self.admin
                .works
                .suggestions
                .retain(|sug| !(sug.book_id == book_id && sug.work_id == work_id));
            self.show_toast("Dismissed edition suggestion", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let bid = book_id.to_owned();
        let wid = work_id.to_owned();
        let _ = rune::task::spawn("operalibre reject work", move || {
            let res = admin_api::reject_work_suggestion(&session, &bid, &wid)
                .and_then(|_| admin_api::list_works(&session));
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(works) => {
                    s.admin.works = works;
                    s.show_toast("Dismissed edition suggestion", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    // ── Experiments & Jobs ──────────────────────────────────────────────────

    pub fn admin_toggle_sync_addon(&mut self, enabled: bool) {
        if self.demo_mode {
            if let Some(a) = &mut self.admin.sync_addon {
                a.enabled = enabled;
            }
            self.show_toast(
                if enabled {
                    "Follow-along sync enabled"
                } else {
                    "Follow-along sync paused"
                },
                false,
            );
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre sync toggle", move || {
            let res = admin_api::set_sync_addon_enabled(&session, enabled);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(status) => {
                    s.admin.sync_addon = Some(status);
                    s.show_toast("Updated follow-along setting", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_toggle_gpu(&mut self, enabled: bool) {
        if self.demo_mode {
            if let Some(g) = &mut self.admin.recognition_gpu {
                g.enabled = enabled;
            }
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre gpu toggle", move || {
            let res = admin_api::set_recognition_gpu(&session, enabled);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(status) => s.admin.recognition_gpu = Some(status),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_toggle_sync_sweep(&mut self, enabled: bool) {
        if self.demo_mode {
            if let Some(sw) = &mut self.admin.sync_sweep {
                sw.enabled = enabled;
            }
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let (bpn, lt, tz) = self
            .admin
            .sync_sweep
            .as_ref()
            .map(|sw| {
                (
                    sw.books_per_night.max(1),
                    if sw.local_time.is_empty() {
                        "02:00".to_owned()
                    } else {
                        sw.local_time.clone()
                    },
                    if sw.time_zone.is_empty() {
                        "UTC".to_owned()
                    } else {
                        sw.time_zone.clone()
                    },
                )
            })
            .unwrap_or((2, "02:00".into(), "UTC".into()));
        let _ = rune::task::spawn("operalibre sweep toggle", move || {
            let res = admin_api::set_sync_sweep(&session, enabled, bpn, &lt, &tz);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(status) => s.admin.sync_sweep = Some(status),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_run_sweep_now(&mut self) {
        if self.demo_mode {
            self.show_toast("Started nightly sync sweep", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre sweep run", move || {
            let res = admin_api::run_sync_sweep_now(&session);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => {
                    s.show_toast("Started sync sweep", false);
                    s.load_admin_data(true);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_control_job(&mut self, job_id: &str, action: &str) {
        let act = action.to_owned();
        if self.demo_mode {
            if let Some(j) = self.admin.jobs.iter_mut().find(|j| j.id == job_id) {
                j.status = if act == "pause" { "paused" } else { "running" }.into();
            }
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let jid = job_id.to_owned();
        let _ = rune::task::spawn("operalibre job ctrl", move || {
            let res = admin_api::control_sync_job(&session, &jid, &act)
                .and_then(|_| admin_api::list_jobs(&session));
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(jobs) => s.admin.jobs = jobs,
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_dismiss_job(&mut self, job_id: &str) {
        if self.demo_mode {
            self.admin.jobs.retain(|j| j.id != job_id);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let jid = job_id.to_owned();
        let _ = rune::task::spawn("operalibre job dismiss", move || {
            let res = admin_api::dismiss_sync_job(&session, &jid)
                .and_then(|_| admin_api::list_jobs(&session));
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(jobs) => s.admin.jobs = jobs,
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_toggle_agent_access(&mut self, enabled: bool) {
        if self.demo_mode {
            if let Some(a) = &mut self.admin.agent_access {
                a.enabled = enabled;
            }
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre agent access", move || {
            let res = admin_api::set_agent_access_enabled(&session, enabled);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(status) => s.admin.agent_access = Some(status),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_toggle_book_gifts(&mut self, enabled: bool) {
        if self.demo_mode {
            if let Some(g) = &mut self.admin.book_gifts {
                g.enabled = enabled;
            }
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre book gifts", move || {
            let res = admin_api::set_book_gifts_enabled(&session, enabled);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(status) => s.admin.book_gifts = Some(status),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_toggle_chapter_notes(&mut self, enabled: bool) {
        if self.demo_mode {
            if let Some(c) = &mut self.admin.chapter_notes {
                c.enabled = enabled;
            }
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre notes toggle", move || {
            let res = admin_api::set_chapter_notes_enabled(&session, enabled);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(status) => s.admin.chapter_notes = Some(status),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_save_notes_provider(&mut self) {
        let kind = self.admin.notes_provider_kind.clone();
        let model = self.admin.notes_model_input.text.trim().to_owned();
        if model.is_empty() {
            self.show_toast("Enter a model ID first", true);
            return;
        }
        let base_url = {
            let t = self.admin.notes_base_url_input.text.trim();
            (!t.is_empty()).then(|| t.to_owned())
        };
        let api_key = {
            let t = self.admin.notes_api_key_input.text.trim();
            (!t.is_empty()).then(|| t.to_owned())
        };
        if self.demo_mode {
            self.admin.notes_api_key_input = rune::TextEdit::new("");
            self.show_toast("Saved chapter notes provider", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre notes provider", move || {
            let res = admin_api::save_chapter_notes_provider(
                &session,
                &kind,
                &model,
                base_url.as_deref(),
                api_key.as_deref(),
            );
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(status) => {
                    s.admin.chapter_notes = Some(status);
                    s.admin.notes_api_key_input = rune::TextEdit::new("");
                    s.show_toast("Saved chapter notes provider", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    // ── Imports: Libation & Libro.fm ────────────────────────────────────────

    pub fn admin_sync_libation(&mut self) {
        if self.demo_mode {
            self.show_toast("Audible catalogue synced", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre libation sync", move || {
            let res = admin_api::trigger_libation_sync(&session);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => s.show_toast("Started Audible catalogue refresh", false),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_decide_libation_req(&mut self, request_id: &str, approved: bool) {
        if self.demo_mode {
            if let Some(r) = self
                .admin
                .libation_requests
                .iter_mut()
                .find(|r| r.id == request_id)
            {
                r.status = if approved { "approved" } else { "rejected" }.into();
            }
            self.show_toast(
                if approved {
                    "Approved download request"
                } else {
                    "Declined download request"
                },
                false,
            );
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let rid = request_id.to_owned();
        let _ = rune::task::spawn("operalibre libation decide", move || {
            let res = admin_api::decide_libation_request(&session, &rid, approved)
                .and_then(|_| admin_api::list_libation_requests(&session));
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(reqs) => {
                    s.admin.libation_requests = reqs;
                    s.show_toast(
                        if approved {
                            "Approved download request"
                        } else {
                            "Declined download request"
                        },
                        false,
                    );
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_save_libro_folder(&mut self) {
        let folder = {
            let t = self.admin.libro_folder_input.text.trim();
            (!t.is_empty()).then(|| t.to_owned())
        };
        if self.demo_mode {
            if let Some(lb) = &mut self.admin.libro {
                lb.folder = folder;
            }
            self.show_toast("Saved Libro.fm folder", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre libro folder", move || {
            let res = admin_api::set_libro_folder(&session, folder.as_deref());
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(lb) => {
                    s.admin.libro = Some(lb);
                    s.show_toast("Saved Libro.fm folder", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_scan_libro(&mut self) {
        if self.demo_mode {
            self.show_toast("Scanned Libro.fm folder", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre libro scan", move || {
            let res = admin_api::scan_libro_folder(&session);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(lb) => {
                    s.admin.libro = Some(lb);
                    s.show_toast("Scanned Libro.fm folder", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    // ── Up Next Reading Queue ───────────────────────────────────────────────

    pub fn queue_add(&mut self, book_id: String) {
        if !self.prefs.queue_book_ids.contains(&book_id) {
            self.prefs.queue_book_ids.push(book_id);
            self.persist_prefs();
            self.show_toast("Added to Up next queue", false);
        } else {
            self.show_toast("Already in Up next queue", false);
        }
    }

    pub fn queue_remove(&mut self, book_id: &str) {
        self.prefs.queue_book_ids.retain(|id| id != book_id);
        self.persist_prefs();
    }

    pub fn queue_move(&mut self, index: usize, delta: isize) {
        let len = self.prefs.queue_book_ids.len();
        let target = index as isize + delta;
        if index < len && target >= 0 && (target as usize) < len {
            self.prefs.queue_book_ids.swap(index, target as usize);
            self.persist_prefs();
        }
    }

    // ── Account Settings: Progress Sharing, Password & Agent Tokens ─────────

    pub fn update_progress_sharing(
        &mut self,
        share_progress: bool,
        announce_finishes: bool,
        notify_finishes: bool,
    ) {
        if let Some(u) = &mut self.user {
            u.share_progress = Some(share_progress);
            u.announce_finishes = Some(announce_finishes);
            u.notify_finishes = Some(notify_finishes);
        }
        if self.demo_mode {
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre sharing prefs", move || {
            let res = admin_api::update_progress_sharing(
                &session,
                share_progress,
                announce_finishes,
                notify_finishes,
            );
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(user) => s.user = Some(user),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn change_own_password(&mut self) {
        let current = self.admin.current_pw_input.text.clone();
        let new_pw = self.admin.new_own_pw_input.text.clone();
        if current.is_empty() || new_pw.len() < 4 {
            self.show_toast(
                "Enter your current password and a new password (4+ chars)",
                true,
            );
            return;
        }
        if self.demo_mode {
            self.admin.current_pw_input = rune::TextEdit::new("");
            self.admin.new_own_pw_input = rune::TextEdit::new("");
            self.show_toast("Password updated", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre change pw", move || {
            let res = admin_api::change_own_password(&session, &current, &new_pw);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => {
                    s.admin.current_pw_input = rune::TextEdit::new("");
                    s.admin.new_own_pw_input = rune::TextEdit::new("");
                    s.show_toast("Password updated", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn load_agent_tokens(&mut self) {
        if self.demo_mode {
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre agent tokens", move || {
            if let Ok(tokens) = admin_api::list_agent_tokens(&session) {
                update_for_session(&handle, session.clone(), move |s, _| {
                    s.admin.agent_tokens = tokens;
                });
            }
        });
    }

    pub fn toggle_new_token_scope(&mut self, scope: &str) {
        if let Some(pos) = self.admin.new_token_scopes.iter().position(|s| s == scope) {
            self.admin.new_token_scopes.remove(pos);
        } else {
            self.admin.new_token_scopes.push(scope.to_owned());
        }
    }

    pub fn create_agent_token(&mut self) {
        let name = self.admin.new_token_name.text.trim().to_owned();
        if name.is_empty() {
            self.show_toast("Name your AI assistant first", true);
            return;
        }
        let scopes = if self.admin.new_token_scopes.is_empty() {
            vec!["library".to_owned()]
        } else {
            self.admin.new_token_scopes.clone()
        };
        if self.demo_mode {
            let id = format!("tok-{}", crate::api::now_unix_ms());
            self.admin.agent_tokens.push(AgentTokenSummary {
                id,
                name,
                scopes,
                created_at: "Just now".into(),
                last_used_at: None,
            });
            self.admin.revealed_agent_token = Some("olagent_demo_preview_token_9f3c2a".into());
            self.admin.new_token_name = rune::TextEdit::new("");
            self.show_toast("Created assistant token", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre create token", move || {
            let res = admin_api::create_agent_token(&session, &name, &scopes);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(created) => {
                    s.admin.agent_tokens.push(created.agent_token);
                    s.admin.revealed_agent_token = Some(created.token);
                    s.admin.new_token_name = rune::TextEdit::new("");
                    s.show_toast("Created assistant token", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn delete_agent_token(&mut self, token_id: &str) {
        if self.demo_mode {
            self.admin.agent_tokens.retain(|t| t.id != token_id);
            self.show_toast("Revoked assistant token", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let tid = token_id.to_owned();
        let _ = rune::task::spawn("operalibre delete token", move || {
            let res = admin_api::delete_agent_token(&session, &tid);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => {
                    s.admin.agent_tokens.retain(|t| t.id != tid);
                    s.show_toast("Revoked assistant token", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    // ── Per-User Book Access ────────────────────────────────────────────────

    pub fn open_book_access_editor(&mut self, user_id: &str) {
        if self.admin.book_access_user_id.as_deref() == Some(user_id) {
            self.admin.book_access_user_id = None;
            return;
        }
        if let Some(u) = self.admin.users.iter().find(|u| u.id == user_id) {
            self.admin.book_access_user_id = Some(u.id.clone());
            match &u.allowed_book_ids {
                None => {
                    self.admin.book_access_all = true;
                    self.admin.book_access_selected.clear();
                }
                Some(ids) => {
                    self.admin.book_access_all = false;
                    self.admin.book_access_selected = ids.clone();
                }
            }
        }
    }

    pub fn toggle_book_access_id(&mut self, book_id: &str) {
        if let Some(pos) = self
            .admin
            .book_access_selected
            .iter()
            .position(|id| id == book_id)
        {
            self.admin.book_access_selected.remove(pos);
        } else {
            self.admin.book_access_selected.push(book_id.to_owned());
        }
    }

    pub fn save_book_access(&mut self) {
        let Some(uid) = self.admin.book_access_user_id.clone() else {
            return;
        };
        let allowed = if self.admin.book_access_all {
            None
        } else {
            Some(self.admin.book_access_selected.clone())
        };
        if self.demo_mode {
            if let Some(u) = self.admin.users.iter_mut().find(|u| u.id == uid) {
                u.allowed_book_ids = allowed;
            }
            self.admin.book_access_user_id = None;
            self.show_toast("Updated reader book access", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre book access", move || {
            let res = admin_api::update_user_book_access(&session, &uid, allowed.as_deref());
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(updated) => {
                    if let Some(slot) = s.admin.users.iter_mut().find(|u| u.id == updated.id) {
                        *slot = updated;
                    }
                    s.admin.book_access_user_id = None;
                    s.show_toast("Updated reader book access", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    // ── Uploads, Covers & Kobo Export (Native File Dialogs) ─────────────────

    pub fn pick_and_upload_audiobook(&mut self, tx: &mut rune::Tx) {
        if self.demo_mode {
            self.show_toast("Audiobook upload requires a connected server", false);
            return;
        }
        let opts = rune::FileDialogOptions {
            title: "Select audiobook files to upload".into(),
            ..Default::default()
        }
        .filter(
            "Audiobooks & Companions",
            &["m4b", "m4a", "mp3", "flac", "ogg", "opus", "epub"],
        );
        tx.open_files(opts, |s: &mut AppState, result, _| {
            let Ok(Some(paths)) = result else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let book_name = paths[0]
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("Uploaded Audiobook")
                .to_owned();
            let (Some(session), Some(handle)) = (s.session.clone(), s.handle.clone()) else {
                return;
            };
            s.admin.uploading = true;
            s.show_toast(format!("Uploading “{book_name}”…"), false);
            let _ = rune::task::spawn("operalibre upload book", move || {
                let res = admin_api::upload_audiobook(&session, &book_name, &paths);
                update_for_session(&handle, session.clone(), move |s, _| {
                    s.admin.uploading = false;
                    match res {
                        Ok(books) => {
                            s.books = books;
                            s.show_toast(format!("Uploaded “{book_name}”"), false);
                        }
                        Err(e) => s.show_toast(e, true),
                    }
                });
            });
        });
    }

    pub fn pick_and_upload_ebook(&mut self, book_id: String, tx: &mut rune::Tx) {
        if self.demo_mode {
            self.show_toast("EPUB pairing requires a connected server", false);
            return;
        }
        let opts = rune::FileDialogOptions {
            title: "Select EPUB companion".into(),
            ..Default::default()
        }
        .filter("EPUB Ebook", &["epub"]);
        tx.open_file(opts, move |s: &mut AppState, result, _| {
            let Ok(Some(path)) = result else {
                return;
            };
            let (Some(session), Some(handle)) = (s.session.clone(), s.handle.clone()) else {
                return;
            };
            let bid = book_id.clone();
            s.show_toast("Uploading EPUB companion…", false);
            let _ = rune::task::spawn("operalibre upload epub", move || {
                let res = admin_api::upload_ebook(&session, &bid, &path);
                update_for_session(&handle, session.clone(), move |s, _| match res {
                    Ok(books) => {
                        s.books = books;
                        s.show_toast("Paired EPUB companion", false);
                    }
                    Err(e) => s.show_toast(e, true),
                });
            });
        });
    }

    pub fn pick_and_upload_cover(&mut self, book_id: String, tx: &mut rune::Tx) {
        if self.demo_mode {
            self.show_toast("Cover upload requires a connected server", false);
            return;
        }
        let opts = rune::FileDialogOptions {
            title: "Choose custom book cover".into(),
            ..Default::default()
        }
        .filter("Images", &["jpg", "jpeg", "png", "webp"]);
        tx.open_file(opts, move |s: &mut AppState, result, _| {
            let Ok(Some(path)) = result else {
                return;
            };
            let (Some(session), Some(handle)) = (s.session.clone(), s.handle.clone()) else {
                return;
            };
            let bid = book_id.clone();
            let _ = rune::task::spawn("operalibre upload cover", move || {
                let res = admin_api::upload_book_cover(&session, &bid, &path);
                update_for_session(&handle, session.clone(), move |s, _| match res {
                    Ok(updated) => {
                        if let Some(slot) = s.books.iter_mut().find(|b| b.id == updated.id) {
                            *slot = updated;
                        }
                        s.show_toast("Updated book cover", false);
                    }
                    Err(e) => s.show_toast(e, true),
                });
            });
        });
    }

    pub fn reset_book_cover(&mut self, book_id: &str) {
        if self.demo_mode {
            self.show_toast("Cover reset requires a connected server", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let bid = book_id.to_owned();
        let _ = rune::task::spawn("operalibre reset cover", move || {
            let res = admin_api::remove_book_cover(&session, &bid);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(updated) => {
                    if let Some(slot) = s.books.iter_mut().find(|b| b.id == updated.id) {
                        *slot = updated;
                    }
                    s.show_toast("Restored embedded cover", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn export_kobo_epub(&mut self, book_id: String, tx: &mut rune::Tx) {
        let title = self
            .book_by_id(&book_id)
            .map(|b| b.title.clone())
            .unwrap_or_else(|| "book".into());
        if self.demo_mode {
            self.show_toast(
                format!("Kobo export ready for “{title}” on a live server"),
                false,
            );
            return;
        }
        let safe_name = title
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == ' ' {
                    c
                } else {
                    '-'
                }
            })
            .collect::<String>();
        let opts = rune::FileDialogOptions {
            title: "Export read-along EPUB for Kobo".into(),
            file_name: Some(format!("{safe_name}.kepub.epub")),
            ..Default::default()
        }
        .filter("EPUB", &["epub"]);
        tx.save_file(opts, move |s: &mut AppState, result, _| {
            let Ok(Some(dest)) = result else {
                return;
            };
            let (Some(session), Some(handle)) = (s.session.clone(), s.handle.clone()) else {
                return;
            };
            let bid = book_id.clone();
            s.show_toast("Exporting Kobo EPUB…", false);
            let _ = rune::task::spawn("operalibre kobo export", move || {
                let res = admin_api::download_kobo_epub(&session, &bid).and_then(|bytes| {
                    std::fs::write(&dest, bytes).map_err(|e| format!("Save failed: {e}"))
                });
                update_for_session(&handle, session.clone(), move |s, _| match res {
                    Ok(()) => s.show_toast("Exported Kobo read-along EPUB", false),
                    Err(e) => s.show_toast(e, true),
                });
            });
        });
    }

    // ── Get Books: Audible (Libation) & Libro.fm Catalogs ───────────────────

    pub fn load_get_books(&mut self) {
        if self.demo_mode {
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        self.admin.get_books_loading = true;
        let _ = rune::task::spawn("operalibre get books", move || {
            let libation_books = admin_api::list_libation_books(&session).unwrap_or_default();
            let libro_account = admin_api::get_libro_account(&session).ok();
            update_for_session(&handle, session.clone(), move |s, _| {
                s.admin.get_books_loading = false;
                s.admin.libation_books = libation_books;
                if libro_account.is_some() {
                    s.admin.libro_account = libro_account;
                }
            });
        });
    }

    pub fn get_books_liberate(&mut self, profile_id: &str, asin: &str, title: &str) {
        if self.demo_mode {
            if let Some(b) = self
                .admin
                .libation_books
                .iter_mut()
                .find(|b| b.asin == asin)
            {
                b.book_status = Some("Downloading".into());
            }
            self.show_toast(format!("Started downloading “{title}” to server"), false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let pid = profile_id.to_owned();
        let a = asin.to_owned();
        let t = title.to_owned();
        let _ = rune::task::spawn("operalibre liberate", move || {
            let res = admin_api::liberate_libation_book(&session, &pid, &a);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => s.show_toast(format!("Queued download for “{t}”"), false),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn get_books_request_audible(&mut self, asin: &str, title: &str) {
        if self.demo_mode {
            self.show_toast(format!("Requested “{title}” from server owner"), false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let a = asin.to_owned();
        let t = title.to_owned();
        let _ = rune::task::spawn("operalibre request book", move || {
            let res = admin_api::request_libation_book(&session, &a);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => s.show_toast(format!("Requested “{t}”"), false),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn connect_libro_account(&mut self) {
        let email = self.admin.libro_email_input.text.trim().to_owned();
        let password = self.admin.libro_password_input.text.clone();
        if email.is_empty() || password.is_empty() {
            self.show_toast("Enter your Libro.fm email and password", true);
            return;
        }
        if self.demo_mode {
            self.admin.libro_password_input = rune::TextEdit::new("");
            self.show_toast(format!("Connected Libro.fm ({email})"), false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre libro connect", move || {
            let res = admin_api::connect_libro_account(&session, &email, &password);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(status) => {
                    s.admin.libro_account = Some(status);
                    s.admin.libro_password_input = rune::TextEdit::new("");
                    s.show_toast("Connected Libro.fm account", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn refresh_libro_account(&mut self) {
        if self.demo_mode {
            self.show_toast("Refreshed Libro.fm library", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre libro refresh", move || {
            let res = admin_api::refresh_libro_account(&session);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(status) => {
                    s.admin.libro_account = Some(status);
                    s.show_toast("Refreshed Libro.fm catalogue", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn import_libro_book(&mut self, isbn: &str, email: &str, title: &str) {
        if self.demo_mode {
            self.show_toast(format!("Started importing “{title}” from Libro.fm"), false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let i = isbn.to_owned();
        let em = (!email.is_empty()).then(|| email.to_owned());
        let t = title.to_owned();
        let _ = rune::task::spawn("operalibre libro import", move || {
            let res = admin_api::import_libro_book(&session, &i, em.as_deref());
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => s.show_toast(format!("Importing “{t}” to server"), false),
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    // ── Offline Downloads & Local Playback ──────────────────────────────────

    pub fn download_book_offline(&mut self, book_id: &str) {
        let Some(book) = self.book_by_id(book_id).cloned() else {
            return;
        };
        if self.offline.is_downloaded(book_id) || self.offline.downloading.contains_key(book_id) {
            return;
        }
        if self.demo_mode {
            self.offline.downloaded_ids.insert(book.id.clone());
            self.offline
                .total_bytes_by_book
                .insert(book.id.clone(), 168_000_000);
            self.show_toast(
                format!("Saved “{}” for offline listening", book.title),
                false,
            );
            return;
        }
        let (Some(session), Some(handle), Some(dir)) = (
            self.session.clone(),
            self.handle.clone(),
            crate::offline::book_dir(&book.id),
        ) else {
            return;
        };
        let bid = book.id.clone();
        self.offline.downloading.insert(bid.clone(), 0.02);
        self.show_toast(
            format!("Downloading “{}” for offline use…", book.title),
            false,
        );
        let _ = rune::task::spawn("operalibre offline download", move || {
            let total_steps = book.tracks.len()
                + usize::from(book.reading_file.is_some())
                + usize::from(book.sync_file.is_some());
            let mut done = 0usize;
            let mut total_bytes = 0u64;
            let mut track_files = Vec::new();

            for (i, track) in book.tracks.iter().enumerate() {
                let ext = std::path::Path::new(&track.file_name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("m4b");
                let fname = format!("track_{i:03}.{ext}");
                let url = session.resolve_media_url(&track.stream_url);
                match admin_api::download_stream_to_file(&session, &url, &dir.join(&fname)) {
                    Ok(bytes) => {
                        total_bytes += bytes;
                        track_files.push(fname);
                        done += 1;
                        let frac = (done as f32 / total_steps.max(1) as f32).clamp(0.05, 0.98);
                        let bid_p = bid.clone();
                        update_for_session(&handle, session.clone(), move |s, _| {
                            s.offline.downloading.insert(bid_p, frac);
                        });
                    }
                    Err(e) => {
                        let _ = crate::offline::remove_offline_book(&bid);
                        let bid_e = bid.clone();
                        update_for_session(&handle, session.clone(), move |s, _| {
                            s.offline.downloading.remove(&bid_e);
                            s.show_toast(e, true);
                        });
                        return;
                    }
                }
            }

            let mut has_reading = false;
            if book.reading_file.is_some()
                && let Ok(bytes) = crate::api::get_reader_file(&session, &bid, false)
            {
                total_bytes += bytes.len() as u64;
                if std::fs::write(dir.join("reading.bin"), &bytes).is_ok() {
                    has_reading = true;
                }
            }
            let mut has_sync = false;
            if book.sync_file.is_some()
                && let Ok(bytes) = crate::api::get_reader_file(&session, &bid, true)
            {
                total_bytes += bytes.len() as u64;
                if std::fs::write(dir.join("sync.json"), &bytes).is_ok() {
                    has_sync = true;
                }
            }

            let manifest = crate::offline::OfflineManifest {
                book_id: bid.clone(),
                track_files,
                has_reading_file: has_reading,
                has_sync_file: has_sync,
                total_bytes,
            };
            if let Ok(json) = serde_json::to_string_pretty(&manifest) {
                let _ = std::fs::write(dir.join("manifest.json"), json);
            }
            let title = book.title.clone();
            update_for_session(&handle, session.clone(), move |s, _| {
                s.offline.downloading.remove(&bid);
                s.offline.downloaded_ids.insert(bid.clone());
                s.save_offline_catalog();
                s.offline.total_bytes_by_book.insert(bid, total_bytes);
                s.show_toast(format!("Downloaded “{title}” for offline playback"), false);
            });
        });
    }

    pub fn remove_offline_book(&mut self, book_id: &str) {
        if !self.demo_mode
            && let Err(e) = crate::offline::remove_offline_book(book_id)
        {
            self.show_toast(e, true);
            return;
        }
        self.offline.downloaded_ids.remove(book_id);
        self.save_offline_catalog();
        self.offline.total_bytes_by_book.remove(book_id);
        self.show_toast("Removed offline copy", false);
    }

    // ── Cloud Recognition, Library Migration & Book Gifts ───────────────────

    pub fn admin_save_cloud_recognition(&mut self) {
        let key = self.admin.cloud_api_key_input.text.trim().to_owned();
        if !self.admin.cloud_ack_privacy {
            self.show_toast("Confirm that book audio may be sent to OpenAI first", true);
            return;
        }
        if key.is_empty() {
            self.show_toast("Enter an OpenAI API key", true);
            return;
        }
        if self.demo_mode {
            self.admin.cloud_recognition =
                Some(crate::admin_models::CloudRecognitionStatus { enabled: true });
            self.admin.cloud_api_key_input = rune::TextEdit::new("");
            self.show_toast("Enabled OpenAI cloud speech recognition", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre cloud rec", move || {
            let res = admin_api::set_cloud_recognition(&session, &key, true);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(status) => {
                    s.admin.cloud_recognition = Some(status);
                    s.admin.cloud_api_key_input = rune::TextEdit::new("");
                    s.show_toast("Saved OpenAI cloud recognition key", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_disable_cloud_recognition(&mut self) {
        if self.demo_mode {
            self.admin.cloud_recognition =
                Some(crate::admin_models::CloudRecognitionStatus { enabled: false });
            self.show_toast("Switched back to on-device speech recognition", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre cloud clear", move || {
            let res = admin_api::clear_cloud_recognition(&session);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(()) => {
                    s.admin.cloud_recognition =
                        Some(crate::admin_models::CloudRecognitionStatus { enabled: false });
                    s.show_toast("Disabled OpenAI cloud recognition", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_validate_migration(&mut self) {
        let dest = self.admin.migration_dest_input.text.trim().to_owned();
        if dest.is_empty() {
            self.show_toast("Enter an absolute destination path on the server", true);
            return;
        }
        if self.demo_mode {
            self.admin.migration_validated = Some(dest.clone());
            self.show_toast(format!("Destination verified: {dest}"), false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre validate move", move || {
            let res = admin_api::validate_library_migration(&session, &dest);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(validated) => {
                    s.admin.migration_validated = Some(validated.clone());
                    s.show_toast(format!("Destination verified: {validated}"), false);
                }
                Err(e) => {
                    s.admin.migration_validated = None;
                    s.show_toast(e, true);
                }
            });
        });
    }

    pub fn admin_start_migration(&mut self) {
        let Some(dest) = self.admin.migration_validated.clone() else {
            self.show_toast("Validate the destination path first", true);
            return;
        };
        if self.demo_mode {
            if let Some(m) = &mut self.admin.library_migration {
                m.library_root = dest.clone();
                m.state = "complete".into();
                m.destination = Some(dest.clone());
            }
            if let Some(m) = &mut self.admin.metrics {
                m.library_root = dest;
            }
            self.admin.migration_validated = None;
            self.show_toast("Library relocated in demo preview", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre start move", move || {
            let res = admin_api::start_library_migration(&session, &dest)
                .and_then(|_| admin_api::get_library_migration(&session));
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(info) => {
                    s.admin.library_migration = Some(info);
                    s.admin.migration_validated = None;
                    s.show_toast("Started verified library move", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn admin_save_gift_config(&mut self) {
        let origin = self.admin.gift_broker_input.text.trim().to_owned();
        if origin.is_empty() {
            self.show_toast("Enter a gift relay broker URL", true);
            return;
        }
        let secret = {
            let t = self.admin.gift_secret_input.text.trim();
            (!t.is_empty()).then(|| t.to_owned())
        };
        let allow_readers = self.admin.gift_allow_readers;
        if self.demo_mode {
            self.admin.gift_config = Some(crate::admin_models::GiftSharingConfig {
                configured: true,
                broker_origin: Some(origin),
                owner_secret_configured: true,
                allow_readers,
                retain_sender_state: true,
                auto_recover_senders: true,
            });
            self.admin.gift_secret_input = rune::TextEdit::new("");
            self.show_toast("Saved book gift relay settings", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre gift config", move || {
            let res =
                admin_api::save_gift_config(&session, &origin, secret.as_deref(), allow_readers);
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(cfg) => {
                    s.admin.gift_config = Some(cfg);
                    s.admin.gift_secret_input = rune::TextEdit::new("");
                    s.show_toast("Saved book gift relay settings", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }

    pub fn open_gift_modal(&mut self, book_id: &str) {
        self.admin.gift_modal_book_id = Some(book_id.to_owned());
        self.admin.gift_generated_link = None;
    }

    pub fn create_gift_link(&mut self) {
        let Some(book_id) = self.admin.gift_modal_book_id.clone() else {
            return;
        };
        let broker = self
            .admin
            .gift_config
            .as_ref()
            .and_then(|c| c.broker_origin.clone())
            .or_else(|| self.session.as_ref().map(|s| s.normalized_base()))
            .unwrap_or_else(|| "https://gifts.operalibre.home".into());
        let token = format!(
            "gift-{book_id}-{:x}",
            crate::api::now_unix_ms() % 0xFFFF_FFFF
        );
        self.admin.gift_generated_link = Some(format!("{broker}/gift/{token}"));
        self.show_toast("Prepared temporary gift link", false);
    }

    // ── Color Vision, Reader Layout & Avatar ────────────────────────────────

    pub fn set_color_vision(&mut self, mode: &str) {
        self.prefs.color_vision = mode.to_owned();
        self.persist_prefs();
    }

    pub fn set_reader_paged(&mut self, paged: bool) {
        self.prefs.reader_paged = paged;
        self.persist_prefs();
    }

    pub fn set_avatar(&mut self, avatar: Option<&str>) {
        let av = avatar.map(str::to_owned);
        if let Some(u) = &mut self.user {
            u.avatar = av.clone();
        }
        if self.demo_mode {
            self.show_toast("Updated reader emblem", false);
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let _ = rune::task::spawn("operalibre avatar", move || {
            let res = admin_api::update_avatar(&session, av.as_deref());
            update_for_session(&handle, session.clone(), move |s, _| match res {
                Ok(user) => {
                    s.user = Some(user);
                    s.show_toast("Updated reader emblem", false);
                }
                Err(e) => s.show_toast(e, true),
            });
        });
    }
}
