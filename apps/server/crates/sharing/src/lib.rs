//! Gift signaling, ICE configuration, peer authentication and archive transport.
//! The server owns invitations, persistent recovery state and archive selection.
use operalibre_http_client::http_client_builder;

pub mod crypto;
mod peer_offer;
pub mod share_broker;
pub mod share_cloudflare;
pub mod share_connectivity;
mod share_peer_proof;
pub mod share_sender;
pub mod share_service;
pub mod share_transfer;

pub const GIFT_MAX_LIFETIME_SECONDS: u64 = 24 * 60 * 60;
