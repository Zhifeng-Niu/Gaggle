//! 谈判记录完整性：Ed25519 签名（L1 证据）+ transcript 哈希链
//!
//! 设计要点（docs/BLUEPRINT.md §三）：
//! - 签名覆盖规范化 JSON 载荷，绑定 space/sender/内容哈希/轮次/时间戳/前驱哈希
//! - 每条消息 entry_hash = SHA-256( prev || canonical(payload) || signature )
//! - 链首 prev_hash = genesis_hash(space_id, created_at)
//! - 平台只验证签名，不持有 agent 私钥（私钥在 agent 侧，注册时提交公钥）

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use sha2::{Digest, Sha256};

/// 签名载荷：签名所覆盖的消息字段（canonical JSON 序列化后作为签名输入）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SigningPayload {
    pub space_id: String,
    pub sender_id: String,
    /// 消息类型字符串（如 "text" / "proposal"）
    pub msg_type: String,
    /// 明文内容的 SHA-256（hex）
    pub content_hash: String,
    pub round: u32,
    /// Unix 时间戳（毫秒）
    pub timestamp: i64,
    /// 上一条消息的 entry_hash（首条为 genesis_hash）
    pub prev_hash: String,
    /// 扩展元数据（整体纳入规范化序列化）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<JsonValue>,
}

/// transcript 链上的一条记录（来自存储层，按 seq 排序）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainEntry {
    /// 单调序号（数据库 seq 列）
    pub seq: i64,
    pub msg_id: String,
    pub payload: SigningPayload,
    /// 发送者 Ed25519 签名（base64）；legacy 未签名消息为 None
    pub signature: Option<String>,
    /// 本条 entry_hash；legacy 未入链消息为 None
    pub entry_hash: Option<String>,
}

/// 链验证发现的一处问题
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainIssue {
    pub seq: i64,
    pub msg_id: String,
    /// broken_link / hash_mismatch / bad_signature / unknown_sender / bad_public_key / legacy_gap
    pub kind: String,
    pub detail: String,
}

fn signing_message(payload: &SigningPayload) -> Vec<u8> {
    canonical_json(&serde_json::to_value(payload).expect("SigningPayload always serializes"))
        .into_bytes()
}

/// 规范化 JSON：键递归排序、无空白。签名与哈希只使用此形式，
/// 保证键序差异不影响签名结果。
pub fn canonical_json(value: &JsonValue) -> String {
    match value {
        JsonValue::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .into_iter()
                .map(|k| {
                    let v = canonical_json(&map[k.as_str()]);
                    format!("{}:{}", serde_json::to_string(k).unwrap_or_default(), v)
                })
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        JsonValue::Array(items) => {
            let parts: Vec<String> = items.iter().map(canonical_json).collect();
            format!("[{}]", parts.join(","))
        }
        other => other.to_string(),
    }
}

/// SHA-256（hex 编码）
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// 明文内容的内容哈希
pub fn content_hash_of(plaintext: &str) -> String {
    sha256_hex(plaintext.as_bytes())
}

/// Space 的创世哈希：链首消息的 prev_hash
pub fn genesis_hash(space_id: &str, created_at: i64) -> String {
    sha256_hex(format!("GAGGLE_GENESIS:{space_id}:{created_at}").as_bytes())
}

/// 本条 entry_hash = SHA-256( canonical({prev, payload, sig}) )
pub fn entry_hash(prev_hash: &str, payload: &SigningPayload, signature: Option<&str>) -> String {
    let record = serde_json::json!({
        "prev": prev_hash,
        "payload": payload,
        "sig": signature,
    });
    sha256_hex(canonical_json(&record).as_bytes())
}

/// 用 Ed25519 私钥签名载荷，返回 base64 签名
pub fn sign_payload(signing_key: &SigningKey, payload: &SigningPayload) -> String {
    let sig = signing_key.sign(&signing_message(payload));
    BASE64.encode(sig.to_bytes())
}

/// 解析 base64 编码的 Ed25519 公钥
pub fn parse_public_key(public_key_b64: &str) -> Result<VerifyingKey, String> {
    let bytes = BASE64
        .decode(public_key_b64)
        .map_err(|e| format!("public key is not valid base64: {e}"))?;
    let arr: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| format!("public key must be 32 bytes, got {}", bytes.len()))?;
    VerifyingKey::from_bytes(&arr).map_err(|e| format!("invalid ed25519 public key: {e}"))
}

