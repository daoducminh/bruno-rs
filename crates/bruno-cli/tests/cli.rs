//! What the recorded cases leave out: TLS, whose certificates would expire, the HTML report, file
//! names that Windows cannot store, and what is different from the original on purpose (see
//! DIFFERENCES.md).

#[path = "support/server.rs"]
mod server;

use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::json;
use tempfile::TempDir;

struct Done {
    code: Option<i32>,
    out: String,
    err: String,
}

/// A folder with a collection and these other files.
fn collection(files: &[(&str, &str)]) -> TempDir {
    let folder = TempDir::new().unwrap();
    fs::write(folder.path().join("bruno.json"), r#"{"version": "1", "name": "test", "type": "collection"}"#).unwrap();
    for (name, content) in files {
        fs::write(folder.path().join(name), content).unwrap();
    }
    folder
}

fn request(url: &str, more: &str) -> String {
    format!("meta {{\n  name: a\n  type: http\n  seq: 1\n}}\n\nget {{\n  url: {url}\n  body: none\n  auth: none\n}}\n{more}")
}

fn bru(folder: &Path, args: &[&str]) -> Done {
    let mut command = Command::new(env!("CARGO_BIN_EXE_bru"));
    for (name, _) in
        std::env::vars().filter(|(name, _)| name.to_lowercase().ends_with("_proxy") || name == "NODE_EXTRA_CA_CERTS")
    {
        command.env_remove(name);
    }
    let output = command.args(args).current_dir(folder).output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    Done { code: output.status.code(), out: text(output.stdout), err: text(output.stderr) }
}

#[test]
fn says_what_is_not_supported() {
    let folder = collection(&[("a.bru", &request("http://localhost:1", ""))]);
    let run = |args: &[&str]| bru(folder.path(), args);

    let import = run(&["import", "openapi"]);
    assert_eq!(import.code, Some(1));
    assert!(import.err.contains("`bru import` is not part of bruno-rs"), "{}", import.err);

    let http2 = run(&["run", "--http-version", "2"]);
    assert_eq!(http2.code, Some(1));
    assert!(http2.err.contains("does not support HTTP/2"), "{}", http2.err);

    let no_file = run(&["run", "--env-file", "nope.bru"]);
    assert_eq!(no_file.code, Some(6));
    assert!(no_file.err.contains("Environment file not found"), "{}", no_file.err);
}

#[test]
fn stops_quietly_when_nobody_reads() {
    let files: Vec<_> = (0..9).map(|i| (format!("{i}.bru"), request("http://127.0.0.1:1", ""))).collect();
    let files: Vec<_> = files.iter().map(|(name, content)| (name.as_str(), content.as_str())).collect();
    let folder = collection(&files);
    let mut command = Command::new(env!("CARGO_BIN_EXE_bru"));
    let mut program = command.args(["run", "--delay", "100"]).current_dir(folder.path());
    program = program.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut program = program.spawn().unwrap();
    drop(program.stdout.take());
    let output = program.wait_with_output().unwrap();
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stderr).as_ref()), (Some(1), ""));
}

#[test]
fn developer_sandbox_warns_and_runs() {
    let script = "\nscript:pre-request {\n  console.log('ran', 1 + 1);\n  const fs = require('fs');\n}\n";
    let folder = collection(&[("a.bru", &request("http://localhost:1", script))]);
    let done = bru(folder.path(), &["run", "--sandbox", "developer"]);
    assert!(done.err.contains("safe sandbox only"), "{}", done.err);
    assert!(done.out.contains("ran 2"), "{}", done.out);
    assert_eq!(done.code, Some(1));
}

#[test]
fn scripts_survive_what_crashes_the_original() {
    let script = r#"
script:pre-request {
  const tried = async (name, f) => {
    try { console.log(name, 'gives', await f()); } catch (e) { console.log(name, 'throws', e.name, e.message); }
  };
  const deep = () => deep();
  await tried('deep', deep);
  await tried('add', () => bru.cookies.add());
  await tried('remove', () => bru.cookies.remove());
  await tried('run', () => bru.runRequest());
  await tried('run 5', () => bru.runRequest(5));
  console.log('still here');
}
"#;
    let folder = collection(&[("a.bru", &request("http://localhost:1", script))]);
    let done = bru(folder.path(), &["run"]);
    assert!(done.out.contains("deep throws RangeError"), "{}", done.out);
    assert!(done.out.contains("add throws Error cookieObj must be a non-null object"), "{}", done.out);
    // The console of a script shows `undefined` as null.
    for line in ["remove gives null", "run throws TypeError", "run 5 gives {}", "still here"] {
        assert!(done.out.contains(line), "{line}: {}", done.out);
    }
}

