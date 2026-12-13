// 原生可执行入口：将启动交给库中的统一应用装配，不另建运行时或业务状态。
// 保留发布版 Windows 子系统属性，避免桌面启动时附带控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// 从桌面进程进入库的跨平台启动流程。
fn main() {
    personal_campus_daily_helper::run();
}
