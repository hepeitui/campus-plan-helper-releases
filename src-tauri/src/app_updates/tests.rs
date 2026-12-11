// 更新信任边界回归：用合成清单、公开签名样本和本机 HTTP 服务驱动更新引擎。
// 覆盖版本与设备筛选、下载校验、取消和安装授权，不使用应用私有签名材料。
use super::*;
use std::{io::{Read, Write}, net::TcpListener, sync::atomic::{AtomicBool, AtomicUsize, Ordering}};

// Public synthetic "test" fixture from minisign-verify 0.3.0's documented example.
// 这些测试不使用应用签名密钥或任何私密签名材料。
const PUBLIC: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
const SIGNATURE: &str = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1633700835\tfile:test\tprehashed\nwLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==";
// 构造仅信任本机测试地址和公开签名样本的更新配置。
fn config()->Config {Config{sources:Sources{release_page_url:"https://localhost/releases".into(),android_manifest_url:"https://localhost/manifest".into(),allowed_download_hosts:vec!["localhost".into()]},key:PublicKey::from_base64(PUBLIC).unwrap(),test_root:None}}
// 构造有两种受支持架构的 Android 设备信息，并使用测试指定的缓存目录。
fn info(root:PathBuf)->InstallationInfo {InstallationInfo{version_code:10,sdk_int:30,supported_abis:vec!["arm64-v8a".into(),"armeabi-v7a".into()],can_request_installs:false,cache_dir:root}}
// 为指定 URL 生成与四字节签名样本匹配的 Android 更新清单。
fn manifest(url:&str)->serde_json::Value {serde_json::json!({"schemaVersion":1,"version":"1.2.3","versionCode":11,"notes":"Synthetic update","platforms":{"android-aarch64":{"url":url,"signature":STANDARD.encode(SIGNATURE),"sha256":format!("{:x}",Sha256::digest(b"test")),"size":4,"minSdk":24}}})}
// 将便于测试修改的 JSON 值编码成候选筛选函数实际接收的字节。
fn choose_value(v:&serde_json::Value,i:&InstallationInfo,c:&Config)->Result<Option<(Update,Asset)>>{choose(&serde_json::to_vec(v).unwrap(),i,c)}
struct TestPlatform {info:InstallationInfo,permission:AtomicBool,validated:AtomicUsize,installed:AtomicUsize,reject_archive:AtomicBool}
impl Platform for TestPlatform {
    // 返回模拟设备的新快照，使测试能观测安装权限的变化。
    fn info(&self)->Result<InstallationInfo>{let mut i=self.info.clone();i.can_request_installs=self.permission.load(Ordering::SeqCst);Ok(i)}
    // 检查版本及架构参数、累计校验次数，并按测试设置决定是否拒绝安装包。
    fn validate(&self,_:&str,version:u64,abi:&str)->Result<()>{assert_eq!(version,11);assert_eq!(abi,"arm64-v8a");self.validated.fetch_add(1,Ordering::SeqCst);if self.reject_archive.load(Ordering::SeqCst){Err("安装包身份或版本不匹配".into())}else{Ok(())}}
    // 模拟系统安装流程：先验证安装包，有权限时才记录安装器已打开。
    fn install(&self,path:&str,version:u64,abi:&str)->Result<String>{self.validate(path,version,abi)?;if !self.permission.load(Ordering::SeqCst){return Ok("permission-required".into());}self.installed.fetch_add(1,Ordering::SeqCst);Ok("installer-opened".into())}
    // 为模拟设备返回已处理的权限设置请求，不打开真实系统页面。
    fn settings(&self)->Result<()>{Ok(())}
}
// 建立测试引擎，并返回可调整权限和查看调用计数的平台实例。
fn engine(c:Config,root:PathBuf)->(Arc<Engine>,Arc<TestPlatform>){let p=Arc::new(TestPlatform{info:info(root),permission:AtomicBool::new(false),validated:AtomicUsize::new(0),installed:AtomicUsize::new(0),reject_archive:AtomicBool::new(false)});(Arc::new(Engine::new(c,p.clone())),p)}
// 向引擎预置可由测试调整的候选，并返回更新标识和预期缓存路径。
fn seed(e:&Engine,url:&str,edit:impl FnOnce(&mut Asset))->(String,PathBuf){let (update,mut asset)=choose_value(&manifest(url),&e.platform.info().unwrap(),&e.config).unwrap().unwrap();edit(&mut asset);let path=e.platform.info().unwrap().cache_dir.join("app-updates").join(format!("{}.apk",update.id));let id=update.id.clone();let mut s=e.state.lock().unwrap();s.snapshot.update=Some(update.clone());s.snapshot.total=Some(asset.size);s.candidate=Some(Candidate{update,asset,path:path.clone()});(id,path)}

