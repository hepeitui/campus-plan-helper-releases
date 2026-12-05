mod files;
pub use files::{BackupFiles, BackupWrite};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct PlatformError(pub &'static str);
impl From<std::io::Error> for PlatformError {
    fn from(_: std::io::Error) -> Self { Self("LOCAL_FILE_ERROR") }
}

