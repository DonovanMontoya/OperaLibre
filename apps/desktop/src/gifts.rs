use crate::{
    admin_api,
    api::Session,
    state::{AppState, update_for_session},
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Inventory {
    book_id: String,
    max_bytes: u64,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Asset {
    id: String,
    kind: String,
    available: bool,
    size_bytes: u64,
    disabled_reason: Option<String>,
}

pub struct Selection {
    ids: Vec<String>,
    pub summary: String,
}

impl Inventory {
    fn select(self, book: &str) -> Result<Selection, String> {
        let invalid = "No usable gift selection. Check the files and the server size limit.";
        if self.book_id != book || self.assets.len() > 256 {
            return Err(invalid.into());
        }
        let mut ids = Vec::new();
        let mut bytes = 0u64;
        let mut audio = 0;
        let (mut metadata, mut ebook, mut cover) = (false, false, false);
        for asset in self.assets {
            if !asset.available || asset.disabled_reason.is_some() {
                continue;
            }
            match asset.kind.as_str() {
                "metadata" => metadata = true,
                "audio" => audio += 1,
                "ebook" if !ebook => ebook = true,
                "cover" if !cover => cover = true,
                _ => continue,
            }
            if asset.id.is_empty() || ids.contains(&asset.id) {
                return Err(invalid.into());
            }
            bytes = bytes.checked_add(asset.size_bytes).ok_or(invalid)?;
            ids.push(asset.id);
        }
        if !metadata || (audio == 0 && !ebook) || bytes > self.max_bytes {
            return Err(invalid.into());
        }
        let mut parts = vec!["Metadata".to_owned()];
        if audio > 0 {
            parts.push(format!("Audio ({audio})"));
        }
        if ebook {
            parts.push("Ebook".into());
        }
        if cover {
            parts.push("Cover".into());
        }
        parts.push(crate::admin_models::format_bytes(bytes));
        Ok(Selection {
            ids,
            summary: parts.join(" · "),
        })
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
    fn link(self) -> Result<String, String> {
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
            || self.management_token.len() < 32
            || self.gift_url.contains(&self.management_token)
            || self.expires_at <= 0
        {
            return Err(invalid.into());
        }
        Ok(self.gift_url)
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
        self.admin.gift_modal_book_id = Some(book_id.to_owned());
        self.admin.gift_generated_link = None;
        self.admin.gift_selection = None;
        let request = crate::api::next_write_ms();
        self.admin.gift_request = request;
        if self.demo_mode {
            self.admin.gift_selection = Some(Selection {
                ids: vec![],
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
                    Err(error) => {
                        s.admin.gift_modal_book_id = None;
                        s.show_toast(error, true);
                    }
                }
            });
        });
    }

    pub fn create_gift_link(&mut self) {
        let Some(book) = self.admin.gift_modal_book_id.clone() else {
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
        self.admin.gift_sending = true;
        let request = self.admin.gift_request;
        let body =
            serde_json::json!({"bookId":book,"selectedAssetIds":items.ids,"expiresInSeconds":900});
        std::thread::spawn(move || {
            let result = admin_api::auth_post_json(&session, "/api/shares/selected", &body, 120)
                .and_then(Created::link);
            update_for_session(&handle, session, move |s, _| {
                s.admin.gift_sending = false;
                if s.admin.gift_request != request {
                    return;
                }
                match result {
                    Ok(link) => s.admin.gift_generated_link = Some(link),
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
            self.admin.gift_modal_book_id = None;
            self.admin.gift_generated_link = None;
            self.admin.gift_selection = None;
        }
    }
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
}
