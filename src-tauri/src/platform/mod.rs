// 平台文件能力入口：向业务运行时统一导出记录包文件操作与写出结果。
// 使用稳定的平台错误类型隔离系统文件选择、保存和分享实现。
mod files;
pub use files::{BackupFiles, BackupWrite};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct PlatformError(pub &'static str);
impl From<std::io::Error> for PlatformError {
    fn from(_: std::io::Error) -> Self { Self("LOCAL_FILE_ERROR") }
}

