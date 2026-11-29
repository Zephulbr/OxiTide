//! TLS to a TIDAL Connect device (TC-D7).
//!
//! Receivers present a leaf issued by "TIDAL TS CA" with no CN and no
//! subjectAltName, and are reached by IP. TIDAL's own controller verifies the
//! chain against its embedded CA bundle and skips the name check
//! (`checkServerIdentity: () => null`, `rejectUnauthorized: true`). This does
//! the same, as the probe did: the chain, its validity dates and the
//! server-auth usage are checked; the name is not.
//!
//! The only anchors are the two certificates of that bundle. There is no OS
//! store, no Mozilla roots and no `ws://` path anywhere in this crate. A test
//! CA enters only through [`Trust::from_ca_der`], which exists in test builds
//! of this crate alone, so no configuration can reach it.

use std::sync::{Arc, Mutex, OnceLock};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::Resumption;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, TrustAnchor, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};

use crate::error::{Error, Result};

/// TIDAL's Connect CA bundle as shipped in TIDAL desktop 2.48.0
/// (`app/main/tidalConnect/websocket.js`): "TIDAL TS CA", then "TIDAL Root
/// CA". The probe's two certificates (`tools/connect-probe/src/tls.rs`), whose
/// SHA-256 fingerprints a test pins.
pub const TIDAL_CONNECT_CA_PEM: &str = include_str!("tidal_connect_ca.pem");

/// The name handed to rustls. Receivers are reached by IP and the name is
/// never checked, so a fixed placeholder stands in: with SNI off it never
/// goes on the wire, and nothing rustls keeps or reports carries the
/// device's address.
const PLACEHOLDER_NAME: &str = "tidal-connect-device.invalid";

/// The trust anchors a connection verifies against.
#[derive(Clone)]
pub(crate) struct Trust {
    anchors: Arc<Vec<TrustAnchor<'static>>>,
}

impl Trust {
    /// TIDAL's Connect CA, parsed once.
    pub(crate) fn tidal() -> Result<Self> {
        static ANCHORS: OnceLock<std::result::Result<Arc<Vec<TrustAnchor<'static>>>, String>> =
            OnceLock::new();
        ANCHORS
            .get_or_init(|| parse_bundle(TIDAL_CONNECT_CA_PEM).map(Arc::new))
            .clone()
            .map(|anchors| Self { anchors })
            .map_err(Error::TlsConfig)
    }

    /// A test CA instead of TIDAL's. Test builds of this crate, or the
    /// `test-support` feature (other crates' tests) only.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_ca_der(der: &[u8]) -> Self {
        let cert = CertificateDer::from(der.to_vec());
        let anchor = webpki::anchor_from_trusted_cert(&cert)
            .expect("test CA")
            .to_owned();
        Self {
            anchors: Arc::new(vec![anchor]),
        }
    }

    #[cfg(test)]
    pub(crate) fn anchor_count(&self) -> usize {
        self.anchors.len()
    }
}

fn parse_bundle(pem: &str) -> std::result::Result<Vec<TrustAnchor<'static>>, String> {
    let mut anchors = Vec::new();
    for cert in CertificateDer::pem_slice_iter(pem.as_bytes()) {
        let cert = cert.map_err(|e| format!("CA bundle: {e:?}"))?;
        let anchor =
            webpki::anchor_from_trusted_cert(&cert).map_err(|e| format!("CA bundle: {e:?}"))?;
        anchors.push(anchor.to_owned());
    }
    if anchors.len() != 2 {
        return Err(format!(
            "CA bundle: expected 2 certificates, found {}",
            anchors.len()
        ));
    }
    Ok(anchors)
}

/// Verifies a device's chain against [`Trust`] without a name check, and
/// keeps why a chain failed so the caller can tell a foreign certificate
/// from any other TLS failure. One per connection attempt.
#[derive(Debug)]
pub(crate) struct Verifier {
    anchors: Arc<Vec<TrustAnchor<'static>>>,
    provider: Arc<CryptoProvider>,
    failure: Mutex<Option<String>>,
}

impl std::fmt::Debug for Trust {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Trust({} anchors)", self.anchors.len())
    }
}

impl Verifier {
    /// Why the chain was rejected, if it was.
    pub(crate) fn failure(&self) -> Option<String> {
        self.failure.lock().unwrap().clone()
    }

