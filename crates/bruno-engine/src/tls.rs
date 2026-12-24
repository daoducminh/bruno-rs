//! TLS setup: which certificates are trusted and sent, and readable errors.

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use rustls::{CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};

use crate::certificate::{Refused, Verifier};
use crate::http::Error;
use crate::network::{Transport, Trust};
use crate::watch::Watch;

type Boxed = Box<dyn ReadWrite>;
pub trait ReadWrite: Read + Write + Send {}
impl<T: Read + Write + Send + ?Sized> ReadWrite for T {}

pub fn wrap(config: &Arc<ClientConfig>, host: &str, socket: Boxed, watch: &Watch) -> Result<Boxed, Error> {
    let name = ServerName::try_from(host.trim_matches(['[', ']']).to_string())
        .map_err(|_| Error::new("Invalid server name"))?;
    let connection = ClientConnection::new(config.clone(), name).map_err(|e| describe(&e))?;
    let mut stream = StreamOwned::new(connection, socket);
    // Handshake now, so certificate problems surface before anything is sent.
    while stream.conn.is_handshaking() {
        stream.conn.complete_io(&mut stream.sock).map_err(|e| error(&e))?;
    }
    if watch.is_on() {
        describe_connection(&stream.conn).into_iter().for_each(|line| watch.note(|| line));
    }
    Ok(Box::new(stream))
}

/// The protocol of a connection, and whom the other end says it is.
fn describe_connection(connection: &ClientConnection) -> Vec<String> {
    let version = connection.protocol_version().map_or(String::new(), |v| format!("{v:?}").replace('_', "."));
    let suite = connection.negotiated_cipher_suite().map_or(String::new(), |s| format!("{:?}", s.suite()));
    let mut lines = vec![format!("SSL connection using {version} / {suite}")];
    let shown = connection.peer_certificates().and_then(<[_]>::first);
    if let Some((_, certificate)) = shown.and_then(|c| x509_parser::parse_x509_certificate(c).ok()) {
        let life = certificate.validity();
        lines.push("Server certificate:".into());
        lines.push(format!("  subject: {}", certificate.subject()));
        lines.push(format!("  issuer: {}", certificate.issuer()));
        lines.push(format!("  valid from {} to {}", life.not_before, life.not_after));
    }
    lines
}

/// The certificates in a file, up to the first one that is broken.
fn read_certificates(file: &Path) -> Vec<CertificateDer<'static>> {
    let pem = std::fs::read(file).unwrap_or_default();
    CertificateDer::pem_slice_iter(&pem).map_while(Result::ok).collect()
}

/// By whom they trust, and the authorities from the file of a client certificate.
type Verifiers = Vec<(Trust, Vec<CertificateDer<'static>>, Arc<Verifier>)>;

/// Reading all trusted certificates takes a few milliseconds, so it happens once for each choice.
static VERIFIERS: Mutex<Verifiers> = Mutex::new(Vec::new());

fn verifier(provider: &Arc<CryptoProvider>, trust: &Trust, more: &[CertificateDer<'static>]) -> Arc<Verifier> {
    let mut verifiers = VERIFIERS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, _, verifier)) = verifiers.iter().find(|(whom, authorities, _)| whom == trust && authorities == more)
    {
        return verifier.clone();
    }
    let asks_system = std::env::var_os("NODE_USE_SYSTEM_CA").is_some_and(|on| on == "1");
    let mut trusted = Vec::new();
    if matches!(trust, Trust::System(_)) || *trust == Trust::Bundled && asks_system {
        trusted.extend(rustls_native_certs::load_native_certs().certs);
    }
    if !matches!(trust, Trust::File(_)) {
        trusted.extend(webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().cloned());
    }
    trusted.extend(trust.file().map(|file| read_certificates(file)).unwrap_or_default());
    if let Some(file) = std::env::var_os("NODE_EXTRA_CA_CERTS") {
        trusted.extend(read_certificates(Path::new(&file)));
    }
    trusted.extend(more.iter().cloned());
    let verifier = Arc::new(Verifier::new(provider.clone(), trusted));
    verifiers.push((trust.clone(), more.to_vec(), verifier.clone()));
    verifier
}

/// What the other end has to show, and what this one shows when it is asked.
pub fn config(t: &Transport) -> Result<Arc<ClientConfig>, Error> {
    // ring builds everywhere; its missing post-quantum key exchange does not matter here.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| describe(&e))?;
    let own = t.identity.as_ref().map(|identity| identity.own()).transpose()?;
    let more = own.map_or(&[][..], |own| &own.authorities);
    let verifier = match t.insecure {
        true => Arc::new(Verifier::new(provider.clone(), more.iter().cloned())),
        false => verifier(&provider, &t.trust, more),
    };
    let shown = own.and_then(|own| {
        let certificates = match own.certificates.as_slice() {
            [alone] => verifier.issuers(alone),
            all => all.to_vec(),
        };
        Some(SingleCertAndKey::from(CertifiedKey::new(certificates, own.key.clone()?)))
    });
    let check: Arc<dyn ServerCertVerifier> = if t.insecure { Arc::new(AcceptAny(provider)) } else { verifier };
    let builder = builder.dangerous().with_custom_certificate_verifier(check);
    let mut config = match shown {
        Some(shown) => builder.with_client_cert_resolver(Arc::new(shown)),
        None => builder.with_no_client_auth(),
    };
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

pub fn error(e: &io::Error) -> Error {
    match e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()) {
        Some(tls) => describe(tls),
        None if e.kind() == io::ErrorKind::UnexpectedEof => Error::coded(
            "ECONNRESET",
            "Client network socket disconnected before secure TLS connection was established",
        ),
        None => Error::new(e.to_string()),
    }
}

fn describe(e: &rustls::Error) -> Error {
    match e {
        rustls::Error::InvalidCertificate(CertificateError::Other(other)) => match other.0.downcast_ref::<Refused>() {
            Some(refused) => Error::coded(refused.code, refused.message.clone()),
            None => Error::new(e.to_string()),
        },
        rustls::Error::InvalidMessage(_) => Error::coded("EPROTO", "write EPROTO: wrong version number"),
        e => Error::new(e.to_string()),
    }
}

/// `--insecure`: any certificate will do.
#[derive(Debug)]
struct AcceptAny(Arc<CryptoProvider>);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        _: &CertificateDer,
        _: &[CertificateDer],
        _: &ServerName,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
