// 本机身份与安全凭据存储抽象：按平台选择后端，并为工作区提供独立凭据命名空间。
// 桌面使用系统保护与原子替换保存，Android 委托 JNI 后端；敏感缓冲按既有策略清零。
use crate::local_store::Identity;
use sha2::{Digest, Sha256};
use std::{path::{Path, PathBuf}, sync::Arc};
use uuid::Uuid;

#[cfg(target_os = "android")]
pub mod android;

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct StorageError(pub &'static str);
impl From<std::io::Error> for StorageError {
    // 将底层文件读写失败转换为稳定的存储错误码。
    fn from(_: std::io::Error) -> Self { Self("LOCAL_FILE_ERROR") }
}

pub trait NativeStorage: Send + Sync {
    // 取得指定工作区的设备身份；是否可创建或迁移旧身份由参数控制。
    fn identity(&self, root: &Path, workspace_id: Uuid, allow_create: bool, migrate_legacy: bool) -> Result<Identity, StorageError>;
    // 读取指定根目录和键下的凭据字节，找不到时返回空值。
    fn load(&self, root: &Path, key: &str) -> Result<Option<Vec<u8>>, StorageError>;
    // 将凭据字节写入以根目录和键指定的安全存储位置。
    fn store(&self, root: &Path, key: &str, bytes: &[u8]) -> Result<(), StorageError>;
    // 从指定的安全存储根目录移除对应键的凭据。
    fn remove(&self, root: &Path, key: &str) -> Result<(), StorageError>;
}

// 取得当前系统的本机存储后端；Android 要求原生存储已初始化。
pub fn default_storage() -> Result<Arc<dyn NativeStorage>, StorageError> {
    #[cfg(target_os = "android")]
    { android::storage() }
    #[cfg(not(target_os = "android"))]
    { Ok(Arc::new(DesktopStorage)) }
}

#[derive(Clone)]
pub struct SecureVault { root: PathBuf, backend: Arc<dyn NativeStorage> }
impl SecureVault {
    // 将安全凭据访问绑定到一个存储根目录和共享后端。
    pub fn new(root: PathBuf, backend: Arc<dyn NativeStorage>) -> Self { Self { root, backend } }
    // 在绑定的根目录中查找该键，未保存时返回空值。
    pub fn load(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> { self.backend.load(&self.root, key) }
    // 写入绑定根目录的凭据，超过 1 MiB 时不调用后端。
    pub fn store(&self, key: &str, bytes: &[u8]) -> Result<(), StorageError> {
        if bytes.len() > 1024 * 1024 { return Err(StorageError("SECRET_TOO_LARGE")); }
        self.backend.store(&self.root, key, bytes)
    }
    // 从绑定的根目录移除指定键，不影响其他根目录中的同名凭据。
    pub fn remove(&self, key: &str) -> Result<(), StorageError> { self.backend.remove(&self.root, key) }
    // 在线程池读取凭据，避免同步存储操作阻塞异步执行器。
    pub async fn load_async(&self, key: String) -> Result<Option<Vec<u8>>, StorageError> {
        let vault = self.clone();
        tokio::task::spawn_blocking(move || vault.load(&key)).await.map_err(|_| StorageError("SECURE_STORAGE_UNAVAILABLE"))?
    }
    // 在线程池存入凭据，在写入任务丢弃输入缓冲区时清零。
    pub async fn store_async(&self, key: String, bytes: zeroize::Zeroizing<Vec<u8>>) -> Result<(), StorageError> {
        let vault = self.clone();
        tokio::task::spawn_blocking(move || vault.store(&key, &bytes)).await.map_err(|_| StorageError("SECURE_STORAGE_UNAVAILABLE"))?
    }
    // 在线程池删除凭据，让异步调用者无需同步等待文件操作。
    pub async fn remove_async(&self, key: String) -> Result<(), StorageError> {
        let vault = self.clone();
        tokio::task::spawn_blocking(move || vault.remove(&key)).await.map_err(|_| StorageError("SECURE_STORAGE_UNAVAILABLE"))?
    }
}

pub struct DesktopStorage;
impl NativeStorage for DesktopStorage {
    // 验证本地加密身份属于该工作区；仅在允许创建时迁移旧身份或生成新身份。
    fn identity(&self, root: &Path, workspace_id: Uuid, allow_create: bool, migrate_legacy: bool) -> Result<Identity, StorageError> {
        let directory = root.join("identities");
        let path = directory.join(format!("{workspace_id}.dpapi"));
        if path.exists() {
            let record = std::fs::read(&path).ok().and_then(|bytes| unprotect(&bytes).ok()).and_then(|clear| serde_json::from_slice::<(Uuid, String, String)>(&clear).ok());
            if let Some((workspace, id, binding)) = record {
                if workspace == workspace_id && Uuid::parse_str(&id).is_ok() && binding.len() >= 32 {
                    return Ok(Identity { device_id: id, secure_binding: binding });
                }
            }
            if !allow_create { return Err(StorageError("SECURE_IDENTITY_UNAVAILABLE")); }
            std::fs::rename(&path, directory.join(format!("unusable-{}.dpapi", Uuid::new_v4())))?;
        } else if !allow_create { return Err(StorageError("SECURE_IDENTITY_UNAVAILABLE")); }
        std::fs::create_dir_all(&directory)?;
        if migrate_legacy {
            let legacy = root.join("device-identity.dpapi");
            if legacy.exists() {
                let migrated = unprotect(&std::fs::read(&legacy)?).ok().and_then(|clear| serde_json::from_slice::<(String, String)>(&clear).ok());
                if let Some((id, binding)) = migrated {
                    if Uuid::parse_str(&id).is_ok() && binding.len() >= 32 {
                        let record = zeroize::Zeroizing::new(serde_json::to_vec(&(workspace_id, &id, &binding)).map_err(|_| StorageError("SECURE_IDENTITY_UNAVAILABLE"))?);
                        atomic_write(&path, &protect(&record)?)?;
                        std::fs::rename(legacy, root.join(format!("migrated-identity-{}.dpapi", Uuid::new_v4())))?;
                        return Ok(Identity { device_id: id, secure_binding: binding });
                    }
                }
                std::fs::rename(legacy, root.join(format!("migrated-identity-{}.dpapi", Uuid::new_v4())))?;
            }
        }
        let id = Uuid::new_v4().to_string();
        let binding = format!("{}{}", Uuid::new_v4(), Uuid::new_v4());
        let clear = zeroize::Zeroizing::new(serde_json::to_vec(&(workspace_id, &id, &binding)).map_err(|_| StorageError("SECURE_IDENTITY_UNAVAILABLE"))?);
        atomic_write(&path, &protect(&clear)?)?;
        Ok(Identity { device_id: id, secure_binding: binding })
    }
    // 读取大小受限的加密凭据文件并解封，文件缺失时返回空值。
    fn load(&self, root: &Path, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        use std::io::Read;
        let file = match std::fs::File::open(vault_path(root, key)) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(StorageError("SECURE_STORAGE_UNAVAILABLE")),
        };
        let mut bytes = Vec::new();
        file.take(2 * 1024 * 1024 + 1).read_to_end(&mut bytes).map_err(|_| StorageError("SECURE_STORAGE_UNAVAILABLE"))?;
        if bytes.len() > 2 * 1024 * 1024 { return Err(StorageError("SECURE_STORAGE_UNAVAILABLE")); }
        unprotect(&bytes).map(|clear| Some(clear.to_vec()))
    }
    // 限制凭据明文大小，经系统加密后原子替换目标文件。
    fn store(&self, root: &Path, key: &str, bytes: &[u8]) -> Result<(), StorageError> {
        if bytes.len() > 1024 * 1024 { return Err(StorageError("SECRET_TOO_LARGE")); }
        atomic_write(&vault_path(root, key), &protect(bytes)?)
    }
    // 删除对应键的桌面凭据文件，文件已不存在也视为成功。
    fn remove(&self, root: &Path, key: &str) -> Result<(), StorageError> {
        match std::fs::remove_file(vault_path(root, key)) {
            Ok(()) => Ok(()), Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()), Err(_) => Err(StorageError("SECURE_STORAGE_UNAVAILABLE")),
        }
    }
}
// 将凭据键映射为根目录下的固定格式文件名，不把原始键当作路径使用。
fn vault_path(root: &Path, key: &str) -> PathBuf { root.join("vault").join(format!("{:x}.dpapi", Sha256::digest(key.as_bytes()))) }
// 在目标旁写入并同步临时文件，再原子替换目标；失败时清理临时文件。
pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    std::fs::create_dir_all(path.parent().ok_or(StorageError("INVALID_PATH"))?)?;
    let temp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let result = (|| {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new().create_new(true).write(true).open(&temp)?;
        file.write_all(bytes)?; file.sync_all()?; drop(file); replace(&temp, path)
    })();
    if result.is_err() { let _ = std::fs::remove_file(temp); }
    result
}
// 按平台移动文件并替换目标；Windows 额外要求系统在返回前完成写入。
pub(crate) fn replace(from: &Path, to: &Path) -> Result<(), StorageError> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
        let source: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
        let destination: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } == 0 { return Err(StorageError("LOCAL_FILE_ERROR")); }
        Ok(())
    }
    #[cfg(not(windows))]
    { std::fs::rename(from, to).map_err(Into::into) }
}
// 调用 Windows 的系统数据保护接口，并在释放系统缓冲区前清除解密数据。
#[cfg(windows)]
fn crypt(bytes: &[u8], decrypt: bool) -> Result<Vec<u8>, StorageError> {
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN}};
    let input = CRYPT_INTEGER_BLOB { cbData: bytes.len().try_into().map_err(|_| StorageError("SECRET_TOO_LARGE"))?, pbData: bytes.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    let success = unsafe { if decrypt { CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output) } else { CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output) } };
    if success == 0 { return Err(StorageError("SECURE_STORAGE_UNAVAILABLE")); }
    let result = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    if decrypt { unsafe { std::ptr::write_bytes(output.pbData, 0, output.cbData as usize); } }
    unsafe { LocalFree(output.pbData.cast()); }
    Ok(result)
}
// 在 Windows 上加密待写入的凭据；其他系统不提供此桌面加密能力。
fn protect(bytes: &[u8]) -> Result<Vec<u8>, StorageError> {
    #[cfg(windows)] { crypt(bytes, false) }
    #[cfg(not(windows))] { let _ = bytes; Err(StorageError("SECURE_STORAGE_UNAVAILABLE")) }
}
// 在 Windows 上解封凭据，并让返回的明文缓冲区在释放时清零。
fn unprotect(bytes: &[u8]) -> Result<zeroize::Zeroizing<Vec<u8>>, StorageError> {
    #[cfg(windows)] { crypt(bytes, true).map(zeroize::Zeroizing::new) }
    #[cfg(not(windows))] { let _ = bytes; Err(StorageError("SECURE_STORAGE_UNAVAILABLE")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::HashMap, sync::Mutex};

    #[derive(Default)]
    struct MemoryStorage(Mutex<HashMap<(PathBuf, String), Vec<u8>>>);
    impl NativeStorage for MemoryStorage {
        // 内存测试后端只保存凭据，不提供设备身份。
        fn identity(&self, _: &Path, _: Uuid, _: bool, _: bool) -> Result<Identity, StorageError> {
            Err(StorageError("SECURE_IDENTITY_UNAVAILABLE"))
        }
        // 按根目录和键从测试内存中复制已有的凭据字节。
        fn load(&self, root: &Path, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
            Ok(self.0.lock().unwrap().get(&(root.to_path_buf(), key.to_owned())).cloned())
        }
        // 把凭据复制到内存映射，供测试观察是否发生写入。
        fn store(&self, root: &Path, key: &str, bytes: &[u8]) -> Result<(), StorageError> {
            self.0.lock().unwrap().insert((root.to_path_buf(), key.to_owned()), bytes.to_vec());
            Ok(())
        }
        // 从内存映射中移除指定根目录和键的记录，允许重复删除。
        fn remove(&self, root: &Path, key: &str) -> Result<(), StorageError> {
            self.0.lock().unwrap().remove(&(root.to_path_buf(), key.to_owned()));
            Ok(())
        }
    }

    // 验证异步读写能访问共享后端，同名凭据按根目录隔离，重复删除也成功。
    #[tokio::test]
    async fn vault_async_uses_shared_backend_and_scopes_roots() {
        let backend = Arc::new(MemoryStorage::default());
        let first = SecureVault::new(PathBuf::from("first"), backend.clone());
        let second = SecureVault::new(PathBuf::from("second"), backend);
        first.store_async("session".into(), zeroize::Zeroizing::new(b"secret".to_vec())).await.unwrap();
        assert_eq!(first.clone().load_async("session".into()).await.unwrap(), Some(b"secret".to_vec()));
        assert_eq!(second.load_async("session".into()).await.unwrap(), None);
        first.remove_async("session".into()).await.unwrap();
        first.remove_async("session".into()).await.unwrap();
        assert_eq!(first.load("session").unwrap(), None);
    }

    // 验证凭据超过大小上限时直接拒绝，而不是写入后端。
    #[test]
    fn vault_rejects_oversized_secrets_before_backend_write() {
        let backend = Arc::new(MemoryStorage::default());
        let vault = SecureVault::new(PathBuf::from("root"), backend.clone());
        assert_eq!(vault.store("large", &vec![0; 1024 * 1024 + 1]).unwrap_err().0, "SECRET_TOO_LARGE");
        assert!(backend.0.lock().unwrap().is_empty());
    }

    // 验证无界面打开缺失身份时，即使允许迁移也不会创建目录。
    #[test]
    fn headless_missing_identity_never_creates_directories() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("absent");
        assert!(DesktopStorage.identity(&root, Uuid::new_v4(), false, true).is_err());
        assert!(!root.exists());
    }

    // 验证无界面发现损坏身份时不替换文件，也不动旧身份。
    #[test]
    fn headless_corrupt_identity_preserves_file_and_legacy() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = Uuid::new_v4();
        let directory = temp.path().join("identities");
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join(format!("{workspace}.dpapi"));
        std::fs::write(&path, b"corrupt").unwrap();
        let legacy = temp.path().join("device-identity.dpapi");
        std::fs::write(&legacy, b"legacy").unwrap();
        assert!(DesktopStorage.identity(temp.path(), workspace, false, true).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"corrupt");
        assert_eq!(std::fs::read(legacy).unwrap(), b"legacy");
        assert_eq!(std::fs::read_dir(directory).unwrap().count(), 1);
    }

    // 验证允许迁移后旧身份的设备标识和绑定秘密得以保留。
    #[cfg(windows)]
    #[test]
    fn legacy_identity_migrates_without_rotating_writer() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = Uuid::new_v4();
        let id = Uuid::new_v4().to_string();
        let binding = format!("{}{}", Uuid::new_v4(), Uuid::new_v4());
        let legacy = temp.path().join("device-identity.dpapi");
        std::fs::write(&legacy, protect(&serde_json::to_vec(&(&id, &binding)).unwrap()).unwrap()).unwrap();
        assert!(DesktopStorage.identity(temp.path(), workspace, false, true).is_err());
        assert!(legacy.exists());
        let identity = DesktopStorage.identity(temp.path(), workspace, true, true).unwrap();
        assert_eq!(identity.device_id, id);
        assert_eq!(identity.secure_binding, binding);
        assert!(!legacy.exists());
        let reopened = DesktopStorage.identity(temp.path(), workspace, false, false).unwrap();
        assert_eq!(reopened.device_id, id);
    }

    // 验证 Windows 加密身份可重新打开，凭据可覆盖写入并删除。
    #[cfg(windows)]
    #[test]
    fn windows_identity_and_vault_preserve_existing_encryption_contract() {
        let temp = tempfile::tempdir().unwrap();
        let workspace = Uuid::new_v4();
        let identity = DesktopStorage.identity(temp.path(), workspace, true, false).unwrap();
        let reopened = DesktopStorage.identity(temp.path(), workspace, false, false).unwrap();
        assert_eq!(identity.device_id, reopened.device_id);
        assert_eq!(identity.secure_binding, reopened.secure_binding);
        let vault = SecureVault::new(temp.path().to_path_buf(), Arc::new(DesktopStorage));
        vault.store("session", b"old").unwrap();
        vault.store("session", b"new").unwrap();
        assert_eq!(vault.load("session").unwrap(), Some(b"new".to_vec()));
        vault.remove("session").unwrap();
        assert_eq!(vault.load("session").unwrap(), None);
    }
}
