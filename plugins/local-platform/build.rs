// 生成本地平台插件的 Tauri 命令权限与 Android 工程集成信息。
// 注册私有目录和工作区身份命令，并将移动端实现定位到 android 子目录。
fn main() {
    tauri_plugin::Builder::new(&["get_private_root", "get_workspace_identity"])
        .android_path("android")
        .build();
}
