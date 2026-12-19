// GeZi for fnOS —— 网盘公共类型 / 客户端身份档案 / 分享链接解析
// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanKind {
    Quark,
    Uc,
    Aliyun,
}

impl PanKind {
    pub fn as_str(self) -> &'static str {
        match self {
            PanKind::Quark => "quark",
            PanKind::Uc => "uc",
            PanKind::Aliyun => "aliyun",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            PanKind::Quark => "夸克网盘",
            PanKind::Uc => "UC 网盘",
            PanKind::Aliyun => "阿里云盘",
        }
    }
    pub fn from_str(s: &str) -> AppResult<Self> {
        match s {
            "quark" => Ok(PanKind::Quark),
            "uc" => Ok(PanKind::Uc),
            "aliyun" => Ok(PanKind::Aliyun),
            other => Err(AppError::bad(format!("未知网盘: {other}"))),
        }
    }
    /// 默认单文件连接数（对 NAS 场景下调过：原桌面端是 512/256/64）
    pub fn default_conns(self) -> usize {
        match self {
            PanKind::Quark => 64,
            PanKind::Uc => 48,
            PanKind::Aliyun => 24,
        }
    }
}

/// 客户端身份档案：取链与下载必须使用同一份，否则服务端会认为身份自相矛盾。
#[derive(Debug, Clone)]
pub struct Profile {
    pub api_base: &'static str,
    pub account_url: &'static str,
    pub api_ua: &'static str,
    pub dl_ua: &'static str,
    pub referer: &'static str,
    pub origin: &'static str,
    pub query: &'static [(&'static str, &'static str)],
    /// 与 UA 自洽的 Sec-Ch-Ua（UC 客户端身份需要；网页域不能带）
    pub sec_ch_ua: Option<&'static str>,
}

const QUARK_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) quark-cloud-drive/3.14.2 Chrome/112.0.5615.165 Electron/24.1.3.8 Safari/537.36 Channel/pckk_other_ch";
// 与上游 PanClientProfile 逐字一致：Channel 必须是 ucpan_other_ch，
// Sec-Ch-Ua 里的 Chromium 版本必须和 UA 对得上，否则等于自证非客户端。
const UC_API_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) uc-cloud-drive/2.5.20 Chrome/100.0.4896.160 Electron/18.3.5.4-b478491100 Safari/537.36 Channel/ucpan_other_ch";
const UC_SEC_CH_UA: &str = "\"Not=A?Brand\";v=\"99\", \"Chromium\";v=\"100\", \"Google Chrome\";v=\"100\"";
const UC_WEB_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

pub const ALIYUN_API_BASE: &str = "https://api.aliyundrive.com";
pub const ALIYUN_AUTH_BASE: &str = "https://auth.aliyundrive.com";

impl PanKind {
    pub fn profile(self) -> Profile {
        match self {
            PanKind::Quark => Profile {
                api_base: "https://drive-pc.quark.cn",
                account_url: "https://pan.quark.cn/account/info?fr=pc&platform=pc",
                api_ua: QUARK_UA,
                dl_ua: QUARK_UA,
                referer: "https://pan.quark.cn/",
                origin: "https://pan.quark.cn",
                query: &[("pr", "ucpro"), ("fr", "pc"), ("sys", "win32"), ("ve", "3.14.2")],
                sec_ch_ua: None,
            },
            PanKind::Uc => Profile {
                api_base: "https://pc-api.uc.cn",
                account_url: "https://drive.uc.cn/account/info",
                api_ua: UC_API_UA,
                dl_ua: UC_API_UA,
                referer: "https://drive.uc.cn/",
                origin: "https://drive.uc.cn",
                query: &[("pr", "UCBrowser"), ("fr", "pc"), ("sys", "win32"), ("ve", "1.8.8")],
                sec_ch_ua: Some(UC_SEC_CH_UA),
            },
            PanKind::Aliyun => Profile {
                api_base: ALIYUN_API_BASE,
                account_url: "https://api.aliyundrive.com/v2/user/get",
                api_ua: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
                dl_ua: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
                referer: "https://www.alipan.com/",
                origin: "https://www.alipan.com",
                query: &[],
                sec_ch_ua: None,
            },
        }
    }

