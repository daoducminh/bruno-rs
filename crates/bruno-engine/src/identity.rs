//! Client certificates: the settings that name them, and what their files hold.
//! The errors are those of OpenSSL and Node.js.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use bruno_core::der::{self, Elements, Fault, BAD_HEADER, CUT_OFF, NESTED, SEQUENCE};
use bruno_core::pem::{self, Blocks};
use bruno_lang::js;
use regex::Regex;
use rustls::crypto::ring::sign::any_supported_type;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs1KeyDer, PrivatePkcs8KeyDer, PrivateSec1KeyDer};
use rustls::sign::SigningKey;
use serde_json::Value;
use x509_parser::prelude::{FromDer, SubjectPublicKeyInfo, X509Certificate};

use crate::files;
use crate::http::Error;
use crate::inspect::Thrown;
use crate::pfx;

/// A client certificate in the settings of a collection, with its variables filled in.
#[derive(Clone, Debug)]
pub struct Setting(pub Value);

/// Which files cannot be read, and why.
pub struct Unread {
    pub files: &'static str,
    pub error: Thrown,
}

impl Setting {
    /// Whether it is meant for requests that begin at `url`. A `*` in its domain matches anything.
    /// For scripts and tokens the address may lack the protocol.
    pub fn is_for(&self, url: &str, by_script: bool) -> bool {
        let domain = js::get_str(&self.0, "domain").unwrap_or_default();
        let start = if by_script { "(https://|grpc://|grpcs://)?" } else { "https://" };
        let pattern = domain.replace('.', r"\.").replace('*', ".*").replace('{', r"\{").replace('}', r"\}");
        let is_match = || Regex::new(&format!("^{start}{pattern}")).is_ok_and(|r| r.is_match(url));
        !domain.is_empty() && !url.is_empty() && is_match()
    }

    /// Reads the files, up to the first one that cannot be read.
    pub fn read(&self, collection: &Path, by_script: bool) -> (Identity, Option<Unread>) {
        let mut identity = Identity {
            passphrase: js::get_str(&self.0, "passphrase").unwrap_or_default().into(),
            ..Identity::default()
        };
        let kind = js::get_str(&self.0, "type").filter(|kind| !kind.is_empty()).unwrap_or("cert");
        let Identity { cert, key, pfx, .. } = &mut identity;
        let (files, mut wanted) = match kind {
            "cert" => ("cert/key", vec![("certFilePath", cert), ("keyFilePath", key)]),
            "pfx" => ("pfx", vec![("pfxFilePath", pfx)]),
            _ => return (identity, None),
        };
        let path = |name: &str| match self.0.get(name) {
            v if by_script && !v.is_some_and(js::truthy) => {
                Err(Thrown::new(format!("{name} is required for {kind} type")))
            }
            Some(Value::String(path)) => Ok(files::resolve(collection, path)),
            v => {
                let message = format!("The \"path\" argument must be of type string. Received {}", js::received(v));
                Err(Thrown::of_type("ERR_INVALID_ARG_TYPE", message))
            }
        };
        let mut read = || {
            let paths = wanted.iter().map(|(name, _)| path(name)).collect::<Result<Vec<_>, _>>()?;
            for (path, (_, content)) in paths.iter().zip(&mut wanted) {
                **content = Some(files::read(path)?);
            }
            Ok(())
        };
        let unread = read().err().map(|error| Unread { files, error });
        (identity, unread)
    }
}

/// The contents of the files of a client certificate.
#[derive(Default, Debug)]
pub struct Identity {
    cert: Option<Vec<u8>>,
    key: Option<Vec<u8>>,
    pfx: Option<Vec<u8>>,
    passphrase: String,
    own: OnceLock<Result<Own, Error>>,
}

/// What the files hold.
#[derive(Default, Debug)]
pub struct Own {
    /// Without a key there is nothing to show.
    pub key: Option<Arc<dyn SigningKey>>,
    /// The certificate of the key, and those that a PEM file has after it.
    pub certificates: Vec<CertificateDer<'static>>,
    /// More authorities, which come with a pfx file.
    pub authorities: Vec<CertificateDer<'static>>,
}

impl Identity {
    /// Fails when the files are of another kind or do not belong together.
    pub fn own(&self) -> Result<&Own, Error> {
        self.own.get_or_init(|| self.load()).as_ref().map_err(Clone::clone)
    }

