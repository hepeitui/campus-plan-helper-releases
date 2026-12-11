// 工作区级学习通读取核心：管理授权、会话、只读快照映射和冻结预览的确认保存。
// 以账号、工作区代次和会话代次防止陈旧结果写入，续登与后台执行须遵守独立授权。
//! 学习通同步以工作区为单位，必须经过明确授权。
use crate::{model::{Command,EntityKind,ImportDraft,ImportPreview,Workspace},native_storage::SecureVault,workspace_runtime::WorkspaceRuntime,xxt_client::{XxtClient,XxtCookie,XxtRecord,XxtSnapshot,XxtFetchCursor,XxtBatch}};
use serde::{Deserialize,Serialize};
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{collections::HashMap,sync::Arc,time::Duration};
use tokio::sync::Mutex;
use crate::xxt_progress::{Observer,Foreground};
type Result<T,E=String> = std::result::Result<T,E>;
#[derive(Clone,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct XxtStatus {pub connected:bool,#[serde(default)]pub remembered:bool,#[serde(default)]pub credentials_saved:bool,pub enabled:bool,pub interval_minutes:u64,pub categories:Vec<String>,pub last_success:Option<String>,pub last_error:Option<String>,pub account_label:Option<String>}
// 默认未连接且不启用同步；同步间隔初值为 60 分钟。
impl Default for XxtStatus {fn default()->Self {Self{connected:false,remembered:false,credentials_saved:false,enabled:false,interval_minutes:60,categories:vec![],last_success:None,last_error:None,account_label:None}}}
#[derive(Clone,Serialize,Deserialize)]
struct Credentials {account:String,password:String}
// 凭据离开作用域时清零账号和密码的字符串内容。
impl Drop for Credentials {fn drop(&mut self){use zeroize::Zeroize;self.account.zeroize();self.password.zeroize();}}
#[derive(Clone,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
struct Grant {#[serde(default)]version:u8,#[serde(default)]grant_id:String,#[serde(default)]with_default_reminders:bool,#[serde(default)]next_run_at:Option<String>,#[serde(default)]last_run_at:Option<String>,status:XxtStatus,account:String,cookies:Vec<XxtCookie>,applied:bool,#[serde(default,skip_serializing_if="Option::is_none")]credentials:Option<Credentials>}
struct Frozen {with_default_reminders:bool,preview:ImportPreview,categories:Vec<String>,generation:u64,epoch:u64,account:String}
struct Inner {workspace:String,epoch:u64,session_epoch:u64,generation:u64,grant:Option<Grant>,client:Option<Arc<XxtClient>>,remember:bool,previews:HashMap<String,Frozen>}
pub struct XxtSync {workspace:Arc<WorkspaceRuntime>,diagnostics:Arc<crate::xxt_diagnostics::XxtDiagnostics>,inner:Mutex<Inner>,flight:Mutex<()>,foreground:Foreground,vault:SecureVault,cancel:tokio::sync::watch::Sender<()>,cancel_epoch:std::sync::atomic::AtomicU64,last_run:std::sync::Mutex<Option<String>>,#[cfg(test)]login_fixture:Mutex<Option<Result<XxtClient>>>}
pub(crate) enum AutomationSettingsUpdate {
 Patch(crate::local_store::reminders::XxtAutomationPatch),
 ToggleBackground,
}
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct XxtPreview {pub preview:ImportPreview,pub items:Vec<XxtRecord>,pub notes:Vec<String>}
#[derive(Serialize)]
pub struct XxtUpdate {pub workspace:Workspace,pub status:XxtStatus}
// 生成 SHA-256 十六进制摘要，用于导入来源标识和预览指纹。
fn hash(s:&str)->String {format!("{:x}",Sha256::digest(s.as_bytes()))}
// 仅接受 30 至 1440 分钟的同步间隔，包含两个边界。
fn interval(n:u64)->Result<u64>{if (30..=1440).contains(&n){Ok(n)}else{Err("同步间隔必须为 30–1440 分钟".into())}}
// 将所选分类排序去重，仅接受作业、考试和通知组成的非空范围。
fn categories(mut values:Vec<String>)->Result<Vec<String>> {values.sort();values.dedup();if values.is_empty()||values.iter().any(|s|!matches!(s.as_str(),"assignments"|"exams"|"notices")){return Err("请选择作业、考试或通知".into())}Ok(values)}
// 核对当前连接、工作区和代次是否仍与操作开始时的授权一致。
fn lease_valid(workspace:&str,epoch:u64,generation:u64,expected_workspace:&str,expected_epoch:u64,expected_generation:u64,current_epoch:u64,connected:bool)->bool {
 connected&&workspace==expected_workspace&&epoch==expected_epoch&&epoch==current_epoch&&generation==expected_generation
}
// 核对映射使用的工作区及其修订号，拒绝基于过期数据生成的导入预览。
fn mapped_revision(current:&Workspace,preview:&ImportPreview)->Result<()> {
 if preview.workspace_id!=current.workspace_id||preview.workspace_revision!=current.workspace_revision {Err("PREVIEW_STALE".into())}else{Ok(())}
}
// 确认保存后记录本次授权并设置下次运行时间，同时作废旧授权下的预览和读取。
fn apply_consent(i:&mut Inner,cancel:&tokio::sync::watch::Sender<()>,enabled:bool,minutes:u64,categories:Vec<String>) {
 i.generation+=1;
 cancel.send_replace(());
 i.previews.clear();
 let grant=i.grant.as_mut().expect("checked grant remains locked");
 grant.applied=true;grant.version=2;grant.grant_id=uuid::Uuid::new_v4().to_string();grant.next_run_at=Some((chrono::Utc::now()+chrono::Duration::minutes(minutes as i64)).to_rfc3339());
 grant.status.enabled=enabled;
 grant.status.interval_minutes=minutes;
 grant.status.categories=categories;
 grant.status.last_success=Some(chrono::Utc::now().to_rfc3339());
 grant.status.last_error=None;
}
// 即使会话持久化失败也返回已保存的工作区，并标明自动同步已暂停。
fn committed_update(workspace:Workspace,mut status:XxtStatus,saved:Result<()>)->XxtUpdate {
 if let Err(error)=saved {
  status.enabled=false;status.credentials_saved=false;status.remembered=false;
  status.last_error=Some(format!("数据已保存，但学习通配置/会话未持久化，自动同步已暂停，请重新连接：{error}"));
 }
 XxtUpdate{workspace,status}
}
// 等待工作区代次变化；订阅时若代次已不匹配则立即返回。
async fn epoch_changed(state:&WorkspaceRuntime,epoch:u64){let mut changed=state.subscribe();if state.generation()!=epoch{return}let _=changed.changed().await;}
impl XxtSync {
 // 初始化工作区同步服务，设置诊断、取消通知与互斥执行状态，暂不载入登录。
 pub fn new(workspace:Arc<WorkspaceRuntime>,vault:SecureVault)->Arc<Self>{let diagnostics=Arc::new(crate::xxt_diagnostics::XxtDiagnostics::new(&workspace.root));Arc::new(Self{workspace,diagnostics,vault,foreground:Foreground::default(),cancel_epoch:std::sync::atomic::AtomicU64::new(0),last_run:std::sync::Mutex::new(None),flight:Mutex::new(()),cancel:tokio::sync::watch::channel(()).0,inner:Mutex::new(Inner{workspace:String::new(),epoch:0,session_epoch:0,generation:0,grant:None,client:None,remember:false,previews:HashMap::new()}),#[cfg(test)]login_fixture:Mutex::new(None)})}
 // 对齐当前工作区和会话代次；普通数据变更只作废读取与预览，切换会话时从安全存储恢复登录。
 async fn scope(&self,state:&WorkspaceRuntime,i:&mut Inner)->Result<()> {
  let workspace=state.current().await?.workspace_id;let epoch=state.generation();let session_epoch=state.session_generation();
  if i.workspace==workspace&&i.session_epoch==session_epoch {
   if i.epoch!=epoch {i.generation+=1;self.cancel.send_replace(());i.previews.clear();i.epoch=epoch;}
   return Ok(())
  }
  if i.workspace!=workspace||i.session_epoch!=session_epoch {i.generation+=1;self.cancel.send_replace(());i.previews.clear();i.client=None;i.grant=None;i.remember=false;i.workspace=workspace;i.epoch=epoch;i.session_epoch=session_epoch;
   if let Some(bytes)=self.vault.load_async(format!("xxt:{}",i.workspace)).await.map_err(|e|e.to_string())? {let bytes=zeroize::Zeroizing::new(bytes);let mut grant:Grant=serde_json::from_slice(&bytes).map_err(|_|"学习通保存的连接无效，请重新连接")?;if grant.version<2{grant.version=2;grant.grant_id=uuid::Uuid::new_v4().to_string();grant.with_default_reminders=false;grant.next_run_at=Some((chrono::Utc::now()+chrono::Duration::minutes(grant.status.interval_minutes as i64)).to_rfc3339());self.vault.store_async(format!("xxt:{}",i.workspace),zeroize::Zeroizing::new(serde_json::to_vec(&grant).map_err(|e|e.to_string())?)).await.map_err(|_|"旧授权迁移失败，请重新连接")?;}*self.last_run.lock().unwrap_or_else(|e|e.into_inner())=grant.last_run_at.clone();grant.status.remembered=true;grant.status.credentials_saved=grant.credentials.is_some();i.client=Some(Arc::new(XxtClient::new(grant.cookies.clone())?.with_diagnostics(self.diagnostics.clone())));i.grant=Some(grant);i.remember=true;}
  }Ok(())
 }
 // 按是否记住登录，将工作区的授权写入安全存储或移除已有记录。
 async fn save(&self,i:&Inner)->Result<()> {let key=format!("xxt:{}",i.workspace);if i.remember {if let Some(grant)=&i.grant {self.vault.store_async(key,zeroize::Zeroizing::new(serde_json::to_vec(grant).map_err(|_|"学习通配置无法保存")?)).await.map_err(|e|e.to_string())?;}}else{self.vault.remove_async(key).await.map_err(|e|e.to_string())?;}Ok(())}
 // 刷新工作区范围后返回不含登录凭据的公开同步状态。
 pub async fn status(&self)->Result<XxtStatus>{let state=&*self.workspace;let mut i=self.inner.lock().await;self.scope(state,&mut i).await?;Ok(i.grant.as_ref().map(|g|g.status.clone()).unwrap_or_default())}
 // 原子更新工作区的自动化设置，仅在授权已保存并记住登录时允许新开启后台运行。
 pub(crate) async fn update_automation_settings(&self,workspace_id:&str,update:AutomationSettingsUpdate,android:bool)->Result<(crate::local_store::reminders::XxtAutomationSettings,crate::local_store::reminders::XxtAutomationSettings)> {
  let mut i=self.inner.lock().await;
  let state=&*self.workspace;
  let _operation=state.operation.lock().await;
  let store=state.expected(workspace_id).await?;
  let previous=store.load_xxt_automation_settings().await.map_err(|e|e.to_string())?;
  let mut next=previous.clone();
  match update {
   AutomationSettingsUpdate::Patch(patch)=>{
    if let Some(value)=patch.background_enabled{next.background_enabled=value;}
    if let Some(value)=patch.system_notifications_enabled{next.system_notifications_enabled=value;}
    if let Some(value)=patch.exact_reminders_enabled{next.exact_reminders_enabled=value;}
   }
   AutomationSettingsUpdate::ToggleBackground=>next.background_enabled=!next.background_enabled,
  }
  if next.exact_reminders_enabled&&!android{return Err("此平台不支持 Android 精确提醒授权".into())}
  if !previous.background_enabled&&next.background_enabled {
   self.scope(state,&mut i).await?;
   if !i.remember||!i.grant.as_ref().is_some_and(|g|g.applied&&g.status.enabled){
    return Err("请先点击「读取并加入」并实际保存、启用自动同步并记住登录，再开启后台运行".into())
   }
  }
  let saved=store.configure_xxt_automation(next).await.map_err(|e|e.to_string())?;
  Ok((previous,saved))
 }
 // 导入成功后保存会话，并将写入结果反映到返回值和内存状态中。
 async fn saved_update(&self,i:&mut Inner,workspace:Workspace)->XxtUpdate {
  let status=i.grant.as_ref().expect("committed import retains locked grant").status.clone();
  let update=committed_update(workspace,status,self.save_session(i).await);
  i.grant.as_mut().expect("committed import retains locked grant").status=update.status.clone();
  update
 }
 // 用账号和密码建立登录客户端；测试时可改用预先提供的客户端结果。
 async fn password_client(&self,credentials:&Credentials)->Result<XxtClient>{
  #[cfg(test)]
  if let Some(result)=self.login_fixture.lock().await.take(){return result}
  crate::xxt_auth::password_login(&credentials.account,&credentials.password).await
 }
 // 登录并验证学习通账号，仅在原工作区和操作仍有效时安装连接。
 pub async fn connect_password(&self,account:String,password:String,workspace:String,epoch:u64,remember:bool)->Result<XxtStatus>{
  let credentials=Credentials{account,password};
  let state=&*self.workspace;let _flight=self.flight.try_lock().map_err(|_|"学习通正在同步")?;
  let cancel_epoch=self.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst);
  let(generation,mut cancellation)={let mut i=self.inner.lock().await;self.scope(state,&mut i).await?;if i.workspace!=workspace||i.epoch!=epoch{return Err("WORKSPACE_MISMATCH".into())}(i.generation,self.cancel.subscribe())};
  let client=tokio::select!{biased;_=cancellation.changed()=>return Err("学习通连接授权已取消".into()),_=epoch_changed(state,epoch)=>return Err("WORKSPACE_MISMATCH".into()),r=self.password_client(&credentials)=>Arc::new(r?.with_diagnostics(self.diagnostics.clone()))};
  let identity=tokio::select!{biased;_=cancellation.changed()=>return Err("学习通连接授权已取消".into()),_=epoch_changed(state,epoch)=>return Err("WORKSPACE_MISMATCH".into()),r=client.authenticate()=>r?};
  self.install_client(client,identity,Some(credentials),workspace,epoch,generation,cancel_epoch,remember).await
 }
 // 清除旧读取检查点并按用户选择持久化新连接；取消或工作区变更后不得替换旧授权。
 async fn install_client(&self,client:Arc<XxtClient>,(account,label):(String,String),credentials:Option<Credentials>,workspace:String,epoch:u64,generation:u64,cancel_epoch:u64,remember:bool)->Result<XxtStatus>{
  let cookies=client.session_cookies()?;
  let state=&*self.workspace;let mut i=self.inner.lock().await;let _op=state.operation.lock().await;state.expected(&workspace).await?;if state.generation()!=epoch||i.workspace!=workspace||i.generation!=generation||self.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst)!=cancel_epoch{return Err("学习通连接授权已取消".into())}
  let grant=Grant{version:2,grant_id:uuid::Uuid::new_v4().to_string(),with_default_reminders:false,next_run_at:None,last_run_at:None,status:XxtStatus{connected:true,remembered:remember,credentials_saved:remember&&credentials.is_some(),account_label:Some(label),..Default::default()},account,cookies,applied:false,credentials};
  self.clear_checkpoint(&workspace).await?;
  let key=format!("xxt:{workspace}");
  if remember{self.vault.store_async(key,zeroize::Zeroizing::new(serde_json::to_vec(&grant).map_err(|_|"学习通配置无法保存")?)).await.map_err(|e|e.to_string())?;}else{self.vault.remove_async(key).await.map_err(|e|e.to_string())?;}
  if state.generation()!=epoch||self.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst)!=cancel_epoch{self.save(&i).await?;return Err("学习通连接授权已取消".into())}
  i.generation+=1;self.cancel();i.previews.clear();i.client=Some(client);i.remember=remember;i.grant=Some(grant);Ok(i.grant.as_ref().unwrap().status.clone())
 }
 // 仅在同步授权仍有效且有登录凭据时为原账号续登，不改变已确认的同步范围。
 async fn renew(&self,workspace:&str,epoch:u64,generation:u64,cancel_epoch:u64)->Result<Arc<XxtClient>>{
  let (credentials,account)={let i=self.inner.lock().await;check(&i,&self.workspace,workspace,epoch,generation)?;let g=i.grant.as_ref().unwrap();(g.credentials.clone().ok_or("XXT_AUTH_REQUIRED: 请在本机重新登录学习通")?,g.account.clone())};
  let mut cancellation=self.cancel.subscribe();
  let client=tokio::select!{biased;_=cancellation.changed()=>return Err("学习通同步授权已取消".into()),_=epoch_changed(&self.workspace,epoch)=>return Err("WORKSPACE_MISMATCH".into()),r=async{
   let client=self.password_client(&credentials).await?.with_diagnostics(self.diagnostics.clone());
   if client.authenticate().await?.0!=account{return Err("学习通账号已改变，请重新连接".to_owned())}Ok::<_,String>(Arc::new(client))
  }=>r?};
  let cookies=client.session_cookies()?;
  let mut i=self.inner.lock().await;check(&i,&self.workspace,workspace,epoch,generation)?;
  if self.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst)!=cancel_epoch{return Err("学习通同步授权已取消".into())}
  self.clear_checkpoint(workspace).await?;i.previews.clear();i.client=Some(client.clone());let g=i.grant.as_mut().unwrap();g.cookies=cookies;g.status.connected=true;
  self.save_session(&mut i).await?;Ok(client)
 }
 // 持久化当前会话；失败时标记未保存、暂停自动同步并尝试清除旧记录。
 async fn save_session(&self,i:&mut Inner)->Result<()>{
  if let Err(error)=self.save(i).await{if let Some(g)=i.grant.as_mut(){g.status.credentials_saved=false;g.status.remembered=false;g.status.enabled=false;g.status.last_error=Some(match g.status.last_error.take(){Some(previous)=>format!("{previous}；本机登录保存失败：{error}"),None=>error.clone()});}i.remember=false;let _=self.vault.remove_async(format!("xxt:{}",i.workspace)).await;return Err(error)}Ok(())
 }
 // 核对当前授权后，用客户端最新的会话 Cookie 更新安全存储中的连接记录。
 async fn refresh_cookies(&self,client:&XxtClient,workspace:&str,epoch:u64,generation:u64)->Result<()>{
  let cookies=client.session_cookies()?;let mut i=self.inner.lock().await;check(&i,&self.workspace,workspace,epoch,generation)?;i.grant.as_mut().unwrap().cookies=cookies;self.save_session(&mut i).await
 }
 // 在当前授权和时限内读取所选分类；会话过期最多续登一次，并拒绝其他账号的结果。
 async fn fetch(&self,state:&WorkspaceRuntime,categories:Vec<String>,expected:Option<(String,u64,u64)>,observer:Option<&Observer>)->Result<(XxtSnapshot,String,u64,u64)> {
  let cancel_epoch=self.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst);
  let (mut client,workspace,epoch,generation,account,mut cancellation)={let mut i=self.inner.lock().await;self.scope(state,&mut i).await?;if let Some((workspace,epoch,generation))=&expected{check(&i,state,workspace,*epoch,*generation)?;}let grant=i.grant.as_ref().ok_or("请先登录并连接学习通")?;if !grant.status.connected{return Err("请在本机重新登录学习通".into())}(i.client.clone().ok_or("请重新连接学习通")?,i.workspace.clone(),i.epoch,i.generation,grant.account.clone(),self.cancel.subscribe())};
  self.mark_running(&workspace,epoch,generation).await?;
  let deadline=tokio::time::Instant::now()+Duration::from_secs(900);let mut renewal_attempted=false;
  let result=tokio::select!{biased;
   _=cancellation.changed()=>return Err("学习通同步授权已取消".into()),
   _=epoch_changed(state,epoch)=>return Err("工作区已改变，学习通同步已取消".into()),
   r=tokio::time::timeout_at(deadline,async{
    let first=client.snapshot(&categories,observer).await;
    if first.as_ref().err().is_some_and(|e|crate::xxt_auth::is_auth_expired(e)){
     renewal_attempted=true;
     if let Some(observer)=observer {observer.stage("authenticating");}
     client=self.renew(&workspace,epoch,generation,cancel_epoch).await?;
     client.snapshot(&categories,observer).await
    }else{first}
   })=>r.map_err(|_|if renewal_attempted{"XXT_LOGIN_NETWORK: 学习通续登或读取超时，请检查网络后稍后重试".to_owned()}else{"学习通同步超时，请检查网络后手动重试".to_owned()}).and_then(|r|r)
  };
  if self.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst)!=cancel_epoch{return Err("学习通同步授权已取消".into())}
  match result {Ok(snapshot) if snapshot.account_key==account=>{self.refresh_cookies(&client,&workspace,epoch,generation).await?;Ok((snapshot,workspace,epoch,generation))},other=>{
   let error=other.err().unwrap_or_else(||"学习通账号已改变，请重新连接".into());
   self.pause_lease(&workspace,epoch,generation,&error).await?;Err(error)
  }}
 }
 // 读取失败时暂停对应授权并清除预览和检查点；认证失效等情况还会清除续登凭据。
 async fn pause_lease(&self,workspace:&str,epoch:u64,generation:u64,error:&str)->Result<()>{
  let mut i=self.inner.lock().await;check(&i,&self.workspace,workspace,epoch,generation)?;self.clear_checkpoint(workspace).await?;i.previews.clear();
  if let Some(g)=i.grant.as_mut(){g.status.enabled=false;g.status.last_error=Some(error.into());if crate::xxt_auth::is_auth_expired(error)||(error.starts_with("XXT_LOGIN_")&&!error.starts_with("XXT_LOGIN_NETWORK:"))||error.contains("账号已改变")||error.contains("本人验证")||error.contains("验证码"){g.status.connected=false;g.credentials=None;g.status.credentials_saved=false;}}
  i.generation+=1;self.cancel();self.save_session(&mut i).await
 }
 // 读取所选分类并生成绑定当前账号、代次和工作区修订号的冻结预览，不保存任务变更。
 pub async fn preview(&self,selected:Vec<String>,with_default_reminders:bool,observer:Option<Observer>)->Result<XxtPreview>{let state=&*self.workspace;let _flight=self.flight.try_lock().map_err(|_|"学习通正在同步")?;let registration=observer.as_ref().map(|o|self.foreground.register(o.id()));if let Some(o)=&observer{o.stage("starting");}let result=async{let selected=categories(selected)?;let(mut snapshot,workspace,epoch,generation)=self.fetch(state,selected.clone(),None,observer.as_ref()).await?;
  if let Some(r)=&registration{r.check()?;}if let Some(o)=&observer{o.stage("preparing");}
  let mut i=self.inner.lock().await;let _op=state.operation.lock().await;check(&i,state,&workspace,epoch,generation)?;let store=state.expected(&workspace).await?;let current=store.load_workspace(&workspace).await.map_err(|e|e.to_string())?;
  let observed=chrono::Utc::now();let (mut commands,mut notes)=map_records_detail_at(&current,&snapshot,with_default_reminders,observed);let reconciled=crate::xxt_reconciliation::reconcile_missing(&current,&snapshot,&selected,&mut commands);if reconciled>0{notes.push(format!("已将 {reconciled} 项本次完整读取中已不存在的学习通待办标为完成"));}snapshot.records.retain(|record|eligible_record(record)&&!record_before(record,observed-chrono::Duration::days(7)));let preview=store.preview_import(ImportDraft{workspace_id:workspace,generation:format!("xxt:{epoch}:{generation}"),fingerprint:hash(&serde_json::to_string(&snapshot.records).map_err(|_|"学习通预览无效")?),commands}).await.map_err(|e|e.to_string())?;
  mapped_revision(&current,&preview)?;
  if let Some(r)=&registration{r.protect()?;}
  i.previews.insert(preview.preview_id.clone(),Frozen{with_default_reminders,preview:preview.clone(),categories:selected,generation,epoch,account:snapshot.account_key});Ok(XxtPreview{preview,items:snapshot.records,notes})
  };match &registration{Some(r)=>r.run(result).await,None=>result.await}
 }
 // 消耗指定的冻结预览，核对原账号与授权后保存导入并更新同步设置。
 pub async fn apply(&self,id:String,enabled:bool,minutes:u64)->Result<XxtUpdate>{let state=&*self.workspace;let minutes=interval(minutes)?;let mut i=self.inner.lock().await;let _op=state.operation.lock().await;let frozen=i.previews.remove(&id).ok_or("学习通预览已失效，请重新读取并加入")?;check(&i,state,&frozen.preview.workspace_id,frozen.epoch,frozen.generation)?;if i.grant.as_ref().map(|g|g.account.as_str())!=Some(frozen.account.as_str()){return Err("学习通账号已改变".into())}let workspace=state.expected(&frozen.preview.workspace_id).await?.apply_import(&id).await.map_err(|e|e.to_string())?;
  state.invalidate();
  apply_consent(&mut i,&self.cancel,enabled,minutes,frozen.categories);i.grant.as_mut().unwrap().with_default_reminders=frozen.with_default_reminders;Ok(self.saved_update(&mut i,workspace).await)
 }
 // 调整自动同步开关与间隔，启用前要求已有实际保存过的导入且连接仍有效。
 pub async fn configure(&self,enabled:bool,minutes:u64)->Result<XxtStatus>{let state=&*self.workspace;let minutes=interval(minutes)?;let mut i=self.inner.lock().await;self.scope(state,&mut i).await?;let grant=i.grant.as_mut().ok_or("请先连接学习通")?;if enabled&&(!grant.applied||!grant.status.connected){return Err("请先登录、点击「读取并加入」并实际保存一次，再开启自动同步".into())}grant.status.enabled=enabled;grant.status.interval_minutes=minutes;grant.grant_id=uuid::Uuid::new_v4().to_string();grant.next_run_at=Some((chrono::Utc::now()+chrono::Duration::minutes(minutes as i64)).to_rfc3339());i.generation+=1;self.cancel();i.previews.clear();self.save_session(&mut i).await?;Ok(i.grant.as_ref().unwrap().status.clone())}
 // 撤销工作区的学习通连接并清除预览、持久授权和检查点，保留已导入的数据。
 pub async fn disconnect(&self)->Result<XxtStatus>{let state=&*self.workspace;let mut i=self.inner.lock().await;self.scope(state,&mut i).await?;i.generation+=1;self.cancel.send_replace(());i.grant=None;i.client=None;i.remember=false;i.previews.clear();self.save(&i).await?;self.clear_checkpoint(&i.workspace).await?;Ok(XxtStatus::default())}
 // 按既有授权读取并保存更新；自动执行须已开启，手动执行在保存开始后不再接受取消。
 pub async fn now(&self,automatic:bool,observer:Option<Observer>)->Result<XxtUpdate>{let state=&*self.workspace;let _flight=self.flight.try_lock().map_err(|_|"学习通正在同步")?;let observer=observer.filter(|_|!automatic);let registration=observer.as_ref().map(|o|self.foreground.register(o.id()));if let Some(o)=&observer{o.stage("starting");}let result=async{let (selected,lease)={let mut i=self.inner.lock().await;self.scope(state,&mut i).await?;let g=i.grant.as_ref().ok_or("请先连接学习通")?;if !g.applied||automatic&&!g.status.enabled{return Err("请先点击「读取并加入」，再开启自动同步".into())}(g.status.categories.clone(),(i.workspace.clone(),i.epoch,i.generation))};let(snapshot,workspace,epoch,generation)=self.fetch(state,selected,Some(lease),observer.as_ref()).await?;
  if let Some(r)=&registration{r.check()?;}if let Some(o)=&observer{o.stage("preparing");}
  let mut i=self.inner.lock().await;let _op=state.operation.lock().await;check(&i,state,&workspace,epoch,generation)?;let store=state.expected(&workspace).await?;let current=store.load_workspace(&workspace).await.map_err(|e|e.to_string())?;let mut commands=map_records_with_reminders(&current,&snapshot,i.grant.as_ref().unwrap().with_default_reminders);crate::xxt_reconciliation::reconcile_missing(&current,&snapshot,&i.grant.as_ref().unwrap().status.categories,&mut commands);let preview=store.preview_import(ImportDraft{workspace_id:workspace,generation:format!("xxt:{epoch}:{generation}"),fingerprint:hash(&serde_json::to_string(&snapshot.records).map_err(|_|"学习通数据无效")?),commands}).await.map_err(|e|e.to_string())?;mapped_revision(&current,&preview)?;
  if let Some(r)=&registration{r.protect()?;}if let Some(o)=&observer{o.update(|s|{s.stage="saving";s.cancellable=false;});}
  let workspace=store.apply_import(&preview.preview_id).await.map_err(|e|e.to_string())?;
  state.invalidate();
  let g=i.grant.as_mut().expect("checked grant remains locked");g.status.last_success=Some(chrono::Utc::now().to_rfc3339());g.status.last_error=None;let minutes=g.status.interval_minutes;g.next_run_at=Some((chrono::Utc::now()+chrono::Duration::minutes(minutes as i64)).to_rfc3339());Ok(self.saved_update(&mut i,workspace).await)
  };match &registration{Some(r)=>r.run(result).await,None=>result.await}
 }
 // 返回最近一次开始读取的时间，没有记录时返回空。
 pub fn last_run_at(&self)->Option<String>{self.last_run.lock().unwrap_or_else(|e|e.into_inner()).clone()}
 // 确认授权有效后记录读取开始时间，并同步到连接会话记录。
 async fn mark_running(&self,workspace:&str,epoch:u64,generation:u64)->Result<()>{let mut i=self.inner.lock().await;check(&i,&self.workspace,workspace,epoch,generation)?;let now=chrono::Utc::now().to_rfc3339();*self.last_run.lock().unwrap_or_else(|e|e.into_inner())=Some(now.clone());i.grant.as_mut().unwrap().last_run_at=Some(now);self.save_session(&mut i).await}
 // 推进取消代次并发出通知，使正在执行的登录或读取失效。
 pub fn cancel(&self){self.cancel_epoch.fetch_add(1,std::sync::atomic::Ordering::SeqCst);self.cancel.send_replace(());}
 // 仅当操作 ID 对应的前台读取尚可中断时，发出取消通知。
 pub fn cancel_read(&self,operation_id:&str)->bool{self.foreground.cancel(operation_id,||self.cancel())}
 // 判断已有导入授权的自动同步是否已到下次执行时间。
 pub async fn auto_due(&self)->Result<bool>{let mut i=self.inner.lock().await;self.scope(&self.workspace,&mut i).await?;Ok(i.grant.as_ref().is_some_and(|g|g.applied&&g.status.enabled&&g.next_run_at.as_ref().and_then(|s|chrono::DateTime::parse_from_rfc3339(s).ok()).is_some_and(|t|t<=chrono::Utc::now())))}
 // 仅在工作区开启后台运行时查询可供调度器使用的授权摘要。
 pub async fn background_grant(&self)->Result<Option<BackgroundGrant>>{let store=self.workspace.active.read().await.clone();if !store.load_xxt_automation_settings().await.map_err(|e|e.to_string())?.background_enabled{return Ok(None)}self.authorized_grant().await}
 // 排程失败时暂停自动同步、撤销旧排程授权，并将失败原因写入公开状态。
 pub async fn scheduling_failed(&self,error:&str)->XxtStatus{let mut i=self.inner.lock().await;if let Some(g)=i.grant.as_mut(){g.status.enabled=false;g.status.last_error=Some(format!("数据已保存，但后台/提醒排程失败：{error}"));g.grant_id=uuid::Uuid::new_v4().to_string();}i.generation+=1;self.cancel();if let Err(storage_error)=self.save(&i).await{if let Some(g)=i.grant.as_mut(){g.status.last_error=Some(format!("后台排程失败：{error}；配置持久失败：{storage_error}"));}}i.grant.as_ref().map(|g|g.status.clone()).unwrap_or_else(||XxtStatus{last_error:Some(error.into()),..Default::default()})}
 // 仅为记住登录且已确认并开启自动同步的连接返回后台授权摘要，不返回凭据。
 pub async fn authorized_grant(&self)->Result<Option<BackgroundGrant>>{let mut i=self.inner.lock().await;self.scope(&self.workspace,&mut i).await?;Ok(i.grant.as_ref().filter(|g|i.remember&&g.applied&&g.status.enabled).map(|g|BackgroundGrant{workspace_id:i.workspace.clone(),grant_id:g.grant_id.clone(),interval_minutes:g.status.interval_minutes,next_run_at:g.next_run_at.clone()}))}

}
// 在读取或写入前复核工作区与授权代次；不匹配则要求重新读取。
fn check(i:&Inner,state:&WorkspaceRuntime,workspace:&str,epoch:u64,generation:u64)->Result<()>{if !lease_valid(&i.workspace,i.epoch,i.generation,workspace,epoch,generation,state.generation(),i.grant.is_some()){Err("学习通同步授权已改变，请重新读取并加入".into())}else{Ok(())}}
// 将学习通快照转换为任务与来源绑定命令，不为新任务加默认提醒。
pub fn map_records(workspace:&Workspace,snapshot:&XxtSnapshot)->Vec<Command>{map_records_with_reminders(workspace,snapshot,false)}
// 按用户选择映射默认提醒，仅返回用于导入的命令，省略预览提示。
pub fn map_records_with_reminders(workspace:&Workspace,snapshot:&XxtSnapshot,defaults:bool)->Vec<Command>{map_records_detail(workspace,snapshot,defaults).0}
// 判断记录能否参与常规导入：通知不限日期，作业和考试至少要有一个非空时间字段。
fn eligible_record(record:&XxtRecord)->bool {
 record.category=="notices"||[record.start.as_deref(),record.due.as_deref(),record.date.as_deref()].into_iter().any(|value|value.is_some_and(|value|!value.trim().is_empty()))
}
// 以当前时间为筛选基准生成导入命令和预览提示。
fn map_records_detail(workspace:&Workspace,snapshot:&XxtSnapshot,defaults:bool)->(Vec<Command>,Vec<String>){
 map_records_detail_at(workspace,snapshot,defaults,chrono::Utc::now())
}
// 按截止、开始、日期的优先级判定是否早于阈值，纯日期按中国本地日历比较。
fn record_before(record:&XxtRecord,cutoff:chrono::DateTime<chrono::Utc>)->bool {
 let Some(raw)=record.due.as_deref().or(record.start.as_deref()).or(record.date.as_deref())else{return false};
 if let Ok(time)=chrono::DateTime::parse_from_rfc3339(raw){return time.to_utc()<cutoff}
 // 只有日期、没有具体时间时，截止边界与来源日期都按中国当地的日历日期比较。
 chrono::NaiveDate::parse_from_str(raw,"%Y-%m-%d").ok().is_some_and(|date|date<cutoff.with_timezone(&chrono::FixedOffset::east_opt(8*3600).unwrap()).date_naive())
}
// 按指定时间筛掉过旧或无日期的新任务，基于上次来源快照合并变更并保留本地修改。
fn map_records_detail_at(workspace:&Workspace,snapshot:&XxtSnapshot,defaults:bool,observed:chrono::DateTime<chrono::Utc>)->(Vec<Command>,Vec<String>){
 let mut warnings=Vec::new();let mut skipped=0;let mut old=0;let cutoff=observed-chrono::Duration::days(7);
 let index:HashMap<_,_>=workspace.entities.iter().map(|e|(e.id.as_str(),e)).collect();let mut commands=Vec::new();let account=hash(&format!("https://i.chaoxing.com:{}",snapshot.account_key));
 for record in &snapshot.records{let undated=!eligible_record(record);let aged=record_before(record,cutoff);if undated{skipped+=1}if aged{old+=1}let source=format!("{}:{}",record.category,record.id);let id=format!("xxt-{}",hash(&format!("{account}:{source}")));let binding=format!("xxt-binding-{}",hash(&format!("{account}:{source}")));
 let mut baseline=json!({"title":record.title,"notes":format!("{}\n{}",record.notes,record.url),"start":record.start,"due":record.due,"date":record.date,"dueEstimate":record.due_estimate,"sourceCompleted":record.source_completed,"sourceClosed":record.source_closed});
 let existing=index.get(id.as_str()).copied();let owned=index.get(binding.as_str()).copied();
 let mut payload=if let Some(entity)=existing{if entity.kind!=EntityKind::Task||entity.versions.len()!=1||entity.versions[0].deleted{continue}let Some(mut value)=entity.versions[0].payload.clone()else{continue};if !owned.is_some_and(|b|b.kind==EntityKind::SourceBinding&&b.versions.len()==1&&!b.versions[0].deleted&&b.versions[0].payload.as_ref().is_some_and(|p|p["accountKey"]==account&&p["entityId"]==id&&p["businessKey"]==source)){continue}
 let Some(previous)=value.get("sourceStatus").and_then(Value::as_str).and_then(|s|serde_json::from_str::<Value>(s).ok())else{continue};
 if undated||aged {
  // 被忽略的记录不能覆盖本地字段，但来源明确显示已提交时，
  // 仍要将已导入的任务标为完成。不得恢复带删除标记的任务。
  if record.source_completed==Some(true)&&(value["status"]!="done"||previous["sourceCompleted"]!=true) {
   value["status"]=json!("done");let mut previous=previous;
   previous["sourceCompleted"]=json!(true);value["sourceStatus"]=json!(previous.to_string());
   commands.push(Command{id:id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(value)});
  }
  continue
 }
 // 来源日期缺失表示未知，不表示日期已被删除；保留上次已知的来源日期作为基准。
 if baseline["due"].is_null() && baseline["date"].is_null() { for key in ["due","date","dueEstimate"] { baseline[key]=previous.get(key).cloned().unwrap_or(Value::Null); } }
 if baseline["start"].is_null() { baseline["start"]=previous.get("start").cloned().unwrap_or(Value::Null); }
 for key in ["title","notes","start"] { let unchanged=value.get(key).filter(|v|!v.is_null())==previous.get(key).filter(|v|!v.is_null()); if unchanged { value[key]=baseline[key].clone(); } }
 let dates_unchanged=["due","date"].iter().all(|key|value.get(*key).filter(|v|!v.is_null())==previous.get(*key).filter(|v|!v.is_null()));
 if dates_unchanged { for key in ["due","date","dueEstimate"] { value[key]=baseline[key].clone(); } } else { value.as_object_mut().unwrap().remove("dueEstimate"); }
 let invalid=value["start"].as_str().zip(value["due"].as_str()).is_some_and(|(a,b)|chrono::DateTime::parse_from_rfc3339(a).ok().zip(chrono::DateTime::parse_from_rfc3339(b).ok()).is_some_and(|(a,b)|a>b));
 if invalid{let old=entity.versions[0].payload.as_ref().unwrap();for key in ["start","due","date","dueEstimate"] {value[key]=old.get(key).cloned().unwrap_or(Value::Null);}warnings.push(format!("{}：来源时间与本地时间冲突，已保留本地开始和结束时间",record.title));}value
 }else{if owned.is_some()||undated||aged{continue}json!({"id":id,"title":record.title,"status":if record.source_completed==Some(true){"done"}else{"todo"},"notes":baseline["notes"],"start":record.start,"due":record.due,"date":record.date,"dueEstimate":record.due_estimate,"reminders":if defaults&&record.category!="notices"&&record.due.is_some()&&record.due_estimate.is_none(){json!([{"minutesBefore":4320},{"minutesBefore":1440},{"minutesBefore":240},{"minutesBefore":60}])}else{json!([])},"sourceId":binding})};
 if record.source_completed==Some(true){payload["status"]=json!("done");}
 payload["sourceStatus"]=Value::String(baseline.to_string());if existing.is_none_or(|e|e.versions[0].payload.as_ref()!=Some(&payload)){commands.push(Command{id:id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(payload)});}
 if existing.is_none(){commands.push(Command{id:binding.clone(),kind:EntityKind::SourceBinding,deleted:false,payload:Some(json!({"id":binding,"platform":"xxt","issuerOrigin":"https://i.chaoxing.com","accountKey":account,"entityId":id,"businessKey":source,"entityKind":"task"}))});}
 }if skipped>0{warnings.push(format!("已忽略 {skipped} 项无开始时间、截止时间或日期的学习通作业／考试"));}if old>0{warnings.push(format!("已忽略 {old} 项早于一周前的学习通任务（已存任务仅同步明确已提交状态）"));}(commands,warnings)
}

