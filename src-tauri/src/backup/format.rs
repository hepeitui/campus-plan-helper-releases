// SPDX-License-Identifier: AGPL-3.0-or-later
// 记录包与历史加密格式编解码：验证边界、身份和快照结构，再执行编码或解密。
// 当前离线迁移包过滤学习通数据及凭据；旧密钥派生和认证加密工具保留为独立格式能力。
use aes_gcm::{aead::{AeadInPlace, KeyInit}, Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD, Engine};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use uuid::Uuid;
use zeroize::Zeroizing;
use crate::sync::{remote_store::{canonical_uuid, KdfParameters, WorkspaceHeader, WrappedKey}, snapshot::SyncSnapshot};

pub const MAX_HEADER_BYTES: usize = 16 * 1024;
pub const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;
const SNAPSHOT_MAGIC: &[u8; 8] = b"CPLSNP01";
const BACKUP_MAGIC: &[u8; 8] = b"CPLBAK01";

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("ENCRYPTED_FORMAT_INVALID")] Invalid,
    #[error("ENCRYPTED_FORMAT_TOO_LARGE")] TooLarge,
    #[error("ENCRYPTED_AUTHENTICATION_FAILED")] Authentication,
    #[error("ENCRYPTED_RANDOM_FAILED")] Random,
}
pub type Result<T, E = FormatError> = std::result::Result<T, E>;
/// Native-only secret: deliberately neither serializable nor Debug.
pub struct WorkspaceKey(Zeroizing<[u8; 32]>);

#[derive(Serialize, Deserialize)]
#[serde(rename_all="camelCase", deny_unknown_fields)]
pub struct TransferCredentials { pub username: String, pub password: String }
impl Drop for TransferCredentials {
    fn drop(&mut self) { use zeroize::Zeroize; self.username.zeroize(); self.password.zeroize(); }
}
impl TransferCredentials {
    pub fn validate(&self)->Result<()> {
        if self.username.trim().is_empty() || self.password.is_empty() || self.username.len()>1024 || self.password.len()>16384 { return Err(FormatError::Invalid); }
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all="camelCase", deny_unknown_fields)]
pub struct TransferBody { pub format:u8, pub snapshot:SyncSnapshot, pub credentials:Option<TransferCredentials> }
impl TransferBody {
    pub fn includes_xxt_information(&self)->bool { self.snapshot.includes_xxt() || self.credentials.is_some() }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SnapshotHeader { format: u8, workspace_id: String, file_id: String, nonce_b64: String }
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BackupHeader { format: u8, workspace_id: String, file_id: String, nonce_b64: String, kdf: KdfParameters, wrapped_key: WrappedKey }

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    OsRng.try_fill_bytes(&mut bytes).map_err(|_| FormatError::Random)?;
    Ok(bytes)
}
fn valid_id(id: Uuid) -> Result<()> { if id.is_nil() { Err(FormatError::Invalid) } else { Ok(()) } }
fn decode<const N: usize>(value: &str) -> Result<[u8; N]> {
    // Reject oversized encodings before allocating or decoding.
    if value.len() != 4 * N.div_ceil(3) { return Err(FormatError::Invalid); }
    let bytes = STANDARD.decode(value).map_err(|_| FormatError::Invalid)?;
    if STANDARD.encode(&bytes) != value { return Err(FormatError::Invalid); }
    bytes.try_into().map_err(|_| FormatError::Invalid)
}
fn derive(kdf: &KdfParameters, passphrase: &str) -> Result<Zeroizing<[u8; 32]>> {
    if kdf.name != "argon2id" || kdf.memory_ki_b != 65536 || kdf.iterations != 3 || kdf.parallelism != 1 { return Err(FormatError::Invalid); }
    let salt = decode::<16>(&kdf.salt_b64)?;
    let params = Params::new(65536, 3, 1, Some(32)).map_err(|_| FormatError::Invalid)?;
    let mut key = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params).hash_password_into(passphrase.as_bytes(), &salt, &mut *key).map_err(|_| FormatError::Invalid)?;
    Ok(key)
}
fn cipher(key: &[u8; 32]) -> Aes256Gcm { Aes256Gcm::new(key.into()) }
fn wrap(workspace: Uuid, passphrase: &str, key: &WorkspaceKey) -> Result<(KdfParameters, WrappedKey)> {
    let kdf = KdfParameters { name: "argon2id".into(), salt_b64: STANDARD.encode(random::<16>()?), memory_ki_b: 65536, iterations: 3, parallelism: 1 };
    let wrapping_key = derive(&kdf, passphrase)?;
    let nonce = random::<12>()?;
    let mut bytes = Zeroizing::new(key.0.to_vec());
    cipher(&wrapping_key).encrypt_in_place(Nonce::from_slice(&nonce), format!("CPLKEY1/{workspace}").as_bytes(), &mut *bytes).map_err(|_| FormatError::Authentication)?;
    Ok((kdf, WrappedKey { algorithm: "AES-256-GCM".into(), nonce_b64: STANDARD.encode(nonce), ciphertext_b64: STANDARD.encode(&*bytes) }))
}
fn unwrap(workspace: Uuid, kdf: &KdfParameters, wrapped: &WrappedKey, passphrase: &str) -> Result<WorkspaceKey> {
    valid_id(workspace)?;
    if wrapped.algorithm != "AES-256-GCM" { return Err(FormatError::Invalid); }
    let nonce = decode::<12>(&wrapped.nonce_b64)?;
    let mut bytes = Zeroizing::new(decode::<48>(&wrapped.ciphertext_b64)?.to_vec());
    let wrapping_key = derive(kdf, passphrase)?;
    cipher(&wrapping_key).decrypt_in_place(Nonce::from_slice(&nonce), format!("CPLKEY1/{workspace}").as_bytes(), &mut *bytes).map_err(|_| FormatError::Authentication)?;
    let mut key = Zeroizing::new([0; 32]);
    if bytes.len() != key.len() { return Err(FormatError::Invalid); }
    key.copy_from_slice(&bytes);
    Ok(WorkspaceKey(key))
}
pub fn create_workspace_header(workspace_id: Uuid, passphrase: &str) -> Result<(WorkspaceHeader, WorkspaceKey)> {
    valid_id(workspace_id)?;
    let key = WorkspaceKey(Zeroizing::new(random::<32>()?));
    let (kdf, wrapped_key) = wrap(workspace_id, passphrase, &key)?;
    Ok((WorkspaceHeader { format: 1, workspace_id, kdf, wrapped_key }, key))
}
pub fn unlock_workspace_header(header: &WorkspaceHeader, passphrase: &str) -> Result<WorkspaceKey> {
    if header.format != 1 { return Err(FormatError::Invalid); }
    unwrap(header.workspace_id, &header.kdf, &header.wrapped_key, passphrase)
}
struct BoundedBody(Zeroizing<Vec<u8>>);
impl Write for BoundedBody {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > (MAX_BODY_BYTES - 16).saturating_sub(self.0.len()) { return Err(io::Error::other("body limit")); }
        self.0.extend_from_slice(bytes); Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}