// 检查清单只接受设备兼容、来自受信地址且具有有效文件元数据的新版本。
#[test]
fn manifest_enforces_version_device_abi_sdk_size_hash_and_source(){
    let c=config();let mut i=info(PathBuf::new());let mut v=manifest("https://localhost/update.apk");
    assert_eq!(choose_value(&v,&i,&c).unwrap().unwrap().0.abi,"arm64-v8a");
    v["versionCode"]=10.into();assert!(choose_value(&v,&i,&c).unwrap().is_none());
    v["versionCode"]=9.into();assert!(choose_value(&v,&i,&c).unwrap().is_none());
    v["versionCode"]=0.into();assert!(choose_value(&v,&i,&c).is_err());v["versionCode"]=11.into();
    i.supported_abis=vec!["x86_64".into()];assert!(choose_value(&v,&i,&c).is_err());i.supported_abis=vec!["arm64-v8a".into()];
    for (field,value) in [("minSdk",serde_json::json!(31)),("size",serde_json::json!(MAX_APK+1)),("size",serde_json::json!(0)),("sha256",serde_json::json!("not-a-hash")),("url",serde_json::json!("http://localhost/file")),("url",serde_json::json!("https://localhost.evil/file")),("url",serde_json::json!("https://user:secret@localhost/file")),("signature",serde_json::json!("broken"))] {let mut invalid=v.clone();invalid["platforms"]["android-aarch64"][field]=value;assert!(choose_value(&invalid,&i,&c).is_err(),"{field}");}
}
// 用实际配置作对照，确认无效地址、公钥或未受信主机不能通过解析。
#[test]
fn windows_and_android_configuration_reject_invalid_sources_and_keys(){
    let production:serde_json::Value=serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
    let plugins:HashMap<String,serde_json::Value>=serde_json::from_value(production["plugins"].clone()).unwrap();
    assert!(Config::parse(&plugins).is_ok());
    for url in ["http://example.com/update","https://user:password@example.com/update","file:///update","https://example.com/update#fragment"] {let mut p=plugins.clone();p.get_mut("updater").unwrap()["endpoints"]=serde_json::json!([url]);assert!(Config::parse(&p).is_err());}
    for key in ["", "not-base64", "UldRbG92ZWx5LWJ1dC1ub3QtYS1rZXk="] {let mut p=plugins.clone();p.get_mut("updater").unwrap()["pubkey"]=key.into();assert!(Config::parse(&p).is_err());}
    let mut p=plugins.clone();p.get_mut("appUpdates").unwrap()["androidManifestUrl"]="https://untrusted.example/manifest".into();assert!(Config::parse(&p).is_err());
    let mut p=plugins;p.get_mut("appUpdates").unwrap()["releasePageUrl"]="http://example.com".into();assert!(Config::parse(&p).is_err());
}

