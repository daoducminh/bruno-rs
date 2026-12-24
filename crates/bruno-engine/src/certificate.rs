//! Decides whether a server can be trusted, with the rules and the words of OpenSSL and Node.js.
//! webpki has to agree, except for the few kinds of certificates that it does not read.

use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::verify_server_cert_signed_by_trust_anchor;
use rustls::crypto::{
    verify_tls12_signature, verify_tls13_signature, verify_tls13_signature_with_raw_key, CryptoProvider,
};
use rustls::pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{CertificateError, DigitallySignedStruct, OtherError, RootCertStore, SignatureScheme};
use x509_parser::oid_registry::*;
use x509_parser::prelude::{ASN1Time, FromDer, GeneralName, ParsedExtension, X509Certificate, X509Name, X509Version};

/// Why a certificate is not trusted, in the words of Node.js.
#[derive(Debug)]
pub struct Refused {
    pub code: &'static str,
    pub message: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Refused {}

fn refuse(code: &'static str, message: impl Into<String>) -> rustls::Error {
    CertificateError::Other(OtherError(Arc::new(Refused { code, message: message.into() }))).into()
}

/// The extensions that OpenSSL knows and that may be critical.
const KNOWN: [Oid; 11] = [
    OID_X509_EXT_KEY_USAGE,
    OID_X509_EXT_SUBJECT_ALT_NAME,
    OID_X509_EXT_BASIC_CONSTRAINTS,
    OID_X509_EXT_NAME_CONSTRAINTS,
    OID_X509_EXT_CRL_DISTRIBUTION_POINTS,
    OID_X509_EXT_CERTIFICATE_POLICIES,
    OID_X509_EXT_POLICY_MAPPINGS,
    OID_X509_EXT_POLICY_CONSTRAINTS,
    OID_X509_EXT_EXTENDED_KEY_USAGE,
    OID_X509_EXT_INHIBIT_ANY_POLICY,
    OID_X509_EXT_CERT_TYPE,
];

fn read<'a>(certificate: &'a CertificateDer) -> Option<X509Certificate<'a>> {
    X509Certificate::from_der(certificate).ok().map(|(_, certificate)| certificate)
}

fn signs_itself(certificate: &X509Certificate) -> bool {
    certificate.issuer() == certificate.subject()
}

fn is_signed_by(certificate: &X509Certificate, issuer: &X509Certificate) -> bool {
    certificate.issuer() == issuer.subject()
        && certificate.signature_algorithm == certificate.signature
        && certificate.verify_signature(Some(issuer.public_key())).is_ok()
}

/// Whether a certificate may be the one of a server or, for an `issuer`, sign others.
fn is_fit(certificate: &X509Certificate, issuer: bool) -> bool {
    let (Ok(usage), Ok(extended), Ok(constraints)) =
        (certificate.key_usage(), certificate.extended_key_usage(), certificate.basic_constraints())
    else {
        return false;
    };
    let usage = usage.map(|usage| usage.value);
    let for_servers = extended.is_none_or(|extended| extended.value.server_auth);
    for_servers
        && if issuer {
            let old_root = certificate.version() == X509Version::V1 && signs_itself(certificate);
            usage.is_none_or(|usage| usage.key_cert_sign())
                && constraints.map_or(usage.is_some() || old_root, |c| c.value.ca)
        } else {
            let old_type = |e: &ParsedExtension| matches!(e, ParsedExtension::NSCertType(t) if !t.ssl_server());
            usage.is_none_or(|usage| usage.digital_signature() || usage.key_encipherment() || usage.key_agreement())
                && !certificate.extensions().iter().any(|e| old_type(e.parsed_extension()))
        }
}

