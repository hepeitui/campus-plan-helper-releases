// SPDX-License-Identifier: AGPL-3.0-or-later
// 工作区生命周期与目录选择：复用打开的存储，管理当前选择、全局根目录和会话代次。
// 操作锁与变更通知协调切换和读取失效，保留既有目录兼容且后台不得擅自创建空库。
use crate::{local_store::LocalStore,model::Workspace,native_storage::NativeStorage,sync::remote_store::canonical_uuid};
use std::{collections::HashMap,path::{Path,PathBuf},sync::{Arc,OnceLock,atomic::{AtomicU64,Ordering}}};
use tokio::sync::{Mutex,RwLock,watch};
use uuid::Uuid;
type Result<T> = std::result::Result<T,String>;
fn err(e:impl std::fmt::Display)->String{e.to_string()}
pub struct WorkspaceRuntime {pub root:PathBuf,pub config_root:PathBuf,pub active:RwLock<Arc<LocalStore>>,pub operation:Mutex<()>,stores:Mutex<HashMap<String,Arc<LocalStore>>>,storage:Arc<dyn NativeStorage>,generation:AtomicU64,session_generation:AtomicU64,changed:watch::Sender<u64>}
static REGISTRY:OnceLock<Mutex<HashMap<PathBuf,Arc<WorkspaceRuntime>>>>=OnceLock::new();
impl WorkspaceRuntime {
 pub async fn get_or_open(config_root:PathBuf,storage:Arc<dyn NativeStorage>,allow_create:bool)->Result<Arc<Self>> {
  if allow_create{std::fs::create_dir_all(&config_root).map_err(err)?;}
  let config_root=config_root.canonicalize().map_err(err)?;
  let mut registry=REGISTRY.get_or_init(||Mutex::new(HashMap::new())).lock().await;
  if let Some(runtime)=registry.get(&config_root){return Ok(runtime.clone())}
  let root=configured_root(&config_root,allow_create)?;let path=root.join("workspace-id");let fresh=!path.exists();
  if fresh&&!allow_create{return Err("WORKSPACE_NOT_FOUND".into())}
  let id=if fresh{Uuid::new_v4().to_string()}else{std::fs::read_to_string(&path).map_err(err)?};canonical_uuid(&id).map_err(err)?;
  if !fresh&&!root.join("workspaces").join(&id).join("planner.sqlite3").is_file(){return Err("WORKSPACE_NOT_FOUND".into())}
  let identity=storage.identity(&root,Uuid::parse_str(&id).map_err(err)?,allow_create,true).map_err(err)?;
  let store=Arc::new(LocalStore::open(&root,&id,identity).await.map_err(err)?);if fresh{atomic_write(&path,id.as_bytes())?;}
  let value=Arc::new(Self{root,config_root:config_root.clone(),active:RwLock::new(store.clone()),operation:Mutex::new(()),stores:Mutex::new(HashMap::from([(id,store)])),storage,generation:AtomicU64::new(0),session_generation:AtomicU64::new(0),changed:watch::channel(0).0});registry.insert(config_root,value.clone());Ok(value)
 }
 pub fn root(&self)->&Path{&self.root}
 pub fn generation(&self)->u64{self.generation.load(Ordering::SeqCst)}
 /// Authentication scope changes only on workspace selection or destructive replacement.
 pub fn session_generation(&self)->u64{self.session_generation.load(Ordering::SeqCst)}
 pub fn invalidate_session(&self){self.session_generation.fetch_add(1,Ordering::SeqCst);self.invalidate();}
 pub fn subscribe(&self)->watch::Receiver<u64>{self.changed.subscribe()}
 pub fn invalidate(&self){let n=self.generation.fetch_add(1,Ordering::SeqCst)+1;self.changed.send_replace(n);#[cfg(target_os="android")]let _=crate::android_background::refresh_widgets();}
 pub async fn current(&self)->Result<Workspace>{let store=self.active.read().await.clone();store.load_workspace(store.workspace_id()).await.map_err(err)}
 pub async fn expected(&self,id:&str)->Result<Arc<LocalStore>>{let store=self.active.read().await.clone();if store.workspace_id()!=id{return Err("WORKSPACE_MISMATCH".into())}Ok(store)}
 pub async fn list(&self)->Result<Vec<String>>{let mut ids=Vec::new();for entry in std::fs::read_dir(self.root.join("workspaces")).map_err(err)?{let entry=entry.map_err(err)?;let id=entry.file_name().to_string_lossy().into_owned();if canonical_uuid(&id).is_ok()&&entry.path().join("planner.sqlite3").is_file(){ids.push(id)}}ids.sort();Ok(ids)}
 pub async fn store(&self,id:&str,create:bool)->Result<Arc<LocalStore>>{canonical_uuid(id).map_err(err)?;let mut stores=self.stores.lock().await;if let Some(store)=stores.get(id){return Ok(store.clone())}if !create&&!self.root.join("workspaces").join(id).join("planner.sqlite3").is_file(){return Err("WORKSPACE_NOT_FOUND".into())}let identity=self.storage.identity(&self.root,Uuid::parse_str(id).map_err(err)?,create,false).map_err(err)?;let store=Arc::new(LocalStore::open(&self.root,id,identity).await.map_err(err)?);stores.insert(id.into(),store.clone());Ok(store)}
 pub async fn select_locked(&self,store:Arc<LocalStore>)->Result<()>{atomic_write(&self.root.join("workspace-id"),store.workspace_id().as_bytes())?;*self.active.write().await=store;self.invalidate_session();Ok(())}
 pub fn global_root(&self)->Result<Option<String>>{let path=self.config_root.join("workspace-root");if !path.is_file(){return Ok(Some(self.root.to_string_lossy().into_owned()))}Ok(Some(std::fs::read_to_string(path).map_err(err)?.trim().to_owned()))}
 pub async fn set_global_root(&self,raw:String)->Result<String>{let path=resolve_global_root(&raw,true)?;atomic_write(&self.config_root.join("workspace-root"),path.to_string_lossy().as_bytes())?;Ok(path.to_string_lossy().into_owned())}
}
// Keep the configuration directory stable: both native singleton registries key on it.
// A saved override is evidence of an existing installation even without workspace-id.
pub(crate) fn desktop_config_root(install:Option<&Path>,app_root:&Path)->PathBuf{
 select_desktop_config_root(install,app_root,|path|path.is_file())
}
fn select_desktop_config_root(install:Option<&Path>,app_root:&Path,is_file:impl Fn(&Path)->bool)->PathBuf{
 let Some(install)=install else{return app_root.to_path_buf()};
 let data=install.join("data");
 let candidates=[install,data.as_path(),app_root];
 for marker in ["workspace-root","workspace-id"]{
  for root in candidates{if is_file(&root.join(marker)){return root.to_path_buf()}}
 }
 install.to_path_buf()
}
fn configured_root(app_root:&PathBuf,allow_create:bool)->Result<PathBuf>{
 let config=app_root.join("workspace-root");
 if !config.is_file(){return Ok(app_root.clone());}
 let raw=std::fs::read_to_string(config).map_err(err)?;
 resolve_global_root(raw.trim(),allow_create)
}
fn resolve_global_root(raw:&str,allow_create:bool)->Result<PathBuf>{
 if raw.is_empty(){return Err("INVALID_WORKSPACE_ROOT".into());}
 let path=PathBuf::from(raw);
 if raw.contains("://")||raw.to_ascii_lowercase().contains("onedrive")||raw.to_ascii_lowercase().contains("dropbox")||raw.to_ascii_lowercase().contains("icloud"){return Err("WORKSPACE_ROOT_MUST_BE_LOCAL".into());}
 if allow_create{std::fs::create_dir_all(&path).map_err(err)?;}
 path.canonicalize().map_err(err)
}
fn atomic_write(path:&std::path::Path,bytes:&[u8])->Result<()> {let temp=path.with_extension(format!("{}.tmp",Uuid::new_v4()));std::fs::write(&temp,bytes).map_err(err)?;#[cfg(windows)]{use std::os::windows::ffi::OsStrExt;let source:Vec<u16>=temp.as_os_str().encode_wide().chain(Some(0)).collect();let destination:Vec<u16>=path.as_os_str().encode_wide().chain(Some(0)).collect();let ok=unsafe{windows_sys::Win32::Storage::FileSystem::MoveFileExW(source.as_ptr(),destination.as_ptr(),windows_sys::Win32::Storage::FileSystem::MOVEFILE_REPLACE_EXISTING|windows_sys::Win32::Storage::FileSystem::MOVEFILE_WRITE_THROUGH)};if ok==0{return Err(err(std::io::Error::last_os_error()));}}#[cfg(not(windows))]std::fs::rename(temp,path).map_err(err)?;Ok(())}

#[cfg(test)]
mod tests{
 use super::*;
 #[test]
 fn desktop_root_preserves_existing_locations_and_custom_configuration(){
  let install=Path::new("installation");let app=Path::new("app-local");
  let select=|markers:&[&str]|select_desktop_config_root(Some(install),app,|path|markers.iter().any(|marker|path==Path::new(marker)));
  assert_eq!(select(&[]),install);
  assert_eq!(select(&["installation/data/workspace-id"]),install.join("data"));
  assert_eq!(select(&["app-local/workspace-id"]),app);
  assert_eq!(select(&["installation/workspace-id","installation/data/workspace-id"]),install);
  assert_eq!(select(&["installation/data/workspace-id","app-local/workspace-id"]),install.join("data"));
  assert_eq!(select(&["installation/data/workspace-root"]),install.join("data"));
  assert_eq!(select(&["app-local/workspace-root"]),app);
  assert_eq!(select(&["installation/workspace-id","app-local/workspace-root"]),app);
  assert_eq!(select(&["installation/workspace-root","installation/data/workspace-root","app-local/workspace-root"]),install);
  assert_eq!(select_desktop_config_root(None,app,|_|false),app);
 }
 #[test]
 fn desktop_saved_custom_root_is_resolved_without_moving_legacy_data(){
  let directory=tempfile::tempdir().unwrap();let install=directory.path().join("installation");let app=directory.path().join("app-local");
  let data=install.join("data");let custom=directory.path().join("custom");
  std::fs::create_dir_all(&data).unwrap();std::fs::create_dir_all(&custom).unwrap();
  std::fs::write(data.join("workspace-root"),custom.to_string_lossy().as_bytes()).unwrap();
  std::fs::write(custom.join("workspace-id"),"existing-workspace").unwrap();
  let config=desktop_config_root(Some(&install),&app);
  assert_eq!(config,data);
  assert_eq!(configured_root(&config,false).unwrap(),custom.canonicalize().unwrap());
  assert_eq!(std::fs::read_to_string(custom.join("workspace-id")).unwrap(),"existing-workspace");
  assert!(!install.join("workspace-id").exists());
  assert!(!data.join("workspace-id").exists());
 }
}
