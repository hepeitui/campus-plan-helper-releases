// SPDX-License-Identifier: AGPL-3.0-or-later
// 原生应用业务运行时：协调工作区提交、导入和记录包文件预览及覆盖。
// 冻结输入快照并绑定选择代次与工作区修订，确认时拒绝过期预览且保持凭据边界。
use crate::{backup::format,local_store::LocalStore,model::Workspace,sync::{self,snapshot::SyncSnapshot},platform::BackupFiles,native_storage::{self,SecureVault},workspace_runtime::WorkspaceRuntime};
use std::{collections::HashMap,path::PathBuf,sync::{Arc,atomic::{AtomicU64,Ordering}}};
use tokio::sync::Mutex;
use serde::Serialize;
use sha2::{Digest,Sha256};
use uuid::Uuid;
type Result<T,E=String> = std::result::Result<T,E>;
// 将底层错误转成应用命令可返回的文本。
fn err(e:impl std::fmt::Display)->String {e.to_string()}
#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
pub struct RecoveryPreview {pub preview_id:String,pub workspace_id:String,pub current_workspace_id:String,pub workspace_revision:u64,pub records:usize,pub conflicts:usize,pub different_workspace:bool,pub input_hash:String,pub includes_xxt:bool,pub has_credentials:bool}
struct Frozen {view:RecoveryPreview,snapshot:SyncSnapshot,epoch:u64}
pub struct AppState {pub workspace:Arc<WorkspaceRuntime>,previews:Mutex<HashMap<String,Frozen>>,selection:AtomicU64,epoch:AtomicU64,vault:SecureVault,files:BackupFiles}
impl AppState {
 // 提供学习通流程所用的安全凭据库。
 pub fn xxt_vault(&self)->SecureVault {self.vault.clone()}
 // 读取学习通流程用来识别工作区变化的代次。
 pub fn xxt_epoch(&self)->u64 {self.workspace.generation()}
 // 打开工作区运行时，并初始化安全凭据库、记录包文件操作和预览状态。
 pub async fn open(root:PathBuf,app:tauri::AppHandle)->Result<Arc<Self>> {
  let storage=native_storage::default_storage().map_err(err)?;
  let workspace=WorkspaceRuntime::get_or_open(root,storage.clone(),true).await?;
  Ok(Arc::new(Self{vault:SecureVault::new(workspace.root.clone(),storage),files:BackupFiles::new(app,workspace.root.clone()),workspace,previews:Mutex::new(HashMap::new()),selection:AtomicU64::new(0),epoch:AtomicU64::new(0)}))
 }
 // 读取当前选中工作区的数据。
 pub async fn current(&self)->Result<Workspace>{self.workspace.current().await}
 // 仅当请求仍指向当前工作区时返回它的存储，避免切换后误操作。
 pub async fn expected(&self,id:&str)->Result<Arc<LocalStore>>{self.workspace.expected(id).await}
 // 列出可供用户切换的工作区 ID。
 pub async fn list(&self)->Result<Vec<String>>{self.workspace.list().await}
 // 按 ID 取得工作区存储，是否允许新建由调用方决定。
 async fn store(&self,id:&str,create:bool)->Result<Arc<LocalStore>>{self.workspace.store(id,create).await}
 // 清除已有记录包预览，切换到指定的现有工作区并返回其数据。
 pub async fn switch(&self,id:&str)->Result<Workspace>{
  let _op=self.workspace.operation.lock().await;
  self.epoch.fetch_add(1,Ordering::SeqCst);self.previews.lock().await.clear();
  let store=self.store(id,false).await?;self.workspace.select_locked(store).await?;self.current().await
 }
 // 读取工作区设置中应显示的全局目录。
 pub fn global_root(&self)->Result<Option<String>>{self.workspace.global_root()}
 // 保存用户选择的全局目录，不在当前进程中切换数据位置。
 pub async fn set_global_root(&self,raw:String)->Result<String>{self.workspace.set_global_root(raw).await}
 // 不改变工作区选择，令旧会话和记录包预览失效后重读数据。
 pub async fn reload_current_workspace(&self)->Result<Workspace>{self.epoch.fetch_add(1,Ordering::SeqCst);self.workspace.invalidate_session();self.previews.lock().await.clear();self.current().await}
 // 确认仍在指定工作区后提交导入预览，并通知订阅方数据已变更。
 pub async fn apply_import(&self,workspace_id:&str,preview_id:&str)->Result<Workspace>{
  let _op=self.workspace.operation.lock().await;
  let store=self.expected(workspace_id).await?;
  let value=store.apply_import(preview_id).await.map_err(err)?;
  self.workspace.invalidate();Ok(value)
 }
 // 将当前工作区的非学习通记录导出到本地文件，返回用户是否完成保存。
 pub async fn export(&self)->Result<serde_json::Value>{
  let _op=self.workspace.operation.lock().await;
  let workspace=self.current().await?;
  let snapshot=SyncSnapshot::from_workspace(&workspace).map_err(err)?;
  drop(_op);
  let bytes=tauri::async_runtime::spawn_blocking(move||format::encode_transfer(&snapshot)).await.map_err(|_|"TRANSFER_FORMAT_INVALID")?.map_err(err)?;
  let write=self.files.save(Uuid::parse_str(&workspace.workspace_id).map_err(err)?,&bytes).await.map_err(err)?;
  Ok(serde_json::json!({"written":write.is_some(),"localOnly":true,"destination":write.and_then(|w|w.local_path)}))
 }
 // 读取所选记录包并冻结已过滤的快照，让确认操作只使用这次有效预览。
 pub async fn preview_backup(&self)->Result<Option<RecoveryPreview>> {
  let selection=self.selection.fetch_add(1,Ordering::SeqCst)+1;self.previews.lock().await.clear();
  let baseline=self.current().await?;let epoch=self.epoch.load(Ordering::SeqCst);
  let Some(bytes)=self.files.open().await.map_err(err)? else{return Ok(None)};
  let input_hash=format!("{:x}",Sha256::digest(&bytes));
  let transfer=tauri::async_runtime::spawn_blocking(move||format::decode_transfer(&bytes)).await.map_err(|_|"TRANSFER_FORMAT_INVALID")?.map_err(err)?;
  let includes_xxt=transfer.includes_xxt_information();
  let has_credentials=transfer.credentials.is_some();
  let snapshot=transfer.snapshot.without_xxt_related_to(&SyncSnapshot::from_workspace(&baseline).map_err(err)?);
  let id=snapshot.workspace_id().to_owned();
  let entities=snapshot.entities();
  let view=RecoveryPreview{preview_id:Uuid::new_v4().to_string(),workspace_id:id.clone(),current_workspace_id:baseline.workspace_id.clone(),workspace_revision:baseline.workspace_revision,records:entities.len(),conflicts:entities.iter().filter(|e|sync::merge::conflicted(&e.versions)).count(),different_workspace:id!=baseline.workspace_id,input_hash,includes_xxt,has_credentials};
  let mut previews=self.previews.lock().await;
  if epoch!=self.epoch.load(Ordering::SeqCst)||selection!=self.selection.load(Ordering::SeqCst){return Err("PREVIEW_STALE".into());}
  previews.clear();previews.insert(view.preview_id.clone(),Frozen{view:view.clone(),snapshot,epoch});Ok(Some(view))
 }
 // 消费预览，仅在工作区及其修订未变时覆盖当前记录，并令旧会话失效。
 pub async fn apply_backup(&self,id:&str)->Result<Workspace>{
  let _op=self.workspace.operation.lock().await;
  let frozen=self.previews.lock().await.remove(id).ok_or("PREVIEW_STALE")?;
  let current=self.current().await?;
  if frozen.epoch!=self.epoch.load(Ordering::SeqCst)||current.workspace_id!=frozen.view.current_workspace_id||current.workspace_revision!=frozen.view.workspace_revision{return Err("PREVIEW_STALE".into());}
  let target=self.workspace.active.read().await.clone();
  crate::backup::restore::apply(&target,format::TransferBody{format:1,snapshot:frozen.snapshot,credentials:None},frozen.view.workspace_revision).await?;
  self.epoch.fetch_add(1,Ordering::SeqCst);
  self.workspace.invalidate_session();
  self.current().await
 }
}
