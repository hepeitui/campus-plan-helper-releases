// Rust 侧本地平台适配：定义传输契约并通过移动插件调用 Android 存储、教务、提醒和更新能力。
// 按平台隔离移动实现与不可用返回，转换更新错误；身份绑定秘密不得序列化到 WebView 或日志。
use serde::Deserialize;
use std::path::PathBuf;
use tauri::{plugin::{Builder, TauriPlugin}, Manager, Runtime};

#[derive(Debug, Deserialize)]
pub struct PrivateRoot {
    pub path: PathBuf,
}

// 有意不实现 Serialize 或 Debug：绑定秘密绝不能进入 WebView 或日志。
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceIdentity {
    pub workspace_id: String,
    pub device_id: String,
    pub secure_binding: String,
    pub rotated: bool,
}

/// 仅返回未经验证的可见表格文本；客户端必须请用户手动映射各列。
/// 不返回 HTML、会话、稳定的账号标识，也不自动提供学校的数据结构。
#[derive(Deserialize, serde::Serialize)]
pub struct SchoolCapture {
    pub status: String,
    pub origin: String,
    pub tables: Vec<Vec<Vec<String>>>,
    #[serde(rename = "adapterId", skip_serializing_if = "Option::is_none")]
    pub adapter_id: Option<String>,
    #[serde(rename = "importedSchedule", skip_serializing_if = "Option::is_none")]
    pub imported_schedule: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateInstallationInfo {
    pub package_name: String,
    pub version_name: String,
    pub version_code: u64,
    pub sdk_int: u32,
    pub supported_abis: Vec<String>,
    pub can_request_installs: bool,
    pub cache_dir: PathBuf,
}

#[derive(Debug, Deserialize)]
pub struct AppUpdateInstallResult {
    pub status: String,
}

// 将 Android 安装错误归为已知错误码和中文提示，不向界面传递原始错误详情。
#[cfg(target_os = "android")]
fn app_update_error(error: impl std::fmt::Display) -> String {
    let detail = error.to_string();
    let failures = [
        ("APP_UPDATE_PATH_INVALID", "更新文件不在可信缓存目录，请重新下载"),
        ("APP_UPDATE_PACKAGE_MISMATCH", "更新安装包与当前应用不匹配"),
        ("APP_UPDATE_VERSION_MISMATCH", "更新版本与预期不符或不高于已安装版本，请重新检查"),
        ("APP_UPDATE_SDK_UNSUPPORTED", "当前 Android 系统版本不支持此更新"),
        ("APP_UPDATE_CERT_MISMATCH", "更新签名与已安装应用不一致，无法覆盖安装"),
        ("APP_UPDATE_ABI_MISMATCH", "更新安装包不支持当前设备架构"),
        ("APP_UPDATE_INSTALL_PERMISSION_DENIED", "系统拒绝安装权限，请检查允许安装未知应用设置"),
        ("APP_UPDATE_INSTALLER_UNAVAILABLE", "无法打开系统安装器，请检查系统安装服务"),
        ("APP_UPDATE_SETTINGS_UNAVAILABLE", "无法打开安装权限设置，请在系统设置中手动授权"),
        ("APP_UPDATE_ARCHIVE_INVALID", "无法读取更新安装包，请重新下载"),
    ];
    failures.into_iter().find(|(code, _)| detail.contains(code))
        .map(|(code, message)| format!("{code}: {message}"))
        .unwrap_or_else(|| "APP_UPDATE_NATIVE_UNAVAILABLE: Android 更新服务不可用，请重试".into())
}

pub struct LocalPlatform<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: tauri::plugin::PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    runtime: std::marker::PhantomData<R>,
}

