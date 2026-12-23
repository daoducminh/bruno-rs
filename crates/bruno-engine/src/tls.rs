//! TLS setup: trust stores, client certificates and readable errors.

use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};

use crate::http::{Error, Identity, Transport};

type Boxed = Box<dyn ReadWrite>;
pub trait ReadWrite: Read + Write + Send {}
impl<T: Read + Write + Send + ?Sized> ReadWrite for T {}

pub fn wrap<S: Read + Write + Send + 'static>(t: &Transport, host: &str, socket: S) -> Result<Boxed, Error> {
    let name = ServerName::try_from(host.trim_matches(['[', ']']).to_string()).map_err(|_| Error::new("Invalid server name"))?;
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

fn config(t: &Transport) -> Result<ClientConfig, Error> {
    // ring builds everywhere; its missing post-quantum key exchange does not matter here.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| describe(&e))?;
    let builder = if t.insecure {
        builder.dangerous().with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
    } else {
        let mut roots = RootCertStore::empty();
        if t.ca_file.is_none() || !t.ignore_truststore {
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        }
        if let Some(extra) = std::env::var_os("NODE_EXTRA_CA_CERTS") {
            roots.add_parsable_certificates(read_certs(Path::new(&extra)).unwrap_or_default());
        }
        if let Some(file) = &t.ca_file {
            let certs = read_certs(file).map_err(|e| Error::new(format!("Invalid CA certificate file {}: {e}", file.display())))?;
            roots.add_parsable_certificates(certs);
        }
        builder.with_root_certificates(roots)
    };
    let mut config = match &t.identity {
        Some(id) if id.cert.is_some() || id.pfx.is_some() => {
            let (certs, key) = identity(id)?;
            builder.with_client_auth_cert(certs, key).map_err(|e| describe(&e))?
        }
        _ => builder.with_no_client_auth(),
    };
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

type KeyPair = (Vec<CertificateDer<'static>>, PrivateKeyDer<'static>);

fn identity(id: &Identity) -> Result<KeyPair, Error> {
    let read = |p: &Path| std::fs::read(p).map_err(|e| Error::new(format!("{}: {e}", p.display())));
    if let Some(pfx) = &id.pfx {
        let store = p12_keystore::KeyStore::from_pkcs12(&read(pfx)?, &id.passphrase).map_err(|_| Error::new("mac verify failure"))?;
        let (_, chain) = store.private_key_chain().ok_or_else(|| Error::new("The pfx file holds no private key"))?;
        let certs = chain.chain().iter().map(|c| CertificateDer::from(c.as_der().to_vec())).collect();
        return Ok((certs, PrivatePkcs8KeyDer::from(chain.key().to_vec()).into()));
    }
    let (Some(cert), Some(key)) = (&id.cert, &id.key) else { return Err(Error::new("Incomplete client certificate")) };
    let certs = read_certs(cert).map_err(|e| Error::new(e.to_string()))?;
    let pem = read(key)?;
    let text = String::from_utf8_lossy(&pem);
    if text.contains("BEGIN ENCRYPTED PRIVATE KEY") {
        let bad = |_| Error::new("Could not decrypt the client key; check its passphrase");
        let (_, doc) = pkcs8::SecretDocument::from_pem(text.trim()).map_err(|e| Error::new(e.to_string()))?;
        let info = pkcs8::EncryptedPrivateKeyInfo::try_from(doc.as_bytes()).map_err(|e| Error::new(e.to_string()))?;
        let plain = info.decrypt(id.passphrase.as_bytes()).map_err(bad)?;
        return Ok((certs, PrivatePkcs8KeyDer::from(plain.as_bytes().to_vec()).into()));
    }
    let key = rustls_pemfile::private_key(&mut pem.as_slice()).ok().flatten();
    Ok((certs, key.ok_or_else(|| Error::new("The client key file holds no readable private key"))?))
}

pub fn error(e: &io::Error) -> Error {
    match e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()) {
        Some(tls) => describe(tls),
        None if e.kind() == io::ErrorKind::UnexpectedEof => {
            Error::coded("ECONNRESET", "Client network socket disconnected before secure TLS connection was established")
        }
        None => Error::new(e.to_string()),
    }
}

/// Uses the wording Node.js users know for the common certificate problems.
fn describe(e: &rustls::Error) -> Error {
    use rustls::Error as E;
    match e {
        E::InvalidCertificate(CertificateError::UnknownIssuer) => {
            Error::coded("UNABLE_TO_VERIFY_LEAF_SIGNATURE", "unable to verify the first certificate")
        }
        E::InvalidCertificate(CertificateError::Expired | CertificateError::ExpiredContext { .. }) => {
            Error::coded("CERT_HAS_EXPIRED", "certificate has expired")
        }
        E::InvalidCertificate(CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. }) => {
            Error::coded("ERR_TLS_CERT_ALTNAME_INVALID", "Hostname/IP does not match certificate's altnames")
        }
        E::InvalidMessage(_) => Error::coded("EPROTO", "write EPROTO: wrong version number"),
        e => Error::new(e.to_string()),
    }
}

/// `--insecure`: any certificate will do.
#[derive(Debug)]
struct AcceptAny(Arc<CryptoProvider>);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(&self, _: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
