//! Files of a collection.

use std::io;
use std::path::{Component, Path, PathBuf};

use serde_json::Value;

use crate::inspect::{quoted, Thrown};

/// `path.resolve` without touching the disk.
pub fn normalize(base: &Path, parts: &[&str]) -> PathBuf {
    let mut out = PathBuf::new();
    for part in base.components().chain(parts.iter().flat_map(|p| Path::new(p).components())) {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            c => out.push(c),
        }
    }
    out
}

/// Where a path in a collection leads: `path.join`, or the path itself if it is absolute.
pub fn resolve(base: &Path, path: &str) -> PathBuf {
    if Path::new(path).is_absolute() {
        return path.into();
    }
    let mut out = normalize(base, &[path]);
    if path.ends_with('/') {
        out.push("");
    }
    out
}

/// Why a file cannot be used, in the words of Node.js.
pub fn error(e: &io::Error, action: &str, path: &Path) -> Thrown {
    let path = path.to_string_lossy();
    let (code, what) = match e.kind() {
        io::ErrorKind::InvalidInput => {
            let why = "must be a string, Uint8Array, or URL without null bytes";
            let message = format!("The argument 'path' {why}. Received {}", quoted(&path));
            return Thrown::of_type("ERR_INVALID_ARG_VALUE", message);
        }
        io::ErrorKind::NotFound => ("ENOENT", "no such file or directory"),
        io::ErrorKind::PermissionDenied if e.raw_os_error() == Some(1) => ("EPERM", "operation not permitted"),
        io::ErrorKind::PermissionDenied => ("EACCES", "permission denied"),
        io::ErrorKind::IsADirectory => ("EISDIR", "illegal operation on a directory"),
        io::ErrorKind::NotADirectory => ("ENOTDIR", "not a directory"),
        io::ErrorKind::AlreadyExists => ("EEXIST", "file already exists"),
        io::ErrorKind::InvalidFilename => ("ENAMETOOLONG", "name too long"),
        io::ErrorKind::ReadOnlyFilesystem => ("EROFS", "read-only file system"),
        io::ErrorKind::StorageFull => ("ENOSPC", "no space left on device"),
        _ if e.raw_os_error() == Some(if cfg!(target_os = "linux") { 40 } else { 62 }) => {
            ("ELOOP", "too many symbolic links encountered")
        }
        _ => ("EIO", "i/o error"),
    };
    let mut fields: Vec<(&'static str, Value)> = Vec::new();
    fields.extend(e.raw_os_error().map(|n| ("errno", (-n).into())));
    fields.extend([("code", code.into()), ("syscall", action.into())]);
    let mut message = format!("{code}: {what}, {action}");
    // To read a folder, Node.js opens it first.
    if action != "read" {
        message += &format!(" '{path}'");
        fields.push(("path", path.into()));
    }
    Thrown { fields, ..Thrown::new(message) }
}

/// `fs.readFileSync`.
pub fn read(path: &Path) -> Result<Vec<u8>, Thrown> {
    std::fs::read(path).map_err(|e| {
        let action = if e.kind() == io::ErrorKind::IsADirectory { "read" } else { "open" };
        error(&e, action, path)
    })
}

/// `fs.readFileSync` with the encoding `utf8`.
pub fn read_text(path: &Path) -> Result<String, Thrown> {
    let bytes = read(path)?;
    Ok(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}
