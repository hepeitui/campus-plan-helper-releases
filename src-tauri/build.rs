// 原生应用构建入口，仅在 desktop 功能启用时运行 Tauri 构建集成。
// 无默认功能的核心库检查不执行桌面资源与平台绑定生成。
fn main() {
    #[cfg(feature = "desktop")]
    tauri_build::build();
}
