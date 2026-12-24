//! Certificates and private keys in PEM files, read the way OpenSSL does.

use base64::alphabet::STANDARD;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::Engine as _;
use md5::{Digest, Md5};
use pkcs8::{Document, LineEnding};

use crate::der::{Elements, Fault, Result, BAD_HEADER, CUT_OFF, NESTED};
use crate::pfx;

pub const NO_START: Fault = Fault::new("ERR_OSSL_PEM_NO_START_LINE", "error:0480006C:PEM routines::no start line");
const NO_END: Fault = Fault::new("ERR_OSSL_PEM_BAD_END_LINE", "error:04800066:PEM routines::bad end line");
const BAD_TEXT: Fault = Fault::new("ERR_OSSL_PEM_BAD_BASE64_DECODE", "error:04800064:PEM routines::bad base64 decode");
const NOT_PROC_TYPE: Fault = Fault::new("ERR_OSSL_PEM_NOT_PROC_TYPE", "error:0480006B:PEM routines::not proc type");
const NOT_ENCRYPTED: Fault = Fault::new("ERR_OSSL_PEM_NOT_ENCRYPTED", "error:0480006A:PEM routines::not encrypted");
const NOT_DEK_INFO: Fault = Fault::new("ERR_OSSL_PEM_NOT_DEK_INFO", "error:04800069:PEM routines::not dek info");
const BAD_IV: Fault = Fault::new("ERR_OSSL_PEM_BAD_IV_CHARS", "error:04800067:PEM routines::bad iv chars");
const NO_KEY: Fault = Fault::new("ERR_OSSL_UNSUPPORTED", "error:1E08010C:DECODER routines::unsupported");
const NO_CIPHER: Fault =
    Fault::new("ERR_OSSL_EVP_UNSUPPORTED", "error:0308010C:digital envelope routines::unsupported");
const LOCKED: Fault = Fault::new("ERR_OSSL_BAD_DECRYPT", "error:1C800064:Provider routines::bad decrypt");
/// What else OpenSSL notes when it cannot unlock a key: one with a header, and one in PKCS #8.
const LOCKED_CONTENT: &[&str] = &["error:04800065:PEM routines::bad decrypt"];
const LOCKED_KEY: &[&str] = &[LOCKED_END, "error:1C800064:Provider routines::bad decrypt", LOCKED_END];
const LOCKED_END: &str = "error:11800074:PKCS12 routines::pkcs12 cipherfinal error";
/// OpenSSL has no words for a block without content. This is what Node.js called then.
const UNNAMED: Fault = Fault::unnamed("SSL_CTX_use_certificate_chain");

const PKCS8: &str = "PRIVATE KEY";
const PKCS8_LOCKED: &str = "ENCRYPTED PRIVATE KEY";

/// What stands between the lines with `BEGIN` and `END`.
pub struct Block {
    pub label: String,
    header: String,
    content: Vec<u8>,
}

/// The blocks of a file, one after another.
pub struct Blocks<'a>(std::str::SplitInclusive<'a, char>);

impl<'a> Blocks<'a> {
    pub fn new(pem: &'a str) -> Self {
        Blocks(pem.strip_prefix('\u{feff}').unwrap_or(pem).split_inclusive('\n'))
    }

    /// The next line, without the blanks at its end and whatever is not ASCII there.
    fn line(&mut self) -> Option<&'a str> {
        self.0.next().map(|line| line.trim_end_matches(|c: char| c <= ' ' || !c.is_ascii()))
    }

    fn read(&mut self, label: &str) -> Result<Block> {
        let (mut header, mut text) = (None, String::new());
        let (mut is_header, mut is_last) = (false, false);
        loop {
            let line = self.line().ok_or(NO_END)?;
            is_header |= header.is_none() && line.contains(':');
            if line.is_empty() {
                // What comes before an empty line is the header.
                if header.replace(std::mem::take(&mut text)).is_some() {
                    return Err(NO_END);
                }
            } else if let Some(end) = line.strip_prefix("-----END ") {
                if end.strip_prefix(label) != Some("-----") {
                    return Err(NO_END);
                }
                break;
            } else if is_last {
                return Err(NO_END);
            } else {
                // After a header, lines have this length. Only the last one can be shorter.
                const LENGTH: usize = 64;
                if header.is_some() && line.len() > LENGTH {
                    return Err(UNNAMED);
                }
                is_last = header.is_some() && line.len() < LENGTH;
                text += line;
                text += "\n";
            }
        }
        // A colon makes everything before the first empty line a header.
        if is_header && header.is_none() {
            return Err(UNNAMED);
        }
        let content = decode(&text).ok_or(BAD_TEXT)?;
        if content.is_empty() {
            return Err(UNNAMED);
        }
        Ok(Block { label: label.into(), header: header.unwrap_or_default(), content })
    }
}

impl Iterator for Blocks<'_> {
    type Item = Result<Block>;

    fn next(&mut self) -> Option<Self::Item> {
        /// OpenSSL reads longer lines in pieces.
        const LONGEST: usize = 254;
        loop {
            let line = self.line().filter(|line| line.len() < LONGEST)?;
            if let Some(label) = line.strip_prefix("-----BEGIN ").and_then(|label| label.strip_suffix("-----")) {
                return Some(self.read(label));
            }
        }
    }
}

