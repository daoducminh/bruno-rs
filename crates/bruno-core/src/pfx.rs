//! Certificates and their private key in one `.pfx` or `.p12` file, the format PKCS #12.

use cbc::cipher::{block_padding::Pkcs7, BlockCipher, BlockDecryptMut, KeyInit, KeyIvInit};
use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use sha1::Sha1;
use sha2::digest::{core_api::BlockSizeUser, Digest};
use sha2::{Sha224, Sha256, Sha384, Sha512};

use crate::der::{Element, Elements, Fault, Result, SEQUENCE, WRONG_TAG};

#[derive(Default, Debug)]
pub struct Pfx {
    /// The first private key, as PKCS #8.
    pub key: Option<Vec<u8>>,
    pub certificates: Vec<Vec<u8>>,
}

pub const UNSUPPORTED: Fault = Fault::new("ERR_CRYPTO_UNSUPPORTED_OPERATION", "Unsupported PKCS12 PFX data");
pub const LOCKED: Fault = Fault::unnamed("bad decrypt");

const OBJECT_ID: u8 = 6;
/// The first field with a number instead of a type, `[0]`.
const FIELD: u8 = 0xa0;

/// How most of the identifiers here begin.
const RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d];
/// How those of newer hashes and ciphers begin.
const NIST: &[u8] = &[0x60, 0x86, 0x48, 1, 0x65, 3, 4];
const SCRYPT: &[u8] = &[0x2b, 6, 1, 4, 1, 0xda, 0x47, 4, 11];

/// A passphrase as it is, and the way PKCS #12 writes it: in UTF-16, with a zero at the end.
struct Word<'a> {
    text: &'a str,
    wide: Vec<u8>,
}

impl<'a> Word<'a> {
    fn new(text: &'a str) -> Self {
        Word { text, wide: text.encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect() }
    }
}

pub fn read(file: &[u8], passphrase: &str) -> Result<Pfx> {
    // Node.js passes on only the reason of most errors.
    parse(file, passphrase).map_err(|fault| if fault == UNSUPPORTED { fault } else { fault.reason() })
}

fn parse(file: &[u8], passphrase: &str) -> Result<Pfx> {
    let whole = Elements(file).take().map_err(|_| Fault::unnamed("not enough data"))?;
    let mut parts = whole.inside(SEQUENCE)?;
    let _version = parts.take()?;
    let (kind, mut content) = parts.take()?.typed()?;
    if kind != [1, 7, 1] {
        return Err(WRONG_TAG);
    }
    let content = content.take()?.octets()?;
    let mut word = Word::new(passphrase);
    if let Ok(mac) = parts.take() {
        // Without a passphrase there are two ways to write that.
        if passphrase.is_empty() && !is_signed(&content, &mac, &word) {
            word.wide.clear();
        }
        if !is_signed(&content, &mac, &word) {
            return Err(Fault::unnamed("mac verify failure"));
        }
    }
    let mut out = Pfx::default();
    let mut safes = Elements(&content).take()?.inside(SEQUENCE)?;
    while let Ok(safe) = safes.take() {
        let (kind, mut content) = safe.typed()?;
        match kind {
            [1, 7, 1] => out.collect(&content.take()?.octets()?, &word)?,
            [1, 7, 6] => {
                let mut parts = content.take()?.inside(SEQUENCE)?;
                let (_version, locked) = (parts.take()?, parts.take()?);
                let mut parts = locked.inside(SEQUENCE)?;
                let (_kind, cipher) = (parts.take()?, parts.take()?);
                out.collect(&open(&cipher, &parts.take()?.octets()?, &word)?, &word)?;
            }
            _ => {}
        }
    }
    Ok(out)
}

/// The private key in an `EncryptedPrivateKeyInfo`.
pub fn unlock(locked: &[u8], passphrase: &str) -> Result<Vec<u8>> {
    unlock_with(locked, &Word::new(passphrase))
}

fn unlock_with(locked: &[u8], word: &Word) -> Result<Vec<u8>> {
    let mut parts = Elements(locked).take()?.inside(SEQUENCE)?;
    let cipher = parts.take()?;
    open(&cipher, &parts.take()?.octets()?, word)
}