    fn load(&self) -> Result<Own, Error> {
        if let Some(file) = &self.pfx {
            return self.load_pfx(file);
        }
        let mut own = Own::default();
        if let Some(pem) = &self.cert {
            own.certificates = certificates(pem)?;
        }
        if let Some(pem) = &self.key {
            let key = private_key(pem, &self.passphrase)?;
            match own.certificates.first().map(|certificate| relation(certificate, key.as_ref())) {
                Some(Relation::Other) => {
                    return Err(Error::coded(
                        "ERR_OSSL_X509_KEY_VALUES_MISMATCH",
                        "error:05800074:x509 certificate routines::key values mismatch",
                    ))
                }
                Some(Relation::Same) => own.key = Some(key),
                // OpenSSL keeps one certificate for each kind of key.
                Some(Relation::OtherKind) | None => {}
            }
        }
        Ok(own)
    }

    fn load_pfx(&self, file: &[u8]) -> Result<Own, Error> {
        let content = pfx::read(file, &self.passphrase)?;
        let missing =
            |what: &str| Error::coded("ERR_CRYPTO_OPERATION_FAILED", format!("Unable to load {what} from PFX data"));
        let key = content.key.ok_or_else(|| missing("private key"))?;
        let key = signer(PrivatePkcs8KeyDer::from(key).into())?;
        let mut authorities: Vec<CertificateDer> = content.certificates.into_iter().map(Into::into).collect();
        let fits = |certificate: &CertificateDer| relation(certificate, key.as_ref()) == Relation::Same;
        let i = authorities.iter().position(fits).ok_or_else(|| missing("certificate"))?;
        Ok(Own { certificates: vec![authorities.remove(i)], key: Some(key), authorities })
    }
}

#[derive(PartialEq)]
enum Relation {
    Same,
    Other,
    OtherKind,
}

/// How the public key of a certificate goes with a private key.
fn relation(certificate: &CertificateDer, key: &dyn SigningKey) -> Relation {
    let own = key.public_key();
    let own = own.as_ref().and_then(|own| SubjectPublicKeyInfo::from_der(own.as_ref()).ok()).map(|(_, own)| own);
    let certificate = X509Certificate::from_der(certificate).ok().map(|(_, certificate)| certificate);
    match (own, certificate.as_ref().map(|certificate| certificate.public_key())) {
        (Some(own), Some(shown)) if own.subject_public_key == shown.subject_public_key => Relation::Same,
        (Some(own), Some(shown)) if own.algorithm == shown.algorithm => Relation::Other,
        _ => Relation::OtherKind,
    }
}

impl From<Fault> for Error {
    fn from(fault: Fault) -> Self {
        Error { code: fault.code, earlier: fault.earlier, ..Error::new(fault.message) }
    }
}

/// The certificates of a PEM file.
pub fn certificates(file: &[u8]) -> Result<Vec<CertificateDer<'static>>, Error> {
    let mut found = Vec::new();
    for block in Blocks::new(&String::from_utf8_lossy(file)) {
        let block = block?;
        let is_trusted = block.label == "TRUSTED CERTIFICATE" && found.is_empty();
        if is_trusted || matches!(&*block.label, "CERTIFICATE" | "X509 CERTIFICATE") {
            let mut der = block.open("")?;
            let rest = X509Certificate::from_der(&der).map(|(rest, _)| rest.len());
            let rest = rest.or_else(|_| {
                if Elements(&der).take().is_err_and(|fault| fault == CUT_OFF) {
                    return Err(CUT_OFF.after(&["error:0488000D:PEM routines::ASN1 lib", NESTED, BAD_HEADER]));
                }
                der::check(&der).and(Err(der::WRONG_TAG))
            })?;
            // The first one can have more after it, which says whom to trust.
            if found.is_empty() && rest > 0 {
                Elements(&der[der.len() - rest..]).take()?.inside(SEQUENCE)?;
            }
            der.truncate(der.len() - rest);
            found.push(der.into());
        }
    }
    if found.is_empty() {
        Err(pem::NO_START.into())
    } else {
        Ok(found)
    }
}

/// The first private key of a PEM file.
pub fn private_key(file: &[u8], passphrase: &str) -> Result<Arc<dyn SigningKey>, Error> {
    const INTEGER: u8 = 2;
    pem::private_key(&String::from_utf8_lossy(file), passphrase, |label, key| {
        // All formats begin with a version. Without it this is something else, and the search goes on.
        let version = Elements(&key).take().and_then(|key| key.inside(SEQUENCE)?.take());
        let is_key = version.is_ok_and(|version| version.tag == INTEGER) && der::check(&key).is_ok();
        is_key.then(|| {
            signer(match label {
                "RSA PRIVATE KEY" => PrivatePkcs1KeyDer::from(key).into(),
                "EC PRIVATE KEY" => PrivateSec1KeyDer::from(key).into(),
                _ => PrivatePkcs8KeyDer::from(key).into(),
            })
        })
    })?
}

fn signer(key: PrivateKeyDer) -> Result<Arc<dyn SigningKey>, Error> {
    any_supported_type(&key).map_err(|_| Error::new("This kind of private key is not supported"))
}
