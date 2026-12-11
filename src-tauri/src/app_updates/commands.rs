// 应用更新的平台命令适配：校验主窗口来源后调用 Android 更新引擎或发布页入口。
// Windows 结合注册表与当前安装目录识别 NSIS 安装，避免便携版更新另一份安装。
use super::*;
use tauri::Manager;
// 将更新命令限定在标签和本地页面来源都匹配的主窗口。
pub fn main(window:&tauri::WebviewWindow)->Result<()> {
    let url=window.url().map_err(|_|"无法验证更新窗口")?;
    if window.label()!="main" || !matches!(url.scheme(),"tauri"|"http"|"https") || !matches!(url.host_str(),Some("localhost"|"127.0.0.1"|"tauri.localhost")) {Err("仅主窗口可操作应用更新".into())}else{Ok(())}
}
// 读取应用已注册的 Android 更新引擎；其他平台返回不支持。
fn engine(app:&tauri::AppHandle)->Result<Arc<Engine>>{app.try_state::<Arc<Engine>>().map(|s|s.inner().clone()).ok_or("此平台不支持 Android 应用更新".into())}
// 为主窗口检查 Android 是否存在适合当前设备的新版本。
#[tauri::command] pub async fn check_android_app_update(window:tauri::WebviewWindow,app:tauri::AppHandle)->Result<Snapshot>{main(&window)?;engine(&app)?.check().await}
// 向主窗口返回 Android 更新的当前阶段、进度和权限状态。
#[tauri::command] pub async fn android_app_update_status(window:tauri::WebviewWindow,app:tauri::AppHandle)->Result<Snapshot>{main(&window)?;engine(&app)?.status().await}
// 按更新标识启动 Android 下载，不接收调用方给出的地址。
#[tauri::command] pub async fn download_android_app_update(window:tauri::WebviewWindow,app:tauri::AppHandle,update_id:String)->Result<Snapshot>{main(&window)?;engine(&app)?.download(&update_id).await}
// 按更新标识请求安装已通过验证的 Android 安装包。
#[tauri::command] pub async fn install_android_app_update(window:tauri::WebviewWindow,app:tauri::AppHandle,update_id:String)->Result<Snapshot>{main(&window)?;engine(&app)?.install(&update_id).await}
// 请求中止指定的 Android 下载，并返回取消后的状态。
#[tauri::command] pub async fn cancel_android_app_update(window:tauri::WebviewWindow,app:tauri::AppHandle,update_id:String)->Result<Snapshot>{main(&window)?;engine(&app)?.cancel(&update_id)}
// 为主窗口打开 Android 系统安装权限设置。
#[tauri::command] pub async fn open_android_app_update_install_settings(window:tauri::WebviewWindow,app:tauri::AppHandle)->Result<()>{main(&window)?;engine(&app)?.settings().await}

// 告知主窗口应使用 Android、Windows 安装版、便携版或不支持更新的界面流程。
#[tauri::command]
pub fn app_update_platform(window:tauri::WebviewWindow)->Result<&'static str,String>{
    main(&window)?;
    #[cfg(windows)]
    {Ok(if installed_nsis_directory().is_some(){"windows"}else{"windows-portable"})}
    #[cfg(not(windows))]
    {Ok(if cfg!(target_os="android"){"android"}else{"unsupported"})}
}
// 使用应用配置的官方地址打开发布页，不接受前端传入的网址。
#[tauri::command]
pub fn open_app_release_page(window:tauri::WebviewWindow,app:tauri::AppHandle)->Result<(),String>{
    main(&window)?;
    use tauri_plugin_opener::OpenerExt;
    let config=crate::app_updates::Config::parse(&app.config().plugins.0)?;
    app.opener().open_url(config.sources.release_page_url,None::<&str>).map_err(|_|"无法打开官方更新页面".to_owned())
}
// 从当前用户注册表识别当前运行的 NSIS 安装目录，不把便携版视为已安装版本。
#[cfg(windows)]
pub(crate) fn installed_nsis_directory()->Option<std::path::PathBuf>{
    use tauri::utils::{config::BundleType,platform};
    if platform::bundle_type()!=Some(BundleType::Nsis){return None;}
    let key=winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Campus Planner").ok()?;
    let uninstall:String=key.get_value("UninstallString").ok()?;
    let uninstall=std::path::Path::new(uninstall.trim_matches('"'));
    crate::app_updates::installed_directory(uninstall,&std::env::current_exe().ok()?)
}
