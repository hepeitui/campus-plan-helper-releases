// Rust 侧本地平台适配：定义传输契约并通过移动插件调用 Android 存储、教务、提醒和更新能力。
// 按平台隔离移动实现与不可用返回，转换更新错误；身份绑定秘密不得序列化到 WebView 或日志。
use serde::Deserialize;
use std::path::PathBuf;
use tauri::{plugin::{Builder, TauriPlugin}, Manager, Runtime};

#[derive(Debug, Deserialize)]
pub struct PrivateRoot {
    pub path: PathBuf,
}

// Deliberately not Serialize or Debug: the binding secret must never reach WebView/logs.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceIdentity {
    pub workspace_id: String,
    pub device_id: String,
    pub secure_binding: String,
    pub rotated: bool,
}

/// Unverified visible table text only; the client must ask for manual column mapping.
/// No HTML, session, stable account identity or automatic school schema is returned.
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
    pub fn app_update_installation_info(&self) -> Result<AppUpdateInstallationInfo, String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("appUpdateInstallationInfo", ()).map_err(app_update_error) }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }

    pub fn validate_app_update(&self, path: &str, expected_version_code: u64, expected_abi: &str) -> Result<(), String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("validateAppUpdate", serde_json::json!({
            "path": path, "expectedVersionCode": expected_version_code, "expectedAbi": expected_abi
        })).map_err(app_update_error) }
        #[cfg(not(target_os = "android"))]
        { let _ = (path, expected_version_code, expected_abi); Err("ANDROID_ONLY".into()) }
    }

    pub fn install_app_update(&self, path: &str, expected_version_code: u64, expected_abi: &str) -> Result<AppUpdateInstallResult, String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("installAppUpdate", serde_json::json!({
            "path": path, "expectedVersionCode": expected_version_code, "expectedAbi": expected_abi
        })).map_err(app_update_error) }
        #[cfg(not(target_os = "android"))]
        { let _ = (path, expected_version_code, expected_abi); Err("ANDROID_ONLY".into()) }
    }

    pub fn open_app_update_install_settings(&self) -> Result<(), String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("openAppUpdateInstallSettings", ()).map_err(app_update_error) }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }

    #[cfg(target_os = "android")]
    pub fn xxt_native(&self, command: &str, args: serde_json::Value) -> Result<serde_json::Value,String> {
        if !matches!(command,"requestXxtNotifications"|"openXxtSettings") { return Err("XXT_COMMAND_INVALID".into()); }
        self.handle.run_mobile_plugin(command,args).map_err(|_|"学习通原生操作失败".into())
    }
    /// Called only by the trusted Rust shell with bundled, manifest-selected sources.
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

    pub fn close_school_import(&self) -> Result<(), String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("closeSchool", ()).map_err(|_| "SCHOOL_CAPTURE_CANCELLED".to_string()) }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }

    pub fn navigate_school_import(&self) -> Result<(), String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("navigateSchool", ()).map_err(|_| "SCHOOL_FORMAT_UNSUPPORTED".to_string()) }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }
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

    pub fn get_private_root(&self) -> Result<PrivateRoot, String> {
        #[cfg(target_os = "android")]
        { self.handle.run_mobile_plugin("getPrivateRoot", ()).map_err(|_| "PRIVATE_STORAGE_UNAVAILABLE".into()) }
        #[cfg(not(target_os = "android"))]
        { Err("ANDROID_ONLY".into()) }
    }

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
    #[cfg(target_os = "android")]
    pub fn vault_load(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        #[derive(serde::Serialize)] struct Request<'a> { key: &'a str }
        #[derive(Deserialize)] struct Response { bytes: Option<Vec<u8>> }
        self.handle.run_mobile_plugin::<Response>("vaultLoad", Request { key }).map(|v|v.bytes).map_err(|_|"SECURE_STORAGE_UNAVAILABLE".into())
    }
    #[cfg(target_os = "android")]
    pub fn vault_store(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        #[derive(serde::Serialize)] struct Request<'a> { key: &'a str, bytes: &'a [u8] }
        self.handle.run_mobile_plugin::<()>("vaultStore", Request {key,bytes}).map_err(|_|"SECURE_STORAGE_UNAVAILABLE".into())
    }
    #[cfg(target_os = "android")]
    pub fn vault_remove(&self, key: &str) -> Result<(), String> {
        #[derive(serde::Serialize)] struct Request<'a> { key: &'a str }
        self.handle.run_mobile_plugin::<()>("vaultRemove",Request{key}).map_err(|_|"SECURE_STORAGE_UNAVAILABLE".into())
    }
    #[cfg(target_os = "android")]
    pub fn save_backup(&self, name: &str, path: &std::path::Path, hash: &str) -> Result<bool,String> {
        #[derive(serde::Serialize)] struct Request<'a> {name:&'a str,path:&'a std::path::Path,hash:&'a str}
        #[derive(Deserialize)] struct Response {saved:bool}
        self.handle.run_mobile_plugin::<Response>("saveBackup",Request{name,path,hash}).map(|v|v.saved).map_err(|_|"BACKUP_FILE_ERROR".into())
    }
    #[cfg(target_os = "android")]
    pub fn save_calendar(&self, payload: &str) -> Result<bool,String> {
        #[derive(serde::Serialize)] struct Request<'a> {payload:&'a str}
        #[derive(Deserialize)] struct Response {saved:bool}
        self.handle.run_mobile_plugin::<Response>("saveCalendar",Request{payload}).map(|v|v.saved).map_err(|_|"TIMETABLE_FILE_ERROR".into())
    }
    #[cfg(target_os = "android")]
    pub fn open_backup(&self) -> Result<Option<PathBuf>,String> {
        #[derive(Deserialize)] struct Response {path:Option<PathBuf>}
        self.handle.run_mobile_plugin::<Response>("openBackup",()).map(|v|v.path).map_err(|_|"BACKUP_FILE_ERROR".into())
    }
}

pub trait LocalPlatformExt<R: Runtime> {
    fn local_platform(&self) -> &LocalPlatform<R>;
}

impl<R: Runtime, T: Manager<R>> LocalPlatformExt<R> for T {
    fn local_platform(&self) -> &LocalPlatform<R> {
        self.state::<LocalPlatform<R>>().inner()
    }
}

// No JS invoke handlers: identity secrets are available only to the trusted Rust shell.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("local-platform")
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