#[test]
fn html_report_is_one_page() {
    let checks = "\nassert {\n  res.status: eq 200\n}\n\ntests {\n  test(\"<b>name</b>\", () => {});\n}\n";
    let folder = collection(&[("a.bru", &request("http://localhost:1/<x>", checks))]);
    let done = bru(folder.path(), &["run", "--reporter-html", "out.html"]);
    assert_eq!(done.code, Some(1));
    let page = fs::read_to_string(folder.path().join("out.html")).unwrap();
    assert!(page.starts_with("<!doctype html>") && page.trim_end().ends_with("</html>"));
    assert!(page.contains("Run failed") && page.contains("ECONNREFUSED"), "{page}");
    assert!(!page.contains("<x>") && !page.contains("<b>name</b>"), "{page}");
    assert!(!page.contains("<script") && !page.contains("src="), "{page}");
}

#[test]
#[cfg(unix)]
fn uploads_files_with_unusual_names() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(|| server::serve(listener));
    let body = "\nbody:multipart-form {\n  a: @file(g.)\n  b: @file(q\"uote.txt)\n}\n";
    let request = request(&url, body).replace("get {", "post {").replace("body: none", "body: multipartForm");
    let folder = collection(&[("a.bru", &request), ("g.", "x"), ("q\"uote.txt", "x")]);
    let done = bru(folder.path(), &["run", "--reporter-json", "out.json"]);
    assert_eq!(done.code, Some(0), "{}", done.err);
    let report = fs::read_to_string(folder.path().join("out.json")).unwrap();
    // As the original sends them.
    for sent in [
        r#"name=\"a\"; filename=\"g.\"\r\nContent-Type: application/octet-stream\r\n"#,
        r#"name=\"b\"; filename=\"q%22uote.txt\"\r\nContent-Type: text/plain\r\n"#,
    ] {
        assert!(report.contains(sent), "{report}");
    }
}

mod tls {
    use std::io::{Read, Write};
    use std::sync::Arc;

    use rcgen::{
        date_time_ymd, BasicConstraints, CertificateParams, CustomExtension, DnType, ExtendedKeyUsagePurpose, IsCa,
        Issuer, KeyPair, KeyUsagePurpose,
    };
    use rustls::pki_types::pem::PemObject;
    use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
    use rustls::server::WebPkiClientVerifier;
    use rustls::sign::{CertifiedKey, SingleCertAndKey};
    use rustls::{RootCertStore, ServerConfig, ServerConnection, Stream};

    use super::*;

    struct Certificate {
        pem: String,
        key_pem: String,
        der: CertificateDer<'static>,
        key: Vec<u8>,
    }

    fn named(common_name: &str, names: &[&str]) -> CertificateParams {
        let mut params = CertificateParams::new(names.iter().map(|n| n.to_string()).collect::<Vec<_>>()).unwrap();
        params.distinguished_name.push(DnType::CommonName, common_name);
        params
    }

    fn signed(params: CertificateParams, issuer: Option<&Issuer<'_, KeyPair>>) -> Certificate {
        let key = KeyPair::generate().unwrap();
        let made = match issuer {
            Some(issuer) => params.signed_by(&key, issuer),
            None => params.self_signed(&key),
        };
        let made = made.unwrap();
        Certificate { pem: made.pem(), key_pem: key.serialize_pem(), der: made.der().clone(), key: key.serialize_der() }
    }

    fn authority() -> (Issuer<'static, KeyPair>, Certificate) {
        let mut params = named("Test CA", &[]);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().unwrap();
        let made = params.self_signed(&key).unwrap();
        let shown = Certificate { pem: made.pem(), key_pem: String::new(), der: made.der().clone(), key: Vec::new() };
        (Issuer::new(params, key), shown)
    }

