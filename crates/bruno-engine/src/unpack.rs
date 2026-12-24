//! Compressed bodies. Damaged ones give the errors of Node.js' zlib module.

use std::error::Error as _;
use std::io;

use brotli_decompressor::{BrotliDecompressStream, BrotliResult, BrotliState, StandardAlloc};
use flate2::{Decompress, FlushDecompress, Status};
use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};

use crate::http::Error;

/// Whether axios unpacks bodies with this lowercase `Content-Encoding`.
pub fn is_known(encoding: &str) -> bool {
    matches!(encoding, "gzip" | "x-gzip" | "compress" | "x-compress" | "deflate" | "br" | "zstd")
}

/// Unpacks a body. One that ends too early gives what came before.
pub fn unpack(encoding: &str, body: &[u8]) -> Result<Vec<u8>, Error> {
    match encoding {
        _ if body.is_empty() => Ok(Vec::new()),
        "br" => unbrotli(body),
        "zstd" => unzstd(body),
        // Some servers send raw deflate data without the zlib wrapper.
        "deflate" if body[0] != 0x78 => unzip(&[&[0x78, 0x9c], body].concat()),
        _ => unzip(body),
    }
}

/// Unpacks gzip members or a zlib stream, as the content says.
fn unzip(body: &[u8]) -> Result<Vec<u8>, Error> {
    let is_gzip = body.starts_with(&[0x1f, 0x8b]);
    let (mut rest, mut out) = (body, Vec::new());
    loop {
        let mut member = if is_gzip { Decompress::new_gzip(15) } else { Decompress::new(true) };
        let has_ended = loop {
            out.reserve(1 << 15);
            let read = member.total_in();
            let written = out.len();
            match member.decompress_vec(&rest[read as usize..], &mut out, FlushDecompress::Sync) {
                Ok(Status::StreamEnd) => break true,
                Ok(_) if (member.total_in(), out.len()) == (read, written) => break false,
                Ok(_) => {}
                Err(e) if e.needs_dictionary().is_some() => {
                    return Err(Error::coded("Z_NEED_DICT", "Missing dictionary"))
                }
                Err(e) => return Err(Error::coded("Z_DATA_ERROR", e.message().unwrap_or("Zlib error"))),
            }
        };
        rest = &rest[member.total_in() as usize..];
        // Zeros after a member are padding; anything else has to be another member.
        if !is_gzip || !has_ended || rest.first().is_none_or(|b| *b == 0) {
            return Ok(out);
        }
    }
}

/// The codes of brotli's errors from -1 on.
const BROTLI_ERRORS: [&str; 16] = [
    "ERR__ERROR_FORMAT_EXUBERANT_NIBBLE",
    "ERR__ERROR_FORMAT_RESERVED",
    "ERR__ERROR_FORMAT_EXUBERANT_META_NIBBLE",
    "ERR__ERROR_FORMAT_SIMPLE_HUFFMAN_ALPHABET",
    "ERR__ERROR_FORMAT_SIMPLE_HUFFMAN_SAME",
    "ERR__ERROR_FORMAT_CL_SPACE",
    "ERR__ERROR_FORMAT_HUFFMAN_SPACE",
    "ERR__ERROR_FORMAT_CONTEXT_MAP_REPEAT",
    "ERR__ERROR_FORMAT_BLOCK_LENGTH_1",
    "ERR__ERROR_FORMAT_BLOCK_LENGTH_2",
    "ERR__ERROR_FORMAT_TRANSFORM",
    "ERR__ERROR_FORMAT_DICTIONARY",
    "ERR__ERROR_FORMAT_WINDOW_BITS",
    "ERR__ERROR_FORMAT_PADDING_1",
    "ERR__ERROR_FORMAT_PADDING_2",
    "ERR__ERROR_FORMAT_DISTANCE",
];

fn unbrotli(body: &[u8]) -> Result<Vec<u8>, Error> {
    let mut state = BrotliState::new(StandardAlloc::default(), StandardAlloc::default(), StandardAlloc::default());
    let (mut left, mut read, mut total) = (body.len(), 0, 0);
    let (mut out, mut buffer) = (Vec::new(), vec![0; 1 << 16]);
    loop {
        let (mut room, mut written) = (buffer.len(), 0);
        let result = BrotliDecompressStream(
            &mut left,
            &mut read,
            body,
            &mut room,
            &mut written,
            &mut buffer,
            &mut total,
            &mut state,
        );
        out.extend_from_slice(&buffer[..written]);
        match result {
            BrotliResult::NeedsMoreOutput => {}
            BrotliResult::ResultFailure => {
                let code = usize::try_from(-1 - state.error_code as i32).ok().and_then(|i| BROTLI_ERRORS.get(i));
                return Err(Error { code: code.copied(), ..Error::new("Decompression failed") });
            }
            BrotliResult::ResultSuccess | BrotliResult::NeedsMoreInput => return Ok(out),
        }
    }
}

/// Unpacks one frame. What follows it is left out.
fn unzstd(mut body: &[u8]) -> Result<Vec<u8>, Error> {
    let mut decoder = FrameDecoder::new();
    let mut out = Vec::new();
    let mut result = decoder.reset(&mut body);
    while result.is_ok() && !decoder.is_finished() {
        result = decoder.decode_blocks(&mut body, BlockDecodingStrategy::UptoBlocks(1)).map(drop);
        out.extend(decoder.collect().unwrap_or_default());
    }
    let Err(e) = result else {
        let (given, found) = (decoder.get_checksum_from_data(), decoder.get_calculated_checksum());
        if given.is_some() && given != found {
            return Err(Error::coded("ZSTD_error_checksum_wrong", "Restored data doesn't match checksum"));
        }
        return Ok(out);
    };
    let (code, message) = match &e {
        e if ends_early(e) => return Ok(out),
        FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::BadMagicNumber(_)) => {
            ("ZSTD_error_prefix_unknown", "Unknown frame descriptor")
        }
        FrameDecoderError::WindowSizeTooBig { .. } => {
            ("ZSTD_error_frameParameter_windowTooLarge", "Frame requires too much memory for decoding")
        }
        FrameDecoderError::DictNotProvided { .. } => ("ZSTD_error_dictionary_wrong", "Dictionary mismatch"),
        _ => ("ZSTD_error_corruption_detected", "Data corruption detected"),
    };
    Err(Error::coded(code, message))
}

fn ends_early(e: &FrameDecoderError) -> bool {
    let mut cause = e.source();
    while let Some(e) = cause {
        if e.downcast_ref::<io::Error>().is_some_and(|e| e.kind() == io::ErrorKind::UnexpectedEof) {
            return true;
        }
        cause = e.source();
    }
    false
}
