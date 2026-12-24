//! Values in the encoding of ASN.1, which certificates and private keys are made of.

/// What is wrong with a file: the name that Node.js has for it, and the words of OpenSSL.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fault {
    pub code: Option<&'static str>,
    pub message: &'static str,
    /// What OpenSSL noted before that, the last note first.
    pub earlier: &'static [&'static str],
}

pub type Result<T> = std::result::Result<T, Fault>;

impl Fault {
    pub const fn new(code: &'static str, message: &'static str) -> Fault {
        Fault { code: Some(code), message, earlier: &[] }
    }

    pub const fn unnamed(message: &'static str) -> Fault {
        Fault { code: None, message, earlier: &[] }
    }

    pub const fn after(self, earlier: &'static [&'static str]) -> Fault {
        Fault { earlier, ..self }
    }

    /// Only the reason, which some errors consist of.
    pub fn reason(self) -> Fault {
        Fault::unnamed(self.message.rsplit("::").next().unwrap_or_default())
    }
}

const NO_HEADER: Fault =
    Fault::new("ERR_OSSL_ASN1_HEADER_TOO_LONG", "error:0680007B:asn1 encoding routines::header too long");
pub const CUT_OFF: Fault = Fault::new("ERR_OSSL_ASN1_TOO_LONG", "error:0680009B:asn1 encoding routines::too long");
/// What OpenSSL notes about a value that is cut off, each time further out.
pub const BAD_HEADER: &str = "error:06800066:asn1 encoding routines::bad object header";
pub const NESTED: &str = "error:0688010A:asn1 encoding routines::nested asn1 error";
pub const WRONG_TAG: Fault = Fault::new("ERR_OSSL_ASN1_WRONG_TAG", "error:068000A8:asn1 encoding routines::wrong tag");

pub const SEQUENCE: u8 = 0x30;
/// Marks values that consist of others.
const COMPOUND: u8 = 0x20;
/// More values inside each other are a mistake.
const DEEPEST: usize = 100;

pub struct Element<'a> {
    pub tag: u8,
    pub content: &'a [u8],
    pub whole: &'a [u8],
}

impl<'a> Element<'a> {
    pub fn inside(&self, tag: u8) -> Result<Elements<'a>> {
        if self.tag == tag {
            Ok(Elements(self.content))
        } else {
            Err(WRONG_TAG)
        }
    }

    /// The bytes of a string, which can come in pieces.
    pub fn octets(&self) -> Result<Vec<u8>> {
        if self.tag & COMPOUND == 0 {
            return Ok(self.content.to_vec());
        }
        let mut all = Vec::new();
        let mut pieces = Elements(self.content);
        while !pieces.0.is_empty() {
            all.extend(pieces.take()?.octets()?);
        }
        Ok(all)
    }

    pub fn number(&self) -> usize {
        self.content.iter().fold(0, |n: usize, byte| n.wrapping_mul(256).wrapping_add((*byte).into()))
    }
}

/// Values that follow each other.
pub struct Elements<'a>(pub &'a [u8]);

impl<'a> Elements<'a> {
    pub fn take(&mut self) -> Result<Element<'a>> {
        self.within(DEEPEST)
    }

    fn within(&mut self, depth: usize) -> Result<Element<'a>> {
        let input = self.0;
        let [tag, size, rest @ ..] = input else { return Err(NO_HEADER) };
        let (content, rest) = match size {
            // Firefox does not say how long a value is. Two zeros end it.
            0x80 if tag & COMPOUND != 0 => {
                let mut inner = Elements(rest);
                while !inner.0.starts_with(&[0, 0]) {
                    inner.within(depth.checked_sub(1).ok_or(NO_HEADER)?)?;
                }
                (&rest[..rest.len() - inner.0.len()], &inner.0[2..])
            }
            0x80.. => {
                let (size, rest) = rest.split_at_checked((size & 0x7f).into()).ok_or(NO_HEADER)?;
                let size = size.iter().try_fold(0usize, |n, byte| n.checked_mul(256)?.checked_add((*byte).into()));
                rest.split_at_checked(size.ok_or(NO_HEADER)?).ok_or(CUT_OFF)?
            }
            _ => rest.split_at_checked((*size).into()).ok_or(CUT_OFF)?,
        };
        self.0 = rest;
        Ok(Element { tag: *tag, content, whole: &input[..input.len() - rest.len()] })
    }
}

/// Finds the first value that does not end where it says.
pub fn check(der: &[u8]) -> Result<()> {
    fn check(der: &[u8], depth: usize) -> Result<()> {
        let mut all = Elements(der);
        while !all.0.is_empty() {
            let one = all.take()?;
            if one.tag & COMPOUND != 0 && depth > 0 {
                check(one.content, depth - 1)?;
            }
        }
        Ok(())
    }
    check(der, DEEPEST)
}