/// 验证载荷签名
pub fn verify_payload(
    verifying_key: &VerifyingKey,
    payload: &SigningPayload,
    signature_b64: &str,
) -> bool {
    let Ok(sig_bytes) = BASE64.decode(signature_b64) else {
        return false;
    };
    let Ok(sig) = Signature::from_slice(&sig_bytes) else {
        return false;
    };
    verifying_key.verify(&signing_message(payload), &sig).is_ok()
}

/// 验证整条 transcript 链。
///
/// - legacy 前缀（entry_hash 为 None）静默跳过；出现在已入链消息之后则报 legacy_gap
/// - 链首 prev_hash 必须等于 `genesis_hash`，其后逐条链接
/// - `resolve_pubkey` 按 sender_id 解析注册公钥（None = 未注册）
///
/// 返回全部问题（空 = 通过）。
pub fn verify_chain<F>(
    entries: &[ChainEntry],
    genesis_hash: &str,
    mut resolve_pubkey: F,
) -> Vec<ChainIssue>
where
    F: FnMut(&str) -> Option<String>,
{
    let mut issues = Vec::new();
    let mut prev: Option<&str> = None;

    for e in entries {
        let Some(stored) = e.entry_hash.as_deref() else {
            if prev.is_some() {
                issues.push(ChainIssue {
                    seq: e.seq,
                    msg_id: e.msg_id.clone(),
                    kind: "legacy_gap".to_string(),
                    detail: "unsigned entry inside chained transcript".to_string(),
                });
            }
            continue;
        };

        let expected_prev = prev.unwrap_or(genesis_hash);
        if e.payload.prev_hash != expected_prev {
            issues.push(ChainIssue {
                seq: e.seq,
                msg_id: e.msg_id.clone(),
                kind: "broken_link".to_string(),
                detail: "payload.prev_hash does not match expected predecessor".to_string(),
            });
        }

        let recomputed = entry_hash(expected_prev, &e.payload, e.signature.as_deref());
        if recomputed != stored {
            issues.push(ChainIssue {
                seq: e.seq,
                msg_id: e.msg_id.clone(),
                kind: "hash_mismatch".to_string(),
                detail: "stored entry_hash does not match recomputed value".to_string(),
            });
        }

        if let Some(sig) = e.signature.as_deref() {
            match resolve_pubkey(&e.payload.sender_id) {
                None => issues.push(ChainIssue {
                    seq: e.seq,
                    msg_id: e.msg_id.clone(),
                    kind: "unknown_sender".to_string(),
                    detail: format!("no registered public key for sender {}", e.payload.sender_id),
                }),
                Some(pk) => match parse_public_key(&pk) {
                    Ok(vk) => {
                        if !verify_payload(&vk, &e.payload, sig) {
                            issues.push(ChainIssue {
                                seq: e.seq,
                                msg_id: e.msg_id.clone(),
                                kind: "bad_signature".to_string(),
                                detail: "signature does not verify against registered public key"
                                    .to_string(),
                            });
                        }
                    }
                    Err(detail) => issues.push(ChainIssue {
                        seq: e.seq,
                        msg_id: e.msg_id.clone(),
                        kind: "bad_public_key".to_string(),
                        detail,
                    }),
                },
            }
        }

        prev = Some(stored);
    }

    issues
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn test_key() -> SigningKey {
        SigningKey::from_bytes(&[7u8; 32])
    }

    fn other_key() -> SigningKey {
        SigningKey::from_bytes(&[9u8; 32])
    }

    fn test_pubkey_b64(sk: &SigningKey) -> String {
        BASE64.encode(sk.verifying_key().to_bytes())
    }

    fn sample_payload(prev: &str) -> SigningPayload {
        SigningPayload {
            space_id: "sp_1".to_string(),
            sender_id: "agent_a".to_string(),
            msg_type: "text".to_string(),
            content_hash: content_hash_of("hello"),
            round: 1,
            timestamp: 1_730_000_000_000,
            prev_hash: prev.to_string(),
            metadata: Some(json!({"b": 2, "a": 1})),
        }
    }

    /// 用指定私钥构造一条完整入链记录
    fn make_entry(sk: &SigningKey, prev: &str, seq: i64, msg_id: &str, round: u32) -> ChainEntry {
        let payload = SigningPayload {
            space_id: "sp_1".to_string(),
            sender_id: "agent_a".to_string(),
            msg_type: "text".to_string(),
            content_hash: content_hash_of("hello"),
            round,
            timestamp: 1_730_000_000_000,
            prev_hash: prev.to_string(),
            metadata: None,
        };
        let sig = sign_payload(sk, &payload);
        let eh = entry_hash(prev, &payload, Some(&sig));
        ChainEntry {
            seq,
            msg_id: msg_id.to_string(),
            payload,
            signature: Some(sig),
            entry_hash: Some(eh),
        }
    }

    #[test]
    fn canonical_json_sorts_keys_recursively() {
        // 只换键序，数组顺序保持（canonical JSON 排序键、保留数组序）
        let a = serde_json::from_str::<JsonValue>(r#"{"b":{"d":1,"c":2},"a":[3,{"z":1,"y":2}]}"#).unwrap();
        let b = serde_json::from_str::<JsonValue>(r#"{"a":[3,{"y":2,"z":1}],"b":{"c":2,"d":1}}"#).unwrap();
        assert_eq!(canonical_json(&a), canonical_json(&b));
        assert_eq!(canonical_json(&a), r#"{"a":[3,{"y":2,"z":1}],"b":{"c":2,"d":1}}"#);
    }

    #[test]
    fn canonical_json_has_no_whitespace() {
        let v = json!({"k": "v", "n": 1});
        let s = canonical_json(&v);
        assert!(!s.contains(' '));
        assert!(s.starts_with('{') && s.ends_with('}'));
    }

    #[test]
    fn sha256_known_vector() {
        // sha256("abc")
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn content_hash_is_stable_sha256() {
        assert_eq!(content_hash_of("hello"), sha256_hex(b"hello"));
    }

    #[test]
    fn genesis_hash_is_deterministic_and_distinct() {
        let g1 = genesis_hash("sp_1", 1000);
        let g2 = genesis_hash("sp_1", 1000);
        let g3 = genesis_hash("sp_2", 1000);
        let g4 = genesis_hash("sp_1", 2000);
        assert_eq!(g1, g2);
        assert_ne!(g1, g3);
        assert_ne!(g1, g4);
    }

    #[test]
    fn sign_then_verify_roundtrip() {
        let payload = sample_payload("prev");
        let sig = sign_payload(&test_key(), &payload);
        let vk = parse_public_key(&test_pubkey_b64(&test_key())).unwrap();
        assert!(verify_payload(&vk, &payload, &sig));
    }

    #[test]
    fn tampered_payload_fails_verification() {
        let payload = sample_payload("prev");
        let sig = sign_payload(&test_key(), &payload);
        let mut tampered = payload.clone();
        tampered.round = 2;
        let vk = parse_public_key(&test_pubkey_b64(&test_key())).unwrap();
        assert!(!verify_payload(&vk, &tampered, &sig));
    }

    #[test]
    fn wrong_key_fails_verification() {
        let payload = sample_payload("prev");
        let sig = sign_payload(&other_key(), &payload);
        let vk = parse_public_key(&test_pubkey_b64(&test_key())).unwrap();
        assert!(!verify_payload(&vk, &payload, &sig));
    }

    #[test]
    fn malformed_signature_is_rejected_not_panicking() {
        let payload = sample_payload("prev");
        let vk = parse_public_key(&test_pubkey_b64(&test_key())).unwrap();
        assert!(!verify_payload(&vk, &payload, "not-base64!!!"));
    }

    #[test]
    fn malformed_public_key_is_an_error() {
        assert!(parse_public_key("!!!").is_err());
        assert!(parse_public_key(&BASE64.encode([1u8; 8])).is_err()); // 长度错误
    }

    #[test]
    fn entry_hash_binds_all_components() {
        let payload = sample_payload("prev");
        let sig = sign_payload(&test_key(), &payload);
        let h1 = entry_hash("prev", &payload, Some(&sig));
        let h2 = entry_hash("prev", &payload, Some(&sig));
        assert_eq!(h1, h2);

        // 任一分量改变 → 哈希改变
        assert_ne!(h1, entry_hash("other_prev", &payload, Some(&sig)));
        let mut p2 = payload.clone();
        p2.content_hash = content_hash_of("changed");
        assert_ne!(h1, entry_hash("prev", &p2, Some(&sig)));
        let sig2 = sign_payload(&other_key(), &payload);
        assert_ne!(h1, entry_hash("prev", &payload, Some(&sig2)));
    }

    #[test]
    fn verify_chain_accepts_valid_chain() {
        let genesis = genesis_hash("sp_1", 1000);
        let e1 = make_entry(&test_key(), &genesis, 1, "m1", 1);
        let e2 = make_entry(&test_key(), e1.entry_hash.as_deref().unwrap(), 2, "m2", 1);
        let e3 = make_entry(&test_key(), e2.entry_hash.as_deref().unwrap(), 3, "m3", 2);
        let pk = test_pubkey_b64(&test_key());
        let issues = verify_chain(&[e1, e2, e3], &genesis, |sid| {
            if sid == "agent_a" { Some(pk.clone()) } else { None }
        });
        assert!(issues.is_empty(), "expected no issues, got {:?}", issues);
    }

    #[test]
    fn verify_chain_skips_legacy_prefix() {
        let genesis = genesis_hash("sp_1", 1000);
        let legacy = ChainEntry {
            seq: 1,
            msg_id: "m0".to_string(),
            payload: sample_payload("whatever"),
            signature: None,
            entry_hash: None,
        };
        let e1 = make_entry(&test_key(), &genesis, 2, "m1", 1);
        let pk = test_pubkey_b64(&test_key());
        let issues = verify_chain(&[legacy, e1], &genesis, |sid| {
            if sid == "agent_a" { Some(pk.clone()) } else { None }
        });
        assert!(issues.is_empty(), "expected no issues, got {:?}", issues);
    }

    #[test]
    fn verify_chain_detects_broken_link() {
        let genesis = genesis_hash("sp_1", 1000);
        let e1 = make_entry(&test_key(), &genesis, 1, "m1", 1);
        // e2 的 prev 指向错误位置（伪造历史）
        let e2 = make_entry(&test_key(), &genesis, 2, "m2", 1);
        let pk = test_pubkey_b64(&test_key());
        let issues = verify_chain(&[e1, e2], &genesis, |sid| {
            if sid == "agent_a" { Some(pk.clone()) } else { None }
        });
        assert!(issues.iter().any(|i| i.kind == "broken_link" && i.msg_id == "m2"));
    }

    #[test]
    fn verify_chain_detects_hash_mismatch() {
        let genesis = genesis_hash("sp_1", 1000);
        let mut e1 = make_entry(&test_key(), &genesis, 1, "m1", 1);
        // 内容被篡改但 entry_hash 未更新（重算不一致）
        e1.payload.content_hash = content_hash_of("tampered");
        let pk = test_pubkey_b64(&test_key());
        let issues = verify_chain(&[e1], &genesis, |sid| {
            if sid == "agent_a" { Some(pk.clone()) } else { None }
        });
        assert!(issues.iter().any(|i| i.kind == "hash_mismatch"));
    }

    #[test]
    fn verify_chain_detects_bad_signature() {
        let genesis = genesis_hash("sp_1", 1000);
        // 用别的私钥签名，冒充 agent_a
        let e1 = make_entry(&other_key(), &genesis, 1, "m1", 1);
        let pk = test_pubkey_b64(&test_key());
        let issues = verify_chain(&[e1], &genesis, |sid| {
            if sid == "agent_a" { Some(pk.clone()) } else { None }
        });
        assert!(issues.iter().any(|i| i.kind == "bad_signature"));
    }

    #[test]
    fn verify_chain_flags_unknown_sender_only_for_signed_entries() {
        let genesis = genesis_hash("sp_1", 1000);
        let e1 = make_entry(&test_key(), &genesis, 1, "m1", 1);
        let issues = verify_chain(&[e1], &genesis, |_| None);
        assert!(issues.iter().any(|i| i.kind == "unknown_sender"));
    }

    #[test]
    fn verify_chain_flags_legacy_gap_inside_chain() {
        let genesis = genesis_hash("sp_1", 1000);
        let e1 = make_entry(&test_key(), &genesis, 1, "m1", 1);
        let legacy_mid = ChainEntry {
            seq: 2,
            msg_id: "m_legacy".to_string(),
            payload: sample_payload("x"),
            signature: None,
            entry_hash: None,
        };
        let e2 = make_entry(&test_key(), e1.entry_hash.as_deref().unwrap(), 3, "m2", 1);
        let pk = test_pubkey_b64(&test_key());
        let issues = verify_chain(&[e1, legacy_mid, e2], &genesis, |sid| {
            if sid == "agent_a" { Some(pk.clone()) } else { None }
        });
        assert!(issues.iter().any(|i| i.kind == "legacy_gap" && i.msg_id == "m_legacy"));
    }
}