#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
pub struct BackgroundGrant{pub workspace_id:String,pub grant_id:String,pub interval_minutes:u64,pub next_run_at:Option<String>}
#[derive(Serialize)]
#[serde(tag="status",rename_all="snake_case")]
pub enum BackgroundResult{Pending{run_id:String},Complete{update:XxtUpdate}}
#[derive(Serialize,Deserialize)]
struct FetchManifest{run_id:String,grant_id:String,account:String,categories:Vec<String>,created_at:chrono::DateTime<chrono::Utc>,pages:Vec<String>}
impl XxtSync{
 // 从安全存储中删除指定工作区的读取检查点及其数据分块。
 async fn clear_checkpoint(&self,workspace:&str)->Result<()>{let key=format!("xxt-fetch:{workspace}");if let Some(bytes)=self.vault.load_async(key.clone()).await.map_err(|e|e.to_string())?{if let Ok(m)=serde_json::from_slice::<FetchManifest>(&bytes){for page in m.pages{self.vault.remove_async(page).await.map_err(|e|e.to_string())?;}}}self.vault.remove_async(key).await.map_err(|e|e.to_string())}
 // 分块保存后台读取游标，更新清单指向新分块后再删除旧分块。
 async fn checkpoint(&self,workspace:&str,mut manifest:FetchManifest,cursor:&XxtFetchCursor)->Result<()>{let bytes=zeroize::Zeroizing::new(serde_json::to_vec(cursor).map_err(|e|e.to_string())?);let mut pages=Vec::new();for(chunk_index,chunk)in bytes.chunks(128*1024).enumerate(){let key=format!("xxt-fetch:{workspace}:{}:{chunk_index}",uuid::Uuid::new_v4());self.vault.store_async(key.clone(),zeroize::Zeroizing::new(chunk.to_vec())).await.map_err(|e|e.to_string())?;pages.push(key);}let old=self.vault.load_async(format!("xxt-fetch:{workspace}")).await.map_err(|e|e.to_string())?;manifest.pages=pages;self.vault.store_async(format!("xxt-fetch:{workspace}"),zeroize::Zeroizing::new(serde_json::to_vec(&manifest).map_err(|e|e.to_string())?)).await.map_err(|e|e.to_string())?;if let Some(old)=old.and_then(|b|serde_json::from_slice::<FetchManifest>(&b).ok()){for key in old.pages{self.vault.remove_async(key).await.map_err(|e|e.to_string())?;}}Ok(())}
 // 在后台授权和本轮时限内继续分批读取；未读完保存检查点，完整读取才写入任务。
 pub async fn run_background(&self,workspace:&str,grant_id:&str,run_id:&str,budget:Duration)->Result<BackgroundResult>{
 let started=std::time::Instant::now();let cancel_epoch=self.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst);
 let _flight=self.flight.try_lock().map_err(|_|"学习通正在同步")?;let state=&*self.workspace;
 if !state.expected(workspace).await?.load_xxt_automation_settings().await.map_err(|e|e.to_string())?.background_enabled{return Err("学习通后台运行已关闭".into())}
 let(mut client,account,categories,epoch,generation)={let mut i=self.inner.lock().await;self.scope(state,&mut i).await?;let g=i.grant.as_ref().ok_or("请重新连接学习通")?;if i.workspace!=workspace||g.grant_id!=grant_id||!i.remember||!g.applied||!g.status.enabled||!g.status.connected{return Err("学习通后台授权已撤销".into())}(i.client.clone().ok_or("请重新连接学习通")?,g.account.clone(),g.status.categories.clone(),i.epoch,i.generation)};
 let key=format!("xxt-fetch:{workspace}");let existing=self.vault.load_async(key).await.map_err(|e|e.to_string())?;
 let(manifest,cursor)=if let Some(bytes)=existing{let m:FetchManifest=serde_json::from_slice(&bytes).map_err(|_|"读取检查点损坏")?;if m.grant_id!=grant_id||m.account!=account||m.categories!=categories||chrono::Utc::now()-m.created_at>chrono::Duration::minutes(30){self.pause_lease(workspace,epoch,generation,"学习通读取检查点已过期或授权改变，请手动重新读取").await?;return Err("学习通读取检查点已过期或授权改变".into())}let mut bytes=zeroize::Zeroizing::new(Vec::new());for page in &m.pages{let data=self.vault.load_async(page.clone()).await.map_err(|e|e.to_string())?.ok_or("读取检查点缺页")?;if bytes.len()+data.len()>64*1024*1024{return Err("读取检查点过大".into())}bytes.extend_from_slice(&data);}let cursor=serde_json::from_slice(&bytes).map_err(|_|"读取检查点损坏")?;(m,cursor)}else{(FetchManifest{run_id:run_id.into(),grant_id:grant_id.into(),account:account.clone(),categories:categories.clone(),created_at:chrono::Utc::now(),pages:vec![]},XxtFetchCursor::new(categories)?)};
 self.mark_running(workspace,epoch,generation).await?;
 let mut cancellation=self.cancel.subscribe();let result=tokio::select!{biased;_=cancellation.changed()=>return Err("学习通同步授权已取消".into()),_=epoch_changed(state,epoch)=>return Err("WORKSPACE_MISMATCH".into()),r=async{
  let first=client.read_batch(cursor,budget.saturating_sub(started.elapsed()),None).await;
  if first.as_ref().err().is_some_and(|e|crate::xxt_auth::is_auth_expired(e)){
   let remaining=budget.saturating_sub(started.elapsed());
   client=tokio::time::timeout(remaining,self.renew(workspace,epoch,generation,cancel_epoch)).await.map_err(|_|"XXT_LOGIN_NETWORK: 学习通续登超时，请检查网络后稍后重试".to_owned())??;
   let cursor=XxtFetchCursor::new(manifest.categories.clone())?;
   client.read_batch(cursor,budget.saturating_sub(started.elapsed()),None).await
  }else{first}
 }=>r};
 if self.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst)!=cancel_epoch{return Err("学习通同步授权已取消".into())}
 match result{
  Ok(XxtBatch::Pending(cursor,_))=>{
   if let Some(error)=&cursor.transient_error{self.pause_lease(workspace,epoch,generation,error).await?;return Err(error.clone())}
   self.refresh_cookies(&client,workspace,epoch,generation).await?;
   let i=self.inner.lock().await;check(&i,state,workspace,epoch,generation)?;if self.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst)!=cancel_epoch{return Err("学习通同步授权已取消".into())}let run_id=manifest.run_id.clone();self.checkpoint(workspace,manifest,&cursor).await?;Ok(BackgroundResult::Pending{run_id})
  },
  Ok(XxtBatch::Complete(snapshot))=>{
   if snapshot.account_key!=account{let error="学习通账号已改变，请重新连接";self.pause_lease(workspace,epoch,generation,error).await?;return Err(error.into())}
   self.refresh_cookies(&client,workspace,epoch,generation).await?;
   let mut update=self.commit_background(snapshot,workspace,epoch,generation).await?;
   if let Err(error)=self.clear_checkpoint(workspace).await{update.status=self.scheduling_failed(&format!("读取已保存，但检查点清理失败：{error}")).await;}Ok(BackgroundResult::Complete{update})
  },
  Err(error)=>{self.pause_lease(workspace,epoch,generation,&error).await?;Err(error)}
 }
 }
 // 写入后台完整快照前复核授权、后台开关和工作区修订号，保存后记录下次运行时间。
 async fn commit_background(&self,snapshot:XxtSnapshot,workspace:&str,epoch:u64,generation:u64)->Result<XxtUpdate>{let mut i=self.inner.lock().await;let _op=self.workspace.operation.lock().await;check(&i,&self.workspace,workspace,epoch,generation)?;let store=self.workspace.expected(workspace).await?;if !store.load_xxt_automation_settings().await.map_err(|e|e.to_string())?.background_enabled{return Err("学习通后台运行已关闭".into())}let current=store.load_workspace(workspace).await.map_err(|e|e.to_string())?;let mut commands=map_records_with_reminders(&current,&snapshot,i.grant.as_ref().unwrap().with_default_reminders);crate::xxt_reconciliation::reconcile_missing(&current,&snapshot,&i.grant.as_ref().unwrap().status.categories,&mut commands);let preview=store.preview_import(ImportDraft{workspace_id:workspace.into(),generation:format!("xxt:{epoch}:{generation}"),fingerprint:hash(&serde_json::to_string(&snapshot.records).map_err(|e|e.to_string())?),commands}).await.map_err(|e|e.to_string())?;mapped_revision(&current,&preview)?;let workspace=store.apply_import(&preview.preview_id).await.map_err(|e|e.to_string())?;self.workspace.invalidate();let g=i.grant.as_mut().unwrap();g.status.last_success=Some(chrono::Utc::now().to_rfc3339());g.status.last_error=None;g.next_run_at=Some((chrono::Utc::now()+chrono::Duration::minutes(g.status.interval_minutes as i64)).to_rfc3339());Ok(self.saved_update(&mut i,workspace).await)}
}