impl<R: Runtime> LocalPlatform<R> {
    // 查询 Android 已安装版本、设备兼容信息和安装权限，供更新流程选择安装包。
    pub fn app_update_installation_info(&self) -> Result<AppUpdateInstallationInfo, String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("appUpdateInstallationInfo", ()).map_err(app_update_error) }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }

    // 请求 Android 校验缓存中的更新包是否符合预期版本和架构，不启动安装。
    pub fn validate_app_update(&self, path: &str, expected_version_code: u64, expected_abi: &str) -> Result<(), String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("validateAppUpdate", serde_json::json!({
            "path": path, "expectedVersionCode": expected_version_code, "expectedAbi": expected_abi
        })).map_err(app_update_error) }
        #[cfg(not(target_os = "android"))]
        { let _ = (path, expected_version_code, expected_abi); Err("ANDROID_ONLY".into()) }
    }

    // 让 Android 校验更新包并尝试交给系统安装器，返回原生处理状态。
    pub fn install_app_update(&self, path: &str, expected_version_code: u64, expected_abi: &str) -> Result<AppUpdateInstallResult, String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("installAppUpdate", serde_json::json!({
            "path": path, "expectedVersionCode": expected_version_code, "expectedAbi": expected_abi
        })).map_err(app_update_error) }
        #[cfg(not(target_os = "android"))]
        { let _ = (path, expected_version_code, expected_abi); Err("ANDROID_ONLY".into()) }
    }

    // 打开 Android 的应用安装权限设置页，并返回打开操作的结果。
    pub fn open_app_update_install_settings(&self) -> Result<(), String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("openAppUpdateInstallSettings", ()).map_err(app_update_error) }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }

    // 只把申请通知权限和打开自动化设置两种学习通操作转给 Android 插件。
    #[cfg(target_os = "android")]
    pub fn xxt_native(&self, command: &str, args: serde_json::Value) -> Result<serde_json::Value,String> {
        if !matches!(command,"requestXxtNotifications"|"openXxtSettings") { return Err("XXT_COMMAND_INVALID".into()); }
        self.handle.run_mobile_plugin(command,args).map_err(|_|"学习通原生操作失败".into())
    }
    // 用可信外壳选定的学校和适配资源启动 Android 教务导入会话。
    /// 仅由可信 Rust 外壳调用，使用随应用打包且由清单选定的资源。
    pub fn open_school_import(&self, school_key: String, entry_url: Option<String>,
        protocol: Option<String>, adapter_id: Option<String>, adapter_script: Option<String>,
        host_script: &str) -> Result<(), String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("openSchool", serde_json::json!({
            "schoolKey": school_key, "entryUrl": entry_url, "protocol": protocol,
            "adapterId": adapter_id, "adapterScript": adapter_script, "hostScript": host_script
        })).map_err(|_| "SCHOOL_FORMAT_UNSUPPORTED".to_string()) }
        #[cfg(not(target_os = "android"))]
        { let _ = (school_key, entry_url, protocol, adapter_id, adapter_script, host_script);
          Err("ANDROID_ONLY".into()) }
    }

    // 关闭 Android 教务导入界面，结束当前导入会话。
    pub fn close_school_import(&self) -> Result<(), String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("closeSchool", ()).map_err(|_| "SCHOOL_CAPTURE_CANCELLED".to_string()) }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }

    // 让当前 Android 教务导入会话重新打开学校入口页，取消进行中的采集。
    pub fn navigate_school_import(&self) -> Result<(), String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("navigateSchool", ()).map_err(|_| "SCHOOL_FORMAT_UNSUPPORTED".to_string()) }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }
    // 获取教务页面的可见表格文本，不返回登录会话，也不推断列含义。
    pub fn capture_school(&self) -> Result<SchoolCapture, String> {
        #[cfg(target_os = "android")]
        {
            self.handle.run_mobile_plugin("captureSchool", ()).map_err(|error| {
                let detail = error.to_string();
                ["SCHOOL_LOGIN_REQUIRED", "SCHOOL_FORMAT_UNSUPPORTED",
                 "SCHOOL_CAPTURE_CANCELLED", "SCHOOL_CAPTURE_BUSY"]
                    .into_iter().find(|code| detail.contains(code))
                    .unwrap_or("SCHOOL_FORMAT_UNSUPPORTED").to_string()
            })
        }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }

    // 向 Android 插件取得应用私有根目录，供原生存储使用。
    pub fn get_private_root(&self) -> Result<PrivateRoot, String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("getPrivateRoot", ()).map_err(|_| "PRIVATE_STORAGE_UNAVAILABLE".into()) }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }

    // 从 Android 安全存储取得该工作区的身份及绑定秘密，只交给 Rust 外壳。
    pub fn get_workspace_identity(&self, workspace_id: &str) -> Result<WorkspaceIdentity, String> {
        #[cfg(target_os = "android")]
        {
            #[derive(serde::Serialize)]
            #[serde(rename_all = "camelCase")]
            struct Request<'a> { workspace_id: &'a str }
            self.handle.run_mobile_plugin("getWorkspaceIdentity", Request { workspace_id })
                .map_err(|_| "SECURE_IDENTITY_UNAVAILABLE".into())
        }
        #[cfg(not(target_os = "android"))]
        { let _ = workspace_id; Err("ANDROID_ONLY".into()) }
    }
    // 按键从 Android 安全存储读取凭据，未找到时返回空值。
    #[cfg(target_os = "android")]
    pub fn vault_load(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        #[derive(serde::Serialize)] struct Request<'a> { key: &'a str }
        #[derive(Deserialize)] struct Response { bytes: Option<Vec<u8>> }
        self.handle.run_mobile_plugin::<Response>("vaultLoad", Request { key }).map(|v|v.bytes).map_err(|_|"SECURE_STORAGE_UNAVAILABLE".into())
    }
    // 通过 Android 插件在安全存储中保存指定键的凭据字节。
    #[cfg(target_os = "android")]
    pub fn vault_store(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        #[derive(serde::Serialize)] struct Request<'a> { key: &'a str, bytes: &'a [u8] }
        self.handle.run_mobile_plugin::<()>("vaultStore", Request {key,bytes}).map_err(|_|"SECURE_STORAGE_UNAVAILABLE".into())
    }
    // 通知 Android 插件删除指定键对应的安全存储凭据。
    #[cfg(target_os = "android")]
    pub fn vault_remove(&self, key: &str) -> Result<(), String> {
        #[derive(serde::Serialize)] struct Request<'a> { key: &'a str }
        self.handle.run_mobile_plugin::<()>("vaultRemove",Request{key}).map_err(|_|"SECURE_STORAGE_UNAVAILABLE".into())
    }
    // 将已暂存的记录包和校验摘要交给 Android 保存流程，返回用户是否保存。
    #[cfg(target_os = "android")]
    pub fn save_backup(&self, name: &str, path: &std::path::Path, hash: &str) -> Result<bool,String> {
        #[derive(serde::Serialize)] struct Request<'a> {name:&'a str,path:&'a std::path::Path,hash:&'a str}
        #[derive(Deserialize)] struct Response {saved:bool}
        self.handle.run_mobile_plugin::<Response>("saveBackup",Request{name,path,hash}).map(|v|v.saved).map_err(|_|"BACKUP_FILE_ERROR".into())
    }
    // 把日历内容交给 Android 文档选择器保存，并区分保存与取消。
    #[cfg(target_os = "android")]
    pub fn save_calendar(&self, payload: &str) -> Result<bool,String> {
        #[derive(serde::Serialize)] struct Request<'a> {payload:&'a str}
        #[derive(Deserialize)] struct Response {saved:bool}
        self.handle.run_mobile_plugin::<Response>("saveCalendar",Request{payload}).map(|v|v.saved).map_err(|_|"TIMETABLE_FILE_ERROR".into())
    }
    // 请求 Android 选择记录包并暂存到应用内，返回暂存路径或取消。
    #[cfg(target_os = "android")]
    pub fn open_backup(&self) -> Result<Option<PathBuf>,String> {
        #[derive(Deserialize)] struct Response {path:Option<PathBuf>}
        self.handle.run_mobile_plugin::<Response>("openBackup",()).map(|v|v.path).map_err(|_|"BACKUP_FILE_ERROR".into())
    }
}

pub trait LocalPlatformExt<R: Runtime> {
    // 提供从 Tauri 应用或窗口访问已注册本地平台能力的接口。
    fn local_platform(&self) -> &LocalPlatform<R>;
}

impl<R: Runtime, T: Manager<R>> LocalPlatformExt<R> for T {
    // 从应用托管状态借用本地平台适配器，不重新注册插件。
    fn local_platform(&self) -> &LocalPlatform<R> {
        self.state::<LocalPlatform<R>>().inner()
    }
}

// 构建本地平台插件，使可信 Rust 外壳可访问系统能力。
// 不提供 JavaScript 调用处理器：只有可信 Rust 外壳能访问身份秘密。
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("local-platform")
        // 插件启动时注册 Android 实现，并将平台适配器放入应用状态供 Rust 使用。
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            let platform = LocalPlatform {
                handle: api.register_android_plugin("org.personal.campusplanner", "LocalPlatformPlugin")?,
            };
            #[cfg(not(target_os = "android"))]
            let platform = {
                let _ = api;
                LocalPlatform { runtime: std::marker::PhantomData::<R> }
            };
            app.manage(platform);
            Ok(())
        })
        .build()
}
