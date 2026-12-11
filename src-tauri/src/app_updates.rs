// 受信应用更新核心：解析固定来源清单，筛选兼容版本并管理下载与安装状态。
// 下载受大小、哈希和签名约束；平台接口负责安装，IPC 不接收任意下载地址或路径。
//! 应用更新的信任边界：不通过 IPC 接收 URL 或文件系统路径。
use base64::{engine::general_purpose::STANDARD, Engine as _};
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::PathBuf, sync::{Arc, Mutex}, time::Duration};
use tokio::{io::AsyncWriteExt, sync::watch};

const MAX_APK: u64 = 256 * 1024 * 1024;
type Result<T, E = String> = std::result::Result<T, E>;
const MAX_MANIFEST: usize = 64 * 1024;

// 仅当卸载程序存在且与当前可执行文件位于同一实际目录时，返回原安装路径。
/// 注册表查找和 NSIS 安装包识别由 commands 平台适配器负责。
/// 便携版可执行文件不得更新注册表登记的另一份安装。
pub fn installed_directory(uninstaller:&std::path::Path,executable:&std::path::Path)->Option<PathBuf> {
    let registered=uninstaller.parent()?.canonicalize().ok()?;
    let directory=executable.parent()?;
    let current=directory.canonicalize().ok()?;
    (registered==current && uninstaller.is_file()).then(||directory.to_path_buf())
}
// 用系统原生字符串拼接 NSIS 安装目录参数，保留路径原样。
pub fn nsis_directory_argument(directory:&std::path::Path)->std::ffi::OsString {
    let mut argument=std::ffi::OsString::from("/D=");
    argument.push(directory);
    argument
}

