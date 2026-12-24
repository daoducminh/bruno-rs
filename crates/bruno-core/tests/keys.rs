//! Certificates and keys written by OpenSSL, Firefox and Java. The expected errors are those of Node.js.

use std::path::Path;

use bruno_core::der::Fault;
use bruno_core::{pem, pfx};
use p256::pkcs8::DecodePrivateKey;
use p256::SecretKey;

fn file(name: &str) -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/keys").join(name)).unwrap()
}

fn text(name: &str) -> String {
    String::from_utf8(file(name)).unwrap()
}

fn key() -> SecretKey {
    SecretKey::from_pkcs8_pem(&text("key.pem")).unwrap()
}

#[test]
fn reads_pfx_files_of_several_programs() {
    let certificate = pem::Blocks::new(&text("cert.pem")).next().unwrap().unwrap().open("").unwrap();
    for name in ["openssl.pfx", "des.pfx", "firefox.pfx", "java.pfx"] {
        let read = pfx::read(&file(name), "password").unwrap();
        assert!(SecretKey::from_pkcs8_der(&read.key.unwrap()).unwrap() == key(), "{name}");
        assert_eq!(read.certificates, std::slice::from_ref(&certificate), "{name}");
        // Firefox makes 600,000 rounds of a hash for each try.
        for wrong in ["", "Password"].into_iter().filter(|_| name != "firefox.pfx") {
            assert_eq!(pfx::read(&file(name), wrong).unwrap_err().message, "mac verify failure", "{name}");
        }
        let cut = &file(name)[..500];
        assert_eq!(pfx::read(cut, "password").unwrap_err().message, "not enough data", "{name}");
    }
    assert_eq!(pfx::read(&file("key.pem"), "password").unwrap_err(), Fault::unnamed("wrong tag"));
}

#[test]
fn refuses_ciphers_that_nodejs_refuses() {
    assert_eq!(pfx::read(&file("rc2.pfx"), "password").unwrap_err(), pfx::UNSUPPORTED);
    assert_eq!(pfx::read(&file("rc2.pfx"), "wrong").unwrap_err().message, "mac verify failure");
}

#[test]
fn opens_locked_keys() {
    let open = |text: &str, passphrase: &str| {
        pem::private_key(text, passphrase, |label, der| match label {
            "PRIVATE KEY" => SecretKey::from_pkcs8_der(&der).ok(),
            _ => SecretKey::from_sec1_der(&der).ok(),
        })
    };
    assert!(open(&text("key.pem"), "") == Ok(key()));
    const LOCKED: &str = "error:1C800064:Provider routines::bad decrypt";
    const END: &str = "error:11800074:PKCS12 routines::pkcs12 cipherfinal error";
    let files: [(&str, &[&str]); 3] = [
        ("locked.pem", &[END, LOCKED, END]),
        ("locked-scrypt.pem", &[END, LOCKED, END]),
        ("locked-traditional.pem", &["error:04800065:PEM routines::bad decrypt"]),
    ];
    for (name, earlier) in files {
        // Text and other blocks can come first, and lines can end in other ways.
        let around = format!("Bag Attributes\n{}{}", text("cert.pem"), text(name)).replace('\n', " \r\n");
        assert!(open(&text(name), "password") == Ok(key()), "{name}");
        assert!(open(&around, "password") == Ok(key()), "{name}");
        let wrong = open(&text(name), "wrong").err();
        assert!(wrong == Some(Fault::new("ERR_OSSL_BAD_DECRYPT", LOCKED).after(earlier)), "{name}");
    }
}

#[test]
fn names_what_is_wrong_with_a_pem_file() {
    let good = text("cert.pem");
    let read = |text: &str| {
        let blocks: Result<Vec<_>, _> = pem::Blocks::new(text).map(|block| block?.open("")).collect();
        blocks.map(|blocks| blocks.len()).map_err(|fault| fault.code.unwrap_or("-"))
    };
    let lines: Vec<&str> = good.lines().collect();
    let with = |i: usize, line: &str| {
        let mut lines = lines.clone();
        lines[i] = line;
        lines.join("\n")
    };
    assert_eq!(read(&good.repeat(2)), Ok(2));
    assert_eq!(read(&format!("\u{feff}{}", good.trim_end())), Ok(1));
    assert_eq!(read(&good.replace('\n', "\\n")), Ok(0));
    assert_eq!(read(&with(2, "?")), Err("ERR_OSSL_PEM_BAD_BASE64_DECODE"));
    assert_eq!(read(&with(2, "")), Err("ERR_OSSL_PEM_NOT_PROC_TYPE"));
    assert_eq!(read(&with(lines.len() - 1, "-----END X-----")), Err("ERR_OSSL_PEM_BAD_END_LINE"));
    assert_eq!(read(&lines[..4].join("\n")), Err("ERR_OSSL_PEM_BAD_END_LINE"));
    assert_eq!(read("-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----\n"), Err("-"));
}
