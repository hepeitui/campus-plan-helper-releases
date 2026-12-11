// 前台学习通读取进度观察：为单次调用维护阶段、计数、取消和脱敏失败信息。
// 通过观察者转发更新，并隔离并发或过期调用，避免把后台读取冒充当前前台进度。
//! 按调用跟踪前台读取进度，不记录敏感信息。
use serde::Serialize;
use std::sync::{Arc,Mutex};
use std::future::Future;
#[derive(Clone,Default,Serialize)]
#[serde(rename_all="camelCase")]
pub struct XxtReadProgress {
 pub operation_id:String,pub sequence:u64,pub stage:&'static str,
 pub courses_read:usize,pub courses_total:Option<usize>,pub assignments_read:usize,
 pub exams_read:usize,pub notices_read:usize,pub notice_pages_read:usize,pub cancellable:bool,
}
pub type Observer = Arc<ReadObserver>;
pub struct ReadObserver { state:Mutex<XxtReadProgress>,send:Box<dyn Fn(XxtReadProgress)+Send+Sync> }
impl ReadObserver {
 // 为一次前台读取创建观察者，初始状态允许取消。
 pub fn new(operation_id:String,send:impl Fn(XxtReadProgress)+Send+Sync+'static)->Observer {Arc::new(Self{state:Mutex::new(XxtReadProgress{operation_id,cancellable:true,..Default::default()}),send:Box::new(send)})}
 // 修改共享进度并递增序号，按更新顺序发送状态快照。
 pub fn update(&self,change:impl FnOnce(&mut XxtReadProgress)){let mut state=self.state.lock().unwrap_or_else(|e|e.into_inner());change(&mut state);state.sequence+=1;(self.send)(state.clone());}
 // 切换读取阶段，保留已有计数并发出进度更新。
 pub fn stage(&self,stage:&'static str){self.update(|s|s.stage=stage);}
 // 取出用于关联进度与取消请求的操作编号。
 pub fn id(&self)->String{self.state.lock().unwrap_or_else(|e|e.into_inner()).operation_id.clone()}
}
pub const CANCELLED:&str="XXT_READ_CANCELLED: 已取消学习通读取";
#[derive(Default)]
pub struct Foreground {active:Mutex<Option<Arc<Operation>>>}
struct Operation {id:String,cancelled:std::sync::atomic::AtomicBool,protected:std::sync::atomic::AtomicBool,changed:tokio::sync::watch::Sender<()>}
pub struct Registration<'a>{owner:&'a Foreground,operation:Arc<Operation>}
impl Foreground {
 // 注册当前前台读取，返回一个随调用结束自动清理的登记对象。
 pub fn register(&self,id:String)->Registration<'_>{let operation=Arc::new(Operation{id,cancelled:Default::default(),protected:Default::default(),changed:tokio::sync::watch::channel(()).0});*self.active.lock().unwrap_or_else(|e|e.into_inner())=Some(operation.clone());Registration{owner:self,operation}}
 // 只取消编号匹配且尚未受提交保护的操作，并唤醒等待中的读取。
 pub fn cancel(&self,id:&str,notify:impl FnOnce())->bool{let active=self.active.lock().unwrap_or_else(|e|e.into_inner());let Some(op)=active.as_ref().filter(|op|op.id==id&&!op.protected.load(std::sync::atomic::Ordering::SeqCst))else{return false};op.cancelled.store(true,std::sync::atomic::Ordering::SeqCst);op.changed.send_replace(());notify();true}
}
impl Registration<'_>{
 // 检查本次读取是否已被取消，若已取消则返回统一错误。
 pub fn check(&self)->Result<(),String>{if self.operation.cancelled.load(std::sync::atomic::Ordering::SeqCst){Err(CANCELLED.into())}else{Ok(())}}
 // 在进入提交前与取消请求互斥，只有尚未取消的操作才能进入保护状态。
 pub fn protect(&self)->Result<(),String>{let _active=self.owner.active.lock().unwrap_or_else(|e|e.into_inner());self.check()?;self.operation.protected.store(true,std::sync::atomic::Ordering::SeqCst);Ok(())}
 // 提交受保护后保留原结果，否则优先报告取消。
 pub fn result<T>(&self,result:Result<T,String>)->Result<T,String>{if self.operation.protected.load(std::sync::atomic::Ordering::SeqCst){result}else{self.check().and(result)}}
 // 等待读取或取消通知；两者同时就绪时优先处理取消。
 pub async fn run<T>(&self,future:impl Future<Output=Result<T,String>>)->Result<T,String>{let mut changed=self.operation.changed.subscribe();self.check()?;let result=tokio::select!{biased;_=changed.changed()=>Err(CANCELLED.into()),result=future=>result};self.result(result)}
}
// 登记对象释放时仅清除自身对应的操作，不清除后来注册的前台读取。
impl Drop for Registration<'_>{fn drop(&mut self){let mut active=self.owner.active.lock().unwrap_or_else(|e|e.into_inner());if active.as_ref().is_some_and(|op|Arc::ptr_eq(op,&self.operation)){*active=None;}}}
// 第一项测试验证取消须匹配编号且不能打断提交；第二项验证旧登记释放不影响新操作。
#[cfg(test)]mod tests{use super::*;#[test]fn matching_cancellation_and_commit_protection(){let f=Foreground::default();{let r=f.register("one".into());assert!(!f.cancel("old",||panic!()));assert!(f.cancel("one",||{}));assert!(r.check().unwrap_err().starts_with("XXT_READ_CANCELLED"));}assert!(!f.cancel("one",||panic!()));let r=f.register("two".into());r.protect().unwrap();assert!(!f.cancel("two",||panic!()));assert_eq!(r.result(Ok(42)),Ok(42));}#[test]fn stale_registration_drop_preserves_new_operation(){let f=Foreground::default();let old=f.register("old".into());let new=f.register("new".into());drop(old);assert!(!f.cancel("old",||panic!()));assert!(f.cancel("new",||{}));assert!(new.check().is_err());}}