/// What OpenSSL says is wrong with a chain that starts at the server's certificate: the last
/// problem it meets. It looks for the root, then at each certificate on the way up, and then at the
/// dates on the way down. `trusted` is about the last certificate.
fn problem(chain: &[X509Certificate], trusted: bool) -> Option<rustls::Error> {
    let rooted = chain.last().is_some_and(signs_itself);
    let alone = chain.len() == 1;
    let mut problem = match (rooted, trusted) {
        (true, true) => None,
        (true, false) if alone => Some(("DEPTH_ZERO_SELF_SIGNED_CERT", "self-signed certificate")),
        (true, false) => Some(("SELF_SIGNED_CERT_IN_CHAIN", "self-signed certificate in certificate chain")),
        (false, true) => Some(("UNABLE_TO_GET_ISSUER_CERT", "unable to get issuer certificate")),
        (false, false) => Some(("UNABLE_TO_GET_ISSUER_CERT_LOCALLY", "unable to get local issuer certificate")),
    };
    for (i, certificate) in chain.iter().enumerate() {
        if certificate.extensions().iter().any(|e| e.critical && !KNOWN.contains(&e.oid)) {
            problem = Some(("UNSPECIFIED", "unhandled critical extension"));
        }
        if !is_fit(certificate, i > 0) {
            problem = Some(("INVALID_PURPOSE", "unsuitable certificate purpose"));
        }
        let longest = certificate.basic_constraints().ok().flatten().and_then(|c| c.value.path_len_constraint);
        let between = chain[..i].iter().skip(1).filter(|c| !signs_itself(c)).count();
        if longest.is_some_and(|longest| between > longest as usize) {
            problem = Some(("PATH_LENGTH_EXCEEDED", "path length constraint exceeded"));
        }
    }
    if chain[..chain.len() - 1].iter().any(|c| c.signature_algorithm.algorithm == OID_PKCS1_SHA1WITHRSA) {
        problem = Some(("UNSPECIFIED", "CA signature digest algorithm too weak"));
    }
    if alone && !rooted {
        problem = Some(("UNABLE_TO_VERIFY_LEAF_SIGNATURE", "unable to verify the first certificate"));
    }
    // The dates of an issuer without an issuer of its own do not matter.
    let dated = if rooted || alone { chain.len() } else { chain.len() - 1 };
    for i in (0..dated).rev() {
        let issuer = chain.get(i + 1).and_then(|issuer| issuer.key_usage().ok().flatten());
        if issuer.is_some_and(|usage| !usage.value.key_cert_sign()) {
            problem = Some(("UNSPECIFIED", "key usage does not include certificate signing"));
        }
        let validity = chain[i].validity();
        if !validity.is_valid() {
            problem = Some(match validity.not_before > ASN1Time::now() {
                true => ("CERT_NOT_YET_VALID", "certificate is not yet valid"),
                false => ("CERT_HAS_EXPIRED", "certificate has expired"),
            });
        }
    }
    problem.map(|(code, message)| refuse(code, message))
}

/// Whether webpki refuses a chain only because it does not read such certificates: one that a
/// server and an authority share, or that the user trusts directly, version 1, and critical
/// policies. Limits on names are webpki's to check, so with those there are no exceptions.
fn is_beyond_webpki(refused: &rustls::Error, chain: &[X509Certificate]) -> bool {
    let rustls::Error::InvalidCertificate(CertificateError::Other(OtherError(why))) = refused else {
        return chain.len() == 1;
    };
    let kind = matches!(
        why.downcast_ref(),
        Some(
            webpki::Error::CaUsedAsEndEntity
                | webpki::Error::UnsupportedCertVersion
                | webpki::Error::UnsupportedCriticalExtension
        )
    );
    chain.len() == 1 || kind && chain.iter().all(|c| matches!(c.name_constraints(), Ok(None)))
}

#[derive(Debug)]
pub struct Verifier {
    provider: Arc<CryptoProvider>,
    roots: RootCertStore,
    /// The trusted certificates by the raw name of their subject.
    trusted: HashMap<Vec<u8>, Vec<CertificateDer<'static>>>,
}

impl Verifier {
    pub fn new(provider: Arc<CryptoProvider>, certificates: impl IntoIterator<Item = CertificateDer<'static>>) -> Self {
        let mut trusted: HashMap<Vec<u8>, Vec<_>> = HashMap::new();
        let mut roots = RootCertStore::empty();
        for der in certificates {
            let Some(certificate) = read(&der) else { continue };
            let same = trusted.entry(certificate.subject().as_raw().to_vec()).or_default();
            if same.contains(&der) {
                continue;
            }
            // A trusted certificate that another one signed is only a step on the way to a root.
            if signs_itself(&certificate) && is_fit(&certificate, true) && certificate.validity().is_valid() {
                let _ = roots.add(der.clone());
            }
            same.push(der);
        }
        Verifier { provider, roots, trusted }
    }

    fn named(&self, name: &X509Name) -> &[CertificateDer<'static>] {
        self.trusted.get(name.as_raw()).map_or(&[], Vec::as_slice)
    }

