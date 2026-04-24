//! 证据上链模块（模拟版）
//!
//! 黑客松 Demo 模式：模拟 Solana Memo Program 的证据 hash 上链
//! 真实版本需要 solana-client, solana-sdk 依赖
//!
//! 交易 instruction data 格式：
//!   "GAGGLE:<space_id>:<evidence_type>:<hash>"

use sha2::Digest;

use crate::error::GaggleError;

/// 证据类型
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum EvidenceType {
    /// 会话Hash（用于验证谈判记录完整性）
    SessionHash,
    /// 最终协议（成交结果）
    FinalAgreement,
}

impl EvidenceType {
    pub fn as_str(&self) -> &'static str {
        match self {
            EvidenceType::SessionHash => "session_hash",
            EvidenceType::FinalAgreement => "final_agreement",
        }
    }
}

impl std::fmt::Display for EvidenceType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// 证据结构
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Evidence {
    /// Space ID
    pub space_id: String,
    /// 证据类型
    pub evidence_type: EvidenceType,
    /// SHA-256 Hash
    pub hash: String,
    /// 创建时间戳
    pub created_at: i64,
    /// Solana交易签名（模拟）
    pub tx_signature: Option<String>,
    /// Solana Slot（模拟）
    pub slot: Option<u64>,
}

impl Evidence {
    /// 创建新证据
    pub fn new(space_id: String, evidence_type: EvidenceType, hash: String) -> Self {
        Self {
            space_id,
            evidence_type,
            hash,
            created_at: chrono::Utc::now().timestamp_millis(),
            tx_signature: None,
            slot: None,
        }
    }
}

/// 模拟 Solana 上链客户端
#[allow(dead_code)]
pub struct SolanaEvidenceClient {
    rpc_url: String,
    payer_pubkey: String,
}

impl SolanaEvidenceClient {
    /// 从环境变量创建客户端
    ///
    /// 环境变量：
    ///   SOLANA_RPC_URL - RPC端点（默认 devnet）
    ///   SOLANA_PRIVATE_KEY - Base58 编码的私钥（可选，模拟模式不验证）
    pub fn from_env() -> Result<Self, GaggleError> {
        let rpc_url = std::env::var("SOLANA_RPC_URL")
            .unwrap_or_else(|_| "https://api.devnet.solana.com".to_string());

        let private_key_str = std::env::var("SOLANA_PRIVATE_KEY")
            .unwrap_or_else(|_| {
                // 模拟模式：生成一个默认的公钥
                let mut hasher = sha2::Sha256::new();
                hasher.update(b"gaggle-demo-payer");
                let hash = format!("{:x}", hasher.finalize());
                hash
            });

        // 从私钥字符串模拟生成公钥
        let mut hasher = sha2::Sha256::new();
        hasher.update(private_key_str.as_bytes());
        let payer_pubkey = format!("{:x}", hasher.finalize());

        tracing::info!(
            "SolanaEvidenceClient initialized (MOCK MODE): rpc={}, payer={}",
            rpc_url,
            &payer_pubkey[..16]
        );

        Ok(Self { rpc_url, payer_pubkey })
    }

    /// 从参数创建客户端（方便测试）
    pub fn new(rpc_url: &str, _private_key_base58: &str) -> Result<Self, GaggleError> {
        let mut hasher = sha2::Sha256::new();
        hasher.update(b"test-payer");
        let payer_pubkey = format!("{:x}", hasher.finalize());
        Ok(Self {
            rpc_url: rpc_url.to_string(),
            payer_pubkey,
        })
    }

    /// 获取 payer 公钥
    pub fn payer_pubkey(&self) -> String {
        self.payer_pubkey.clone()
    }

    /// 检查余额（模拟：返回模拟余额）
    pub fn get_balance(&self) -> Result<u64, GaggleError> {
        // 模拟余额：返回 1 SOL
        Ok(1_000_000_000)
    }

    /// 请求 airdrop（模拟）
    pub fn request_airdrop(&self, _lamports: u64) -> Result<String, GaggleError> {
        // 模拟交易签名
        let mut hasher = sha2::Sha256::new();
        hasher.update(format!("airdrop:{}", chrono::Utc::now().timestamp_millis()).as_bytes());
        let sig = format!("{:x}", hasher.finalize());
        Ok(sig)
    }

    /// 提交证据到链上（模拟）
    ///
    /// 通过 Memo Program 将证据写入交易 instruction data
    /// 格式: "GAGGLE:<space_id>:<evidence_type>:<hash>"
    pub fn submit_evidence(
        &self,
        space_id: &str,
        evidence_type: &EvidenceType,
        hash: &str,
    ) -> Result<(String, u64), GaggleError> {
        // 构造 instruction data
        let memo_data = format!("GAGGLE:{}:{}:{}", space_id, evidence_type, hash);

        // 模拟交易签名
        let mut hasher = sha2::Sha256::new();
        hasher.update(
            format!("{}:{}:{}", memo_data, chrono::Utc::now().timestamp_millis(), self.payer_pubkey)
                .as_bytes(),
        );
        let signature = format!("{:x}", hasher.finalize());

        // 模拟 slot
        let slot = chrono::Utc::now().timestamp_millis() as u64 / 400; // ~400ms per slot

        tracing::info!(
            "Evidence submitted (MOCK): space_id={}, type={}, hash={}, tx={}, slot={}",
            space_id,
            evidence_type,
            hash,
            &signature[..16],
            slot
        );

        Ok((signature, slot))
    }
}

/// 验证证据Hash
pub fn verify_hash(data: &str, expected_hash: &str) -> bool {
    let mut hasher = sha2::Sha256::new();
    hasher.update(data.as_bytes());
    let computed = format!("{:x}", hasher.finalize());
    computed == expected_hash
}

/// 从谈判记录计算Session Hash
pub fn compute_session_hash(messages: &[crate::negotiation::SpaceMessage]) -> String {
    let mut hasher = sha2::Sha256::new();

    for msg in messages {
        hasher.update(msg.id.as_bytes());
        hasher.update(msg.space_id.as_bytes());
        hasher.update(msg.sender_id.as_bytes());
        hasher.update(format!("{:?}", msg.msg_type).as_bytes());
        hasher.update(msg.content.cipher.as_bytes());
        hasher.update(msg.content.nonce.as_bytes());
        hasher.update(msg.timestamp.to_le_bytes());
        hasher.update(msg.round.to_le_bytes());
    }

    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_memo_data_format() {
        let data = format!("GAGGLE:test-space:{}:abc123", EvidenceType::SessionHash);
        assert_eq!(data, "GAGGLE:test-space:session_hash:abc123");
    }

    #[test]
    fn test_verify_hash() {
        let data = "test evidence data";
        let mut hasher = sha2::Sha256::new();
        hasher.update(data.as_bytes());
        let hash = format!("{:x}", hasher.finalize());
        assert!(verify_hash(data, &hash));
        assert!(!verify_hash(data, "wrong_hash"));
    }
}
