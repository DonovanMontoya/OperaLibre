//! Shared TLS policy for outbound server and gift transport requests.
use std::sync::{Arc, LazyLock};

/// Start every outbound HTTP client here. Certificates are checked against the
/// bundled Mozilla roots rather than the host's store, which minimal NAS and
/// container installs often lack.
pub fn http_client_builder() -> reqwest::ClientBuilder {
    static TLS: LazyLock<rustls::ClientConfig> = LazyLock::new(outbound_tls_config);
    reqwest::Client::builder().tls_backend_preconfigured(TLS.clone())
}

/// rustls runs on aws-lc-rs, whose defaults offer the hybrid X25519MLKEM768
/// key exchange first, so recorded traffic stays private even against a
/// future quantum computer. Servers without it fall back to X25519.
fn outbound_tls_config() -> rustls::ClientConfig {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .expect("aws-lc-rs supports the default TLS versions")
    .with_root_certificates(roots)
    .with_no_client_auth()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbound_tls_offers_hybrid_post_quantum_key_exchange_first() {
        let config = outbound_tls_config();
        let groups: Vec<_> = config
            .crypto_provider()
            .kx_groups
            .iter()
            .map(|group| group.name())
            .collect();
        assert_eq!(
            groups.first(),
            Some(&rustls::NamedGroup::X25519MLKEM768),
            "{groups:?}"
        );
        assert!(groups.contains(&rustls::NamedGroup::X25519), "{groups:?}");
    }
}
