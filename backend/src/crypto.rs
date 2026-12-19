// GeZi for fnOS —— 凭证加密（替代桌面端的 Windows DPAPI）
// SPDX-License-Identifier: AGPL-3.0-or-later
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use rand::RngCore;
use std::path::Path;

const PREFIX: &str = "enc:v1:";

fn read_or_create_key(dir: &Path) -> anyhow::Result<[u8; 32]> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("secret.key");
    if let Ok(bytes) = std::fs::read(&path) {
        if bytes.len() == 32 {
            return Ok(bytes.try_into().unwrap());
        }
    }
    let mut key = [0u8; 32];
    rand::rng().fill_bytes(&mut key);
    std::fs::write(&path, key)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(key)
}

pub struct Cipher {
    key: [u8; 32],
}

impl Cipher {
    pub fn new(dir: &Path) -> anyhow::Result<Self> {
        Ok(Self {
            key: read_or_create_key(dir)?,
        })
    }

    pub fn encrypt(&self, plain: &str) -> anyhow::Result<String> {
        let cipher = Aes256Gcm::new_from_slice(&self.key)
            .map_err(|_| anyhow::anyhow!("加密密钥长度错误"))?;
        let mut nonce = [0u8; 12];
        rand::rng().fill_bytes(&mut nonce);
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce), plain.as_bytes())
            .map_err(|_| anyhow::anyhow!("加密失败"))?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&ct);
        Ok(format!("{PREFIX}{}", B64.encode(out)))
    }

    pub fn decrypt(&self, stored: &str) -> anyhow::Result<String> {
        let Some(body) = stored.strip_prefix(PREFIX) else {
            // 兼容早期明文
            return Ok(stored.to_string());
        };
        let raw = B64.decode(body)?;
        if raw.len() < 13 {
            anyhow::bail!("密文长度异常");
        }
        let (nonce, ct) = raw.split_at(12);
        let cipher = Aes256Gcm::new_from_slice(&self.key)
            .map_err(|_| anyhow::anyhow!("加密密钥长度错误"))?;
        let pt = cipher
            .decrypt(Nonce::from_slice(nonce), ct)
            .map_err(|_| anyhow::anyhow!("解密失败（密钥已更换？）"))?;
        Ok(String::from_utf8(pt)?)
    }
}
