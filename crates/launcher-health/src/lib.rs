//! Wire format shared by the release launcher and the server's health route.
use serde::{Deserialize, Serialize};

pub const PUBLIC_KEY_FILE: &str = "operalibre-server.pub";
pub const CHALLENGE: &str = "x-operalibre-launcher-challenge";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub ok: bool,
    // Managed rollbacks can restart a pre-identity server. The launcher
    // requires server_id and an authenticated proof for every browser open.
    #[serde(default)]
    pub server_id: String,
    #[serde(default)]
    pub scanning: bool,
    pub ready: bool,
    #[serde(default)]
    pub catalogue_error: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launcher_proof: Option<Vec<u8>>,
}

impl Health {
    /// Both sides describe the same TCP connection. A response from another
    /// port, process, request or stage of startup cannot stand in for this one.
    pub fn message(&self, challenge: &str, pid: u32, port: u16, client_port: u16) -> String {
        format!(
            "OperaLibre launcher v1\n{challenge}\n{pid}\n{port}\n{client_port}\n{}\n{}\n{}\n{}\n{}",
            self.ok, self.scanning, self.ready, self.catalogue_error, self.server_id
        )
    }
}