fn decode(text: &str) -> Option<Vec<u8>> {
    let any_bits = GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true);
    // A hyphen ends the text.
    let text = text.split('-').next()?.split_ascii_whitespace().collect::<String>();
    GeneralPurpose::new(&STANDARD, any_bits).decode(text).ok()
}

impl Block {
    /// The content, for which the passphrase is needed if the header names a cipher.
    pub fn open(self, passphrase: &str) -> Result<Vec<u8>> {
        if self.header.is_empty() {
            return Ok(self.content);
        }
        let blank = |c| c == ' ' || c == '\t';
        let kind = self.header.strip_prefix("Proc-Type:").ok_or(NOT_PROC_TYPE)?.trim_start_matches(blank);
        let rest = kind.strip_prefix("4,").and_then(|kind| kind.trim_start_matches(blank).strip_prefix("ENCRYPTED\n"));
        let cipher = rest.ok_or(NOT_ENCRYPTED)?.strip_prefix("DEK-Info:").ok_or(NOT_DEK_INFO)?;
        unlock_content(cipher, &self.content, passphrase).map_err(|fault| match fault {
            NO_CIPHER | LOCKED => fault.after(LOCKED_CONTENT),
            _ => fault,
        })
    }
}

/// The header names the cipher and its first block, and MD5 makes the key.
fn unlock_content(cipher: &str, locked: &[u8], passphrase: &str) -> Result<Vec<u8>> {
    type Decrypt = fn(&[u8], &[u8], &[u8]) -> Result<Vec<u8>>;
    let (cipher, iv) = cipher.trim().split_once(',').ok_or(NO_CIPHER)?;
    let (decrypt, size, block): (Decrypt, _, _) = match cipher {
        "AES-128-CBC" => (pfx::decrypt::<aes::Aes128>, 16, 16),
        "AES-192-CBC" => (pfx::decrypt::<aes::Aes192>, 24, 16),
        "AES-256-CBC" => (pfx::decrypt::<aes::Aes256>, 32, 16),
        "DES-EDE3-CBC" => (pfx::decrypt::<des::TdesEde3>, 24, 8),
        _ => return Err(NO_CIPHER),
    };
    let iv = iv.get(..2 * block).and_then(|iv| hex::decode(iv).ok()).ok_or(BAD_IV)?;
    let mut key = Vec::new();
    let mut last = Vec::new();
    while key.len() < size {
        last = Md5::new().chain_update(&last).chain_update(passphrase).chain_update(&iv[..8]).finalize().to_vec();
        key.extend(&last);
    }
    decrypt(&key[..size], &iv, locked).map_err(|_| LOCKED)
}

/// The first private key of a file that `read` makes something of, given its label and its content.
/// Keys in PKCS #8 come without their passphrase.
pub fn private_key<K>(pem: &str, passphrase: &str, read: impl Fn(&'static str, Vec<u8>) -> Option<K>) -> Result<K> {
    const LABELS: [&str; 5] = [PKCS8, PKCS8_LOCKED, "RSA PRIVATE KEY", "EC PRIVATE KEY", "DSA PRIVATE KEY"];
    let mut fault = None;
    let mut missing = NO_KEY;
    // Blocks without an end do not count.
    for mut block in Blocks::new(pem).flatten() {
        let mut label = LABELS.into_iter().find(|label| *label == block.label);
        // A header that is too short for its purpose is no header.
        if block.header.len() <= "Proc-Type:".len() {
            block.header.clear();
        }
        let mut key = block.open(passphrase);
        if let (Some(PKCS8_LOCKED), Ok(locked)) = (label, &key) {
            key = match pfx::unlock(locked, passphrase) {
                Err(pfx::UNSUPPORTED) => Err(NO_CIPHER.after(&[NO_CIPHER.message])),
                Err(pfx::LOCKED) => Err(LOCKED.after(LOCKED_KEY)),
                Err(_) => continue,
                key => key,
            };
            label = Some(PKCS8);
        }
        match (label, key) {
            (None, Ok(_)) => {}
            // OpenSSL has a second look for a key, but it complains about what it found first.
            (None, Err(why)) => {
                fault.get_or_insert(why);
            }
            (Some(_), Err(why)) => return Err(fault.unwrap_or(why)),
            (Some(label), Ok(key)) => {
                if Elements(&key).take().is_err_and(|fault| fault == CUT_OFF) {
                    missing = NO_KEY.after(&[NESTED, BAD_HEADER, CUT_OFF.message]);
                }
                match read(label, key) {
                    Some(key) => return Ok(key),
                    None if fault.is_some() => break,
                    None => {}
                }
            }
        }
    }
    Err(fault.unwrap_or(missing))
}

/// The first private key of a file, if it needs a passphrase, as a file that needs none.
pub fn unlock(pem: &str, passphrase: &str) -> Option<String> {
    let is_locked = |block: &Block| block.label == PKCS8_LOCKED || !block.header.is_empty();
    Blocks::new(pem).flatten().find(|block| block.label.ends_with(PKCS8)).filter(is_locked)?;
    private_key(pem, passphrase, |label, key| Document::try_from(key).ok()?.to_pem(label, LineEnding::LF).ok()).ok()
}
