//! RFC 7250 raw public keys. Verify both the enrolled Ed25519 SPKI and the
//! CertificateVerify transcript. TLS 1.2, PSKs, early data and tickets are off.
use super::{policy::Binding, state_io::*};
use rustls::{
    ClientConfig, DigitallySignedStruct, DistinguishedName, Error, ServerConfig, SignatureScheme,
    client::{
        AlwaysResolvesClientRawPublicKeys, Resumption,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{CryptoProvider, verify_tls13_signature_with_raw_key},
    pki_types::{
        CertificateDer, PrivatePkcs8KeyDer, ServerName, SubjectPublicKeyInfoDer, UnixTime,
    },
    server::{
        AlwaysResolvesServerRawPublicKeys, NoServerSessionStorage,
        danger::{ClientCertVerified, ClientCertVerifier},
    },
    sign::CertifiedKey,
    version::TLS13,
};
use std::{result::Result as TlsResult, sync::Arc};
use tokio::net::TcpStream;
use tokio_rustls::{TlsAcceptor, TlsConnector, TlsStream};

// Match the existing target's sole provider on macOS and static Linux.
// Rotate the provider together with the target when hybrid KEX is available.
#[expect(
    deprecated,
    reason = "same ring provider as the current node, no hybrid KEX"
)]
fn provider() -> Arc<CryptoProvider> {
    rustls::crypto::ring::default_provider().into()
}

// RFC 8410 id-Ed25519, absent parameters and a 32-byte BIT STRING.
const SPKI: &[u8] = &[
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];
#[derive(Debug)]
struct Pin([u8; 32]);
impl Pin {
    fn verify(
        &self,
        cert: &CertificateDer<'_>,
        rest: &[CertificateDer<'_>],
    ) -> TlsResult<(), Error> {
        if !rest.is_empty() || cert.as_ref().strip_prefix(SPKI) != Some(self.0.as_slice()) {
            return Err(Error::General("unenrolled device key".into()));
        }
        Ok(())
    }
}

macro_rules! signatures {
    () => {
        fn requires_raw_public_keys(&self) -> bool {
            true
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![SignatureScheme::ED25519]
        }
        fn verify_tls12_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &DigitallySignedStruct,
        ) -> TlsResult<HandshakeSignatureValid, Error> {
            Err(Error::General("requires TLS 1.3".into()))
        }
        fn verify_tls13_signature(
            &self,
            msg: &[u8],
            cert: &CertificateDer<'_>,
            sig: &DigitallySignedStruct,
        ) -> TlsResult<HandshakeSignatureValid, Error> {
            self.verify(cert, &[])?;
            if sig.scheme != SignatureScheme::ED25519 {
                return Err(Error::General("wrong signature algorithm".into()));
            }
            verify_tls13_signature_with_raw_key(
                msg,
                &SubjectPublicKeyInfoDer::from(cert.as_ref()),
                sig,
                &provider().signature_verification_algorithms,
            )
        }
    };
}
impl ClientCertVerifier for Pin {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        leaf: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> TlsResult<ClientCertVerified, Error> {
        self.verify(leaf, chain)?;
        Ok(ClientCertVerified::assertion())
    }
    signatures!();
}
impl ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> TlsResult<ServerCertVerified, Error> {
        self.verify(leaf, chain)?;
        Ok(ServerCertVerified::assertion())
    }
    signatures!();
}

fn credentials(bytes: Vec<u8>, expected: [u8; 32]) -> Result<Arc<CertifiedKey>> {
    let key = provider()
        .key_provider
        .load_private_key(PrivatePkcs8KeyDer::from(bytes).into())
        .map_err(|_| bad("invalid Ed25519 private key"))?;
    let spki = CertificateDer::from(
        key.public_key()
            .ok_or_else(|| bad("missing public key"))?
            .as_ref()
            .to_vec(),
    );
    Pin(expected)
        .verify(&spki, &[])
        .map_err(|_| bad("wrong device private key"))?;
    Ok(Arc::new(CertifiedKey::new(vec![spki], key)))
}

pub async fn handshake(
    s: TcpStream,
    client: bool,
    b: &Binding,
    secret: Vec<u8>,
) -> Result<TlsStream<TcpStream>> {
    let tls = if client {
        let mut cfg = ClientConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&TLS13])
            .map_err(|_| bad("TLS 1.3 unavailable"))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pin(b.target)))
            .with_client_cert_resolver(Arc::new(AlwaysResolvesClientRawPublicKeys::new(
                credentials(secret, b.source)?,
            )));
        cfg.enable_sni = false;
        cfg.resumption = Resumption::disabled();
        cfg.enable_early_data = false;
        cfg.alpn_protocols = vec![b.alpn.clone()];
        let name = ServerName::try_from("peer.invalid").map_err(|_| bad("invalid peer name"))?;
        TlsStream::Client(TlsConnector::from(Arc::new(cfg)).connect(name, s).await?)
    } else {
        let mut cfg = ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(&[&TLS13])
            .map_err(|_| bad("TLS 1.3 unavailable"))?
            .with_client_cert_verifier(Arc::new(Pin(b.source)))
            .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(
                credentials(secret, b.target)?,
            )));
        cfg.send_tls13_tickets = 0;
        cfg.session_storage = Arc::new(NoServerSessionStorage {});
        cfg.max_early_data_size = 0;
        cfg.alpn_protocols = vec![b.alpn.clone()];
        TlsStream::Server(TlsAcceptor::from(Arc::new(cfg)).accept(s).await?)
    };
    let state = tls.get_ref().1;
    if state.alpn_protocol() != Some(b.alpn.as_slice())
        || state.protocol_version() != Some(rustls::ProtocolVersion::TLSv1_3)
        || !state.peer_certificates().is_some_and(|v| v.len() == 1)
    {
        return Err(bad("wrong device context"));
    }
    Ok(tls)
}
