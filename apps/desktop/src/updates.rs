use std::path::PathBuf;
use std::process::{Command, Stdio};

use rune::Tx;
use serde::Deserialize;

use crate::state::AppState;

#[derive(Deserialize)]
pub struct Offer {
    pub version: Option<String>,
    digest: Option<String>,
    pub message: String,
}

#[derive(Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    Checked(Offer),
    Installing,
    Failed(String),
    Installed,
}

struct InstalledApp {
    bundle: PathBuf,
    updater: PathBuf,
}

impl InstalledApp {
    fn find() -> Option<Self> {
        if !cfg!(target_os = "macos") || rune::is_headless() {
            return None;
        }
        let binary = std::env::current_exe().ok()?;
        let contents = binary.parent()?.parent()?;
        let bundle = contents.parent()?;
        let updater = contents.join("MacOS/operalibre-desktop-updater");
        (bundle.extension().is_some_and(|ext| ext == "app") && updater.is_file()).then(|| Self {
            bundle: bundle.to_owned(),
            updater,
        })
    }

    fn command(&self, action: &str) -> Command {
        let mut command = Command::new(&self.updater);
        command.arg(action).arg(&self.bundle);
        command
    }

    fn run(&self, action: &str, args: &[&str]) -> Result<Vec<u8>, String> {
        let output = self
            .command(action)
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            let detail = String::from_utf8_lossy(&output.stderr);
            Err(if detail.trim().is_empty() {
                "The updater stopped unexpectedly. Try checking again.".into()
            } else {
                detail.trim().into()
            })
        }
    }

    fn relaunch(&self, tx: &mut Tx) -> Result<(), String> {
        self.command("relaunch")
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        tx.quit();
        Ok(())
    }
}

impl AppState {
    pub fn check_for_updates(&mut self) {
        self.show_updates = true;
        if matches!(
            self.update_status,
            UpdateStatus::Checking | UpdateStatus::Installing | UpdateStatus::Installed
        ) {
            return;
        }
        let Some(app) = InstalledApp::find() else {
            self.update_status =
                UpdateStatus::Failed("Updates are available from the macOS app bundle.".into());
            return;
        };
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.update_status = UpdateStatus::Checking;
        std::thread::spawn(move || {
            let result = app.run("check", &[]).and_then(|bytes| {
                serde_json::from_slice(&bytes)
                    .map_err(|_| "The updater returned an unreadable response.".into())
            });
            handle.update(move |s, _| {
                s.update_status = result.map_or_else(UpdateStatus::Failed, UpdateStatus::Checked);
            });
        });
    }

    pub fn install_update(&mut self) {
        let UpdateStatus::Checked(offer) = &self.update_status else {
            return;
        };
        let (Some(version), Some(digest)) = (offer.version.clone(), offer.digest.clone()) else {
            return;
        };
        let (Some(app), Some(handle)) = (InstalledApp::find(), self.handle.clone()) else {
            return;
        };
        self.update_status = UpdateStatus::Installing;
        std::thread::spawn(move || {
            let result = app.run("install", &[&version, &digest]);
            handle.update(move |s, tx| {
                if let Err(message) = result {
                    s.update_status = UpdateStatus::Failed(message);
                    return;
                }
                s.update_status = UpdateStatus::Installed;
                if app.relaunch(tx).is_err() {
                    s.show_updates = true;
                }
            });
        });
    }
}
