// 记录包文件平台适配：处理本人选择文件的读取、桌面保存与 Android 分享流程。
// 读取和写出前限制文件大小，复用原子写入及平台接口，不把任意文件能力暴露给网页。
use super::PlatformError;
use crate::native_storage::atomic_write;
#[cfg(not(target_os="android"))]
use crate::native_storage::replace;
use std::{path::PathBuf,io::Read};
use sha2::{Digest,Sha256};
const MAX:usize=crate::backup::format::MAX_BODY_BYTES;
#[derive(serde::Serialize)]
#[serde(rename_all="camelCase")]
pub struct BackupWrite {pub file_name:String,pub local_path:Option<String>}
pub struct BackupFiles {app:tauri::AppHandle,root:PathBuf}
impl BackupFiles {
    pub fn new(app:tauri::AppHandle,root:PathBuf)->Self {Self{app,root}}
    pub async fn save(&self,workspace_id:uuid::Uuid,bytes:&[u8])->Result<Option<BackupWrite>,PlatformError> {
        validate(bytes)?;
        let name=format!("{}-{}.cplbackup",workspace_id,chrono::Utc::now().format("%Y%m%dT%H%M%SZ"));
        #[cfg(target_os="android")]
        {
            use tauri_plugin_local_platform::LocalPlatformExt;
            let dir=self.root.join("backup-staging");std::fs::create_dir_all(&dir)?;
            let temp=dir.join(format!("{}.tmp",uuid::Uuid::new_v4()));
            atomic_write(&temp,bytes).map_err(|_|PlatformError("LOCAL_FILE_ERROR"))?;
            let app=self.app.clone();
            let picker_name=name.clone();
            let picker_temp=temp.clone();
            let hash=format!("{:x}",Sha256::digest(bytes));
            let result=tauri::async_runtime::spawn_blocking(move||app.local_platform().save_backup(&picker_name,&picker_temp,&hash)).await;
            let _=std::fs::remove_file(temp);
            return result.map_err(|_|PlatformError("BACKUP_FILE_ERROR"))?.map(|saved|if saved {Some(BackupWrite{file_name:name,local_path:None})}else{None}).map_err(|_|PlatformError("BACKUP_FILE_ERROR"));
        }
        #[cfg(not(target_os="android"))]
        {
            use tauri_plugin_dialog::DialogExt;
            let picker=self.app.dialog().file().add_filter("Campus record package (not encrypted)",&["cplbackup"]).set_file_name(&name);
            let selected=tauri::async_runtime::spawn_blocking(move||picker.blocking_save_file()).await.map_err(|_|PlatformError("BACKUP_FILE_ERROR"))?;
            let destination=match selected {Some(path)=>path.into_path().map_err(|_|PlatformError("BACKUP_FILE_ERROR"))?,None=>return Ok(None)};
            let temp=destination.with_extension(format!("{}.tmp",uuid::Uuid::new_v4()));
            let result=(|| {atomic_write(&temp,bytes).map_err(|_|PlatformError("LOCAL_FILE_ERROR"))?;let read=bounded(&temp)?;validate(&read)?;if Sha256::digest(bytes)!=Sha256::digest(&read){return Err(PlatformError("BACKUP_VERIFICATION_FAILED"));}replace(&temp,&destination).map_err(|_|PlatformError("LOCAL_FILE_ERROR"))})();
            if result.is_err(){let _=std::fs::remove_file(temp);}result?;
            Ok(Some(BackupWrite{file_name:destination.file_name().ok_or(PlatformError("BACKUP_FILE_ERROR"))?.to_string_lossy().into_owned(),local_path:Some(destination.to_string_lossy().into_owned())}))
        }
    }
    pub async fn open(&self)->Result<Option<Vec<u8>>,PlatformError> {
        #[cfg(target_os="android")]
        {
            use tauri_plugin_local_platform::LocalPlatformExt;
            let app=self.app.clone();
            let root=self.root.clone();
            tauri::async_runtime::spawn_blocking(move|| {
                let staged=app.local_platform().open_backup().map_err(|_|PlatformError("BACKUP_FILE_ERROR"))?;
                match staged {
                    None=>Ok(None),
                    Some(path)=>{
                        let dir=root.join("backup-staging").canonicalize()?;
                        let path=path.canonicalize()?;
                        if path.parent()!=Some(dir.as_path()){return Err(PlatformError("BACKUP_FILE_ERROR"));}
                        let result=bounded(&path);
                        let _=std::fs::remove_file(path);
                        let bytes=result?;
                        validate(&bytes)?;
                        Ok(Some(bytes))
                    }
                }
            }).await.map_err(|_|PlatformError("BACKUP_FILE_ERROR"))?
        }
        #[cfg(not(target_os="android"))]
        {use tauri_plugin_dialog::DialogExt;let picker=self.app.dialog().file().add_filter("Campus record package",&["cplbackup"]);let path=tauri::async_runtime::spawn_blocking(move||picker.blocking_pick_file()).await.map_err(|_|PlatformError("BACKUP_FILE_ERROR"))?;match path {None=>Ok(None),Some(path)=>{let bytes=bounded(&path.into_path().map_err(|_|PlatformError("BACKUP_FILE_ERROR"))?)?;validate(&bytes)?;Ok(Some(bytes))}}}
    }
}
fn bounded(path:&std::path::Path)->Result<Vec<u8>,PlatformError>{let file=std::fs::File::open(path)?;if file.metadata()?.len()>MAX as u64{return Err(PlatformError("BACKUP_TOO_LARGE"));}let mut bytes=Vec::new();file.take((MAX+1) as u64).read_to_end(&mut bytes)?;if bytes.len()>MAX{return Err(PlatformError("BACKUP_TOO_LARGE"));}Ok(bytes)}
// Semantic validation belongs to the bounded transfer decoder; legacy magic is
// allowed through here so runtime can return an explicit unsupported-format error.
fn validate(bytes:&[u8])->Result<(),PlatformError>{if bytes.is_empty()||bytes.len()>MAX{return Err(PlatformError("TRANSFER_FORMAT_INVALID"));}Ok(())}