#[derive(Clone, Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Sources { pub release_page_url: String, pub android_manifest_url: String, pub allowed_download_hosts: Vec<String> }
#[derive(Clone)]
pub struct Config {
    pub sources: Sources,
    pub key: PublicKey,
    #[cfg(test)]
    test_root: Option<reqwest::Certificate>,
}
// 解析更新地址，只接受有主机且不含凭据或片段的 HTTPS URL。
fn https(value: &str) -> Result<url::Url> {
    let u=url::Url::parse(value).map_err(|_|"更新来源配置无效")?;
    if u.scheme()!="https" || u.host_str().is_none() || !u.username().is_empty() || u.password().is_some() || u.fragment().is_some() { return Err("更新来源必须是不含凭据的 HTTPS 地址".into()); }
    Ok(u)
}
// 将更新配置中的 Base64 文本解码成用于验签的 Minisign 公钥。
fn public_key(encoded:&str)->Result<PublicKey> {
    let bytes=STANDARD.decode(encoded.trim()).map_err(|_|"更新公钥配置无效")?;
    let text=std::str::from_utf8(&bytes).map_err(|_|"更新公钥配置无效")?;
    PublicKey::decode(text).map_err(|_|"更新公钥配置无效".into())
}
impl Config {
    // 读取应用的更新配置，校验下载来源白名单、清单地址和验签公钥。
    pub fn parse(plugins:&HashMap<String,serde_json::Value>)->Result<Self> {
        let updater=plugins.get("updater").ok_or("缺少更新配置")?;
        let endpoints=updater.get("endpoints").and_then(|v|v.as_array()).filter(|v|!v.is_empty()).ok_or("缺少更新地址")?;
        for endpoint in endpoints { https(endpoint.as_str().ok_or("更新地址配置无效")?)?; }
        let key=public_key(updater.get("pubkey").and_then(|v|v.as_str()).ok_or("缺少更新公钥")?)?;
        let sources:Sources=serde_json::from_value(plugins.get("appUpdates").ok_or("缺少应用更新来源")?.clone()).map_err(|_|"应用更新来源配置无效")?;
        https(&sources.release_page_url)?;
        if sources.allowed_download_hosts.is_empty() || sources.allowed_download_hosts.iter().any(|h| h.is_empty() || h.contains(['/', ':', '@', '?', '#', '\\']) || h.to_ascii_lowercase()!=*h || url::Host::parse(h).is_err()) {return Err("更新主机白名单无效".into());}
        let config=Self{sources,key,#[cfg(test)] test_root:None}; config.allowed(&https(&config.sources.android_manifest_url)?)?; Ok(config)
    }
    // 确认下载或重定向地址的主机在受信白名单内。
    fn allowed(&self,u:&url::Url)->Result<()> {https(u.as_str())?; if !self.sources.allowed_download_hosts.iter().any(|h|Some(h.as_str())==u.host_str()) {return Err("更新下载主机不受信任".into());} Ok(())}
    // 创建带连接、读取和总时限的客户端，并限制更新重定向。
    fn client(&self)->Result<reqwest::Client> {
        let config=self.clone();
        // 重定向回调逐跳校验目标地址，超过跳转上限时停止请求。
        let builder=reqwest::Client::builder().connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30)).timeout(Duration::from_secs(600)).redirect(reqwest::redirect::Policy::custom(move|attempt|{
            if attempt.previous().len()>=5 || config.allowed(attempt.url()).is_err(){attempt.error("更新重定向不受信任")}else{attempt.follow()}
        }));
        #[cfg(test)]
        let builder=if let Some(cert)=&self.test_root {builder.add_root_certificate(cert.clone())}else{builder}.no_proxy();
        builder.build().map_err(|_|"无法初始化更新网络连接".into())
    }
}
#[derive(Clone)]
pub struct InstallationInfo { pub version_code:u64, pub sdk_int:u32, pub supported_abis:Vec<String>, pub can_request_installs:bool, pub cache_dir:PathBuf }
pub trait Platform:Send+Sync {
    // 提供设备的当前版本、系统版本、支持的架构、安装权限和缓存路径。
    fn info(&self)->Result<InstallationInfo>;
    // 平台需检查候选安装包的身份、目标版本和设备架构。
    fn validate(&self,path:&str,version:u64,abi:&str)->Result<()>;
    // 平台负责交给系统安装器，并说明是否需要用户开启安装权限。
    fn install(&self,path:&str,version:u64,abi:&str)->Result<String>;
    // 打开系统中管理应用安装权限的页面。
    fn settings(&self)->Result<()>;
}
#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
pub struct Update { pub id:String,pub version:String,pub version_code:u64,pub notes:String,pub size:u64,pub abi:String }
#[derive(Clone,Copy,Serialize)]
#[serde(rename_all="lowercase")]
enum ErrorStage { Check, Install }
#[derive(Clone,Serialize)]
#[serde(rename_all="camelCase")]
pub struct Snapshot {pub status:String,pub update:Option<Update>,pub downloaded:u64,pub total:Option<u64>,pub error:Option<String>,error_stage:Option<ErrorStage>,pub can_request_installs:bool}
// 初始化空闲状态，此时没有更新候选、下载进度或错误。
impl Default for Snapshot {fn default()->Self{Self{status:"idle".into(),update:None,downloaded:0,total:None,error:None,error_stage:None,can_request_installs:false}}}
#[derive(Clone,Deserialize)]
#[serde(rename_all="camelCase")]
struct Asset { url:String,signature:String,sha256:String,size:u64,min_sdk:u32 }
#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct Manifest {schema_version:u32,version:String,version_code:u64,notes:String,platforms:HashMap<String,Asset>}
#[derive(Clone)]
struct Candidate { update:Update,asset:Asset,path:PathBuf }
struct State {snapshot:Snapshot,candidate:Option<Candidate>,verified:bool,busy:bool,cancellable:bool,cancel:watch::Sender<bool>}
pub struct Engine {config:Config,platform:Arc<dyn Platform>,state:Mutex<State>}
// 从清单挑出比当前版本更新的设备架构候选，并校验系统要求与文件元数据。
fn choose(bytes:&[u8],info:&InstallationInfo,config:&Config)->Result<Option<(Update,Asset)>> {
    let m:Manifest=serde_json::from_slice(bytes).map_err(|_|"更新清单格式无效")?;
    if m.schema_version!=1 || m.version.trim().is_empty() || m.version.len()>128 || m.version_code==0 {return Err("更新清单版本无效".into());}
    if m.version_code<=info.version_code {return Ok(None);}
    let selected=info.supported_abis.iter().find_map(|abi|{
        let name=match abi.as_str(){"arm64-v8a"=>"android-aarch64","armeabi-v7a"=>"android-armv7","x86"=>"android-i686","x86_64"=>"android-x86_64",_=>return None};
        m.platforms.get(name).map(|a|(abi,a))
    }).ok_or("此设备架构暂无可用更新")?;
    let (abi,a)=selected;
    config.allowed(&https(&a.url)?)?;
    if a.size==0 || a.size>MAX_APK || a.min_sdk>info.sdk_int || a.min_sdk<24 || a.sha256.len()!=64 || !a.sha256.bytes().all(|b|b.is_ascii_hexdigit()) {return Err("更新文件大小、系统要求或摘要无效".into());}
    signature(&a.signature)?;
    Ok(Some((Update{id:uuid::Uuid::new_v4().to_string(),version:m.version,version_code:m.version_code,notes:m.notes,size:a.size,abi:abi.clone()},a.clone())))
}
// 把清单中的 Base64 签名转换为可供文件验签的 Minisign 签名。
fn signature(encoded:&str)->Result<Signature>{let bytes=STANDARD.decode(encoded).map_err(|_|"更新签名格式无效")?;Signature::decode(std::str::from_utf8(&bytes).map_err(|_|"更新签名格式无效")?).map_err(|_|"更新签名格式无效".into())}
impl Engine {
    // 用固定更新配置和平台安装接口建立引擎，初始没有正在执行的操作。
    pub fn new(config:Config,platform:Arc<dyn Platform>)->Self {let(cancel,_)=watch::channel(false);Self{config,platform,state:Mutex::new(State{snapshot:Snapshot::default(),candidate:None,verified:false,busy:false,cancellable:false,cancel})}}
    // 将同步的平台安装信息查询移到阻塞线程，避免占用异步执行器。
    async fn info(&self)->Result<InstallationInfo>{let p=self.platform.clone();tokio::task::spawn_blocking(move||p.info()).await.map_err(|_|"无法读取安装信息")?}
    // 返回更新快照；已进入安装阶段时重新读取系统安装权限。
    pub async fn status(&self)->Result<Snapshot>{
        let refresh={let s=self.state.lock().unwrap();matches!(s.snapshot.status.as_str(),"ready"|"permission-required"|"installer-opened")};
        if refresh {let info=self.info().await?;self.state.lock().unwrap().snapshot.can_request_installs=info.can_request_installs;}
        Ok(self.state.lock().unwrap().snapshot.clone())
    }
    // 独占更新操作，检查候选标识与安装所需的验证状态，并重置取消信号。
    fn begin(&self,id:Option<&str>,status:&str)->Result<Option<Candidate>> {
        let mut s=self.state.lock().unwrap();if s.busy{return Err("更新操作正在进行".into());}
        if let Some(id)=id {if s.candidate.as_ref().map(|c|c.update.id.as_str())!=Some(id){return Err("更新已失效，请重新检查".into());}}
        if status=="verifying" && !s.verified {return Err("请先下载并验证更新".into());}
        if status=="downloading" {s.verified=false;s.snapshot.downloaded=0;}
        s.busy=true;s.cancellable=status=="downloading";s.cancel.send_replace(false);s.snapshot.status=status.into();s.snapshot.error=None;s.snapshot.error_stage=None;Ok(s.candidate.clone())
    }
    // 将失败阶段留在原生快照中，供后续状态读取区分检查与下载安装错误。
    fn finish(&self,result:Result<()>,success:&str,error_stage:ErrorStage)->Snapshot {
        let mut s=self.state.lock().unwrap();s.busy=false;s.cancellable=false;
        let cancelled=*s.cancel.borrow();
        if cancelled {s.snapshot.status="cancelled".into();s.snapshot.error=None;}else{match result{Ok(())=>{s.snapshot.status=success.into();if success=="ready"{s.verified=true;}},Err(e)=>{s.snapshot.status="error".into();s.snapshot.error=Some(e);s.snapshot.error_stage=Some(error_stage);}}}
        s.snapshot.clone()
    }
    // 从固定地址获取有大小上限的清单；成功时替换候选并清理旧缓存。
    pub async fn check(&self)->Result<Snapshot>{
        self.begin(None,"checking")?;
        let result=async {
            let info=self.info().await?;
            let mut response=self.config.client()?.get(&self.config.sources.android_manifest_url).send().await.map_err(|_|"检查更新网络连接失败")?;
            status(response.status())?;
            if response.content_length().is_some_and(|n|n>MAX_MANIFEST as u64){return Err("更新清单过大".into());}
            let mut bytes=Vec::new();while let Some(chunk)=response.chunk().await.map_err(|_|"读取更新清单失败")? {if bytes.len()+chunk.len()>MAX_MANIFEST{return Err("更新清单过大".into());}bytes.extend_from_slice(&chunk);}
            let candidate=choose(&bytes,&info,&self.config)?.map(|(update,asset)|Candidate{path:info.cache_dir.join("app-updates").join(format!("{}.apk",update.id)),update,asset});
            let old={let mut s=self.state.lock().unwrap();let old=s.candidate.take();s.verified=false;s.snapshot=Snapshot{can_request_installs:info.can_request_installs,update:candidate.as_ref().map(|c|c.update.clone()),total:candidate.as_ref().map(|c|c.asset.size),..Snapshot::default()};s.candidate=candidate;old};
            if let Some(old)=old {let _=tokio::fs::remove_file(old.path).await;}
            Ok(())
        }.await;
        let available=self.state.lock().unwrap().candidate.is_some();Ok(self.finish(result,if available{"available"}else{"idle"},ErrorStage::Check))
    }
    // 下载指定候选；取消或校验失败时删除缓存，完成后返回最新状态。
    pub async fn download(&self,id:&str)->Result<Snapshot>{
        let c=self.begin(Some(id),"downloading")?.unwrap();
        let mut cancel=self.state.lock().unwrap().cancel.subscribe();
        let result=self.transfer(&c,&mut cancel).await;
        let cancelled={let mut s=self.state.lock().unwrap();s.cancellable=false;let cancelled=*s.cancel.borrow();cancelled};
        let result=if cancelled {Err("更新已取消".into())}else{result};
        if result.is_err(){let _=tokio::fs::remove_file(&c.path).await;}
        Ok(self.finish(result,"ready",ErrorStage::Install))
    }
    // 分块写入并上报进度，核对大小、摘要、签名及平台安装包信息。
    async fn transfer(&self,c:&Candidate,cancel:&mut watch::Receiver<bool>)->Result<()> {
        if *cancel.borrow(){return Err("更新已取消".into());}
        let client=self.config.client()?;
        let mut response=tokio::select! {
            biased;
            _=cancel.changed()=>return Err("更新已取消".into()),
            response=client.get(&c.asset.url).send()=>response.map_err(|_|"下载更新网络连接失败")?,
        };
        status(response.status())?;
        if response.content_length().is_some_and(|n|n!=c.asset.size){return Err("更新文件长度不匹配".into());}
        let sig=signature(&c.asset.signature)?;
        let mut verifier=self.config.key.verify_stream(&sig).map_err(|_|"更新签名算法不受支持")?;
        tokio::fs::create_dir_all(c.path.parent().unwrap()).await.map_err(|_|"无法创建更新缓存")?;
        let mut file=tokio::fs::File::create(&c.path).await.map_err(|_|"无法写入更新缓存")?;
        let mut hash=Sha256::new();
        let mut count=0u64;
        let streamed=async {
            loop {
                if *cancel.borrow(){return Err("更新已取消".to_owned());}
                let chunk=tokio::select! {
                    biased;
                    _=cancel.changed()=>return Err("更新已取消".to_owned()),
                    chunk=response.chunk()=>chunk.map_err(|_|"下载更新中断")?,
                };
                let Some(chunk)=chunk else{break};
                count+=chunk.len() as u64;
                if count>c.asset.size || count>MAX_APK{return Err("更新文件超过声明大小".into());}
                file.write_all(&chunk).await.map_err(|_|"更新缓存写入失败")?;
                hash.update(&chunk);
                verifier.update(&chunk);
                self.state.lock().unwrap().snapshot.downloaded=count;
            }
            Ok(())
        }.await;
        // 取消时也要等 Tokio 的文件系统操作结束：在 Windows 上，
        // 执行阻塞操作的线程可能仍占用文件，导致未下载完的文件无法删除。
        let flushed=file.flush().await.map_err(|_|"更新缓存写入失败".to_owned());
        drop(file);
        streamed?;
        flushed?;
        if *cancel.borrow(){return Err("更新已取消".into());}
        self.state.lock().unwrap().snapshot.status="verifying".into();
        if count!=c.asset.size{return Err("更新文件不完整".into());}
        if format!("{:x}",hash.finalize())!=c.asset.sha256.to_ascii_lowercase(){return Err("更新文件 SHA256 校验失败".into());}
        verifier.finalize().map_err(|_|"更新文件签名校验失败")?;
        let p=self.platform.clone();
        let c=c.clone();
        tokio::task::spawn_blocking(move||p.validate(c.path.to_str().ok_or("更新缓存路径无效")?,c.update.version_code,&c.update.abi)).await.map_err(|_|"更新安装包校验失败")?
    }
    // 仅将已验证且仍有效的候选交给平台安装，并记录系统的响应。
    pub async fn install(&self,id:&str)->Result<Snapshot>{
        let c=self.begin(Some(id),"verifying")?.unwrap();let p=self.platform.clone();
        let result=tokio::task::spawn_blocking(move||p.install(c.path.to_str().ok_or("更新缓存路径无效")?,c.update.version_code,&c.update.abi)).await.map_err(|_|"无法打开系统安装器".to_owned()).and_then(|r|r);
        let (result,status)=match result {Ok(s) if s=="permission-required"||s=="installer-opened"=>(Ok(()),s),Ok(_)=>(Err("系统安装器响应无效".into()),"error".into()),Err(e)=>(Err(e),"error".into())};
        if result.is_ok(){self.state.lock().unwrap().snapshot.can_request_installs=status=="installer-opened";}
        Ok(self.finish(result,&status,ErrorStage::Install))
    }
    // 只允许取消当前候选仍可中止的下载，并通知下载任务停止。
    pub fn cancel(&self,id:&str)->Result<Snapshot>{let mut s=self.state.lock().unwrap();if s.candidate.as_ref().map(|c|c.update.id.as_str())!=Some(id){return Err("更新已失效，请重新检查".into());}if !s.cancellable || !s.busy{return Err("当前更新不可取消".into());}s.cancel.send_replace(true);s.snapshot.status="cancelled".into();Ok(s.snapshot.clone())}
    // 在阻塞线程中调用平台接口，打开系统的安装权限设置。
    pub async fn settings(&self)->Result<()> {let p=self.platform.clone();tokio::task::spawn_blocking(move||p.settings()).await.map_err(|_|"无法打开安装权限设置")?}
}
// 把非成功 HTTP 响应转换为仅包含状态码的更新错误。
fn status(status:reqwest::StatusCode)->Result<()> {if status.is_success(){Ok(())}else{Err(format!("更新服务器返回 HTTP {}",status.as_u16()))}}