    /// A certificate and its issuers, as far as they are known.
    pub fn issuers(&self, der: &CertificateDer<'static>) -> Vec<CertificateDer<'static>> {
        let chain = self.chain(der, &[]).map(|(chain, _)| chain).unwrap_or_default();
        let known = |c: &X509Certificate| {
            self.named(c.subject()).iter().find(|der| read(der).is_some_and(|other| other == *c)).cloned()
        };
        [der.clone()].into_iter().chain(chain.iter().skip(1).filter_map(known)).collect()
    }

    /// The certificates from the given one towards its root, as far as they are known, and whether
    /// the last one is trusted.
    fn chain<'a>(
        &'a self,
        der: &'a CertificateDer,
        sent: &'a [CertificateDer],
    ) -> Option<(Vec<X509Certificate<'a>>, bool)> {
        let mut chain = vec![read(der)?];
        let mut trusted = self.named(chain[0].subject()).contains(der);
        while let Some(last) = chain.last().filter(|last| chain.len() < 10 && !signs_itself(last)) {
            // The first one that is valid now, or else the first one.
            fn issuer<'a>(of: &X509Certificate, among: &'a [CertificateDer]) -> Option<X509Certificate<'a>> {
                among.iter().filter_map(read).filter(|c| is_signed_by(of, c)).min_by_key(|c| !c.validity().is_valid())
            }
            let known = issuer(last, self.named(last.issuer()));
            let is_known = known.is_some();
            let Some(next) = known.or_else(|| issuer(last, sent)) else { break };
            trusted = is_known;
            chain.push(next);
        }
        Some((chain, trusted))
    }
}

/// What OpenSSL says when a name is outside the limits of an authority.
fn in_other_words(refused: rustls::Error, chain: &[X509Certificate]) -> rustls::Error {
    match &refused {
        rustls::Error::InvalidCertificate(CertificateError::Other(OtherError(why)))
            if matches!(why.downcast_ref(), Some(webpki::Error::NameConstraintViolation)) =>
        {
            let permitted = chain
                .iter()
                .filter_map(|c| c.name_constraints().ok().flatten())
                .any(|limits| limits.value.permitted_subtrees.is_some());
            refuse("UNSPECIFIED", if permitted { "permitted subtree violation" } else { "excluded subtree violation" })
        }
        _ => refused,
    }
}

