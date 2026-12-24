//! Files of a collection.

use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::inspect::quoted;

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
#[derive(Clone, Debug)]
pub struct FileError {
    pub message: String,
    /// What `console.error` prints for it.
    pub printed: String,
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl FileError {
    /// One that is about the path and not about the file.
    pub fn of_type(code: &str, message: String) -> FileError {
        FileError { printed: format!("TypeError [{code}]: {message} {{\n  code: '{code}'\n}}"), message }
    }

    pub fn new(e: &io::Error, action: &str, path: &Path) -> FileError {
        let path = path.to_string_lossy();
        let (code, what) = match e.kind() {
            io::ErrorKind::InvalidInput => {
                let why = "must be a string, Uint8Array, or URL without null bytes";
                let message = format!("The argument 'path' {why}. Received {}", quoted(&path));
                return FileError::of_type("ERR_INVALID_ARG_VALUE", message);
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
        // To read a folder, Node.js opens it first.
        let (place, path) = match action {
            "read" => (String::new(), String::new()),
            _ => (format!(" '{path}'"), format!(",\n  path: {}", quoted(&path))),
        };
        let message = format!("{code}: {what}, {action}{place}");
        let number = e.raw_os_error().map_or(String::new(), |n| format!("  errno: {},\n", -n));
        let printed = format!("Error: {message} {{\n{number}  code: '{code}',\n  syscall: '{action}'{path}\n}}");
        FileError { message, printed }
    }
}

/// `fs.readFileSync`.
pub fn read(path: &Path) -> Result<Vec<u8>, FileError> {
    std::fs::read(path).map_err(|e| {
        let action = if e.kind() == io::ErrorKind::IsADirectory { "read" } else { "open" };
        FileError::new(&e, action, path)
    })
}

/// `fs.readFileSync` with the encoding `utf8`.
pub fn read_text(path: &Path) -> Result<String, FileError> {
    let bytes = read(path)?;
    Ok(String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned()))
}
