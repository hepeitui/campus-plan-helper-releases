fn main() {
    tauri_plugin::Builder::new(&["get_private_root", "get_workspace_identity"])
        .android_path("android")
        .build();
}