// 仅处理一次请求的 TLS 测试服务，只监听回环地址，使用与应用无关的临时 TLS 密钥。
// 可选的同步开关让取消时机可控，不用休眠，也不依赖时序假设。
struct Server {url:String,cert:reqwest::Certificate,thread:Option<std::thread::JoinHandle<()>>}
impl Server {
    // 在本机启动单请求 TLS 服务，按需暂停响应体以便测试中途取消。
    fn start(code:u16,headers:&str,body:Vec<u8>,gate:Option<(tokio::sync::oneshot::Sender<()>,std::sync::mpsc::Receiver<()>)>)->Self {
        let certified=rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let cert=reqwest::Certificate::from_der(certified.cert.der()).unwrap();
        let key=rustls::pki_types::PrivatePkcs8KeyDer::from(certified.key_pair.serialize_der());
        let tls=rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![certified.cert.der().clone()],key.into()).unwrap();
        let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();let port=listener.local_addr().unwrap().port();listener.set_nonblocking(true).unwrap();let headers=headers.to_owned();
        let thread=std::thread::spawn(move||{
            let deadline=std::time::Instant::now()+Duration::from_secs(4);
            let socket=loop {match listener.accept(){Ok((s,_))=>break s,Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>{if std::time::Instant::now()>deadline{return;}std::thread::sleep(Duration::from_millis(5));},Err(_)=>return}};
            // 在 Windows 上，接入的套接字继承监听器的非阻塞模式。
            // Rustls 的阻塞式 StreamOwned 在握手期间不能收到 WSAEWOULDBLOCK。
            socket.set_nonblocking(false).unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();socket.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut stream=rustls::StreamOwned::new(rustls::ServerConnection::new(Arc::new(tls)).unwrap(),socket);
            let mut request=Vec::new();let mut byte=[0u8;1];while !request.ends_with(b"\r\n\r\n") {if stream.read_exact(&mut byte).is_err(){return;}request.push(byte[0]);if request.len()>8192{return;}}
            if write!(stream,"HTTP/1.1 {code} Fixture\r\nConnection: close\r\n{headers}\r\n").is_err(){return;}
            if let Some((started,release))=gate {if stream.write_all(&body[..1]).and_then(|_|stream.flush()).is_err(){return;}let _=started.send(());let _=release.recv_timeout(Duration::from_secs(3));let _=stream.write_all(&body[1..]);}else{let _=stream.write_all(&body);}
            let _=stream.flush();stream.conn.send_close_notify();let _=stream.flush();
        });Self{url:format!("https://localhost:{port}/fixture"),cert,thread:Some(thread)}
    }
    // 让测试引擎从这个本机端点读取清单，并仅为该客户端添加测试证书。
    fn config(&self)->Config{let mut c=config();c.sources.android_manifest_url=self.url.clone();c.test_root=Some(self.cert.clone());c}
}
// 释放本机服务时等待线程结束，避免测试请求残留。
impl Drop for Server {fn drop(&mut self){if let Some(t)=self.thread.take(){t.join().unwrap();}}}