fn plaintext(snapshot: &SyncSnapshot) -> Result<Zeroizing<Vec<u8>>> {
    snapshot.validate().map_err(|_| FormatError::Invalid)?;
    let mut body = BoundedBody(Zeroizing::new(Vec::new()));
    serde_json::to_writer(&mut body, snapshot).map_err(|_| FormatError::TooLarge)?;
    Ok(body.0)
}
fn aad(magic: &[u8; 8], workspace: &str, file: &str) -> Vec<u8> {
    format!("{}/{workspace}/{file}", std::str::from_utf8(magic).expect("ASCII magic")).into_bytes()
}
fn seal<H: Serialize>(magic: &[u8; 8], header: &H, nonce: &[u8; 12], workspace: &str, file: &str, key: &WorkspaceKey, mut body: Zeroizing<Vec<u8>>) -> Result<Vec<u8>> {
    let header = serde_json::to_vec(header).map_err(|_| FormatError::Invalid)?;
    if header.len() > MAX_HEADER_BYTES { return Err(FormatError::TooLarge); }
    cipher(&key.0).encrypt_in_place(Nonce::from_slice(nonce), &aad(magic, workspace, file), &mut *body).map_err(|_| FormatError::Authentication)?;
    let mut output = Vec::with_capacity(12 + header.len() + body.len());
    output.extend_from_slice(magic); output.extend_from_slice(&(header.len() as u32).to_be_bytes()); output.extend_from_slice(&header); output.extend_from_slice(&body);
    Ok(output)
}
fn split<'a>(bytes: &'a [u8], magic: &[u8; 8]) -> Result<(&'a [u8], &'a [u8])> {
    if bytes.len() < 12 || &bytes[..8] != magic { return Err(FormatError::Invalid); }
    let length = u32::from_be_bytes(bytes[8..12].try_into().map_err(|_| FormatError::Invalid)?) as usize;
    if length > MAX_HEADER_BYTES { return Err(FormatError::TooLarge); }
    let end = 12usize.checked_add(length).ok_or(FormatError::TooLarge)?;
    if end > bytes.len() || bytes.len() - end < 16 { return Err(FormatError::Invalid); }
    if bytes.len() - end > MAX_BODY_BYTES { return Err(FormatError::TooLarge); }
    Ok((&bytes[12..end], &bytes[end..]))
}
fn validate_header(format: u8, workspace: &str, file: &str, nonce: &str) -> Result<[u8; 12]> {
    if format != 1 || canonical_uuid(workspace).is_err() || canonical_uuid(file).is_err() { return Err(FormatError::Invalid); }
    decode(nonce)
}
fn open(magic: &[u8; 8], ciphertext: &[u8], nonce: &[u8; 12], workspace: &str, file: &str, key: &WorkspaceKey) -> Result<SyncSnapshot> {
    let mut body = Zeroizing::new(ciphertext.to_vec());
    cipher(&key.0).decrypt_in_place(Nonce::from_slice(nonce), &aad(magic, workspace, file), &mut *body).map_err(|_| FormatError::Authentication)?;
    if body.len() > MAX_BODY_BYTES { return Err(FormatError::TooLarge); }
    let snapshot: SyncSnapshot = serde_json::from_slice(&body).map_err(|_| FormatError::Invalid)?;
    if snapshot.workspace_id() != workspace { return Err(FormatError::Invalid); }
    snapshot.validate().map_err(|_| FormatError::Invalid)?;
    Ok(snapshot)
}
pub fn seal_snapshot(snapshot: &SyncSnapshot, device_id: Uuid, key: &WorkspaceKey) -> Result<Vec<u8>> {
    valid_id(device_id)?;
    let body = plaintext(snapshot)?;
    let nonce = random::<12>()?;
    let header = SnapshotHeader { format: 1, workspace_id: snapshot.workspace_id().into(), file_id: device_id.to_string(), nonce_b64: STANDARD.encode(nonce) };
    seal(SNAPSHOT_MAGIC, &header, &nonce, &header.workspace_id, &header.file_id, key, body)
}
pub fn open_snapshot(bytes: &[u8], workspace_id: Uuid, device_id: Uuid, key: &WorkspaceKey) -> Result<SyncSnapshot> {
    let (header, body) = split(bytes, SNAPSHOT_MAGIC)?;
    let header: SnapshotHeader = serde_json::from_slice(header).map_err(|_| FormatError::Invalid)?;
    let nonce = validate_header(header.format, &header.workspace_id, &header.file_id, &header.nonce_b64)?;
    if header.workspace_id != workspace_id.to_string() || header.file_id != device_id.to_string() { return Err(FormatError::Invalid); }
    open(SNAPSHOT_MAGIC, body, &nonce, &header.workspace_id, &header.file_id, key)
}
pub fn seal_backup(snapshot: &SyncSnapshot, passphrase: &str) -> Result<Vec<u8>> {
    let body = plaintext(snapshot)?;
    let workspace = canonical_uuid(snapshot.workspace_id()).map_err(|_| FormatError::Invalid)?;
    // A backup never receives, includes, or reuses a cloud workspace key.
    let key = WorkspaceKey(Zeroizing::new(random::<32>()?));
    let (kdf, wrapped_key) = wrap(workspace, passphrase, &key)?;
    let nonce = random::<12>()?;
    let header = BackupHeader { format: 1, workspace_id: workspace.to_string(), file_id: Uuid::new_v4().to_string(), nonce_b64: STANDARD.encode(nonce), kdf, wrapped_key };
    seal(BACKUP_MAGIC, &header, &nonce, &header.workspace_id, &header.file_id, &key, body)
}
pub fn open_backup(bytes: &[u8], passphrase: &str) -> Result<SyncSnapshot> {
    let (header, body) = split(bytes, BACKUP_MAGIC)?;
    let header: BackupHeader = serde_json::from_slice(header).map_err(|_| FormatError::Invalid)?;
    let nonce = validate_header(header.format, &header.workspace_id, &header.file_id, &header.nonce_b64)?;
    let workspace = canonical_uuid(&header.workspace_id).map_err(|_| FormatError::Invalid)?;
    let key = unwrap(workspace, &header.kdf, &header.wrapped_key, passphrase)?;
    open(BACKUP_MAGIC, body, &nonce, &header.workspace_id, &header.file_id, &key)
}

/// Plain record package. This is deliberately readable, not encrypted.
pub fn encode_transfer(snapshot:&SyncSnapshot)->Result<Vec<u8>> {
    snapshot.validate().map_err(|_|FormatError::Invalid)?;
    let snapshot=snapshot.without_xxt();
    let mut body=BoundedBody(Zeroizing::new(Vec::new()));
    #[derive(Serialize)]
    struct Body<'a> { format:u8, snapshot:&'a SyncSnapshot }
    serde_json::to_writer(&mut body,&Body{format:1,snapshot:&snapshot}).map_err(|_|FormatError::TooLarge)?;
    Ok(std::mem::take(&mut *body.0))
}
pub fn decode_transfer(bytes:&[u8])->Result<TransferBody> {
    if bytes.len()>MAX_BODY_BYTES {return Err(FormatError::TooLarge);}
    let transfer:TransferBody=serde_json::from_slice(bytes).map_err(|_|FormatError::Invalid)?;
    if transfer.format!=1 {return Err(FormatError::Invalid);}
    transfer.snapshot.validate().map_err(|_|FormatError::Invalid)?;
    if let Some(value)=&transfer.credentials {value.validate()?;}
    Ok(transfer)
}
