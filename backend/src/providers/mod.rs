// GeZi for fnOS —— 网盘客户端入口
// SPDX-License-Identifier: AGPL-3.0-or-later
pub mod aliyun;
pub mod aliyun_sign;
pub mod quarkuc;

use crate::error::{AppError, AppResult};
use crate::pan::{AccountInfo, Credential, DownloadLink, FileEntry, PanKind, ShareRef};
use serde_json::Value;

pub struct PanClient {
    pub pan: PanKind,
    pub cred: Credential,
    inner: Inner,
}

/// 创建客户端时的可选行为开关
#[derive(Debug, Clone, Copy, Default)]
pub struct PanOptions {
    /// 阿里云盘：免转存失败时是否走「转存到自己网盘再取链」
    pub aliyun_transfer: bool,
}

enum Inner {
    QuarkUc(quarkuc::QuarkUc),
    Aliyun(aliyun::AliyunClient),
}

impl PanClient {
    pub async fn new(
        pan: PanKind,
        cred: Credential,
        http: reqwest::Client,
        opts: PanOptions,
    ) -> AppResult<Self> {
        let inner = match pan {
            PanKind::Aliyun => {
                let c = aliyun::AliyunClient::new(http, cred.clone(), opts.aliyun_transfer).await?;
                Inner::Aliyun(c)
            }
            _ => Inner::QuarkUc(quarkuc::QuarkUc::new(pan, cred.cookie.clone(), http)),
        };
        Ok(Self { pan, cred, inner })
    }

    pub async fn account_info(&mut self) -> AppResult<AccountInfo> {
        match &mut self.inner {
            Inner::QuarkUc(c) => c.account_info().await,
            Inner::Aliyun(c) => c.account_info().await,
        }
    }

    /// 取分享凭证（阿里会顺带拉一次 access_token）
    pub async fn ensure_share_token(&mut self, share: &mut ShareRef) -> AppResult<()> {
        match &mut self.inner {
            Inner::QuarkUc(c) => c.ensure_share_token(share).await,
            Inner::Aliyun(c) => c.ensure_share_token(share).await,
        }
    }

    pub async fn list_share(
        &mut self,
        share: &mut ShareRef,
        dir_fid: &str,
        page: u32,
        size: u32,
    ) -> AppResult<(Vec<FileEntry>, i64)> {
        match &mut self.inner {
            Inner::QuarkUc(c) => c.list_share(share, dir_fid, page, size).await,
            Inner::Aliyun(c) => c.list_share(share, dir_fid, page, size).await,
        }
    }

    pub async fn download_links(
        &mut self,
        share: &mut ShareRef,
        entries: &[FileEntry],
    ) -> AppResult<Vec<DownloadLink>> {
        match &mut self.inner {
            Inner::QuarkUc(c) => c.download_links(share, entries).await,
            Inner::Aliyun(c) => c.download_links(share, entries).await,
        }
    }

    /// 清理阿里转存留下的临时目录（best-effort）
    pub async fn cleanup_folder(&mut self, folder_id: &str) -> AppResult<()> {
        match &mut self.inner {
            Inner::Aliyun(c) => c.cleanup_folder(folder_id).await,
            _ => Ok(()),
        }
    }

    /// 凭证有变化时返回最新值（阿里轮换 refresh_token、夸克/UC 续期 Cookie）
    pub fn updated_credential(&self) -> Option<Credential> {
        match &self.inner {
            Inner::Aliyun(c) => Some(c.cred.clone()),
            Inner::QuarkUc(c) => {
                let cookie = c.cookie_string();
                if cookie != self.cred.cookie {
                    let mut next = self.cred.clone();
                    next.cookie = cookie;
                    Some(next)
                } else {
                    None
                }
            }
        }
    }

    /// 主动续期（夸克/UC 的 __puus）；阿里由 ensure_access_token 自动处理
    pub async fn refresh_web_cookie(&self) -> AppResult<()> {
        match &self.inner {
            Inner::QuarkUc(c) => {
                c.refresh_cookie().await?;
                Ok(())
            }
            Inner::Aliyun(_) => Ok(()),
        }
    }
}

// ---------------- 各家共用的响应判定 ----------------

/// 夸克/UC 共用的成功判定：code == 0 或 "OK"，且没有显式 status 错误。
pub fn check_body(v: &Value, ctx: &str) -> AppResult<()> {
    if let Some(code) = v.get("code") {
        let ok = match code {
            Value::Number(n) => n.as_i64() == Some(0),
            Value::String(s) => s == "OK" || s == "0",
            _ => true,
        };
        if !ok {
            let msg = v
                .get("message")
                .or_else(|| v.get("msg"))
                .and_then(|m| m.as_str())
                .unwrap_or("未知错误");
            let code_txt = match code {
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.clone(),
                _ => String::new(),
            };
            return Err(AppError::upstream(format!(
                "{ctx}失败：{msg}（code {code_txt}）"
            )));
        }
    } else if let Some(status) = v.get("status").and_then(|s| s.as_i64()) {
        if status != 200 {
            let msg = v
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("未知错误");
            return Err(AppError::upstream(format!("{ctx}失败：{msg}（HTTP {status}）")));
        }
    }
    Ok(())
}

pub fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut cur = v;
    for p in path {
        cur = cur.get(*p)?;
    }
    cur.as_str()
}

pub fn i64_at(v: &Value, path: &[&str]) -> i64 {
    let mut cur = v;
    for p in path {
        match cur.get(*p) {
            Some(c) => cur = c,
            None => return 0,
        }
    }
    match cur {
        Value::Number(n) => n.as_i64().unwrap_or(0),
        Value::String(s) => s.parse().unwrap_or(0),
        _ => 0,
    }
}

pub fn bool_at(v: &Value, path: &[&str]) -> bool {
    let mut cur = v;
    for p in path {
        match cur.get(*p) {
            Some(c) => cur = c,
            None => return false,
        }
    }
    matches!(cur, Value::Bool(true)) || cur.as_i64() == Some(1)
}
