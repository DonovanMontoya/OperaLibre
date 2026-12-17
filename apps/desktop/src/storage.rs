use std::{collections::HashMap, path::PathBuf};

use rune::ColorScheme;
use rune::credentials::Credentials;
use serde::{Deserialize, Serialize};

const CREDENTIAL_SERVICE: &str = "com.operalibre.desktop.session";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedSessionSecret {
    pub server_url: String,
    pub token: String,
    pub media_token: Option<String>,
    pub username: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopPrefs {
    pub reading: crate::reader::Preferences,
    pub connections: crate::sources::Connections,
    pub last_server_url: String,
    pub appearance: String, // "system" | "light" | "dark"
    pub playback_speed: f32,
    pub master_volume: f32,
    pub library_grid: bool,
    pub last_book_id: Option<String>,
    pub reader_chapters: HashMap<String, usize>,
    pub reader_font_size: f32,
    pub reader_serif: bool,
    pub reader_measure: String, // "narrow" | "standard" | "wide"
    pub reader_paper: String,   // "match" | "parchment" | "sepia" | "walnut"
    pub reader_word_highlight: bool,
    pub reader_paged: bool,
    pub dark_theme: String,
    pub light_theme: String,
    pub stronger_cues: bool,
    pub clips_enabled: bool,
    pub color_vision: String, // "standard" | "red-green" | "blue-yellow" | "monochrome"
    pub queue_book_ids: Vec<String>,
}

impl Default for DesktopPrefs {
    fn default() -> Self {
        Self {
            reading: Default::default(),
            connections: Default::default(),
            last_server_url: "http://127.0.0.1:4920".to_owned(),
            appearance: "system".to_owned(),
            playback_speed: 1.0,
            master_volume: 0.9,
            library_grid: true,
            last_book_id: None,
            reader_chapters: HashMap::new(),
            reader_font_size: 19.0,
            reader_serif: true,
            reader_measure: "standard".to_owned(),
            reader_paper: "match".to_owned(),
            reader_word_highlight: true,
            reader_paged: false,
            dark_theme: "warm".into(),
            light_theme: "parchment".into(),
            stronger_cues: false,
            clips_enabled: false,
            color_vision: "standard".to_owned(),
            queue_book_ids: Vec::new(),
        }
    }
}

impl DesktopPrefs {
    pub fn color_scheme(&self) -> ColorScheme {
        match self.appearance.as_str() {
            "light" => ColorScheme::Light,
            "dark" => ColorScheme::Dark,
            _ => ColorScheme::System,
        }
    }

    pub fn set_color_scheme(&mut self, scheme: ColorScheme) {
        self.appearance = match scheme {
            ColorScheme::Light => "light",
            ColorScheme::Dark => "dark",
            ColorScheme::System => "system",
        }
        .to_owned();
    }
}

fn prefs_path() -> Option<PathBuf> {
    if cfg!(test) || rune::is_headless() {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("OperaLibreDesktop")
                .join("prefs.json"),
        )
    }
    #[cfg(target_os = "windows")]
    {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join("OperaLibreDesktop")
                .join("prefs.json"),
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let home = std::env::var_os("HOME")?;
        Some(
            PathBuf::from(home)
                .join(".config")
                .join("operalibre-desktop")
                .join("prefs.json"),
        )
    }
}

pub fn load_prefs() -> DesktopPrefs {
    let Some(path) = prefs_path() else {
        return DesktopPrefs::default();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return DesktopPrefs::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_prefs(prefs: &DesktopPrefs) {
    let Some(path) = prefs_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(prefs) {
        let _ = std::fs::write(path, json);
    }
}

/// Read saved session credentials off the UI thread (Keychain on macOS, Credential Manager on Windows).
pub fn load_saved_session() -> Option<SavedSessionSecret> {
    let store = Credentials::system();
    let cred = store.read(CREDENTIAL_SERVICE).ok()??;
    serde_json::from_slice(cred.secret()).ok()
}

pub fn read_profile(key: u64) -> Option<SavedSessionSecret> {
    let cred = Credentials::system()
        .read(&format!("{CREDENTIAL_SERVICE}.{key}"))
        .ok()??;
    serde_json::from_slice(cred.secret()).ok()
}

pub fn save_profile(key: u64, secret: &SavedSessionSecret) -> bool {
    if cfg!(test) || rune::is_headless() {
        return false;
    }
    let Ok(bytes) = serde_json::to_vec(secret) else {
        return false;
    };
    Credentials::system()
        .write(
            &format!("{CREDENTIAL_SERVICE}.{key}"),
            &secret.username,
            &bytes,
        )
        .is_ok()
}

pub fn forget_profile(key: u64) {
    let _ = Credentials::system().delete(&format!("{CREDENTIAL_SERVICE}.{key}"));
}

pub fn clear_saved_session() {
    let _ = Credentials::system().delete(CREDENTIAL_SERVICE);
}