#[cfg(feature="desktop")]
pub mod commands;
#[cfg(all(feature="desktop",target_os="android"))]
pub struct AndroidPlatform(pub tauri::AppHandle);
#[cfg(all(feature="desktop",target_os="android"))]
impl Platform for AndroidPlatform {
    // 从 Android 原生插件读取设备安装信息，并转换为引擎使用的结构。
    fn info(&self)->Result<InstallationInfo>{use tauri_plugin_local_platform::LocalPlatformExt;let i=self.0.local_platform().app_update_installation_info()?;Ok(InstallationInfo{version_code:i.version_code,sdk_int:i.sdk_int,supported_abis:i.supported_abis,can_request_installs:i.can_request_installs,cache_dir:i.cache_dir})}
    // 请 Android 原生层检查下载的 APK 是否符合应用身份、版本及架构要求。
    fn validate(&self,path:&str,version:u64,abi:&str)->Result<()>{use tauri_plugin_local_platform::LocalPlatformExt;self.0.local_platform().validate_app_update(path,version,abi)}
    // 将 APK 交给 Android 原生安装流程，只返回其安装状态。
    fn install(&self,path:&str,version:u64,abi:&str)->Result<String>{use tauri_plugin_local_platform::LocalPlatformExt;Ok(self.0.local_platform().install_app_update(path,version,abi)?.status)}
    // 通过 Android 原生插件打开允许安装此应用更新的系统设置。
    fn settings(&self)->Result<()>{use tauri_plugin_local_platform::LocalPlatformExt;self.0.local_platform().open_app_update_install_settings()}
}

#[cfg(test)]
mod tests;
