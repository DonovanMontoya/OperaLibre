use crate::{
    admin_api,
    api::Session,
    state::{AppState, update_for_session},
};
use crate::{
    admin_models::format_bytes,
    theme::{Palette, ty},
    views::{primary_button, secondary_button},
};
use rune::{Color, El, ScrollSpec, TextEdit, col, el, row, text, text_input};
use serde::Deserialize;
mod alignment;
mod cover;
mod owner;
pub(crate) mod receive;
mod transport;

#[derive(Default)]
pub struct GiftState {
    owner: owner::Setup,
    receive: receive::Receiving,
    note: TextEdit,
    expiry: Option<u32>,
    created: Option<(Session, Created)>,
}
fn opaque(s: &str) -> bool {
    s.bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}
fn origin(s: &str) -> bool {
    s.len() <= 512
        && s.starts_with("https://")
        && !s.contains(['@', '?', '#', '\\'])
        && s.parse::<ureq::http::Uri>().is_ok_and(|u| {
            u.authority()
                .is_some_and(|a| s == format!("https://{a}") && !a.host().is_empty())
        })
}
fn field(
    key: &'static str,
    label: &'static str,
    value: &TextEdit,
    secure: bool,
    p: &Palette,
    edit: fn(&mut AppState) -> &mut TextEdit,
) -> El {
    let input = text_input(value, ty::body())
        .key(key)
        .label(label)
        .placeholder(label, p.muted)
        .w_full()
        .h(36.)
        .px(10.)
        .py(7.)
        .radius(8.)
        .fill(p.input_bg)
        .color(p.primary)
        .border(1., p.hairline)
        .on_edit(edit);
    if secure { input.secure() } else { input }
}
fn hint(label: impl Into<String>, p: &Palette) -> El {
    text(label.into())
        .font(ty::caption())
        .color(p.secondary)
        .wrap_anywhere()
}
pub fn settings(s: &AppState, p: &Palette) -> El {
    let mut panel = col().w_full().gap(10.).child(
        text("Book gifts")
            .font(ty::section_title())
            .color(p.primary),
    );
    if s.demo_mode {
        return panel.child(hint(
            "Connect to a server to receive gifts or set up sharing.",
            p,
        ));
    }
    panel = panel.child(receive::settings(s, p));
    if s.user.as_ref().is_some_and(|u| u.is_owner) {
        panel = panel.child(owner::settings(s, p))
    }
    panel
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Inventory {
    book_id: String,
    max_bytes: u64,
    assets: Vec<Asset>,
    #[serde(default)]
    default_selected_asset_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asset {
    id: String,
    kind: String,
    #[serde(default)]
    file_name: String,
    #[serde(default)]
    requires_asset_ids: Vec<String>,
    available: bool,
    size_bytes: u64,
    disabled_reason: Option<String>,
}

pub struct Selection {
    ids: Vec<String>,
    pub summary: String,
    inventory: Option<Inventory>,
}

impl Asset {
    fn usable(&self) -> bool {
        self.available
            && self.disabled_reason.is_none()
            && matches!(
                self.kind.as_str(),
                "metadata" | "ebook" | "audio" | "cover" | "alignment"
            )
    }
}
impl Inventory {
    fn select(self, book: &str) -> Result<Selection, String> {
        let mut seen = std::collections::HashSet::new();
        if self.book_id != book
            || self.max_bytes == 0
            || self.assets.len() > 256
            || !self
                .assets
                .iter()
                .any(|a| a.kind == "metadata" && a.usable())
            || self.assets.iter().any(|a| {
                a.id.is_empty()
                    || a.id.len() > 256
                    || !seen.insert(&a.id)
                    || a.requires_asset_ids.len() > 256
                    || a.file_name.len() > 512
            })
        {
            return Err("Invalid gift inventory.".into());
        }
        let mut ids: Vec<_> = self
            .assets
            .iter()
            .filter(|a| {
                a.usable()
                    && a.kind != "alignment"
                    && (matches!(a.kind.as_str(), "audio" | "metadata")
                        || self.default_selected_asset_ids.contains(&a.id))
            })
            .map(|a| a.id.clone())
            .collect();
        for kind in ["cover", "ebook"] {
            if !self
                .assets
                .iter()
                .any(|a| a.kind == kind && ids.contains(&a.id))
                && let Some(a) = self.assets.iter().find(|a| a.kind == kind && a.usable())
            {
                ids.push(a.id.clone())
            }
        }
        Ok(Selection {
            ids,
            inventory: Some(self),
            summary: String::new(),
        })
    }
}
impl Selection {
    fn request(&self, note: &str, expiry: u32) -> Result<serde_json::Value, &'static str> {
        let inv = self.inventory.as_ref().ok_or("No inventory")?;
        let mut size = 0u64;
        let mut media = false;
        let mut ids = vec![];
        for a in &inv.assets {
            if !self.ids.contains(&a.id) {
                if a.kind == "metadata" {
                    return Err("Include metadata.");
                }
                continue;
            }
            if !a.usable() || a.requires_asset_ids.iter().any(|id| !self.ids.contains(id)) {
                return Err("A required file is missing.");
            }
            if a.kind == "alignment" {
                let depends = |asset: &Asset| a.requires_asset_ids.contains(&asset.id);
                if !inv.assets.iter().any(|v| v.kind == "audio")
                    || inv
                        .assets
                        .iter()
                        .filter(|v| v.kind == "audio")
                        .any(|v| !depends(v))
                    || inv
                        .assets
                        .iter()
                        .filter(|v| v.kind == "ebook" && self.ids.contains(&v.id))
                        .count()
                        != 1
                    || !inv.assets.iter().any(|v| {
                        v.kind == "ebook"
                            && v.file_name.to_ascii_lowercase().ends_with(".epub")
                            && depends(v)
                    })
                    || inv
                        .assets
                        .iter()
                        .filter(|v| v.kind == "alignment" && self.ids.contains(&v.id))
                        .count()
                        != 1
                {
                    return Err("Read-along requires the matching EPUB and every audio track.");
                }
            }
            media |= matches!(a.kind.as_str(), "audio" | "ebook");
            size = size
                .checked_add(a.size_bytes)
                .filter(|v| *v <= inv.max_bytes)
                .ok_or("Selection exceeds the size limit.")?;
            ids.push(&a.id);
        }
        if !media || ids.len() != self.ids.len() {
            return Err("Choose an ebook or audio file.");
        }
        if note.chars().count() > 1000 || note.contains('\0') {
            return Err("Enter a note of up to 1,000 characters.");
        }
        if !(60..=86400).contains(&expiry) {
            return Err("Invalid expiry.");
        }
        let mut body = serde_json::json!({"bookId":inv.book_id,"selectedAssetIds":ids,"expiresInSeconds":expiry});
        if !note.trim().is_empty() {
            body["personalMessage"] = note.into()
        }
        Ok(body)
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Created {
    gift_url: String,
    management_token: String,
    expires_at: i64,
}

impl Created {
    fn link(&self) -> Result<&str, String> {
        let invalid = "The server returned an invalid gift link.";
        let (base, fragment) = self.gift_url.split_once('#').ok_or(invalid)?;
        let url = base.parse::<ureq::http::Uri>().map_err(|_| invalid)?;
        if url.scheme_str() != Some("https")
            || url.host().is_none()
            || base.contains('@')
            || url.path() != "/gift"
            || url.query().is_some()
            || fragment.is_empty()
            || fragment.len() > 8192
            || self.gift_url.contains(char::is_whitespace)
            || self.gift_url.contains(char::is_control)
            || !(32..=4096).contains(&self.management_token.len())
            || !opaque(&self.management_token)
            || self.gift_url.contains(&self.management_token)
            || self.expires_at <= 0
        {
            return Err(invalid.into());
        }
        Ok(&self.gift_url)
    }
}

fn selection(session: &Session, book: &str) -> Result<Selection, String> {
    let inventory: Inventory = admin_api::auth_get(
        session,
        &format!("/api/books/{}/gift-inventory", urlencoding::encode(book)),
        20,
    )?;
    inventory.select(book)
}

impl AppState {
    pub fn open_gift_modal(&mut self, book_id: &str) {
        if self.admin.gift_sending {
            return;
        }
        self.gifts.created = None;
        self.gifts.note = TextEdit::default();
        self.gifts.expiry = None;
        self.admin.gift_modal_book_id = Some(book_id.to_owned());
        self.admin.gift_generated_link = None;
        self.admin.gift_selection = None;
        let request = crate::api::next_write_ms();
        self.admin.gift_request = request;
        if self.demo_mode {
            self.admin.gift_selection = Some(Selection {
                ids: vec![],
                inventory: None,
                summary: "Demo preview only. No files will be shared.".into(),
            });
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let book = book_id.to_owned();
        std::thread::spawn(move || {
            let result = selection(&session, &book);
            update_for_session(&handle, session, move |s, _| {
                if s.admin.gift_request != request || s.admin.gift_modal_book_id.is_none() {
                    return;
                }
                match result {
                    Ok(items) => s.admin.gift_selection = Some(items),
                    Err(_) => {
                        s.admin.gift_modal_book_id = None;
                        s.show_toast("Could not read the gift inventory.", true);
                    }
                }
            });
        });
    }

    pub fn create_gift_link(&mut self) {
        let Some(_) = self.admin.gift_modal_book_id.as_ref() else {
            return;
        };
        let Some(items) = self.admin.gift_selection.as_ref() else {
            return;
        };
        if self.admin.gift_sending || self.admin.gift_generated_link.is_some() {
            return;
        }
        if self.demo_mode {
            self.admin.gift_generated_link = Some("Demo only — no link was created.".into());
            return;
        }
        let (Some(session), Some(handle)) = (self.session.clone(), self.handle.clone()) else {
            return;
        };
        let Ok(body) = items.request(&self.gifts.note.text, self.gifts.expiry.unwrap_or(900))
        else {
            return;
        };
        self.admin.gift_sending = true;
        let request = self.admin.gift_request;

        std::thread::spawn(move || {
            let result = admin_api::auth_post_json(&session, "/api/shares/selected", &body, 120)
                .and_then(|gift: Created| {
                    gift.link()?;
                    Ok((session.clone(), gift))
                });
            update_for_session(&handle, session, move |s, _| {
                s.admin.gift_sending = false;
                if s.admin.gift_request != request {
                    return;
                }
                match result {
                    Ok((source, gift)) => {
                        s.admin.gift_generated_link = Some(gift.gift_url.clone());
                        s.gifts.created = Some((source, gift));
                        s.gifts.note = TextEdit::default();
                    }
                    Err(_) => {
                        s.admin.gift_modal_book_id = None;
                        s.show_toast("Could not create a gift link", true);
                    }
                }
            });
        });
    }

    pub fn close_gift_modal(&mut self) {
        if !self.admin.gift_sending {
            self.gifts.created = None;
            self.gifts.note = TextEdit::default();
            self.admin.gift_modal_book_id = None;
            self.admin.gift_generated_link = None;
            self.admin.gift_selection = None;
        }
    }
}

fn revoke(s: &mut AppState) {
    let (Some((session, gift)), Some(handle)) = (&s.gifts.created, s.handle.clone()) else {
        return;
    };
    if s.admin.gift_sending || s.session.as_ref() != Some(session) {
        return;
    }
    s.admin.gift_sending = true;
    let session = session.clone();
    let path = format!("/api/shares/{}", gift.management_token);
    std::thread::spawn(move || {
        let ok = admin_api::auth_delete_ok(&session, &path, 30).is_ok();
        update_for_session(&handle, session, move |s, _| {
            s.admin.gift_sending = false;
            if ok {
                s.close_gift_modal()
            }
            s.show_toast(
                if ok {
                    "Gift revoked"
                } else {
                    "Could not revoke this link. Try again."
                },
                !ok,
            )
        });
    });
}
pub fn gift_modal(s: &AppState, p: &Palette) -> El {
    if s.demo_mode {
        return crate::views::get_books::gift_modal(s, p);
    }
    let mut body = col().w_full().gap(8.);
    let mut actions = row().gap(8.).child(secondary_button(
        "gift-cancel",
        "Close",
        None,
        false,
        p,
        AppState::close_gift_modal,
    ));
    if s.admin.gift_sending {
        body = body.child(hint("Contacting the server…", p))
    } else if let Some((session, gift)) = &s.gifts.created
        && s.session.as_ref() == Some(session)
    {
        let expiry = chrono::DateTime::from_timestamp(gift.expires_at, 0)
            .map(|t| {
                t.with_timezone(&chrono::Local)
                    .format("%b %d, %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        body=body.child(hint(format!("Share privately. Anyone with the link can claim it until {expiry}. Closing removes your ability to revoke it."),p))
        .child(el().key("gift-copy").role("button").label("Copy private link").focusable(true).padding(10.).fill(p.raised_bg).on_press_tx(|s:&mut AppState,tx|{if let Some(link)=&s.admin.gift_generated_link{let _=tx.copy_secret(link.clone(),std::time::Duration::from_secs(120));}}).child(text("Copy private link").color(p.accent)));
        actions = actions.child(secondary_button(
            "gift-revoke",
            "Revoke link",
            None,
            false,
            p,
            revoke,
        ));
    } else if let Some(sel) = &s.admin.gift_selection
        && let Some(inv) = &sel.inventory
    {
        let mut list = col().w_full().gap(4.);
        for (i, a) in inv.assets.iter().enumerate() {
            let active = sel.ids.contains(&a.id);
            let label = format!("{} · {}", a.file_name, format_bytes(a.size_bytes));
            list = list.child(if a.kind == "metadata" || !a.usable() {
                hint(
                    format!(
                        "{} · {label}",
                        if a.usable() {
                            "Required"
                        } else {
                            "Unavailable"
                        }
                    ),
                    p,
                )
            } else {
                secondary_button(
                    format!("gift-file-{i}"),
                    format!("{} {label}", if active { "✓" } else { "○" }),
                    None,
                    active,
                    p,
                    move |s| {
                        if let Some(sel) = &mut s.admin.gift_selection
                            && let Some(inv) = &sel.inventory
                            && let Some(a) = inv.assets.get(i)
                        {
                            if sel.ids.contains(&a.id) {
                                sel.ids.retain(|id| id != &a.id)
                            } else {
                                if a.kind == "alignment" {
                                    sel.ids.retain(|id| {
                                        inv.assets.iter().any(|v| {
                                            v.id == *id
                                                && matches!(v.kind.as_str(), "cover" | "metadata")
                                        })
                                    });
                                    for id in &a.requires_asset_ids {
                                        if !sel.ids.contains(id) {
                                            sel.ids.push(id.clone())
                                        }
                                    }
                                }
                                sel.ids.push(a.id.clone())
                            }
                        }
                    },
                )
            });
        }
        let mut expires = row().gap(5.).flex_wrap();
        let expiry = s.gifts.expiry.unwrap_or(900);
        for (seconds, label) in [
            (300, "5 min"),
            (900, "15 min"),
            (3600, "1 h"),
            (21600, "6 h"),
            (86400, "24 h"),
        ] {
            expires = expires.child(secondary_button(
                format!("gift-expiry-{seconds}"),
                label,
                None,
                seconds == expiry,
                p,
                move |s| s.gifts.expiry = Some(seconds),
            ))
        }
        body = body
            .child(hint(
                format!("Include files up to {}", format_bytes(inv.max_bytes)),
                p,
            ))
            .child(
                col()
                    .key("gift-files")
                    .h(160.)
                    .w_full()
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(list),
            )
            .child(field(
                "gift-note",
                "Personal note (optional)",
                &s.gifts.note,
                false,
                p,
                |s| &mut s.gifts.note,
            ))
            .child(hint("Link works for", p))
            .child(expires);
        if let Err(reason) = sel.request(&s.gifts.note.text, expiry) {
            body = body.child(hint(reason, p))
        } else {
            actions = actions.child(primary_button(
                "gift-create-btn",
                "Create gift link",
                None,
                p,
                AppState::create_gift_link,
            ))
        }
    } else {
        body = body.child(hint("Checking available files…", p))
    }
    el().key("gift-modal-scrim")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .center()
        .fill(Color::BLACK.alpha(0.52))
        .child(
            col()
                .key("gift-modal-dialog")
                .w(520.)
                .padding(22.)
                .gap(16.)
                .radius(16.)
                .fill(p.card_bg)
                .child(text("Gift book").font(ty::section_title()).color(p.primary))
                .child(body)
                .child(actions),
        )
}

pub fn load_local_cover(s: &mut AppState, book_id: &str) -> bool {
    if s.session.is_some()
        || !book_id.starts_with("local-gift-")
        || !s
            .book_by_id(book_id)
            .is_some_and(|book| book.cover_art_url.as_deref() == Some("gift:cover"))
    {
        return false;
    }
    if s.book_by_id(book_id)
        .and_then(|book| s.covers.needs_fetch(book))
        .is_none()
    {
        return true;
    }
    let (Some(dir), Some(handle)) = (crate::offline::book_dir(book_id), s.handle.clone()) else {
        return true;
    };
    let book_id = book_id.to_owned();
    let epoch = s.auth_epoch;
    s.covers.mark_in_flight(book_id.clone());
    std::thread::spawn(move || {
        let path = dir.join("cover.bin");
        let bytes = path
            .symlink_metadata()
            .ok()
            .filter(|m| m.is_file() && m.len() <= 16 * 1024 * 1024)
            .and_then(|_| std::fs::read(path).ok());
        handle.update(move |s, _| {
            if s.auth_epoch != epoch {
                return;
            }
            match bytes {
                Some(bytes) => {
                    s.covers
                        .store_bytes(book_id, bytes, s.audio.active_book_id.as_deref())
                }
                None => s.covers.mark_failed(book_id),
            }
        });
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_uses_only_available_server_assets() {
        let inventory: Inventory = serde_json::from_value(serde_json::json!({
            "bookId":"b","maxBytes":10,"assets":[
                {"id":"m","kind":"metadata","available":true,"sizeBytes":1},
                {"id":"a","kind":"audio","available":true,"sizeBytes":8},
                {"id":"e","kind":"ebook","available":false,"sizeBytes":8},
                {"id":"s","kind":"alignment","available":true,"sizeBytes":8}
            ]
        }))
        .unwrap();
        assert_eq!(inventory.select("b").unwrap().ids, ["m", "a"]);
    }

    #[test]
    fn private_management_tokens_cannot_be_displayed_as_links() {
        let token = "x".repeat(32);
        let created = |fragment: &str| Created {
            gift_url: format!("https://gift.example/gift#{fragment}"),
            management_token: token.clone(),
            expires_at: 1,
        };
        assert!(created(&token).link().is_err());
        assert!(created("invitation").link().is_ok());
    }

    #[test]
    fn selection_checks_size_dependencies_note_and_expiry() {
        let inventory: Inventory = serde_json::from_value(serde_json::json!({
            "bookId":"b","maxBytes":10,"assets":[
                {"id":"m","kind":"metadata","available":true,"sizeBytes":1},
                {"id":"a","kind":"audio","available":true,"sizeBytes":8},
                {"id":"e","kind":"ebook","available":true,"sizeBytes":8,"requiresAssetIds":["a"]}
            ]
        }))
        .unwrap();
        let mut selection = inventory.select("b").unwrap();
        assert!(selection.request("", 900).is_err());
        selection.ids.retain(|id| id != "a");
        assert!(selection.request("", 900).is_err());
        selection.ids = vec!["m".into(), "a".into()];
        assert!(selection.request(&"a".repeat(1001), 900).is_err());
        assert!(selection.request("", 86401).is_err());
        assert_eq!(
            selection.request("Enjoy", 86400).unwrap(),
            serde_json::json!({"bookId":"b","selectedAssetIds":["m","a"],"personalMessage":"Enjoy","expiresInSeconds":86400})
        );
    }
}