/// The public key in a certificate that webpki does not read.
fn raw_key(der: &CertificateDer) -> Option<SubjectPublicKeyInfoDer<'static>> {
    match ParsedCertificate::try_from(der) {
        Ok(_) => None,
        Err(_) => Some(read(der)?.public_key().raw.to_vec().into()),
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        der: &CertificateDer,
        sent: &[CertificateDer],
        name: &ServerName,
        _: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let (chain, trusted) = self.chain(der, sent).ok_or(CertificateError::BadEncoding)?;
        if let Some(problem) = problem(&chain, trusted) {
            return Err(problem);
        }
        let steps: Vec<_> = sent.iter().chain(chain.iter().flat_map(|c| self.named(c.subject()))).cloned().collect();
        let algorithms = self.provider.signature_verification_algorithms.all;
        let checked = ParsedCertificate::try_from(der)
            .and_then(|c| verify_server_cert_signed_by_trust_anchor(&c, &self.roots, &steps, now, algorithms));
        if let Err(refused) = checked {
            if !is_beyond_webpki(&refused, &chain) {
                return Err(in_other_words(refused, &chain));
            }
        }
        match other_name(&chain[0], &name.to_str()) {
            Some(why) => Err(refuse(
                "ERR_TLS_CERT_ALTNAME_INVALID",
                format!("Hostname/IP does not match certificate's altnames: {why}"),
            )),
            None => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        der: &CertificateDer,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        let Some(key) = raw_key(der) else { return verify_tls12_signature(message, der, signed, algorithms) };
        let key = webpki::RawPublicKeyEntity::try_from(&key).map_err(|_| CertificateError::BadEncoding)?;
        let fitting =
            algorithms.mapping.iter().filter(|(scheme, _)| *scheme == signed.scheme).flat_map(|(_, all)| *all);
        match fitting.copied().any(|algorithm| key.verify_signature(algorithm, message, signed.signature()).is_ok()) {
            true => Ok(HandshakeSignatureValid::assertion()),
            false => Err(CertificateError::BadSignature.into()),
        }
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        der: &CertificateDer,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        match raw_key(der) {
            Some(key) => verify_tls13_signature_with_raw_key(message, &key, signed, algorithms),
            None => verify_tls13_signature(message, der, signed, algorithms),
        }
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// Why a certificate is not one for this host, by the rules of `tls.checkServerIdentity`.
fn other_name(certificate: &X509Certificate, host: &str) -> Option<String> {
    let extension = certificate.subject_alternative_name().ok().flatten();
    let names = extension.map_or(&[][..], |e| &e.value.general_names);
    let ip = |bytes: &[u8]| match <[u8; 4]>::try_from(bytes) {
        Ok(four) => Some(IpAddr::from(four)),
        Err(_) => <[u8; 16]>::try_from(bytes).ok().map(IpAddr::from),
    };
    let ips: Vec<IpAddr> =
        names.iter().filter_map(|n| if let GeneralName::IPAddress(bytes) = n { ip(bytes) } else { None }).collect();
    let dns: Vec<&str> =
        names.iter().filter_map(|n| if let GeneralName::DNSName(name) = n { Some(*name) } else { None }).collect();
    let common = certificate.subject().iter_common_name().next().and_then(|c| c.as_str().ok());
    let host = host.strip_suffix('.').unwrap_or(host);
    let list = |items: Vec<String>| items.join(", ");
    if let Ok(address) = host.parse::<IpAddr>() {
        let all = list(ips.iter().map(|ip| ip.to_string()).collect());
        return (!ips.contains(&address)).then(|| format!("IP: {host} is not in the cert's list: {all}"));
    }
    match (dns.as_slice(), common) {
        ([], None) => Some("Cert does not contain a DNS name".into()),
        ([], Some(common)) => (!matches(host, common)).then(|| format!("Host: {host}. is not cert's CN: {common}")),
        (dns, _) if dns.iter().any(|name| matches(host, name)) => None,
        _ => {
            let shown = |n: &GeneralName| match n {
                GeneralName::DNSName(name) => Some(format!("DNS:{name}")),
                GeneralName::IPAddress(bytes) => ip(bytes).map(|ip| format!("IP Address:{ip}")),
                GeneralName::URI(uri) => Some(format!("URI:{uri}")),
                GeneralName::RFC822Name(mail) => Some(format!("email:{mail}")),
                _ => None,
            };
            Some(format!(
                "Host: {host}. is not in the cert's altnames: {}",
                list(names.iter().filter_map(shown).collect())
            ))
        }
    }
}

/// Whether a name of a certificate, which can begin with `*.`, is that of the host.
fn matches(host: &str, pattern: &str) -> bool {
    let (host, pattern) =
        (host.to_ascii_lowercase(), pattern.strip_suffix('.').unwrap_or(pattern).to_ascii_lowercase());
    let (host, pattern): (Vec<&str>, Vec<&str>) = (host.split('.').collect(), pattern.split('.').collect());
    let plain = pattern.iter().all(|part| !part.is_empty() && part.bytes().all(|b| (0x21..=0x7f).contains(&b)));
    if !plain || host.len() != pattern.len() || host[1..] != pattern[1..] {
        return false;
    }
    match pattern[0].split_once('*') {
        Some((before, after)) if !pattern[0].contains("xn--") => {
            pattern.len() > 2
                && !after.contains('*')
                && before.len() + after.len() <= host[0].len()
                && host[0].starts_with(before)
                && host[0].ends_with(after)
        }
        _ => host[0] == pattern[0],
    }
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn names_match_as_in_node() {
        let same = [
            ("a.example", "A.Example."),
            ("b.a.example", "*.a.example"),
            ("web1.a.example", "web*.a.example"),
            ("web1.a.example", "*1.a.example"),
            ("localhost", "localhost"),
        ];
        let other = [
            ("a.example", "b.example"),
            ("a.example", "*.example"),
            ("c.b.a.example", "*.a.example"),
            ("a.example", "*.a.example"),
            ("web1.a.example", "*w*.a.example"),
            ("a.b.example", "a.*.example"),
            ("xn--a.b.example", "xn--*.b.example"),
            ("a", ""),
            ("a..example", "a..example"),
        ];
        for (host, pattern) in same {
            assert!(matches(host, pattern), "{host} {pattern}");
        }
        for (host, pattern) in other {
            assert!(!matches(host, pattern), "{host} {pattern}");
        }
    }
}