// 验证流式下载完成后只进入就绪状态，权限刷新和启动安装器须分别发生。
#[tokio::test]
async fn streamed_signed_download_permission_refresh_and_explicit_installer_handoff(){
    let server=Server::start(200,"",b"test".to_vec(),None);let root=tempfile::tempdir().unwrap();let(e,p)=engine(server.config(),root.path().into());let(id,path)=seed(&e,&server.url,|_|{});
    let snapshot=e.download(&id).await.unwrap();assert_eq!(snapshot.status,"ready","{}",snapshot.error.as_deref().unwrap_or("no error"));assert_eq!(snapshot.downloaded,4);assert_eq!(std::fs::read(path).unwrap(),b"test");assert_eq!(p.validated.load(Ordering::SeqCst),1);assert_eq!(p.installed.load(Ordering::SeqCst),0);
    assert_eq!(e.install(&id).await.unwrap().status,"permission-required");p.permission.store(true,Ordering::SeqCst);assert!(e.status().await.unwrap().can_request_installs);assert_eq!(p.installed.load(Ordering::SeqCst),0);
    assert_eq!(e.install(&id).await.unwrap().status,"installer-opened");assert_eq!(p.installed.load(Ordering::SeqCst),1);
    assert_eq!(e.install(&id).await.unwrap().status,"installer-opened");assert_eq!(p.installed.load(Ordering::SeqCst),2);
}
// 检查大小、哈希、签名或包信息验证失败时会清理文件并拒绝安装。
#[tokio::test]
async fn hash_signature_size_and_archive_failures_remove_files_and_never_install(){
    for case in ["hash","signature","oversize","short","archive"] {
        let body=if case=="short"{b"tes".to_vec()}else{b"test".to_vec()};let server=Server::start(200,"",body,None);let root=tempfile::tempdir().unwrap();let(e,p)=engine(server.config(),root.path().into());
        let(id,path)=seed(&e,&server.url,|a|match case{"hash"=>a.sha256="0".repeat(64),"signature"=>{let mut text=SIGNATURE.to_owned();text=text.replacen("wLMD","xLMD",1);a.signature=STANDARD.encode(text);},"oversize"=>a.size=3,_=>{}});
        p.reject_archive.store(case=="archive",Ordering::SeqCst);
        let snapshot=e.download(&id).await.unwrap();
        assert_eq!(snapshot.status,"error","{case}");
        assert!(matches!(e.status().await.unwrap().error_stage,Some(ErrorStage::Install)));
        let expected=match case{"hash"=>"SHA256","signature"=>"签名校验失败","oversize"=>"超过声明大小","short"=>"不完整","archive"=>"身份或版本",_=>unreachable!()};
        let error=snapshot.error.unwrap();
        assert!(error.contains(expected),"{case}: expected {expected}, got {error}");
        assert!(!path.exists(),"{case}");
        assert!(e.install(&id).await.is_err());
        assert_eq!(p.installed.load(Ordering::SeqCst),0);
    }
}
// 确认 HTTP 错误及超限清单不会被当成已是最新版，且 HTTP 错误保留旧候选。
#[tokio::test]
async fn http_failures_are_errors_not_up_to_date_and_preserve_retry_candidate(){
    for code in [401,403,404,500] {
        let server=Server::start(code,"",vec![],None);let root=tempfile::tempdir().unwrap();let(e,_)=engine(server.config(),root.path().into());let(id,_)=seed(&e,&server.url,|_|{});
        let s=e.check().await.unwrap();assert_eq!(s.status,"error");assert!(s.error.unwrap().contains(&code.to_string()));assert_eq!(s.update.unwrap().id,id);
        let status=serde_json::to_value(e.status().await.unwrap()).unwrap();
        assert_eq!(status["errorStage"].as_str(),Some("check"));
    }
    let server=Server::start(200,"Content-Length: 65537\r\n",vec![],None);let root=tempfile::tempdir().unwrap();let(e,_)=engine(server.config(),root.path().into());assert_eq!(e.check().await.unwrap().status,"error");
}
// 确认重定向目标仍受更新来源约束，不会接受不可信主机或不合规地址。
#[tokio::test]
async fn redirect_policy_rejects_untrusted_host_http_and_credentials(){
    for target in ["https://localhost.evil/update","http://localhost/update","https://user:secret@localhost/update"] {let server=Server::start(302,&format!("Location: {target}\r\n"),vec![],None);let root=tempfile::tempdir().unwrap();let(e,_)=engine(server.config(),root.path().into());assert_eq!(e.check().await.unwrap().status,"error");}
}
// 确认远端在建立连接后断开时，更新检查返回错误而非无需更新。
#[tokio::test]
async fn network_disconnect_is_an_error_not_up_to_date(){
    let listener=TcpListener::bind(("127.0.0.1",0)).unwrap();let port=listener.local_addr().unwrap().port();
    let thread=std::thread::spawn(move||{let(socket,_)=listener.accept().unwrap();drop(socket);});let mut c=config();c.sources.android_manifest_url=format!("https://localhost:{port}/manifest");let root=tempfile::tempdir().unwrap();let(e,_)=engine(c,root.path().into());assert_eq!(e.check().await.unwrap().status,"error");thread.join().unwrap();
}
// 验证下载不能并发，取消会清理残片，且旧候选标识不能继续使用。
#[tokio::test]
async fn cancellation_is_single_flight_removes_partial_and_rejects_stale_ids(){
    let(started,receive)=tokio::sync::oneshot::channel();let(release,gate)=std::sync::mpsc::channel();let server=Server::start(200,"Content-Length: 4\r\n",b"test".to_vec(),Some((started,gate)));let root=tempfile::tempdir().unwrap();let(e,p)=engine(server.config(),root.path().into());let(id,path)=seed(&e,&server.url,|_|{});
    assert!(e.download("stale").await.is_err());assert!(e.install(&id).await.is_err());let task={let e=e.clone();let id=id.clone();tokio::spawn(async move{e.download(&id).await.unwrap()})};receive.await.unwrap();
    assert!(e.check().await.is_err());assert!(e.download(&id).await.is_err());assert_eq!(e.cancel(&id).unwrap().status,"cancelled");let _=release.send(());assert_eq!(task.await.unwrap().status,"cancelled");assert!(!path.exists());assert_eq!(p.validated.load(Ordering::SeqCst),0);assert_eq!(p.installed.load(Ordering::SeqCst),0);
    let(new_id,_)=seed(&e,&server.url,|_|{});assert_ne!(id,new_id);assert!(e.download(&id).await.is_err());assert!(e.cancel(&id).is_err());
}
// 检查重新获取清单成功后，旧安装缓存被清理且旧标识不能再安装。
#[tokio::test]
async fn successful_recheck_replaces_candidate_and_removes_old_verified_cache(){
    let body=serde_json::to_vec(&manifest("https://localhost/new.apk")).unwrap();let server=Server::start(200,"",body,None);let root=tempfile::tempdir().unwrap();let(e,_)=engine(server.config(),root.path().into());let(old_id,path)=seed(&e,"https://localhost/old.apk",|_|{});std::fs::create_dir_all(path.parent().unwrap()).unwrap();std::fs::write(&path,b"test").unwrap();let snapshot=e.check().await.unwrap();assert_eq!(snapshot.status,"available");assert_ne!(snapshot.update.unwrap().id,old_id);assert!(!path.exists());assert!(e.install(&old_id).await.is_err());
}