impl Pfx {
    /// Takes the keys and certificates out of a list of bags.
    fn collect(&mut self, bags: &[u8], word: &Word) -> Result<()> {
        let mut bags = Elements(bags).take()?.inside(SEQUENCE)?;
        while let Ok(bag) = bags.take() {
            let (kind, mut value) = bag.typed()?;
            let value = value.take()?;
            match kind {
                [1, 12, 10, 1, 1] if self.key.is_none() => self.key = Some(value.whole.to_vec()),
                [1, 12, 10, 1, 2] if self.key.is_none() => self.key = Some(unlock_with(value.whole, word)?),
                [1, 12, 10, 1, 3] => {
                    let (kind, mut content) = value.typed()?;
                    if kind == [1, 9, 22, 1] {
                        self.certificates.push(content.take()?.octets()?);
                    }
                }
                [1, 12, 10, 1, 6] => self.collect(value.whole, word)?,
                _ => {}
            }
        }
        Ok(())
    }
}

impl<'a> Element<'a> {
    /// An algorithm: its identifier, and the value that holds its options.
    fn algorithm(&self) -> Result<(&'a [u8], Result<Element<'a>>)> {
        let mut parts = self.inside(SEQUENCE)?;
        let kind = parts.take()?.inside(OBJECT_ID)?.0;
        Ok((kind, parts.take()))
    }

    /// Something that says of what kind it is: the end of the identifier, and the field with the content.
    fn typed(&self) -> Result<(&'a [u8], Elements<'a>)> {
        let (kind, content) = self.algorithm()?;
        Ok((kind.strip_prefix(RSA).unwrap_or(kind), content?.inside(FIELD)?))
    }
}

/// Undoes what an `AlgorithmIdentifier` describes.
fn open(cipher: &Element, data: &[u8], word: &Word) -> Result<Vec<u8>> {
    let (kind, options) = cipher.algorithm()?;
    let mut options = options?.inside(SEQUENCE)?;
    match kind.strip_prefix(RSA) {
        Some([1, 12, 1, keys @ (3 | 4)]) => {
            let (salt, rounds) = (options.take()?.octets()?, options.take()?.number());
            let part = |id, size| derive::<Sha1>(&word.wide, &salt, id, rounds, size);
            match keys {
                3 => decrypt::<des::TdesEde3>(&part(1, 24), &part(2, 8), data),
                _ => decrypt::<des::TdesEde2>(&part(1, 16), &part(2, 8), data),
            }
        }
        Some([1, 5, 13]) => {
            let maker = options.take()?;
            let (kind, iv) = options.take()?.algorithm()?;
            let (key, iv) = (|size| stretch(&maker, word.text, size), iv?.octets()?);
            match (kind.strip_prefix(NIST), kind.strip_prefix(RSA)) {
                (Some([1, 2]), _) => decrypt::<aes::Aes128>(&key(16)?, &iv, data),
                (Some([1, 22]), _) => decrypt::<aes::Aes192>(&key(24)?, &iv, data),
                (Some([1, 42]), _) => decrypt::<aes::Aes256>(&key(32)?, &iv, data),
                (_, Some([3, 7])) => decrypt::<des::TdesEde3>(&key(24)?, &iv, data),
                _ => Err(UNSUPPORTED),
            }
        }
        _ => Err(UNSUPPORTED),
    }
}

