// GeZi for fnOS —— 阿里云盘设备会话签名（secp256k1）
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// 协议来自上游 AliyunSignature.cs：摘要是
//   sha256("{appId}:{deviceId}:{userId}:{nonce}")
// 输出紧凑签名 r(64 hex) + s(64 hex) + recovery(2 hex)，公钥用未压缩格式。
use k256::ecdsa::SigningKey;
use sha2::{Digest, Sha256};

pub const APP_ID: &str = "5dde4e1bdf9e4966b387ba58f4b3fdc3";

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(device_id: &str, user_id: &str, nonce: u64) -> [u8; 32] {
    let msg = format!("{APP_ID}:{device_id}:{user_id}:{nonce}");
    let mut h = Sha256::new();
    h.update(msg.as_bytes());
    let out = h.finalize();
    let mut buf = [0u8; 32];
    buf.copy_from_slice(&out);
    buf
}

/// 生成新的 32 字节私钥（十六进制）
pub fn new_private_key() -> String {
    use rand::RngCore;
    loop {
        let mut buf = [0u8; 32];
        rand::rng().fill_bytes(&mut buf);
        if SigningKey::from_slice(&buf).is_ok() {
            return hex_encode(&buf);
        }
    }
}

/// 未压缩公钥：04 || x || y
pub fn public_key(private_hex: &str) -> anyhow::Result<String> {
    let raw = hex::decode(private_hex)?;
    let key = SigningKey::from_slice(&raw)?;
    let point = key.verifying_key().to_encoded_point(false);
    Ok(hex_encode(point.as_bytes()))
}

/// 返回 (130 位十六进制签名, 未压缩公钥)
pub fn sign(
    private_hex: &str,
    device_id: &str,
    user_id: &str,
    nonce: u64,
) -> anyhow::Result<(String, String)> {
    let raw = hex::decode(private_hex)?;
    let key = SigningKey::from_slice(&raw)?;
    let pubkey = hex_encode(key.verifying_key().to_encoded_point(false).as_bytes());
    let d = digest(device_id, user_id, nonce);
    let (sig, recid) = key.sign_prehash_recoverable(&d)?;
    // k256 默认输出 low-s
    let bytes = sig.to_bytes();
    let sig_hex = format!("{}{}{:02x}", hex_encode(&bytes[..32]), hex_encode(&bytes[32..]), recid.to_byte());
    Ok((sig_hex, pubkey))
}

#[cfg(test)]
mod tests {
    use super::*;
    use k256::ecdsa::signature::hazmat::PrehashVerifier;
    use k256::ecdsa::{Signature, VerifyingKey};

    #[test]
    fn sign_is_130_hex_and_verifies() {
        let priv_hex = new_private_key();
        let device = "00112233445566778899aabbccddeeff";
        let user = "0123456789abcdef0123456789abcdef";
        let (sig_hex, pub_hex) = sign(&priv_hex, device, user, 0).unwrap();
        assert_eq!(sig_hex.len(), 130);
        assert!(pub_hex.starts_with("04"));
        assert_eq!(pub_hex.len(), 130);

        let sig_bytes = hex::decode(&sig_hex[..128]).unwrap();
        let sig = Signature::from_slice(&sig_bytes).unwrap();
        let pub_bytes = hex::decode(&pub_hex).unwrap();
        // 签名是对「摘要本身」做的，验签也必须用 prehash，不能二次哈希
        let vk = VerifyingKey::from_sec1_bytes(&pub_bytes).unwrap();
        vk.verify_prehash(&digest(device, user, 0), &sig).unwrap();
    }
}