// 验证 NSIS 保留含空格和中文的原目录，且便携版不能更新已注册的另一份安装。
#[test]
fn nsis_installer_keeps_original_directory_and_portable_cannot_target_registered_install() {
    let root=tempfile::tempdir().unwrap();
    let installed=root.path().join("原安装目录 with spaces");
    let portable=root.path().join("portable");
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::create_dir_all(&portable).unwrap();
    let uninstaller=installed.join("uninstall.exe");
    std::fs::write(&uninstaller,b"synthetic").unwrap();
    let directory=installed_directory(&uninstaller,&installed.join("app.exe")).unwrap();
    assert_eq!(directory,installed);
    let mut expected=std::ffi::OsString::from("/D=");
    expected.push(&installed);
    assert_eq!(nsis_directory_argument(&directory),expected);
    assert!(installed_directory(&uninstaller,&portable.join("app.exe")).is_none());
    assert!(installed_directory(&installed.join("missing.exe"),&installed.join("app.exe")).is_none());
}

// 区分已装版本匹配的正常结果与逐段读取时才发现的超限清单。
#[tokio::test]
async fn valid_installed_version_is_up_to_date_but_streamed_oversized_manifest_is_error() {
    let mut current=manifest("https://localhost/current.apk");
    current["versionCode"]=10.into();
    let server=Server::start(200,"",serde_json::to_vec(&current).unwrap(),None);
    let root=tempfile::tempdir().unwrap();
    let(e,_)=engine(server.config(),root.path().into());
    let snapshot=e.check().await.unwrap();
    assert_eq!(snapshot.status,"idle");
    assert!(snapshot.update.is_none());
    assert!(snapshot.error.is_none());
    let oversized=Server::start(200,"",vec![b' ';MAX_MANIFEST+1],None);
    let(e,_)=engine(oversized.config(),root.path().into());
    let snapshot=e.check().await.unwrap();
    assert_eq!(snapshot.status,"error");
    assert!(snapshot.error.unwrap().contains("过大"));
}
