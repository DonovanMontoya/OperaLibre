//! Domain-separated signature for the gathered peer description.
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signer, SigningKey};
use serde::Serialize;

const PEER_CONTEXT: &[u8] = b"operalibre-gift-peer-offer-v1\0";
const MAX_OFFER: usize = 64 * 1024;

/// The offer must contain the complete, gathered SDP including ICE candidates.
/// The challenge is a fresh 32-byte random value supplied by the recipient.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PeerOffer<'a> {
    pub(crate) version: u8,
    pub(crate) gift_id: &'a str,
    pub(crate) room: &'a str,
    pub(crate) expires_at: u64,
    pub(crate) archive_size: u64,
    pub(crate) archive_sha256: &'a str,
    pub(crate) generation: u64,
    pub(crate) offset: u64,
    pub(crate) prefix_sha256: &'a str,
    pub(crate) challenge: &'a str,
    pub(crate) offer: &'a str,
}

#[derive(Serialize)]
pub(crate) struct SignedPeerOffer {
    pub(crate) payload: String,
    pub(crate) signature: String,
}

/// Sign only after checking that these values come from the selected archive,
/// link, recovery request, and actual local description, not broker assertions.
pub(crate) fn sign_peer_offer(
    offer: &PeerOffer<'_>,
    signing: &SigningKey,
) -> anyhow::Result<SignedPeerOffer> {
    let valid_id = |s: &str| {
        (16..=128).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    let valid_hash = |s: &str| {
        s.len() == 64
            && s.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    let challenge = URL_SAFE_NO_PAD.decode(offer.challenge)?;
    anyhow::ensure!(
        offer.version == 1
            && valid_id(offer.gift_id)
            && valid_id(offer.room)
            && offer.expires_at <= crate::share_broker::MAX_GENERATION
            && offer.expires_at > 0
            && offer.archive_size > 0
            && offer.archive_size <= 25 * 1024 * 1024 * 1024
            && valid_hash(offer.archive_sha256)
            && offer.generation <= crate::share_broker::MAX_GENERATION
            && offer.offset <= offer.archive_size
            && valid_hash(offer.prefix_sha256)
            && challenge.len() == 32
            && URL_SAFE_NO_PAD.encode(challenge) == offer.challenge
            && !offer.offer.is_empty()
            && offer.offer.len() <= MAX_OFFER,
        "invalid peer offer"
    );
    let payload = serde_json::to_vec(offer)?;
    let mut message = Vec::with_capacity(PEER_CONTEXT.len() + payload.len());
    message.extend_from_slice(PEER_CONTEXT);
    message.extend_from_slice(&payload);
    Ok(SignedPeerOffer {
        payload: URL_SAFE_NO_PAD.encode(payload),
        signature: URL_SAFE_NO_PAD.encode(signing.sign(&message).to_bytes()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[expect(
        clippy::disallowed_methods,
        reason = "writes a test interoperability fixture"
    )]
    #[test]
    fn peer_offer_signs_domain_separated_exact_payload() {
        use ed25519_dalek::{Signature, Verifier};
        let signing = SigningKey::from_bytes(&[1; 32]);
        let challenge = URL_SAFE_NO_PAD.encode([3_u8; 32]);
        let hash = "a".repeat(64);
        let mut offer = PeerOffer {
            version: 1,
            gift_id: "gift____________",
            room: "room____________",
            expires_at: 200,
            archive_size: 22,
            archive_sha256: &hash,
            generation: 2,
            offset: 4,
            prefix_sha256: &hash,
            challenge: &challenge,
            offer: "v=0\r\na=candidate:1\r\n",
        };
        let signed = sign_peer_offer(&offer, &signing).unwrap();
        let payload = URL_SAFE_NO_PAD.decode(&signed.payload).unwrap();
        let signature =
            Signature::from_slice(&URL_SAFE_NO_PAD.decode(&signed.signature).unwrap()).unwrap();
        let mut message = PEER_CONTEXT.to_vec();
        message.extend_from_slice(&payload);
        assert!(signing.verifying_key().verify(&message, &signature).is_ok());
        assert!(
            signing
                .verifying_key()
                .verify(&payload, &signature)
                .is_err()
        );
        offer.offset = 23;
        assert!(sign_peer_offer(&offer, &signing).is_err());
        if let Some(path) = std::env::var_os("OPERALIBRE_PEER_FIXTURE_PATH") {
            let fixture = serde_json::json!({"signed":signed,"publicKey":URL_SAFE_NO_PAD.encode(signing.verifying_key().to_bytes()),"binding":serde_json::from_slice::<serde_json::Value>(&payload).unwrap()});
            std::fs::write(path, serde_json::to_vec(&fixture).unwrap()).unwrap();
        }
    }
}
