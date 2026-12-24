//! Files of a collection.

use std::io;
use std::path::{Path, PathBuf};

pub fn resolve(base: &Path, path: &str) -> PathBuf {
    let path = Path::new(path);
    if path.is_absolute() {
        path.into()
    } else {
        base.join(path)
    }
}

/// The message Node.js gives for a failed file operation.
pub fn node_io_error(e: &io::Error, action: &str, path: &Path) -> String {
    let what = match e.kind() {
        io::ErrorKind::NotFound => "ENOENT: no such file or directory",
        io::ErrorKind::PermissionDenied => "EACCES: permission denied",
        io::ErrorKind::IsADirectory => return "EISDIR: illegal operation on a directory, read".into(),
        _ => return format!("{e}, {action} '{}'", path.display()),
    };
    format!("{what}, {action} '{}'", path.display())
}
