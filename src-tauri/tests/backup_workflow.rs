// SPDX-License-Identifier: AGPL-3.0-or-later
// 验证当前工作区及记录包操作能交给要求 Send 的原生执行器调度。
use personal_campus_daily_helper::local_store::{Identity,LocalStore};
use uuid::Uuid;
use std::future::Future;
// 生成独立的测试设备身份，用于区分原工作区、备份来源和恢复后的新写入者。
fn identity()->Identity {Identity{device_id:Uuid::new_v4().to_string(),secure_binding:Uuid::new_v4().to_string()}}
#[test]
fn opening_workspace_future_satisfies_native_send_executor_contract(){
 // 通过类型约束在编译时检查打开工作区的 future 能否跨线程调度。
 fn require_send(_:impl Future+Send){}
 let id=Uuid::new_v4().to_string();
 // 编译期回归检查：原生恢复从满足 Send 的命令 future 调用 open，
 // 不像最初的实现只在初始化时通过 block_on 调用。
 require_send(LocalStore::open(std::path::PathBuf::from("unused-send-contract"),&id,identity()));
}

// 确保桌面端可跨线程调度切换、导出、预览和应用备份的异步操作。
#[cfg(feature="desktop")]
#[test]
fn recovery_command_futures_satisfy_native_send_executor_contract(){
 // 只接受满足 Send 的 future，让不符合执行器要求的恢复操作无法通过编译。
 fn require_send(_:impl Future+Send){}
 // 把异步调用放进不执行的闭包，只做类型检查而不访问真实工作区。
 let _=|state:&std::sync::Arc<personal_campus_daily_helper::runtime::AppState>|{
  require_send(state.switch(""));
  require_send(state.export());
  require_send(state.preview_backup());
  require_send(state.apply_backup(""));
 };
}