#[cfg(test)]
mod tests {
 use super::*;
 use crate::local_store::{Identity,LocalStore};
 use uuid::Uuid;
 // 构造包含一项未提交且有截止时间的作业快照。
 fn snapshot()->XxtSnapshot {XxtSnapshot{account_key:"native-account".into(),account_label:"Student".into(),records:vec![XxtRecord{id:"course:assignment:7".into(),title:"Homework".into(),notes:"Read chapter".into(),due:Some("2026-12-01T12:00:00+08:00".into()),date:None,due_estimate:None,category:"assignments".into(),url:"https://mooc1.chaoxing.com/work".into(),completed:false,start:None,source_completed:Some(false),source_closed:false}]}}
 // 在测试数据库中生成并校验导入预览，再返回保存后的工作区。
 async fn apply(store:&LocalStore,current:&Workspace,snapshot:&XxtSnapshot)->Workspace {
  let draft=ImportDraft{workspace_id:current.workspace_id.clone(),generation:Uuid::new_v4().to_string(),fingerprint:"test-input".into(),commands:map_records(current,snapshot)};
  let preview=store.preview_import(draft).await.unwrap();
  mapped_revision(current,&preview).unwrap();
  store.apply_import(&preview.preview_id).await.unwrap()
 }
 // 验证缺少有效日期的作业不会被导入，也不会覆盖已存任务的日期或提醒。
 #[tokio::test]
 async fn unknown_source_dates_skip_assignments_without_touching_known_dates_or_reminders() {
  let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();
  let store=LocalStore::open(root.path(),&id,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"s".repeat(32)}).await.unwrap();
  let current=store.load_workspace(&id).await.unwrap();let mut remote=snapshot();
  remote.records[0].start=Some("2026-11-01T08:00:00+08:00".into());
  let workspace=apply(&store,&current,&remote).await;
  remote.records[0].start=None;remote.records[0].due=None;
  remote.records[0].title="Ignored upstream change".into();
  let (commands,notes)=map_records_detail(&workspace,&remote,true);
  assert!(commands.is_empty());assert_eq!(notes,vec!["已忽略 1 项无开始时间、截止时间或日期的学习通作业／考试"]);
  let updated=apply(&store,&workspace,&remote).await;
  let value=updated.entities.iter().find(|e|e.kind==EntityKind::Task).unwrap().versions[0].payload.as_ref().unwrap();
  assert_eq!(value["start"],"2026-11-01T08:00:00+08:00");assert_eq!(value["due"],"2026-12-01T12:00:00+08:00");
  assert_eq!(updated.entities,workspace.entities);
  assert!(map_records_with_reminders(&current,&remote,true).is_empty());
  let mut empty=remote.records[0].clone();empty.id="empty-dates".into();empty.start=Some(String::new());empty.due=Some(" \t".into());empty.date=Some(String::new());
  remote.records.push(empty);
  let (commands,notes)=map_records_detail(&current,&remote,true);
  assert!(commands.is_empty());assert_eq!(notes,vec!["已忽略 2 项无开始时间、截止时间或日期的学习通作业／考试"]);
  remote.records.retain(eligible_record);assert!(remote.records.is_empty());
 }
 // 验证来源更新保留本地编辑，不覆盖冲突版本或复活已删除任务，且会话保存失败不影响已导入的数据。
 #[tokio::test]
 async fn import_preserves_local_fields_and_never_resurrects_deletions() {
  let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();
  let store=LocalStore::open(root.path(),&id,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"s".repeat(32)}).await.unwrap();
  let current=store.load_workspace(&id).await.unwrap();let mut remote=snapshot();
  let workspace=apply(&store,&current,&remote).await;
  let status=XxtStatus{enabled:true,last_success:Some("2026-11-21T00:00:00Z".into()),..Default::default()};
  let warning=committed_update(workspace.clone(),status,Err("SECURE_STORAGE_UNAVAILABLE".into()));
  assert_eq!(warning.workspace,store.load_workspace(&id).await.unwrap());
  assert!(!warning.status.enabled);
  assert!(warning.status.last_error.as_deref().unwrap().starts_with("数据已保存，但"));
  assert!(warning.status.last_success.is_some());
  let task=workspace.entities.iter().find(|e|e.kind==EntityKind::Task).unwrap();
  let mut payload=task.versions[0].payload.clone().unwrap();payload["title"]=json!("My title");payload["status"]=json!("done");payload["notes"]=json!("My notes");payload["due"]=json!("2026-12-03T12:00:00+08:00");
  let edited=store.commit(Command{id:task.id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(payload)},task.revision).await.unwrap();
  remote.records[0].title="Changed upstream".into();remote.records[0].notes="New upstream notes".into();remote.records[0].due=Some("2026-12-02T12:00:00+08:00".into());
  let updated=apply(&store,&edited,&remote).await;
  let value=updated.entities.iter().find(|e|e.id==task.id).unwrap().versions[0].payload.as_ref().unwrap();
  assert_eq!(value["title"],"My title");assert_eq!(value["notes"],"My notes");assert_eq!(value["status"],"done");assert_eq!(value["due"],"2026-12-03T12:00:00+08:00");
  let mut conflicted=updated.clone();
  let entity=conflicted.entities.iter_mut().find(|e|e.id==task.id).unwrap();
  entity.versions.push(entity.versions[0].clone());
  assert!(map_records(&conflicted,&remote).is_empty());
  let revision=updated.entities.iter().find(|e|e.id==task.id).unwrap().revision;
  let deleted=store.commit(Command{id:task.id.clone(),kind:EntityKind::Task,deleted:true,payload:None},revision).await.unwrap();
  assert!(map_records(&deleted,&remote).is_empty());
  remote.records.clear();assert!(map_records(&updated,&remote).is_empty());
 }
 // 验证相同来源条目在不同账号下有不同标识，并且较旧的导入预览不能再保存。
 #[tokio::test]
 async fn source_identity_is_account_scoped_and_preview_is_revision_bound() {
  let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();
  let store=LocalStore::open(root.path(),&id,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"s".repeat(32)}).await.unwrap();
  let current=store.load_workspace(&id).await.unwrap();let remote=snapshot();let commands=map_records(&current,&remote);
  let mut other=snapshot();other.account_key="another-account".into();assert_ne!(commands[0].id,map_records(&current,&other)[0].id);
  let preview=store.preview_import(ImportDraft{workspace_id:id.clone(),generation:"consent-one".into(),fingerprint:"first".into(),commands}).await.unwrap();
  let newer=store.preview_import(ImportDraft{workspace_id:id,generation:"consent-two".into(),fingerprint:"second".into(),commands:vec![]}).await.unwrap();
  assert!(store.apply_import(&preview.preview_id).await.is_err());assert!(store.apply_import(&newer.preview_id).await.is_ok());
 }
 // 验证默认不开启同步，且间隔和所选分类必须符合允许范围。
 #[test]
 fn consent_defaults_are_off_and_intervals_are_bounded() {
  let status=XxtStatus::default();assert!(!status.connected);assert!(!status.enabled);assert!(status.categories.is_empty());
  assert!(interval(29).is_err());assert!(interval(1441).is_err());assert_eq!(interval(30).unwrap(),30);
  assert!(categories(vec![]).is_err());assert!(categories(vec!["courses".into()]).is_err());
 }
 // 验证工作区、任一代次或连接状态变化后，旧授权不再有效。
 #[test]
 fn revoked_or_switched_leases_cannot_apply() {
  assert!(lease_valid("a",1,2,"a",1,2,1,true));
  assert!(!lease_valid("a",1,3,"a",1,2,1,true));
  assert!(!lease_valid("b",1,2,"a",1,2,1,true));
  assert!(!lease_valid("a",1,2,"a",1,2,2,true));
  assert!(!lease_valid("a",1,2,"a",1,2,1,false));
 }
}

