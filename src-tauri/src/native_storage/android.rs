// Android 安全存储桥接：保留 JavaVM 和应用级对象引用，通过 JNI 访问身份及凭据。
// 每次调用附加当前线程，底层加密与持久化交给 Android 原生存储实现。
use super::{NativeStorage, StorageError};
use crate::local_store::Identity;
use jni::{objects::{GlobalRef, JByteArray, JObject, JString, JValue}, JNIEnv, JavaVM};
use std::{path::Path, sync::{Arc, OnceLock}};
use uuid::Uuid;

static STORAGE: OnceLock<Arc<AndroidStorage>> = OnceLock::new();
struct AndroidStorage { vm: JavaVM, object: GlobalRef }

/// Called on a Java entry thread, where the application's class loader is available.
pub fn init(env: &mut JNIEnv<'_>, context: &JObject<'_>) -> Result<(), StorageError> {
    if STORAGE.get().is_some() { return Ok(()); }
    let object = env.new_object("org/personal/campusplanner/NativeStorage", "(Landroid/content/Context;)V", &[JValue::Object(context)]).map_err(|_| failure(env))?;
    let object = env.new_global_ref(object).map_err(|_| failure(env))?;
    let vm = env.get_java_vm().map_err(|_| failure(env))?;
    let _ = STORAGE.set(Arc::new(AndroidStorage { vm, object }));
    Ok(())
}
pub fn storage() -> Result<Arc<dyn NativeStorage>, StorageError> {
    STORAGE.get().cloned().map(|value| value as Arc<dyn NativeStorage>).ok_or(StorageError("SECURE_STORAGE_UNAVAILABLE"))
}
fn failure(env: &mut JNIEnv<'_>) -> StorageError {
    // Never leave a pending Java exception on a background worker's JNI frame.
    let _ = env.exception_clear();
    StorageError("SECURE_STORAGE_UNAVAILABLE")
}
impl NativeStorage for AndroidStorage {
    fn identity(&self, _: &Path, workspace_id: Uuid, allow_create: bool, migrate_legacy: bool) -> Result<Identity, StorageError> {
        let mut env = self.vm.attach_current_thread().map_err(|_| StorageError("SECURE_IDENTITY_UNAVAILABLE"))?;
        env.with_local_frame(8, |env| -> Result<Identity, jni::errors::Error> {
            let id = JObject::from(env.new_string(workspace_id.to_string())?);
            let result = env.call_method(self.object.as_obj(), "identity", "(Ljava/lang/String;ZZ)Ljava/lang/String;", &[JValue::Object(&id), JValue::Bool(allow_create.into()), JValue::Bool(migrate_legacy.into())])?.l()?;
            let json: String = env.get_string(&JString::from(result))?.into();
            #[derive(serde::Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Record { device_id: String, secure_binding: String, workspace_id: Uuid }
            let record: Record = serde_json::from_str(&json).map_err(|_| jni::errors::Error::NullPtr("identity"))?;
            if record.workspace_id != workspace_id || Uuid::parse_str(&record.device_id).is_err() || record.secure_binding.len() < 32 {
                return Err(jni::errors::Error::NullPtr("identity"));
            }
            Ok(Identity { device_id: record.device_id, secure_binding: record.secure_binding })
        }).map_err(|_| { let _ = failure(&mut env); StorageError("SECURE_IDENTITY_UNAVAILABLE") })
    }
    fn load(&self, _: &Path, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        let mut env = self.vm.attach_current_thread().map_err(|_| StorageError("SECURE_STORAGE_UNAVAILABLE"))?;
        env.with_local_frame(8, |env| -> Result<Option<Vec<u8>>, jni::errors::Error> {
            let key = JObject::from(env.new_string(key)?);
            let result = env.call_method(self.object.as_obj(), "load", "(Ljava/lang/String;)[B", &[JValue::Object(&key)])?.l()?;
            if result.is_null() { return Ok(None); }
            let array = JByteArray::from(result);
            if env.get_array_length(&array)? > 1024 * 1024 { return Err(jni::errors::Error::NullPtr("secret size")); }
            Ok(Some(env.convert_byte_array(array)?))
        }).map_err(|_| failure(&mut env))
    }
    fn store(&self, _: &Path, key: &str, bytes: &[u8]) -> Result<(), StorageError> {
        if bytes.len() > 1024 * 1024 { return Err(StorageError("SECRET_TOO_LARGE")); }
        let mut env = self.vm.attach_current_thread().map_err(|_| StorageError("SECURE_STORAGE_UNAVAILABLE"))?;
        env.with_local_frame(8, |env| -> Result<(), jni::errors::Error> {
            let key = JObject::from(env.new_string(key)?);
            let bytes = JObject::from(env.byte_array_from_slice(bytes)?);
            env.call_method(self.object.as_obj(), "store", "(Ljava/lang/String;[B)V", &[JValue::Object(&key), JValue::Object(&bytes)])?;
            Ok(())
        }).map_err(|_| failure(&mut env))
    }
    fn remove(&self, _: &Path, key: &str) -> Result<(), StorageError> {
        let mut env = self.vm.attach_current_thread().map_err(|_| StorageError("SECURE_STORAGE_UNAVAILABLE"))?;
        env.with_local_frame(8, |env| -> Result<(), jni::errors::Error> {
            let key = JObject::from(env.new_string(key)?);
            env.call_method(self.object.as_obj(), "remove", "(Ljava/lang/String;)V", &[JValue::Object(&key)])?;
            Ok(())
        }).map_err(|_| failure(&mut env))
    }
}