    /// UC 的网页域 account/info 认网页 UA，其余一律用 API UA。
    pub fn ua_for(self, url: &str, api: bool) -> &'static str {
        let p = self.profile();
        if !api {
            return p.dl_ua;
        }
        if self == PanKind::Uc && url.contains("drive.uc.cn") {
            return UC_WEB_UA;
        }
        p.api_ua
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShareRef {
    pub pan: PanKind,
    /// 分享 ID（夸克/UC 的 pwd_id，阿里的 share_id）
    pub share_id: String,
    #[serde(default)]
    pub passcode: String,
    #[serde(default)]
    pub stoken: String,
    /// 阿里：x-share-token
    #[serde(default)]
    pub share_token: String,
    #[serde(default)]
    pub share_name: String,
    #[serde(default)]
    pub share_user: String,
    /// 阿里分享需要 share_id + creator 才能列目录
    #[serde(default)]
    pub creator: String,
}

impl ShareRef {
    pub fn new(pan: PanKind, share_id: String, passcode: String) -> Self {
        Self {
            pan,
            share_id,
            passcode,
            stoken: String::new(),
            share_token: String::new(),
            share_name: String::new(),
            share_user: String::new(),
            creator: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub fid: String,
    pub name: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub is_dir: bool,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadLink {
    pub fid: String,
    pub name: String,
    pub size: i64,
    pub url: String,
    /// 下载时必须带的头（与取链身份一致）
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub md5: String,
    #[serde(default)]
    pub sha1: String,
    /// 阿里转存：下载结束后要清理的临时目录 id
    #[serde(default)]
    pub stored_folder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AccountInfo {
    pub name: String,
    pub avatar: String,
    pub user_id: String,
}

/// 账号凭证（加密后落库）。字段刻意做成可选，方便不同网盘共用一张表。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Credential {
    #[serde(default)]
    pub cookie: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub drive_id: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub avatar: String,
    // ---- 阿里设备会话（secp256k1，本地生成后持久化）----
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub device_private_key: String,
    #[serde(default)]
    pub device_signature: String,
    #[serde(default)]
    pub device_expires_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShareInfo {
    pub pan: PanKind,
    pub share_id: String,
    pub share_name: String,
    pub passcode_required: bool,
    pub entries: Vec<FileEntry>,
    pub total: i64,
}

/// 分享链接 / 分享文案解析（含提取码、32 位子目录 fid）。
///
/// 返回 (网盘, 分享 ID, 提取码, 起始目录 fid)
pub fn parse_share_input(input: &str) -> AppResult<(PanKind, String, String, String)> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(AppError::bad("请粘贴分享链接"));
    }

    // 只取第一条链接：从第一个 http 开始，到第二个 http 之前
    let start = trimmed
        .find("http")
        .ok_or_else(|| AppError::bad("请粘贴完整的分享链接（以 http 开头）"))?;
    let mut text = &trimmed[start..];
    if let Some(i) = text[4..].find("http") {
        text = &text[..i + 4];
    }

    let lower = text.to_lowercase();
    let pan = if lower.contains("quark.cn") {
        PanKind::Quark
    } else if lower.contains("uc.cn") {
        PanKind::Uc
    } else if lower.contains("aliyundrive.com") || lower.contains("alipan.com") {
        PanKind::Aliyun
    } else {
        return Err(AppError::bad(
            "无法识别网盘。目前支持：夸克 / UC / 阿里云盘 分享链接",
        ));
    };

    // /s/<id>
    let share_id = text
        .split("/s/")
        .nth(1)
        .map(|rest| {
            rest.chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect::<String>()
        })
        .filter(|s| s.len() >= 6)
        .ok_or_else(|| {
            AppError::bad("链接里没有找到分享 ID，请确认是完整的分享链接（形如 /s/xxxxxx）")
        })?;

    // 提取码：?pwd=xxxx 优先
    let mut passcode = String::new();
    if let Some(caps) = PWD_QUERY.captures(text) {
        passcode = caps.get(1).map(|m| m.as_str().to_string()).unwrap_or_default();
    }
    if passcode.is_empty() {
        // 中文文案：要求关键字前面不是字母数字或 /
        for caps in PWD_CN.captures_iter(text) {
            let Some(m) = caps.get(0) else { continue };
            let prev = text[..m.start()].chars().next_back();
            if matches!(prev, Some(c) if c.is_ascii_alphanumeric() || c == '/' || c == '_') {
                continue;
            }
            if let Some(code) = caps.get(1) {
                passcode = code.as_str().to_string();
                break;
            }
        }
    }

    // 链接里的子目录 fid（32 位），排除分享 ID 本身
    let mut start_fid = String::new();
    for caps in FID32.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            let fid = m.as_str();
            if fid != share_id {
                start_fid = fid.to_string();
            }
        }
    }

    Ok((pan, share_id, passcode, start_fid))
}

static PWD_QUERY: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)pwd=([A-Za-z0-9]+)").unwrap());
static PWD_CN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?:提取码|提取碼|密码|密碼|访问码|訪問碼|口令|pwd)[\s:：=]*([A-Za-z0-9]{1,12})")
        .unwrap()
});
static FID32: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"/([A-Za-z0-9]{32})(?:[-/?#]|$)").unwrap());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quark_link_with_passcode() {
        let (pan, id, pwd, _) = parse_share_input("https://pan.quark.cn/s/abc123def456?pwd=k9m2").unwrap();
        assert_eq!(pan, PanKind::Quark);
        assert_eq!(id, "abc123def456");
        assert_eq!(pwd, "k9m2");
    }

    #[test]
    fn parses_chinese_share_text() {
        let (pan, id, pwd, _) =
            parse_share_input("链接：https://drive.uc.cn/s/8f2c1a9b7d6e 提取码：ab12").unwrap();
        assert_eq!(pan, PanKind::Uc);
        assert_eq!(id, "8f2c1a9b7d6e");
        assert_eq!(pwd, "ab12");
    }

    #[test]
    fn parses_alipan() {
        let (pan, id, _, _) = parse_share_input("https://www.alipan.com/s/Xk39dF2aQ7b").unwrap();
        assert_eq!(pan, PanKind::Aliyun);
        assert_eq!(id, "Xk39dF2aQ7b");
    }

    #[test]
    fn rejects_pwd_inside_share_id() {
        // 分享 ID 本身以 pwd 开头时不能被误当提取码
        let (_, id, pwd, _) = parse_share_input("https://pan.quark.cn/s/pwd1234abcd").unwrap();
        assert_eq!(id, "pwd1234abcd");
        assert_eq!(pwd, "");
    }

    #[test]
    fn rejects_unknown_host() {
        assert!(parse_share_input("https://example.com/s/abc1234567").is_err());
    }
}