#[cfg(test)]
mod completion_tests {
 use super::*;
 use crate::local_store::{Identity,LocalStore};
 use uuid::Uuid;
 // 验证日期筛选的字段优先级、纯日期比较及恰好落在阈值边界的情况。
 #[test]
 fn cutoff_uses_due_then_start_then_date_and_keeps_exact_boundary() {
  let observed=chrono::DateTime::parse_from_rfc3339("2026-12-08T12:00:00+08:00").unwrap().to_utc();
  let cutoff=observed-chrono::Duration::days(7);
  let mut record=XxtRecord{id:"cutoff".into(),title:"Boundary".into(),notes:String::new(),due:Some("2026-12-01T12:00:00+08:00".into()),date:None,due_estimate:None,category:"exams".into(),url:String::new(),completed:false,start:Some("2026-11-01T00:00:00+08:00".into()),source_completed:Some(false),source_closed:false};
  assert!(!record_before(&record,cutoff));
  record.due=Some("2026-12-01T11:59:59+08:00".into());assert!(record_before(&record,cutoff));
  record.due=None;assert!(record_before(&record,cutoff));
  record.start=None;record.date=Some("2026-12-01".into());assert!(!record_before(&record,cutoff));
  record.date=Some("2026-11-30".into());assert!(record_before(&record,cutoff));
  record.date=None;assert!(!record_before(&record,cutoff));
 }
 // 验证过旧和无日期记录各有忽略提示，阈值上的考试仍可保存，来源关闭不等于已完成。
 #[tokio::test]
 async fn cutoff_mapper_counts_ignored_records_and_persists_boundary_record() {
  let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();
  let store=LocalStore::open(root.path(),&id,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"s".repeat(32)}).await.unwrap();
  let current=store.load_workspace(&id).await.unwrap();
  let observed=chrono::DateTime::parse_from_rfc3339("2026-12-08T12:00:00+08:00").unwrap().to_utc();
  let mut record=XxtRecord{id:"boundary".into(),title:"Boundary".into(),notes:String::new(),due:Some("2026-12-01T12:00:00+08:00".into()),date:None,due_estimate:None,category:"exams".into(),url:String::new(),completed:false,start:None,source_completed:Some(false),source_closed:true};
  let mut records=vec![record.clone()];
  record.id="old".into();record.due=Some("2026-12-01T11:59:59+08:00".into());records.push(record.clone());
  record.id="untimed".into();record.due=None;records.push(record);
  let snapshot=XxtSnapshot{account_key:"account".into(),account_label:"Student".into(),records};
  let (commands,notes)=map_records_detail_at(&current,&snapshot,false,observed);
  assert_eq!(commands.iter().filter(|c|c.kind==EntityKind::Task).count(),1);
  assert_eq!(notes,vec!["已忽略 1 项无开始时间、截止时间或日期的学习通作业／考试","已忽略 1 项早于一周前的学习通任务（已存任务仅同步明确已提交状态）"]);
  let preview=store.preview_import(ImportDraft{workspace_id:id,generation:"cutoff".into(),fingerprint:"cutoff".into(),commands}).await.unwrap();
  let saved=store.apply_import(&preview.preview_id).await.unwrap();
  let task=saved.entities.iter().find(|e|e.kind==EntityKind::Task).unwrap();
  assert_eq!(task.versions[0].payload.as_ref().unwrap()["status"],"todo");
 }
 // 验证已提交作业初次导入即完成，后续读取仍能同步提交状态和未被改动的标题。
 #[tokio::test]
 async fn completed_assignment_starts_done_and_subsequent_sync_reconciles_submission() {
  let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();
  let store=LocalStore::open(root.path(),&id,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"s".repeat(32)}).await.unwrap();
  let current=store.load_workspace(&id).await.unwrap();
  let mut snapshot=XxtSnapshot{account_key:"account".into(),account_label:"Student".into(),records:vec![XxtRecord{id:"submitted-work".into(),title:"Submitted assignment".into(),notes:String::new(),due:None,date:Some("2026-12-01".into()),due_estimate:None,category:"assignments".into(),url:"https://mooc1.chaoxing.com/work".into(),completed:true,start:None,source_completed:Some(true),source_closed:false}]};
  let commands=map_records(&current,&snapshot);
  let preview=store.preview_import(ImportDraft{workspace_id:id,generation:"first-consent".into(),fingerprint:"submitted".into(),commands}).await.unwrap();
  let workspace=store.apply_import(&preview.preview_id).await.unwrap();
  let task=workspace.entities.iter().find(|e|e.kind==EntityKind::Task).unwrap();
  assert_eq!(task.versions[0].payload.as_ref().unwrap()["status"],"done");
  let mut payload=task.versions[0].payload.clone().unwrap();payload["status"]=json!("in_progress");
  let edited=store.commit(Command{id:task.id.clone(),kind:EntityKind::Task,deleted:false,payload:Some(payload)},task.revision).await.unwrap();
  snapshot.records[0].title="Updated source title".into();
  let commands=map_records(&edited,&snapshot);
  let update=commands.iter().find(|command|command.id==task.id).unwrap();
  assert_eq!(update.payload.as_ref().unwrap()["status"],"done");
  assert_eq!(update.payload.as_ref().unwrap()["title"],"Updated source title");
 }
}

