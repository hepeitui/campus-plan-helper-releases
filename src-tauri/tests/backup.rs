// SPDX-License-Identifier: AGPL-3.0-or-later
// 历史加密包格式回归：构造独立快照和恶意头部，验证认证、身份绑定与输入边界。
// 覆盖错误口令、密文损坏、派生成本限制和旧格式规范化，样本不读取真实工作区。
use campus_planner_lib::{backup::format::*, sync::{remote_store::WorkspaceHeader, snapshot::SyncSnapshot}};
use aes_gcm::{aead::{Aead, KeyInit, Payload}, Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use uuid::Uuid;

fn snapshot(workspace: Uuid, device: Uuid) -> SyncSnapshot {
    serde_json::from_value(json!({"format":1,"workspaceId":workspace,"entities":[{"id":"lab","kind":"task","versions":[{"versionId":format!("{device}:1"),"clock":{(device.to_string()):1},"deleted":false,"payload":{"id":"lab","title":"Private CS144 title","status":"todo"}}]}]})).unwrap()
}
fn header(bytes: &[u8]) -> Value {
    let length = u32::from_be_bytes(bytes[8..12].try_into().unwrap()) as usize;
    serde_json::from_slice(&bytes[12..12 + length]).unwrap()
}
fn replace_header(bytes: &[u8], value: &Value) -> Vec<u8> {
    let old_length = u32::from_be_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let encoded = serde_json::to_vec(value).unwrap();
    let mut result = bytes[..8].to_vec(); result.extend_from_slice(&(encoded.len() as u32).to_be_bytes()); result.extend(encoded); result.extend_from_slice(&bytes[12 + old_length..]); result
}
fn raw_key(header: &Value, passphrase: &str) -> Vec<u8> {
    let salt = STANDARD.decode(header["kdf"]["saltB64"].as_str().unwrap()).unwrap();
    let mut wrapping = [0;32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(65536,3,1,Some(32)).unwrap()).hash_password_into(passphrase.as_bytes(), &salt, &mut wrapping).unwrap();
    let nonce = STANDARD.decode(header["wrappedKey"]["nonceB64"].as_str().unwrap()).unwrap();
    let ciphertext = STANDARD.decode(header["wrappedKey"]["ciphertextB64"].as_str().unwrap()).unwrap();
    Aes256Gcm::new((&wrapping).into()).decrypt(Nonce::from_slice(&nonce), Payload {msg:&ciphertext,aad:format!("CPLKEY1/{}",header["workspaceId"].as_str().unwrap()).as_bytes()}).unwrap()
}
#[test]
fn real_roundtrip_authentication_and_identity_binding() {
    let workspace = Uuid::new_v4(); let device = Uuid::new_v4(); let data = snapshot(workspace,device);
    let (cloud,key) = create_workspace_header(workspace,"correct passphrase").unwrap();
    let bytes = seal_snapshot(&data,device,&key).unwrap();
    assert_eq!(&bytes[..8],b"CPLSNP01");
    assert!(!bytes.windows(b"Private CS144 title".len()).any(|w|w==b"Private CS144 title"));
    let unlocked = unlock_workspace_header(&cloud,"correct passphrase").unwrap();
    assert_eq!(serde_json::to_value(open_snapshot(&bytes,workspace,device,&unlocked).unwrap()).unwrap(),serde_json::to_value(&data).unwrap());
    assert!(unlock_workspace_header(&cloud,"wrong passphrase").is_err());
    assert!(open_snapshot(&bytes,Uuid::new_v4(),device,&key).is_err());
    assert!(open_snapshot(&bytes,workspace,Uuid::new_v4(),&key).is_err());
    let mut damaged=bytes.clone(); *damaged.last_mut().unwrap()^=1;
    assert!(open_snapshot(&damaged,workspace,device,&key).is_err());
    for field in ["workspaceId","fileId"] {
        let mut changed=header(&bytes); changed[field]=json!(Uuid::new_v4());
        assert!(open_snapshot(&replace_header(&bytes,&changed),workspace,device,&key).is_err());
    }
    let mut changed=header(&bytes); changed["format"]=json!(2);
    assert!(open_snapshot(&replace_header(&bytes,&changed),workspace,device,&key).is_err());
    let mut changed=header(&bytes); changed["unexpected"]=json!(true);
    assert!(open_snapshot(&replace_header(&bytes,&changed),workspace,device,&key).is_err());
    let mut changed=cloud.clone(); changed.workspace_id=Uuid::new_v4();
    assert!(unlock_workspace_header(&changed,"correct passphrase").is_err());
    changed=cloud.clone(); changed.format=2;
    assert!(unlock_workspace_header(&changed,"correct passphrase").is_err());
}
#[test]
fn independent_backup_keys_and_hostile_headers() {
    let workspace=Uuid::new_v4(); let device=Uuid::new_v4(); let data=snapshot(workspace,device);
    let (cloud,_)=create_workspace_header(workspace,"same password").unwrap();
    let first=seal_backup(&data,"same password").unwrap(); let second=seal_backup(&data,"same password").unwrap();
    assert_eq!(&first[..8],b"CPLBAK01");
    assert!(!first.windows(19).any(|w|w==b"Private CS144 title"));
    assert_eq!(serde_json::to_value(open_backup(&first,"same password").unwrap()).unwrap(),serde_json::to_value(data).unwrap());
    assert!(open_backup(&first,"wrong").is_err());
    let a=header(&first); let b=header(&second); let cloud=serde_json::to_value(cloud).unwrap();
    assert_ne!(a["fileId"],b["fileId"]); assert_ne!(a["nonceB64"],b["nonceB64"]);
    assert_ne!(raw_key(&a,"same password"),raw_key(&cloud,"same password"));
    assert_ne!(raw_key(&a,"same password"),raw_key(&b,"same password"));
    for (field,value) in [("memoryKiB",json!(u32::MAX)),("iterations",json!(0)),("parallelism",json!(2)),("name",json!("argon2i")),("saltB64",json!("AAAA"))] {
        let mut changed=a.clone(); changed["kdf"][field]=value;
        assert!(matches!(open_backup(&replace_header(&first,&changed),"same password"),Err(FormatError::Invalid)));
    }
    let mut changed=a.clone(); changed["fileId"]=json!(Uuid::new_v4());
    assert!(open_backup(&replace_header(&first,&changed),"same password").is_err());
    let mut changed=a.clone(); changed["workspaceId"]=json!(Uuid::new_v4());
    assert!(open_backup(&replace_header(&first,&changed),"same password").is_err());
    let mut damaged=first.clone(); *damaged.last_mut().unwrap()^=1;
    assert!(open_backup(&damaged,"same password").is_err());
    let mut changed=a.clone(); changed["format"]=json!(2);
    assert!(open_backup(&replace_header(&first,&changed),"same password").is_err());
    let parsed: WorkspaceHeader=serde_json::from_value(cloud).unwrap();
    let mut hostile=parsed; hostile.kdf.memory_ki_b=u32::MAX;
    assert!(matches!(unlock_workspace_header(&hostile,"same password"),Err(FormatError::Invalid)));
}
#[test]
fn malformed_lengths_magic_and_ciphertext_bounds_are_rejected_before_kdf() {
    assert!(open_backup(b"CPLBAK01","unused").is_err());
    let mut bytes=b"CPLBAK01".to_vec(); bytes.extend_from_slice(&((MAX_HEADER_BYTES+1) as u32).to_be_bytes());
    assert!(matches!(open_backup(&bytes,"unused"),Err(FormatError::TooLarge)));
    let h=json!({"format":1,"workspaceId":Uuid::new_v4(),"fileId":Uuid::new_v4(),"nonceB64":STANDARD.encode([0;12]),"kdf":{},"wrappedKey":{}});
    let encoded=serde_json::to_vec(&h).unwrap();
    let mut bytes=b"CPLBAK01".to_vec(); bytes.extend_from_slice(&(encoded.len() as u32).to_be_bytes()); bytes.extend(encoded); bytes.resize(bytes.len()+MAX_BODY_BYTES+1,0);
    assert!(matches!(open_backup(&bytes,"unused"),Err(FormatError::TooLarge)));
    bytes[0]=b'X'; assert!(matches!(open_backup(&bytes,"unused"),Err(FormatError::Invalid)));
}
#[test]
fn authenticated_invalid_body_schema_is_not_returned() {
    let workspace=Uuid::new_v4(); let device=Uuid::new_v4(); let data=snapshot(workspace,device);
    let bytes=seal_backup(&data,"password").unwrap(); let h=header(&bytes); let key=raw_key(&h,"password");
    for (field,value) in [("nonceB64",json!("AAAA")),("fileId",json!("not-a-uuid")),("unexpected",json!(true))] {
        let mut changed=h.clone(); changed[field]=value;
        assert!(matches!(open_backup(&replace_header(&bytes,&changed),"password"),Err(FormatError::Invalid)));
    }
    let nonce=STANDARD.decode(h["nonceB64"].as_str().unwrap()).unwrap();
    let aad=format!("CPLBAK01/{workspace}/{}",h["fileId"].as_str().unwrap());
    let bad=json!({"format":1,"workspaceId":workspace,"entities":[],"deviceIdentity":"forbidden"});
    let ciphertext=Aes256Gcm::new_from_slice(&key).unwrap().encrypt(Nonce::from_slice(&nonce),Payload{msg:&serde_json::to_vec(&bad).unwrap(),aad:aad.as_bytes()}).unwrap();
    let length=u32::from_be_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let mut corrupt=bytes[..12+length].to_vec(); corrupt.extend(ciphertext);
    assert!(matches!(open_backup(&corrupt,"password"),Err(FormatError::Invalid)));
}

#[test]
fn authenticated_legacy_backup_is_normalized_before_canonical_reexport() {
    let workspace=Uuid::new_v4(); let device=Uuid::new_v4();
    let bytes=seal_backup(&snapshot(workspace,device),"password").unwrap();
    let h=header(&bytes); let key=raw_key(&h,"password");
    let nonce=STANDARD.decode(h["nonceB64"].as_str().unwrap()).unwrap();
    let aad=format!("CPLBAK01/{workspace}/{}",h["fileId"].as_str().unwrap());
    let legacy=json!({"format":1,"workspaceId":workspace,"entities":[{"id":"old","kind":"event","versions":[{
        "versionId":format!("{device}:2"),"clock":{(device.to_string()):2},"deleted":false,
        "payload":{"title":"Old backup","end":"2026-12-01T11:30:00+08:00","location":"A","eventType":"exam","notes":"原文","reminders":[]}
    }]}]});
    let ciphertext=Aes256Gcm::new_from_slice(&key).unwrap().encrypt(Nonce::from_slice(&nonce),Payload{msg:&serde_json::to_vec(&legacy).unwrap(),aad:aad.as_bytes()}).unwrap();
    let length=u32::from_be_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let mut old_backup=bytes[..12+length].to_vec(); old_backup.extend(ciphertext);
    let opened=open_backup(&old_backup,"password").unwrap();
    assert_eq!(opened.entities()[0].kind,campus_planner_lib::model::EntityKind::Task);
    assert_eq!(serde_json::to_value(&opened).unwrap()["format"],4);
    let payload=opened.entities()[0].versions[0].payload.as_ref().unwrap();
    assert_eq!(payload["due"],"2026-12-01T11:30:00+08:00");
    assert_eq!(payload["legacyEventType"],"exam");
    assert!(payload.get("start").is_none());
    let exported=seal_backup(&opened,"password").unwrap();
    let reopened=open_backup(&exported,"password").unwrap();
    assert_eq!(serde_json::to_value(opened).unwrap(),serde_json::to_value(reopened).unwrap());
}