/// Undoes a block cipher whose blocks depend on each other.
pub fn decrypt<C>(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>>
where
    C: BlockDecryptMut + BlockCipher + KeyInit,
{
    let cipher = cbc::Decryptor::<C>::new_from_slices(key, iv).map_err(|_| WRONG_TAG)?;
    cipher.decrypt_padded_vec_mut::<Pkcs7>(data).map_err(|_| LOCKED)
}

/// Makes a key from a passphrase with PBKDF2 or scrypt.
fn stretch(maker: &Element, passphrase: &str, size: usize) -> Result<Vec<u8>> {
    let (kind, options) = maker.algorithm()?;
    let mut options = options?.inside(SEQUENCE)?;
    let (word, salt, rounds) = (passphrase.as_bytes(), options.take()?.octets()?, options.take()?.number());
    let mut key = vec![0; size];
    if kind == SCRYPT {
        let (width, lanes) = (options.take()?.number(), options.take()?.number());
        // OpenSSL does not take more memory than this either.
        let is_small = rounds.checked_mul(width).is_some_and(|size| size <= (32 << 20) / 128) && lanes <= 1 << 10;
        let options = scrypt::Params::new(rounds.max(1).ilog2() as u8, width as u32, lanes as u32, size);
        let options = options.ok().filter(|_| is_small && rounds.is_power_of_two()).ok_or(UNSUPPORTED)?;
        scrypt::scrypt(word, &salt, &options, &mut key).map_err(|_| UNSUPPORTED)?;
        return Ok(key);
    }
    if kind.strip_prefix(RSA) != Some(&[1, 5, 12]) {
        return Err(UNSUPPORTED);
    }
    // The size of the key can come before the hash.
    let hash = options.take().and_then(|e| if e.tag == SEQUENCE { Ok(e) } else { options.take() });
    let hash = match hash {
        Ok(hash) => hash.algorithm()?.0.strip_prefix(RSA).unwrap_or_default(),
        Err(_) => &[2, 7],
    };
    let rounds = rounds as u32;
    match hash {
        [2, 7] => pbkdf2_hmac::<Sha1>(word, &salt, rounds, &mut key),
        [2, 8] => pbkdf2_hmac::<Sha224>(word, &salt, rounds, &mut key),
        [2, 9] => pbkdf2_hmac::<Sha256>(word, &salt, rounds, &mut key),
        [2, 10] => pbkdf2_hmac::<Sha384>(word, &salt, rounds, &mut key),
        [2, 11] => pbkdf2_hmac::<Sha512>(word, &salt, rounds, &mut key),
        _ => return Err(UNSUPPORTED),
    }
    Ok(key)
}

/// Whether the content belongs to the passphrase.
fn is_signed(content: &[u8], mac: &Element, word: &Word) -> bool {
    let check = || {
        let mut parts = mac.inside(SEQUENCE)?;
        let mut digest = parts.take()?.inside(SEQUENCE)?;
        let (kind, _) = digest.take()?.algorithm()?;
        let (expected, salt) = (digest.take()?.octets()?, parts.take()?.octets()?);
        let rounds = parts.take().map_or(1, |n| n.number());
        macro_rules! check {
            ($hash:ty) => {{
                let key = derive::<$hash>(&word.wide, &salt, 3, rounds, <$hash>::output_size());
                let mac = <Hmac<$hash> as Mac>::new_from_slice(&key).map_err(|_| WRONG_TAG)?;
                mac.chain_update(content).verify_slice(&expected).is_ok()
            }};
        }
        Ok::<_, Fault>(match kind.strip_prefix(NIST) {
            None if kind == [0x2b, 14, 3, 2, 26] => check!(Sha1),
            Some([2, 1]) => check!(Sha256),
            Some([2, 2]) => check!(Sha384),
            Some([2, 3]) => check!(Sha512),
            Some([2, 4]) => check!(Sha224),
            _ => false,
        })
    };
    check().unwrap_or(false)
}

/// Makes a key (`id` 1), a first block (2) or a signing key (3) from a passphrase: RFC 7292, appendix B.
fn derive<D: Digest + BlockSizeUser>(word: &[u8], salt: &[u8], id: u8, rounds: usize, size: usize) -> Vec<u8> {
    let block = D::block_size();
    let filled =
        |bytes: &[u8]| -> Vec<u8> { bytes.iter().cycle().take(bytes.len().div_ceil(block) * block).copied().collect() };
    let mut input = [filled(salt), filled(word)].concat();
    let mut out = Vec::new();
    while out.len() < size {
        let mut hash = D::new().chain_update(vec![id; block]).chain_update(&input).finalize();
        for _ in 1..rounds {
            hash = D::digest(&hash);
        }
        out.extend_from_slice(&hash);
        for part in input.chunks_mut(block) {
            // Adds the hash, repeated, and one.
            let mut carry = 1;
            for (i, byte) in part.iter_mut().enumerate().rev() {
                carry += u16::from(*byte) + u16::from(hash[i % hash.len()]);
                *byte = carry as u8;
                carry >>= 8;
            }
        }
    }
    out.truncate(size);
    out
}