#[cfg(test)]
mod race_tests {
 use super::*;
 use crate::local_store::{Identity,LocalStore};
 use uuid::Uuid;
 // 验证映射后、创建预览前发生的本地删除会使旧命令过期，防止任务被恢复。
 #[tokio::test]
 async fn mapped_commands_are_rejected_if_a_local_tombstone_arrives_before_preview() {
  let root=tempfile::tempdir().unwrap();let id=Uuid::new_v4().to_string();
  let store=LocalStore::open(root.path(),&id,Identity{device_id:Uuid::new_v4().to_string(),secure_binding:"s".repeat(32)}).await.unwrap();
  let empty=store.load_workspace(&id).await.unwrap();
  let mut remote=XxtSnapshot{account_key:"account".into(),account_label:"Student".into(),records:vec![XxtRecord{id:"race-work".into(),title:"Original".into(),notes:String::new(),due:None,date:Some("2026-12-01".into()),due_estimate:None,category:"assignments".into(),url:"https://mooc1.chaoxing.com/work".into(),completed:false,start:None,source_completed:Some(false),source_closed:false}]};
  let preview=store.preview_import(ImportDraft{workspace_id:id.clone(),generation:"first".into(),fingerprint:"initial".into(),commands:map_records(&empty,&remote)}).await.unwrap();
  let current=store.apply_import(&preview.preview_id).await.unwrap();
  remote.records[0].title="Changed upstream".into();
  let stale_commands=map_records(&current,&remote);
  let task=current.entities.iter().find(|e|e.kind==EntityKind::Task).unwrap();
  let deleted=store.commit(Command{id:task.id.clone(),kind:EntityKind::Task,deleted:true,payload:None},task.revision).await.unwrap();
  let stale_preview=store.preview_import(ImportDraft{workspace_id:id.clone(),generation:"racing".into(),fingerprint:"stale-mapping".into(),commands:stale_commands}).await.unwrap();
  assert_eq!(mapped_revision(&current,&stale_preview).unwrap_err(),"PREVIEW_STALE");
  let actual=store.load_workspace(&id).await.unwrap();
  assert_eq!(actual,deleted);
  assert!(actual.entities.iter().find(|e|e.id==task.id).unwrap().versions[0].deleted);
 }
 // 验证确认新授权会通知旧读取取消，并使旧代次下的授权失效。
 #[test]
 fn replacement_consent_cancels_old_fetch_and_invalidates_its_lease() {
  let (cancel,receiver)=tokio::sync::watch::channel(());
  let mut i=Inner{workspace:"workspace".into(),epoch:4,session_epoch:0,generation:7,grant:Some(Grant{version:2,grant_id:"grant".into(),with_default_reminders:false,next_run_at:None,last_run_at:None,status:XxtStatus{connected:true,enabled:true,categories:vec!["assignments".into()],..Default::default()},account:"account".into(),cookies:vec![],applied:true,credentials:None}),client:None,remember:false,previews:HashMap::new()};
  apply_consent(&mut i,&cancel,false,60,vec!["notices".into()]);
  assert!(receiver.has_changed().unwrap());
  assert!(!lease_valid(&i.workspace,i.epoch,i.generation,"workspace",4,7,4,true));
  let grant=i.grant.unwrap();
  assert!(!grant.status.enabled);assert_eq!(grant.status.categories,vec!["notices"]);assert_eq!(grant.status.interval_minutes,60);
 }
}