    /// Answers every request with 200, and returns its address. With `clients`, only clients with a
    /// certificate of this authority get that far.
    fn serve(own: &Certificate, clients: Option<&Certificate>) -> String {
        #[allow(deprecated)] // The same one as in the program.
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let builder =
            ServerConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().unwrap();
        let builder = match clients {
            Some(authority) => {
                let mut roots = RootCertStore::empty();
                roots.add(authority.der.clone()).unwrap();
                builder.with_client_cert_verifier(
                    WebPkiClientVerifier::builder_with_provider(roots.into(), provider.clone()).build().unwrap(),
                )
            }
            None => builder.with_no_client_auth(),
        };
        // `with_single_cert` would refuse the unusual ones.
        let key = CertifiedKey::new(
            vec![own.der.clone()],
            provider.key_provider.load_private_key(PrivatePkcs8KeyDer::from(own.key.clone()).into()).unwrap(),
        );
        let config = Arc::new(builder.with_cert_resolver(Arc::new(SingleCertAndKey::from(key))));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut socket in listener.incoming().flatten() {
                let Ok(mut connection) = ServerConnection::new(config.clone()) else { continue };
                let mut stream = Stream::new(&mut connection, &mut socket);
                let mut asked: Vec<u8> = Vec::new();
                let mut buffer = [0; 1024];
                while !asked.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buffer) {
                        Ok(n) if n > 0 => asked.extend(&buffer[..n]),
                        _ => break,
                    }
                }
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                stream.conn.send_close_notify();
                let _ = stream.flush();
            }
        });
        format!("https://localhost:{port}/")
    }

    #[test]
    fn trusts_the_given_authority_only() {
        let (issuer, ca) = authority();
        let url = serve(&signed(named("any", &["localhost"]), Some(&issuer)), None);
        let folder = collection(&[("a.bru", &request(&url, "")), ("ca.pem", &ca.pem)]);
        let unknown = bru(folder.path(), &["run"]);
        assert_eq!(unknown.code, Some(1));
        assert!(unknown.out.contains("unable to verify the first certificate"), "{}", unknown.out);
        for args in [
            &["run", "--cacert", "ca.pem"][..],
            &["run", "--cacert", "ca.pem", "--ignore-truststore"],
            &["run", "--insecure"],
        ] {
            let done = bru(folder.path(), args);
            assert_eq!(done.code, Some(0), "{args:?}: {}{}", done.out, done.err);
        }
    }

    #[test]
    fn trusts_a_given_certificate_that_signed_itself() {
        // Without alternative names the common name counts, as in Node.js.
        let own = signed(named("localhost", &[]), None);
        let folder = collection(&[("a.bru", &request(&serve(&own, None), "")), ("own.pem", &own.pem)]);
        let unknown = bru(folder.path(), &["run"]);
        assert!(unknown.out.contains("(self-signed certificate)"), "{}", unknown.out);
        let done = bru(folder.path(), &["run", "--cacert", "own.pem"]);
        assert_eq!(done.code, Some(0), "{}{}", done.out, done.err);
    }

    #[test]
    fn refuses_the_certificate_of_another_host() {
        let (issuer, ca) = authority();
        let url = serve(&signed(named("localhost", &["other.example"]), Some(&issuer)), None);
        let folder = collection(&[("a.bru", &request(&url, "")), ("ca.pem", &ca.pem)]);
        let done = bru(folder.path(), &["run", "--cacert", "ca.pem"]);
        assert_eq!(done.code, Some(1));
        let expected = "Hostname/IP does not match certificate's altnames: Host: localhost. is not in the cert's altnames: DNS:other.example";
        assert!(done.out.contains(expected), "{}", done.out);
    }

    #[test]
    fn follows_the_rules_of_openssl() {
        fn critical(id: &[u64], content: &[u8]) -> Vec<CustomExtension> {
            let mut extension = CustomExtension::from_oid_content(id, content.to_vec());
            extension.set_criticality(true);
            vec![extension]
        }
        type Change = fn(&mut CertificateParams);
        let cases: [(&str, Change, &str); 8] = [
            ("plain", |_| (), "200 OK"),
            ("authority", |p| p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained), "200 OK"),
            (
                "policies",
                |p| p.custom_extensions = critical(&[2, 5, 29, 32], b"\x30\x06\x30\x04\x06\x02\x2a\x03"),
                "200 OK",
            ),
            (
                "unknown",
                |p| p.custom_extensions = critical(&[1, 2, 3, 4], b"\x0c\x01x"),
                "unhandled critical extension",
            ),
            (
                "client",
                |p| p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth],
                "unsuitable certificate purpose",
            ),
            ("signer", |p| p.key_usages = vec![KeyUsagePurpose::KeyCertSign], "unsuitable certificate purpose"),
            ("old", |p| p.not_after = date_time_ymd(2001, 1, 1), "certificate has expired"),
            ("new", |p| p.not_before = date_time_ymd(2090, 1, 1), "certificate is not yet valid"),
        ];
        let (issuer, ca) = authority();
        let folder = collection(&[("ca.pem", &ca.pem)]);
        for (name, change, _) in &cases {
            let mut params = named(name, &["localhost"]);
            change(&mut params);
            let file =
                request(&serve(&signed(params, Some(&issuer)), None), "").replace("name: a", &format!("name: {name}"));
            fs::write(folder.path().join(format!("{name}.bru")), file).unwrap();
        }
        let done = bru(folder.path(), &["run", "--cacert", "ca.pem"]);
        for (name, _, expected) in cases {
            assert!(done.out.contains(&format!("{name} ({expected})")), "{name}: {}", done.out);
        }
    }

    #[test]
    fn shows_its_own_certificate() {
        let (issuer, ca) = authority();
        let url = serve(&signed(named("any", &["localhost"]), Some(&issuer)), Some(&ca));
        let client = signed(named("client", &[]), Some(&issuer));
        let config = r#"{"enabled": true, "certs": [{"domain": "localhost:*", "type": "cert", "certFilePath": "client.pem", "keyFilePath": "client.key"}]}"#;
        let files = [
            ("a.bru", request(&url, "")),
            ("ca.pem", ca.pem),
            ("client.pem", client.pem),
            ("client.key", client.key_pem),
            ("certs.json", config.into()),
        ];
        let folder = collection(&files.each_ref().map(|(name, content)| (*name, content.as_str())));
        assert_eq!(bru(folder.path(), &["run", "--cacert", "ca.pem"]).code, Some(1));
        let done = bru(folder.path(), &["run", "--cacert", "ca.pem", "--client-cert-config", "certs.json"]);
        assert_eq!(done.code, Some(0), "{}{}", done.out, done.err);
    }

    #[test]
    fn shows_the_certificate_of_a_pfx_file() {
        let keys = Path::new(env!("CARGO_MANIFEST_DIR")).join("../bruno-core/tests/keys");
        let known = fs::read_to_string(keys.join("cert.pem")).unwrap();
        let known = CertificateDer::from_pem_slice(known.as_bytes()).unwrap();
        let known = Certificate { pem: String::new(), key_pem: String::new(), der: known, key: Vec::new() };
        let url = serve(&signed(named("any", &["localhost"]), None), Some(&known));
        let certificate = |file: &str, passphrase: &str| {
            let file = keys.join(file);
            json!({"enabled": true, "certs": [{"domain": "localhost:*", "type": "pfx", "pfxFilePath": file, "passphrase": passphrase}]})
        };
        let folder = collection(&[("a.bru", &request(&url, ""))]);
        for (file, passphrase, expected) in [
            ("openssl.pfx", "password", "(200 OK)"),
            ("java.pfx", "password", "(200 OK)"),
            ("openssl.pfx", "wrong", "(mac verify failure)"),
            ("rc2.pfx", "password", "(Unsupported PKCS12 PFX data)"),
        ] {
            fs::write(folder.path().join("certs.json"), certificate(file, passphrase).to_string()).unwrap();
            let done = bru(folder.path(), &["run", "--insecure", "--client-cert-config", "certs.json"]);
            assert!(done.out.contains(expected), "{file}: {}{}", done.out, done.err);
        }
    }

    /// In the original these requests leave the agent that has the settings. Node.js makes them by itself.
    #[test]
    fn scripts_lose_their_settings_with_the_protocol() {
        let target = serve(&signed(named("any", &["localhost"]), None), None);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let start = format!("http://localhost:{}/", listener.local_addr().unwrap().port());
        let answer = format!("HTTP/1.1 302 Found\r\nLocation: {target}\r\nContent-Length: 0\r\n\r\n");
        std::thread::spawn(move || {
            for mut socket in listener.incoming().flatten() {
                let _ = socket.read(&mut [0; 4096]);
                let _ = socket.write_all(answer.as_bytes());
            }
        });
        let script = format!(
            "for (const url of ['{target}', '{start}']) await bru.sendRequest(url).then((r) => console.log(r.status), (e) => console.log(e.message));"
        );
        let file = request(&target, &format!("script:pre-request {{\n  {script}\n}}\n"));
        let done = bru(collection(&[("a.bru", &file)]).path(), &["run", "--insecure"]);
        assert!(done.out.contains("200\nself-signed certificate\n"), "{}{}", done.out, done.err);
        assert!(done.out.contains("(200 OK)"), "{}", done.out);
    }
}
