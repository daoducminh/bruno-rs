//! Private keys that are locked with a passphrase.

use base64::prelude::{Engine as _, BASE64_STANDARD};
use cbc::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use md5::{Digest, Md5};
use pkcs8::{der::pem::PemLabel, Document, EncryptedPrivateKeyInfo, LineEnding};

/// The same key without the passphrase, from PKCS #8 or the format OpenSSL wrote before it.
pub fn unlock(pem: &str, passphrase: &str) -> Option<String> {
    if pem.contains("\nDEK-Info: ") {
        return unlock_traditional(&pem.replace('\r', ""), passphrase);
    }
    let (_, document) = Document::from_pem(pem.trim()).ok()?;
    let open = EncryptedPrivateKeyInfo::try_from(document.as_bytes()).ok()?.decrypt(passphrase).ok()?;
    Some(open.to_pem(pkcs8::PrivateKeyInfo::PEM_LABEL, LineEnding::LF).ok()?.to_string())
}

/// The cipher and its first block are in the header, and MD5 makes the key.
fn unlock_traditional(pem: &str, passphrase: &str) -> Option<String> {
    let block = pem.split("-----BEGIN ").find(|block| block.contains("\nDEK-Info: "))?;
    let (header, body) = block.split_once("\n\n")?;
    let (cipher, iv) = header.split_once("\nDEK-Info: ")?.1.trim().split_once(',')?;
    let iv = hex::decode(iv).ok()?;
    let locked = BASE64_STANDARD.decode(body.split("-----END").next()?.replace('\n', "")).ok()?;
    let mut key = Vec::new();
    let mut last = Vec::new();
    while key.len() < 32 {
        last = Md5::new().chain_update(&last).chain_update(passphrase).chain_update(iv.get(..8)?).finalize().to_vec();
        key.extend(&last);
    }
    macro_rules! open {
        ($cipher:ty, $size:literal) => {
            cbc::Decryptor::<$cipher>::new_from_slices(&key[..$size], &iv)
                .ok()?
                .decrypt_padded_vec_mut::<Pkcs7>(&locked)
                .ok()?
        };
    }
    let open = match cipher {
        "AES-128-CBC" => open!(aes::Aes128, 16),
        "AES-192-CBC" => open!(aes::Aes192, 24),
        "AES-256-CBC" => open!(aes::Aes256, 32),
        "DES-EDE3-CBC" => open!(des::TdesEde3, 24),
        _ => return None,
    };
    let label =
        ["RSA PRIVATE KEY", "EC PRIVATE KEY", "DSA PRIVATE KEY"].into_iter().find(|label| header.starts_with(label))?;
    Document::try_from(open).ok()?.to_pem(label, LineEnding::LF).ok()
}