#[cfg(test)]
pub(crate) mod automation_settings_tests {
 use super::*;
 use crate::{local_store::{Identity,reminders::{XxtAutomationPatch,XxtAutomationSettings}},native_storage::{NativeStorage,StorageError}};
 use std::{future::Future,path::Path,sync::Mutex as StdMutex};
 #[derive(Default)]
 pub(crate) struct Storage {
  pub(crate) fail_store:std::sync::atomic::AtomicBool,
  values:StdMutex<HashMap<String,Vec<u8>>>,
  identities:StdMutex<HashMap<uuid::Uuid,Identity>>,
  pub(crate) load_barrier:StdMutex<Option<(tokio::sync::oneshot::Sender<()>,std::sync::mpsc::Receiver<()>)>>,
 }
 impl NativeStorage for Storage {
  // 按工作区查找测试设备身份，仅在允许创建时生成并保存新身份。
  fn identity(&self,_:&Path,id:uuid::Uuid,create:bool,_:bool)->std::result::Result<Identity,StorageError>{
   let mut identities=self.identities.lock().unwrap();
   if let Some(identity)=identities.get(&id){return Ok(identity.clone())}
   if !create{return Err(StorageError("IDENTITY_MISSING"))}
   let identity=Identity{device_id:uuid::Uuid::new_v4().to_string(),secure_binding:"test-secure-binding-01234567890123456789".into()};
   identities.insert(id,identity.clone());Ok(identity)
  }
  // 读取内存中的测试存储项；如设置了屏障，先通知测试并等待放行。
  fn load(&self,_:&Path,key:&str)->std::result::Result<Option<Vec<u8>>,StorageError>{
   let barrier=self.load_barrier.lock().unwrap().take();
   if let Some((entered,release))=barrier{let _=entered.send(());release.recv().unwrap();}
   Ok(self.values.lock().unwrap().get(key).cloned())
  }
  // 将测试数据保存在内存中，也可按测试设置模拟存储不可用。
  fn store(&self,_:&Path,key:&str,bytes:&[u8])->std::result::Result<(),StorageError>{if self.fail_store.load(std::sync::atomic::Ordering::SeqCst){return Err(StorageError("TEST_STORAGE_UNAVAILABLE"))}self.values.lock().unwrap().insert(key.into(),bytes.to_vec());Ok(())}
  // 从测试用内存存储中移除指定记录。
  fn remove(&self,_:&Path,key:&str)->std::result::Result<(),StorageError>{self.values.lock().unwrap().remove(key);Ok(())}
 }
 // 创建共享同一内存安全存储的临时目录、工作区和学习通服务。
 pub(crate) async fn fixture()->(tempfile::TempDir,Arc<WorkspaceRuntime>,Arc<Storage>,Arc<XxtSync>){
  let directory=tempfile::tempdir().unwrap();let storage=Arc::new(Storage::default());
  let workspace=WorkspaceRuntime::get_or_open(directory.path().into(),storage.clone(),true).await.unwrap();
  let xxt=XxtSync::new(workspace.clone(),SecureVault::new(workspace.root.clone(),storage.clone()));
  (directory,workspace,storage,xxt)
 }
 // 单次轮询指定异步操作，并断言它尚未完成，以便测试控制并发次序。
 async fn pending<F:Future>(future:std::pin::Pin<&mut F>){
  let mut future=future;
  std::future::poll_fn(|cx|{assert!(future.as_mut().poll(cx).is_pending());std::task::Poll::Ready(())}).await;
 }
 // 构造只更新通知和精确提醒字段的补丁，不改变后台开关。
 fn patch(notifications:Option<bool>,exact:Option<bool>)->AutomationSettingsUpdate{
  AutomationSettingsUpdate::Patch(XxtAutomationPatch{background_enabled:None,system_notifications_enabled:notifications,exact_reminders_enabled:exact})
 }
 // 验证等待工作区操作锁期间切换工作区后，原请求不会修改任何工作区。
 #[tokio::test]
 async fn expected_workspace_is_checked_after_waiting_for_operation(){
  let (_directory,workspace,_storage,xxt)=fixture().await;
  let a=workspace.active.read().await.clone();let b=workspace.store(&uuid::Uuid::new_v4().to_string(),true).await.unwrap();
  let operation=workspace.operation.lock().await;
  let update=xxt.update_automation_settings(a.workspace_id(),patch(Some(true),None),false);tokio::pin!(update);
  pending(update.as_mut()).await;
  workspace.select_locked(b.clone()).await.unwrap();drop(operation);
  assert_eq!(update.await.unwrap_err(),"WORKSPACE_MISMATCH");
  assert_eq!(a.load_xxt_automation_settings().await.unwrap(),XxtAutomationSettings::default());
  assert_eq!(b.load_xxt_automation_settings().await.unwrap(),XxtAutomationSettings::default());
 }
 // 验证写入期间禁止切换工作区，独立补丁互不覆盖，并检查后台授权和平台限制。
 #[tokio::test]
 async fn write_holds_operation_and_independent_patches_preserve_other_fields(){
  let (_directory,workspace,_storage,xxt)=fixture().await;
  let a=workspace.active.read().await.clone();let b=workspace.store(&uuid::Uuid::new_v4().to_string(),true).await.unwrap();
  let gate=a.gate.lock().await;
  let update=xxt.update_automation_settings(a.workspace_id(),patch(Some(true),None),true);tokio::pin!(update);pending(update.as_mut()).await;
  let switch=async{let _operation=workspace.operation.lock().await;workspace.select_locked(b.clone()).await.unwrap();};tokio::pin!(switch);pending(switch.as_mut()).await;
  drop(gate);update.await.unwrap();switch.await;
  assert!(a.load_xxt_automation_settings().await.unwrap().system_notifications_enabled);
  assert_eq!(b.load_xxt_automation_settings().await.unwrap(),XxtAutomationSettings::default());
  {let _operation=workspace.operation.lock().await;workspace.select_locked(a.clone()).await.unwrap();}
  xxt.update_automation_settings(a.workspace_id(),patch(None,Some(true)),true).await.unwrap();
  assert_eq!(a.load_xxt_automation_settings().await.unwrap(),XxtAutomationSettings{background_enabled:false,system_notifications_enabled:true,exact_reminders_enabled:true});
  assert!(xxt.update_automation_settings(a.workspace_id(),AutomationSettingsUpdate::ToggleBackground,true).await.is_err());
  // 即使后台同步已经启用，也不能以此为由阻止离线修改通知设置。
  a.configure_xxt_automation(XxtAutomationSettings{background_enabled:true,system_notifications_enabled:true,exact_reminders_enabled:true}).await.unwrap();
  xxt.update_automation_settings(a.workspace_id(),patch(Some(false),None),true).await.unwrap();
  let (_,next)=xxt.update_automation_settings(a.workspace_id(),AutomationSettingsUpdate::ToggleBackground,true).await.unwrap();
  assert_eq!(next,XxtAutomationSettings{background_enabled:false,system_notifications_enabled:false,exact_reminders_enabled:true});
  assert!(xxt.update_automation_settings(a.workspace_id(),patch(None,Some(true)),false).await.is_err());
  xxt.status().await.unwrap();
  {
   let mut inner=xxt.inner.lock().await;
   inner.remember=true;
   inner.grant=Some(Grant{version:2,grant_id:"fixture-grant".into(),with_default_reminders:false,next_run_at:None,last_run_at:None,status:XxtStatus{enabled:true,..Default::default()},account:"fixture".into(),cookies:vec![],applied:true,credentials:None});
  }
  let (notification,background)=tokio::join!(
   xxt.update_automation_settings(a.workspace_id(),patch(Some(true),None),true),
   xxt.update_automation_settings(a.workspace_id(),AutomationSettingsUpdate::ToggleBackground,true)
  );
  notification.unwrap();background.unwrap();
  assert_eq!(a.load_xxt_automation_settings().await.unwrap(),XxtAutomationSettings{background_enabled:true,system_notifications_enabled:true,exact_reminders_enabled:true});
 }
}