    fn check(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        now: UnixTime,
    ) -> std::result::Result<(), webpki::Error> {
        let cert = webpki::EndEntityCert::try_from(end_entity)?;
        cert.verify_for_usage(
            self.provider.signature_verification_algorithms.all,
            &self.anchors,
            intermediates,
            now,
            // An extended key usage, when present, must include serverAuth
            // (webpki's rule, as in every rustls client and the probe).
            webpki::KeyUsage::server_auth(),
            None,
            None,
        )?;
        Ok(())
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        match self.check(end_entity, intermediates, now) {
            Ok(()) => Ok(ServerCertVerified::assertion()),
            Err(e) => {
                let reason = format!("{e:?}");
                *self.failure.lock().unwrap() = Some(reason.clone());
                Err(rustls::Error::General(format!(
                    "certificate not from TIDAL's Connect CA: {reason}"
                )))
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// A client config for one connection attempt: `trust` as the only anchors,
/// no client certificate, no SNI, no session resumption (every connection
/// verifies the chain afresh and nothing is kept between devices).
pub(crate) fn client_config(trust: &Trust) -> Result<(Arc<ClientConfig>, Arc<Verifier>)> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(Verifier {
        anchors: trust.anchors.clone(),
        provider: provider.clone(),
        failure: Mutex::new(None),
    });
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| Error::TlsConfig(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    config.enable_sni = false;
    config.resumption = Resumption::disabled();
    Ok((Arc::new(config), verifier))
}

/// The server name for [`tokio_rustls::TlsConnector::connect`].
pub(crate) fn placeholder_name() -> ServerName<'static> {
    ServerName::try_from(PLACEHOLDER_NAME).expect("a valid DNS name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Certs;

    fn verifier(trust: &Trust) -> Arc<Verifier> {
        client_config(trust).unwrap().1
    }

    fn bundle() -> Vec<CertificateDer<'static>> {
        CertificateDer::pem_slice_iter(TIDAL_CONNECT_CA_PEM.as_bytes())
            .map(|c| c.unwrap())
            .collect()
    }

    #[test]
    fn the_embedded_bundle_is_the_two_tidal_cas() {
        use sha2::{Digest, Sha256};
        assert_eq!(Trust::tidal().unwrap().anchor_count(), 2);
        let fingerprints: Vec<String> = bundle()
            .iter()
            .map(|der| {
                Sha256::digest(der.as_ref())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect()
            })
            .collect();
        assert_eq!(
            fingerprints,
            [
                // TIDAL TS CA
                "98cdb46a2303843d248bb276cdc82eba60aaafde12443c5e67d67a4daa7915fe",
                // TIDAL Root CA
                "88704ee395200e9d07654ea1469d3d9f339304516a1a95b57bde9fdf5b3256d9",
            ]
        );
    }

    #[test]
    fn a_ca_certificate_is_not_accepted_as_a_server_leaf() {
        // The TS CA itself (CA:TRUE) is not a valid end entity.
        let v = verifier(&Trust::tidal().unwrap());
        assert!(v.check(&bundle()[0], &[], UnixTime::now()).is_err());
    }

    #[test]
    fn a_leaf_from_another_ca_fails_against_tidals_bundle() {
        let certs = Certs::generate();
        let v = verifier(&Trust::tidal().unwrap());
        let err = v.check(&certs.leaf, &[], UnixTime::now()).unwrap_err();
        assert!(matches!(err, webpki::Error::UnknownIssuer), "{err:?}");
    }

    #[test]
    fn the_test_ca_accepts_its_leaf_without_a_name() {
        let certs = Certs::generate();
        let v = verifier(&Trust::from_ca_der(&certs.ca));
        v.check(&certs.leaf, &[], UnixTime::now()).unwrap();
    }

    #[test]
    fn a_leaf_without_server_auth_usage_fails() {
        let certs = Certs::generate();
        let v = verifier(&Trust::from_ca_der(&certs.ca));
        assert!(v
            .check(&certs.client_only_leaf, &[], UnixTime::now())
            .is_err());
    }

    #[test]
    fn a_leaf_from_a_rogue_ca_fails_and_the_reason_is_kept() {
        let certs = Certs::generate();
        let v = verifier(&Trust::from_ca_der(&certs.ca));
        let name = placeholder_name();
        let result = v.verify_server_cert(&certs.rogue_leaf, &[], &name, &[], UnixTime::now());
        assert!(result.is_err());
        assert!(v.failure().unwrap().contains("UnknownIssuer"));
    }

    #[test]
    fn an_expired_leaf_fails() {
        let certs = Certs::generate();
        let v = verifier(&Trust::from_ca_der(&certs.ca));
        let later = UnixTime::since_unix_epoch(std::time::Duration::from_secs(4_200_000_000));
        assert!(v.check(&certs.leaf, &[], later).is_err());
    }

    #[test]
    fn the_config_sends_no_sni_or_alpn() {
        let (config, _) = client_config(&Trust::tidal().unwrap()).unwrap();
        assert!(!config.enable_sni);
        assert!(config.alpn_protocols.is_empty());
    }
}
