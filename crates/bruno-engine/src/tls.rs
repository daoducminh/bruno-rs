//! TLS setup: which certificates are trusted and sent, and readable errors.

use std::collections::BTreeMap;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use bruno_core::pem::unlock;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::sign::{CertifiedKey, SingleCertAndKey};
use rustls::{CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use x509_parser::prelude::{FromDer, X509Certificate};

use crate::certificate::{Refused, Verifier};
use crate::http::{Error, Identity, Transport};

type Boxed = Box<dyn ReadWrite>;
pub trait ReadWrite: Read + Write + Send {}
impl<T: Read + Write + Send + ?Sized> ReadWrite for T {}

pub fn wrap<S: Read + Write + Send + 'static>(t: &Transport, host: &str, socket: S) -> Result<Boxed, Error> {
    let name = ServerName::try_from(host.trim_matches(['[', ']']).to_string())
        .map_err(|_| Error::new("Invalid server name"))?;
    let connection = ClientConnection::new(Arc::new(config(t)?), name).map_err(|e| describe(&e))?;
    let mut stream = StreamOwned::new(connection, socket);
    // Handshake now, so certificate problems surface before anything is sent.
    while stream.conn.is_handshaking() {
        stream.conn.complete_io(&mut stream.sock).map_err(|e| error(&e))?;
    }
    Ok(Box::new(stream))
}

fn read_certs(path: &Path) -> io::Result<Vec<CertificateDer<'static>>> {
    rustls_pemfile::certs(&mut BufReader::new(std::fs::File::open(path)?)).collect()
}

/// By certificate file, and whether everyone's authorities count too.
type Verifiers = BTreeMap<(Option<PathBuf>, bool), Arc<Verifier>>;

/// Reading all trusted certificates takes a few milliseconds, so it happens once for each choice.
static VERIFIERS: Mutex<Verifiers> = Mutex::new(BTreeMap::new());

fn verifier(provider: &Arc<CryptoProvider>, t: &Transport) -> Result<Arc<Verifier>, Error> {
    let everyone = t.ca_file.is_none() || !t.ignore_truststore;
    let mut verifiers = VERIFIERS.lock().unwrap_or_else(PoisonError::into_inner);
    let choice = (t.ca_file.clone(), everyone);
    if let Some(verifier) = verifiers.get(&choice) {
        return Ok(verifier.clone());
    }
    let mut trusted = Vec::new();
    if everyone {
        trusted.extend(rustls_native_certs::load_native_certs().certs);
        trusted.extend(webpki_root_certs::TLS_SERVER_ROOT_CERTS.iter().cloned());
    }
    if let Some(file) = &t.ca_file {
        trusted.extend(
            read_certs(file).map_err(|e| Error::new(format!("Invalid CA certificate file {}: {e}", file.display())))?,
        );
    }
    if let Some(extra) = std::env::var_os("NODE_EXTRA_CA_CERTS") {
        trusted.extend(read_certs(Path::new(&extra)).unwrap_or_default());
    }
    let verifier = Arc::new(Verifier::new(provider.clone(), trusted));
    verifiers.insert(choice, verifier.clone());
    Ok(verifier)
}

fn config(t: &Transport) -> Result<ClientConfig, Error> {
    // ring builds everywhere; its missing post-quantum key exchange does not matter here.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| describe(&e))?;
    let verifier: Arc<dyn ServerCertVerifier> =
        if t.insecure { Arc::new(AcceptAny(provider.clone())) } else { verifier(&provider, t)? };
    let builder = builder.dangerous().with_custom_certificate_verifier(verifier);
    let mut config = match &t.identity {
        Some(id) if id.cert.is_some() || id.pfx.is_some() => match identity(id, &provider)? {
            Some(own) => builder.with_client_cert_resolver(Arc::new(own)),
            None => builder.with_no_client_auth(),
        },
        _ => builder.with_no_client_auth(),
    };
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// The certificate to show a server that asks for one. With a key of another kind than the
/// certificate's there is none.
fn identity(id: &Identity, provider: &CryptoProvider) -> Result<Option<SingleCertAndKey>, Error> {
    let read = |p: &Path| std::fs::read(p).map_err(|e| Error::new(format!("{}: {e}", p.display())));
    let (certs, key): (_, PrivateKeyDer) = if let Some(pfx) = &id.pfx {
        let store = p12_keystore::KeyStore::from_pkcs12(&read(pfx)?, &id.passphrase)
            .map_err(|_| Error::new("mac verify failure"))?;
        let (_, chain) = store.private_key_chain().ok_or_else(|| Error::new("The pfx file holds no private key"))?;
        let certs = chain.chain().iter().map(|c| CertificateDer::from(c.as_der().to_vec())).collect();
        (certs, PrivatePkcs8KeyDer::from(chain.key().to_vec()).into())
    } else {
        let (Some(cert), Some(key)) = (&id.cert, &id.key) else {
            return Err(Error::new("Incomplete client certificate"));
        };
        let certs = read_certs(cert).ok().filter(|certs| !certs.is_empty());
        let mut pem = String::from_utf8_lossy(&read(key)?).into_owned();
        if pem.contains("ENCRYPTED") {
            pem = unlock(&pem, &id.passphrase)
                .ok_or_else(|| Error::new("error:1C800064:Provider routines::bad decrypt"))?;
        }
        let key = rustls_pemfile::private_key(&mut pem.as_bytes()).ok().flatten();
        let certs = certs.ok_or_else(|| Error::new("error:0480006C:PEM routines::no start line"))?;
        (certs, key.ok_or_else(|| Error::new("error:1E08010C:DECODER routines::unsupported"))?)
    };
    let kind = |spki: &[u8]| spki.get(..24).map(<[u8]>::to_vec);
    let own = CertifiedKey::new(certs, provider.key_provider.load_private_key(key).map_err(|e| describe(&e))?);
    let key = own.key.public_key();
    let certificate =
        own.cert.first().and_then(|c| X509Certificate::from_der(c).ok()).map(|(_, c)| c.public_key().raw.to_vec());
    match (key, certificate) {
        (Some(key), Some(certificate)) if key.as_ref() != certificate => match kind(&key) == kind(&certificate) {
            true => Err(Error::new("error:05800074:x509 certificate routines::key values mismatch")),
            false => Ok(None),
        },
        _ => Ok(Some(own.into())),
    }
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