#[cfg(test)]
mod credential_tests {
 use super::*;
 use super::automation_settings_tests::fixture;
 const PROFILE:&str="<html><script>var uid = '42';</script><span aria-label=\"账号：合成账号\"></span></html>";
 const EXPIRED:&str="<html><form action=\"https://passport2.chaoxing.com/fanyalogin\"></form></html>";
 // 用给定的合成响应构造读取测试客户端，无需连接真实服务。
 fn client(bodies:Vec<&str>)->XxtClient{XxtClient::fixture(bodies.into_iter().map(|body|("/base".into(),body.into())).collect())}
 // 构造能完成身份验证并完整读取空通知列表的合成客户端。
 fn complete_client()->XxtClient{XxtClient::fixture(vec![("/base".into(),PROFILE.into()),("/base".into(),PROFILE.into()),("/pc/notice/getNoticeList".into(),r#"{"status":true,"notices":{"list":[],"lastPage":true}}"#.into())])}
 // 用合成账号连接当前测试工作区，并可选择是否记住登录。
 async fn connect(service:&XxtSync,workspace:&WorkspaceRuntime,remember:bool){
  *service.login_fixture.lock().await=Some(Ok(client(vec![PROFILE])));
  let id=workspace.current().await.unwrap().workspace_id;
  service.connect_password("synthetic-account".into(),"synthetic-password".into(),id,workspace.generation(),remember).await.unwrap();
 }
 // 为已连接的测试账号预置已确认的通知同步授权。
 async fn authorize(service:&XxtSync){
  let mut i=service.inner.lock().await;let g=i.grant.as_mut().unwrap();g.applied=true;g.status.enabled=true;g.status.categories=vec!["notices".into()];service.save(&i).await.unwrap();
 }
 // 验证从预览到再次同步的流程在本地编辑后仍能继续，且只有选择记住登录才会持久化。
 #[tokio::test]
 async fn complete_flow_preserves_memory_and_remembered_sessions_across_business_edits(){
  for remember in [false,true] {
   let (_root,workspace,_storage,service)=fixture().await;
   *service.login_fixture.lock().await=Some(Ok(XxtClient::fixture(vec![
    ("/base".into(),PROFILE.into()),
    ("/base".into(),PROFILE.into()),
    ("/pc/notice/getNoticeList".into(),r#"{"status":true,"notices":{"list":[],"lastPage":true}}"#.into()),
    ("/base".into(),PROFILE.into()),
    ("/pc/notice/getNoticeList".into(),r#"{"status":true,"notices":{"list":[],"lastPage":true}}"#.into()),
   ])));
   let id=workspace.current().await.unwrap().workspace_id;
   service.connect_password("synthetic-account".into(),"synthetic-password".into(),id.clone(),workspace.generation(),remember).await.unwrap();
   let preview=service.preview(vec!["notices".into()],false,None).await.unwrap();
   let update=service.apply(preview.preview.preview_id,true,30).await.unwrap();
   assert!(update.status.connected);
   let status=service.status().await.unwrap();assert!(status.connected);assert_eq!(status.remembered,remember);assert_eq!(status.categories,vec!["notices"]);
   let (epoch,generation)={let i=service.inner.lock().await;(i.epoch,i.generation)};
   let store=workspace.expected(&id).await.unwrap();
   store.commit(Command{id:uuid::Uuid::new_v4().to_string(),kind:EntityKind::Task,deleted:false,payload:Some(json!({"title":"Local edit","status":"todo"}))},0).await.unwrap();
   workspace.invalidate();
   assert!(service.status().await.unwrap().connected);
   {let i=service.inner.lock().await;assert!(check(&i,&workspace,&id,epoch,generation).is_err());}
   let update=service.now(false,None).await.unwrap();assert!(update.status.connected);
   let status=service.status().await.unwrap();assert!(status.connected);assert!(status.enabled);assert_eq!(status.categories,vec!["notices"]);assert_eq!(status.remembered,remember);
   assert_eq!(service.vault.load_async(format!("xxt:{id}")).await.unwrap().is_some(),remember);
  }
 }
 // 验证本地数据变更会通知读取取消并使预览失效，但不会撤销已有连接状态。
 #[tokio::test]
 async fn business_mutation_cancels_reads_and_previews_without_revoking_consent(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,false).await;
  service.inner.lock().await.client=Some(Arc::new(XxtClient::fixture(vec![
   ("/base".into(),PROFILE.into()),
   ("/pc/notice/getNoticeList".into(),r#"{"status":true,"notices":{"list":[],"lastPage":true}}"#.into()),
  ])));
  let preview=service.preview(vec!["notices".into()],false,None).await.unwrap();
  let epoch=workspace.generation();
  let changed=epoch_changed(&workspace,epoch);tokio::pin!(changed);
  assert!(tokio::time::timeout(Duration::from_millis(1),changed.as_mut()).await.is_err());
  workspace.invalidate();
  tokio::time::timeout(Duration::from_secs(1),changed).await.unwrap();
  assert!(service.apply(preview.preview.preview_id,false,30).await.is_err());
  let status=service.status().await.unwrap();assert!(status.connected);assert!(!status.enabled);assert!(status.categories.is_empty());
 }
 // 验证会话重置或切出再切回工作区后，不会沿用只保存在内存中的登录。
 #[tokio::test]
 async fn destructive_reset_and_switch_round_trip_discard_memory_authentication(){
  for switch in [false,true] {
   let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,false).await;authorize(&service).await;
   let (id,epoch,generation)={let i=service.inner.lock().await;(i.workspace.clone(),i.epoch,i.generation)};
   if switch {
    let a=workspace.expected(&id).await.unwrap();let b=workspace.store(&uuid::Uuid::new_v4().to_string(),true).await.unwrap();
    let _operation=workspace.operation.lock().await;workspace.select_locked(b).await.unwrap();workspace.select_locked(a).await.unwrap();
   }else{workspace.invalidate_session();}
   {let i=service.inner.lock().await;assert!(check(&i,&workspace,&id,epoch,generation).is_err());}
   assert!(!service.status().await.unwrap().connected);
   assert!(service.now(false,None).await.is_err());
  }
 }
 // 验证会话重置后从安全存储恢复授权，不复用原先内存中的客户端或授权。
 #[tokio::test]
 async fn destructive_reset_reloads_persisted_consent_instead_of_reusing_live_grant(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;authorize(&service).await;
  let client=service.inner.lock().await.client.clone().unwrap();
  let id=workspace.current().await.unwrap().workspace_id;
  let key=format!("xxt:{id}");
  let mut grant:Grant=serde_json::from_slice(&service.vault.load_async(key.clone()).await.unwrap().unwrap()).unwrap();
  grant.applied=false;grant.status.enabled=false;grant.status.categories.clear();
  service.vault.store_async(key.clone(),zeroize::Zeroizing::new(serde_json::to_vec(&grant).unwrap())).await.unwrap();
  workspace.invalidate_session();
  let status=service.status().await.unwrap();assert!(status.connected);assert!(status.remembered);assert!(!status.enabled);assert!(status.categories.is_empty());
  assert!(!Arc::ptr_eq(&client,service.inner.lock().await.client.as_ref().unwrap()));
  assert!(service.now(false,None).await.is_err());
  service.vault.remove_async(key).await.unwrap();workspace.invalidate_session();
  assert!(!service.status().await.unwrap().connected);
 }
 // 验证记住的凭据能恢复但不会经公开状态泄露，且断开连接不修改工作区任务。
 #[tokio::test]
 async fn remembered_credentials_restore_privately_and_disconnect_preserves_workspace(){
  let (_root,workspace,_storage,service)=fixture().await;let before=workspace.current().await.unwrap();
  connect(&service,&workspace,true).await;
  let status=service.status().await.unwrap();assert!(status.credentials_saved);assert!(!status.enabled);
  let public=serde_json::to_string(&status).unwrap();assert!(!public.contains("synthetic-account"));assert!(!public.contains("synthetic-password"));
  let restored=XxtSync::new(workspace.clone(),service.vault.clone());assert!(restored.status().await.unwrap().credentials_saved);
  let i=restored.inner.lock().await;assert!(!i.grant.as_ref().unwrap().applied);drop(i);
  service.disconnect().await.unwrap();assert!(service.vault.load_async(format!("xxt:{}",before.workspace_id)).await.unwrap().is_none());assert_eq!(workspace.current().await.unwrap(),before);
 }
 // 验证不记住登录时不会持久化凭据或会话，新实例无法恢复该连接。
 #[tokio::test]
 async fn memory_login_never_stores_credentials_or_cookie_grant(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,false).await;
  assert!(!service.status().await.unwrap().credentials_saved);
  let id=workspace.current().await.unwrap().workspace_id;assert!(service.vault.load_async(format!("xxt:{id}")).await.unwrap().is_none());
  assert!(!XxtSync::new(workspace,service.vault.clone()).status().await.unwrap().connected);
 }
 // 验证读取遇到会话过期只续登一次，并保留原授权标识和代次。
 #[tokio::test]
 async fn expired_fetch_renews_once_without_changing_consent_or_lease(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;authorize(&service).await;
  let (generation,grant_id)={let mut i=service.inner.lock().await;i.client=Some(Arc::new(client(vec![EXPIRED])));(i.generation,i.grant.as_ref().unwrap().grant_id.clone())};
  *service.login_fixture.lock().await=Some(Ok(complete_client()));
  let update=service.now(true,None).await.unwrap();assert!(update.status.enabled);assert!(update.status.credentials_saved);
  let i=service.inner.lock().await;assert_eq!(i.generation,generation);assert_eq!(i.grant.as_ref().unwrap().grant_id,grant_id);assert!(i.grant.as_ref().unwrap().applied);
 }
 // 验证前后台续登遇到临时网络故障时只暂停自动同步，凭据在切换工作区和重启后仍可用于手动同步。
 #[tokio::test]
 async fn temporary_login_network_failure_preserves_credentials_across_workspace_switch_and_restart(){
  for background in [false,true] {
   let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;authorize(&service).await;
   let before=workspace.current().await.unwrap();let id=before.workspace_id.clone();
   workspace.expected(&id).await.unwrap().configure_xxt_automation(crate::local_store::reminders::XxtAutomationSettings{background_enabled:true,..Default::default()}).await.unwrap();
   let grant_id=service.inner.lock().await.grant.as_ref().unwrap().grant_id.clone();
   service.inner.lock().await.client=Some(Arc::new(client(vec![EXPIRED])));
   let error="XXT_LOGIN_NETWORK: 合成临时登录网络故障";
   *service.login_fixture.lock().await=Some(Err(error.into()));
   let actual=if background{service.run_background(&id,&grant_id,"network-failure",Duration::from_secs(100)).await.err().unwrap()}else{service.now(true,None).await.err().unwrap()};
   assert_eq!(actual,error);assert_eq!(workspace.current().await.unwrap(),before);
   let a=workspace.expected(&id).await.unwrap();let b=workspace.store(&uuid::Uuid::new_v4().to_string(),true).await.unwrap();
   {let _operation=workspace.operation.lock().await;workspace.select_locked(b).await.unwrap();}
   assert!(!service.status().await.unwrap().connected);
   {let _operation=workspace.operation.lock().await;workspace.select_locked(a).await.unwrap();}
   let status=service.status().await.unwrap();assert!(status.connected);assert!(status.credentials_saved);assert!(!status.enabled);assert_eq!(status.last_error.as_deref(),Some(error));
   let restarted=XxtSync::new(workspace.clone(),service.vault.clone());
   let status=restarted.status().await.unwrap();assert!(status.connected);assert!(status.credentials_saved);assert!(!status.enabled);assert_eq!(status.last_error.as_deref(),Some(error));
   {let mut i=restarted.inner.lock().await;assert_eq!(i.grant.as_ref().unwrap().grant_id,grant_id);assert!(i.grant.as_ref().unwrap().applied);i.client=Some(Arc::new(client(vec![EXPIRED])));}
   *restarted.login_fixture.lock().await=Some(Ok(complete_client()));
   let update=restarted.now(false,None).await.unwrap();assert!(update.status.connected);assert!(update.status.credentials_saved);assert!(!update.status.enabled);assert!(update.status.last_error.is_none());
  }
 }
 // 验证续登身份页异常或读取失败时不写入任务、不撤销凭据，重启后仍能手动同步。
 #[tokio::test]
 async fn renewal_authenticate_non_auth_page_and_read_failure_preserve_credentials(){
  for (bodies,expected) in [(vec!["<html>服务暂不可用</html>"],"无法验证学习通账号：缺少 uid，请重新登录"),(vec![],"测试transport未配置响应")] {
   let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;authorize(&service).await;
   let before=workspace.current().await.unwrap();service.inner.lock().await.client=Some(Arc::new(client(vec![EXPIRED])));
   *service.login_fixture.lock().await=Some(Ok(client(bodies)));
   let error=service.now(true,None).await.err().unwrap();
   assert_eq!(error,expected);assert!(!crate::xxt_auth::is_auth_expired(&error));assert_eq!(workspace.current().await.unwrap(),before);
   let restarted=XxtSync::new(workspace.clone(),service.vault.clone());let status=restarted.status().await.unwrap();
   assert!(status.connected);assert!(status.credentials_saved);assert!(!status.enabled);assert_eq!(status.last_error.as_deref(),Some(error.as_str()));assert!(restarted.inner.lock().await.grant.as_ref().unwrap().credentials.is_some());
   restarted.inner.lock().await.client=Some(Arc::new(client(vec![EXPIRED])));*restarted.login_fixture.lock().await=Some(Ok(complete_client()));
   assert!(restarted.now(false,None).await.unwrap().status.credentials_saved);
  }
 }
 // 验证续登后仍判定会话过期或发现账号已变时会撤销保存的凭据，重启后也不会再尝试续登。
 #[tokio::test]
 async fn renewal_authenticate_expiry_and_account_change_revoke_saved_credentials(){
  for body in [EXPIRED,"<script>var uid = '43';</script>"] {
   let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;authorize(&service).await;
   let before=workspace.current().await.unwrap();service.inner.lock().await.client=Some(Arc::new(client(vec![EXPIRED])));
   *service.login_fixture.lock().await=Some(Ok(client(vec![body])));
   let error=service.now(true,None).await.err().unwrap();assert_eq!(workspace.current().await.unwrap(),before);
   if body==EXPIRED{assert!(crate::xxt_auth::is_auth_expired(&error));}else{assert!(error.contains("账号已改变"));}
   let restarted=XxtSync::new(workspace,service.vault.clone());let status=restarted.status().await.unwrap();
   assert!(!status.connected);assert!(!status.credentials_saved);assert!(!status.enabled);assert!(restarted.inner.lock().await.grant.as_ref().unwrap().credentials.is_none());
   *restarted.login_fixture.lock().await=Some(Ok(complete_client()));assert!(restarted.now(false,None).await.is_err());assert!(restarted.login_fixture.lock().await.is_some());
  }
 }
 // 验证续登身份与原账号不一致时不写入工作区，后续必须由用户重新连接。
 #[tokio::test]
 async fn wrong_renewal_identity_never_writes_business_and_requires_explicit_reconnect(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;authorize(&service).await;
  let before=workspace.current().await.unwrap();service.inner.lock().await.client=Some(Arc::new(client(vec![EXPIRED])));
  *service.login_fixture.lock().await=Some(Ok(client(vec!["<script>var uid = '43';</script>"])));
  assert!(service.now(true,None).await.is_err());assert_eq!(workspace.current().await.unwrap(),before);
  let status=service.status().await.unwrap();assert!(!status.enabled);assert!(!status.connected);assert!(!status.credentials_saved);
  *service.login_fixture.lock().await=Some(Err("XXT_LOGIN_REJECTED: 合成拒绝".into()));assert!(service.now(true,None).await.is_err());assert!(service.login_fixture.lock().await.is_some());
 }
 // 验证新的连接被拒绝时，原来有效的连接和授权不受影响。
 #[tokio::test]
 async fn rejected_connect_retains_existing_valid_grant(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;let before=service.inner.lock().await.grant.as_ref().unwrap().grant_id.clone();
  *service.login_fixture.lock().await=Some(Err("XXT_LOGIN_REJECTED: 合成拒绝".into()));
  let id=workspace.current().await.unwrap().workspace_id;assert!(service.connect_password("new-synthetic".into(),"rejected-synthetic".into(),id,workspace.generation(),true).await.is_err());
  assert!(service.status().await.unwrap().connected);assert_eq!(service.inner.lock().await.grant.as_ref().unwrap().grant_id,before);
 }
 // 验证续登成功后若同一次读取再次遇到会话过期，不会再次续登。
 #[tokio::test]
 async fn renewed_session_cannot_retry_expiry_in_same_flight(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;authorize(&service).await;
  service.inner.lock().await.client=Some(Arc::new(client(vec![EXPIRED])));
  *service.login_fixture.lock().await=Some(Ok(client(vec![PROFILE,EXPIRED])));
  assert!(service.now(true,None).await.is_err());assert!(!service.status().await.unwrap().connected);assert!(!service.status().await.unwrap().credentials_saved);
 }
 // 验证取消操作或切换工作区后，旧登录请求的结果不能覆盖现有凭据。
 #[tokio::test]
 async fn cancelled_or_switched_install_cannot_replace_old_credentials(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;
  let (id,epoch,generation,cancel_epoch)={let i=service.inner.lock().await;(i.workspace.clone(),i.epoch,i.generation,service.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst))};
  service.cancel();
  assert!(service.install_client(Arc::new(client(vec![])),("43".into(),"Other".into()),None,id.clone(),epoch,generation,cancel_epoch,true).await.is_err());
  assert_eq!(service.inner.lock().await.grant.as_ref().unwrap().account,"42");
  let b=workspace.store(&uuid::Uuid::new_v4().to_string(),true).await.unwrap();{let _operation=workspace.operation.lock().await;workspace.select_locked(b).await.unwrap();}
  assert!(service.install_client(Arc::new(client(vec![])),("43".into(),"Other".into()),None,id,epoch,generation,service.cancel_epoch.load(std::sync::atomic::Ordering::SeqCst),true).await.is_err());
  assert!(!service.status().await.unwrap().connected);
 }
 // 验证 Android 后台续登会丢弃旧读取检查点，断开后重启也不能使用原后台授权。
 #[tokio::test]
 async fn android_batch_renewal_discards_old_checkpoint_and_revocation_survives_restart(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;authorize(&service).await;
  let id=workspace.current().await.unwrap().workspace_id;
  workspace.expected(&id).await.unwrap().configure_xxt_automation(crate::local_store::reminders::XxtAutomationSettings{background_enabled:true,..Default::default()}).await.unwrap();
  let grant_id=service.inner.lock().await.grant.as_ref().unwrap().grant_id.clone();
  let cursor=XxtFetchCursor::new(vec!["notices".into()]).unwrap();let mut encoded=serde_json::to_value(cursor).unwrap();encoded["account_key"]=json!("43");let cursor:XxtFetchCursor=serde_json::from_value(encoded).unwrap();
  service.checkpoint(&id,FetchManifest{run_id:"old-run".into(),grant_id:grant_id.clone(),account:"42".into(),categories:vec!["notices".into()],created_at:chrono::Utc::now(),pages:vec![]},&cursor).await.unwrap();
  service.inner.lock().await.client=Some(Arc::new(client(vec![EXPIRED])));*service.login_fixture.lock().await=Some(Ok(complete_client()));
  assert!(matches!(service.run_background(&id,&grant_id,"new-run",Duration::from_secs(100)).await.unwrap(),BackgroundResult::Complete{..}));
  assert!(service.vault.load_async(format!("xxt-fetch:{id}")).await.unwrap().is_none());
  service.disconnect().await.unwrap();
  let restarted=XxtSync::new(workspace,service.vault.clone());assert!(restarted.run_background(&id,&grant_id,"late-run",Duration::from_secs(100)).await.is_err());
 }
 // 验证需要本人处理的续登失败会清除已保存的秘密，重启后也不再自动尝试。
 #[tokio::test]
 async fn rejected_renewal_removes_secret_and_does_not_retry_after_restart(){
  for error in ["XXT_LOGIN_VERIFY: 请本人验证","XXT_LOGIN_REJECTED: 合成密码拒绝","XXT_LOGIN_UPDATE: 请更新资料"] {
   let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;authorize(&service).await;
   let before=workspace.current().await.unwrap();service.inner.lock().await.client=Some(Arc::new(client(vec![EXPIRED])));
   *service.login_fixture.lock().await=Some(Err(error.into()));
   assert_eq!(service.now(true,None).await.err().unwrap(),error);assert_eq!(workspace.current().await.unwrap(),before);
   let restarted=XxtSync::new(workspace,service.vault.clone());let status=restarted.status().await.unwrap();assert!(!status.connected);assert!(!status.credentials_saved);assert!(!status.enabled);assert_eq!(status.last_error.as_deref(),Some(error));assert!(restarted.inner.lock().await.grant.as_ref().unwrap().credentials.is_none());
   *restarted.login_fixture.lock().await=Some(Err("XXT_LOGIN_REJECTED: 不应调用".into()));assert!(restarted.now(false,None).await.is_err());assert!(restarted.login_fixture.lock().await.is_some());
  }
 }
 // 验证前台读取只在开始保存前可取消，且取消不会撤销已有的同步授权。
 #[tokio::test]
 async fn foreground_cancellation_preserves_consent_and_cannot_cancel_protected_save(){
  for stage in ["starting","authenticating","preparing","saving"] {
   let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,true).await;authorize(&service).await;
   service.inner.lock().await.client=Some(Arc::new(XxtClient::fixture(vec![("/base".into(),PROFILE.into()),("/pc/notice/getNoticeList".into(),r#"{"status":true,"notices":{"list":[],"lastPage":true}}"#.into())])));
   let before=workspace.current().await.unwrap();let target=service.clone();let accepted=Arc::new(std::sync::Mutex::new(None));let received=accepted.clone();
   let observer=crate::xxt_progress::ReadObserver::new(format!("operation-{stage}"),move |p|{if p.stage==stage{*received.lock().unwrap()=Some(target.cancel_read(&p.operation_id));if stage=="saving"{assert!(!p.cancellable);}}});
   let result=service.now(false,Some(observer)).await;
   assert_eq!(*accepted.lock().unwrap(),Some(stage!="saving"));
   if stage=="saving"{assert!(result.is_ok());}else{assert!(result.err().unwrap().starts_with("XXT_READ_CANCELLED"));assert_eq!(workspace.current().await.unwrap(),before);}
   let status=service.status().await.unwrap();assert!(status.connected);assert!(status.enabled);assert!(status.credentials_saved);assert!(!service.cancel_read(&format!("operation-{stage}")));
  }
 }
 // 验证取消、错误和任务中止都会清理对应的操作登记，忙碌时提交的新请求不会抢占它。
 #[tokio::test]
 async fn foreground_error_drop_and_single_flight_clear_only_matching_registration(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,false).await;
  let (started,mut starting)=tokio::sync::mpsc::unbounded_channel();
  let observer=crate::xxt_progress::ReadObserver::new("held".into(),move |p|{if p.stage=="starting"{let _=started.send(());}});
  let lock=service.inner.lock().await;let active=service.clone();let task=tokio::spawn(async move{active.preview(vec!["notices".into()],false,Some(observer)).await});
  starting.recv().await.unwrap();
  let newer=crate::xxt_progress::ReadObserver::new("newer".into(),|_|panic!("busy operation must not start"));
  assert!(service.preview(vec!["notices".into()],false,Some(newer)).await.is_err());assert!(!service.cancel_read("newer"));assert!(service.cancel_read("held"));assert!(task.await.unwrap().err().unwrap().starts_with("XXT_READ_CANCELLED"));drop(lock);assert!(!service.cancel_read("held"));
  let observer=crate::xxt_progress::ReadObserver::new("error".into(),|_|{});
  assert!(service.preview(vec![],false,Some(observer)).await.is_err());assert!(!service.cancel_read("error"));
  let lock=service.inner.lock().await;let active=service.clone();let (started,mut starting)=tokio::sync::mpsc::unbounded_channel();let observer=crate::xxt_progress::ReadObserver::new("drop".into(),move |p|{if p.stage=="starting"{let _=started.send(());}});let task=tokio::spawn(async move{active.preview(vec!["notices".into()],false,Some(observer)).await});starting.recv().await.unwrap();task.abort();assert!(task.await.err().unwrap().is_cancelled());drop(lock);assert!(!service.cancel_read("drop"));
 }
 // 验证完整手动读取能在预览中提示来源缺失，并在确认保存或直接同步后将旧任务标为完成。
 #[tokio::test]
 async fn complete_scoped_manual_read_reconciles_missing_imported_task_in_preview_and_saved_update(){
  for preview_first in [false,true] {
   let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,false).await;
   let id=workspace.current().await.unwrap().workspace_id;let store=workspace.expected(&id).await.unwrap();let current=store.load_workspace(&id).await.unwrap();
   let snapshot=XxtSnapshot{account_key:"42".into(),account_label:String::new(),records:vec![XxtRecord{id:"1:2:7".into(),title:"Previously imported".into(),notes:String::new(),due:Some("2099-12-01T12:00:00+08:00".into()),date:None,due_estimate:None,category:"assignments".into(),url:"https://i.chaoxing.com/base".into(),completed:false,start:None,source_completed:Some(false),source_closed:false}]};
   let preview=store.preview_import(ImportDraft{workspace_id:id.clone(),generation:"synthetic".into(),fingerprint:"synthetic".into(),commands:map_records(&current,&snapshot)}).await.unwrap();store.apply_import(&preview.preview_id).await.unwrap();workspace.invalidate();
   service.status().await.unwrap();{let mut i=service.inner.lock().await;let g=i.grant.as_mut().unwrap();g.applied=true;g.status.categories=vec!["assignments".into()];i.client=Some(Arc::new(XxtClient::fixture(vec![("/base".into(),"var uid = '42'; var fid = '456';".into()),("/mooc2-ans/visit/courselistdata".into(),"暂无课程".into())])));}
   let update=if preview_first{let preview=service.preview(vec!["assignments".into()],false,None).await.unwrap();assert!(preview.notes.iter().any(|note|note.contains("1 项")&&note.contains("标为完成")));service.apply(preview.preview.preview_id,false,30).await.unwrap()}else{service.now(false,None).await.unwrap()};
   let task=update.workspace.entities.iter().find(|e|e.kind==EntityKind::Task).unwrap();assert!(!task.versions[0].deleted);assert_eq!(task.versions[0].payload.as_ref().unwrap()["status"],"done");
  }
 }
 // 验证平台返回的读取错误不被当成用户取消，出错后释放前台操作 ID 并保留连接。
 #[tokio::test]
 async fn provider_failure_stays_distinct_from_cancel_and_releases_foreground_id(){
  let (_root,workspace,_storage,service)=fixture().await;connect(&service,&workspace,false).await;
  service.inner.lock().await.client=Some(Arc::new(XxtClient::fixture(vec![("/base".into(),PROFILE.into()),("/pc/notice/getNoticeList".into(),r#"{"status":false}"#.into())])));
  let observer=crate::xxt_progress::ReadObserver::new("provider-error".into(),|p|assert!(p.stage!="saving"));
  let error=service.preview(vec!["notices".into()],false,Some(observer)).await.err().unwrap();assert!(!error.starts_with("XXT_READ_CANCELLED"));assert!(!service.cancel_read("provider-error"));assert!(service.status().await.unwrap().connected);
 }
}

#[cfg(test)]
mod credential_storage_failure_tests {
 use super::*;
 // 验证记住登录写入失败时，不会声称凭据已保存，也不会开启自动同步。
 #[tokio::test]
 async fn failed_remember_never_claims_saved_credentials_or_enables_background(){
  let (_root,workspace,storage,service)=super::automation_settings_tests::fixture().await;
  service.status().await.unwrap();
  *service.login_fixture.lock().await=Some(Ok(XxtClient::fixture(vec![("/base".into(),"<script>var uid = '42';</script>".into())])));
  storage.fail_store.store(true,std::sync::atomic::Ordering::SeqCst);
  let id=workspace.current().await.unwrap().workspace_id;
  assert!(service.connect_password("synthetic".into(),"synthetic-secret".into(),id.clone(),workspace.generation(),true).await.is_err());
  let status=service.status().await.unwrap();assert!(!status.connected);assert!(!status.credentials_saved);assert!(!status.enabled);
  assert!(service.vault.load_async(format!("xxt:{id}")).await.unwrap().is_none());
 }
}
