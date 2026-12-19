// GeZi for fnOS —— 阿里云盘
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// 协议移植自上游 src/GeZi.Providers/Aliyun/（AliyunClient.cs）。
// 覆盖：refresh_token 换 access_token（含轮换回写）、分享凭证、分享列目录、免转存取直链。
// 未覆盖：转存到自己网盘再取直链（上游的稳定路径，但需要建目录/复制/轮询一整套，
// 且会往用户网盘写副本），失败时给出明确提示。
use crate::error::{AppError, AppResult};
use crate::pan::{AccountInfo, Credential, DownloadLink, FileEntry, PanKind, ShareRef};
use crate::providers::{i64_at, str_at};
use serde_json::{Value, json};
use std::time::Duration;

const API_BASE: &str = "https://api.aliyundrive.com";
const AUTH_BASE: &str = "https://auth.aliyundrive.com";
const OAUTH_BASE: &str = "https://open.aliyundrive.com";
/// 网页版 OAuth client_id（与上游 AliyunConstants.WebClientId 一致）
const WEB_CLIENT_ID: &str = "25dzX3vbYqktVxyX";
const PAGE_SIZE: u32 = 100;

pub struct AliyunClient {
    http: reqwest::Client,
    pub cred: Credential,
}

impl AliyunClient {
    pub async fn new(http: reqwest::Client, cred: Credential) -> AppResult<Self> {
        Ok(Self { http, cred })
    }

    fn now() -> i64 {
        crate::engine::now()
    }

    fn base_req(&self, method: reqwest::Method, url: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, url)
            .header("User-Agent", PanKind::Aliyun.profile().api_ua)
            .header("Accept", "application/json, text/plain, */*")
            .header("Referer", "https://www.alipan.com/")
            .header("Origin", "https://www.alipan.com")
            .timeout(Duration::from_secs(30))
    }

    fn auth_header(&self) -> String {
        format!("Bearer {}", self.cred.access_token)
    }

    /// 确保 access_token 可用；必要时用 refresh_token 换（并回写轮换后的 token）
    async fn ensure_access_token(&mut self) -> AppResult<()> {
        if !self.cred.access_token.is_empty() && Self::now() < self.cred.expires_at {
            return Ok(());
        }
        if self.cred.refresh_token.is_empty() {
            if self.cred.access_token.is_empty() {
                return Err(AppError::Unauthorized(
                    "阿里云盘未登录：缺少 refresh_token".into(),
                ));
            }
            return Err(AppError::Unauthorized(
                "阿里云盘登录已过期：网页只给了短期 access_token，请重新导入 refresh_token".into(),
            ));
        }

        // 1) 新版 OAuth
        let body = json!({
            "client_id": WEB_CLIENT_ID,
            "grant_type": "refresh_token",
            "refresh_token": self.cred.refresh_token,
        });
        let mut res = self
            .base_req(reqwest::Method::POST, &format!("{OAUTH_BASE}/oauth/access_token"))
            .json(&body)
            .send()
            .await
            .ok();

        // 2) 旧端点回退
        if res.as_ref().map(|r| !r.status().is_success()).unwrap_or(true) {
            let body = json!({
                "grant_type": "refresh_token",
                "refresh_token": self.cred.refresh_token,
            });
            res = self
                .base_req(reqwest::Method::POST, &format!("{AUTH_BASE}/v2/account/token"))
                .json(&body)
                .send()
                .await
                .ok();
        }

        let Some(resp) = res else {
            return Err(AppError::upstream("阿里云盘刷新登录态失败：网络不可达"));
        };
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let access = str_at(&v, &["access_token"]).unwrap_or("");
        if access.is_empty() {
            let msg = str_at(&v, &["message"])
                .or_else(|| str_at(&v, &["error_description"]))
                .or_else(|| str_at(&v, &["error"]))
                .unwrap_or(&text);
            let msg = if msg.trim().is_empty() {
                text.chars().take(120).collect::<String>()
            } else {
                msg.to_string()
            };
            let last_err = format!("HTTP {status}：{msg}");
            return Err(AppError::Unauthorized(format!(
                "阿里云盘刷新登录态失败（refresh_token 可能已过期，需要重新导入）：{last_err}"
            )));
        }

        self.cred.access_token = access.to_string();
        if let Some(rotated) = str_at(&v, &["refresh_token"]) {
            if !rotated.is_empty() {
                self.cred.refresh_token = rotated.to_string();
            }
        }
        if let Some(drive) = str_at(&v, &["default_drive_id"]) {
            if !drive.is_empty() {
                self.cred.drive_id = drive.to_string();
            }
        }
        let expires_in = i64_at(&v, &["expires_in"]);
        self.cred.expires_at = if expires_in > 300 {
            Self::now() + expires_in - 300
        } else {
            Self::now() + 60
        };
        Ok(())
    }

    async fn post(
        &self,
        url: &str,
        body: Value,
        share_token: Option<&str>,
    ) -> AppResult<Value> {
        let mut req = self.base_req(reqwest::Method::POST, url).json(&body);
        if !self.cred.access_token.is_empty() {
            req = req.header("Authorization", self.auth_header());
        }
        if let Some(t) = share_token {
            req = req.header("x-share-token", t);
        }
        let resp = req.send().await?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if status.as_u16() == 401 {
            return Err(AppError::Unauthorized(
                "阿里云盘：登录态已失效，请到「账号」页重新导入 refresh_token".into(),
            ));
        }
        if status.as_u16() == 410 {
            return Err(AppError::upstream(
                "阿里云盘拒绝了这次请求（HTTP 410，通常是被风控或分享凭证失效）",
            ));
        }
        let v: Value = serde_json::from_str(&text).map_err(|_| {
            AppError::upstream(format!(
                "阿里云盘返回了无法解析的内容（HTTP {status}）：{}",
                text.chars().take(160).collect::<String>()
            ))
        })?;
        if !status.is_success() {
            let msg = str_at(&v, &["message"])
                .or_else(|| str_at(&v, &["error_description"]))
                .unwrap_or("请求失败");
            let code = str_at(&v, &["code"]).unwrap_or("");
            return Err(AppError::upstream(format!(
                "阿里云盘：{msg}{}",
                if code.is_empty() {
                    String::new()
                } else {
                    format!("（{code}）")
                }
            )));
        }
        Ok(v)
    }

    pub async fn account_info(&mut self) -> AppResult<AccountInfo> {
        // 只有 refresh_token 时先换一次 access_token，再做校验
        self.ensure_access_token().await?;
        let v = self
            .base_req(reqwest::Method::POST, &format!("{API_BASE}/v2/user/get"))
            .header("Authorization", self.auth_header())
            .json(&json!({}))
            .send()
            .await?;
        let status = v.status();
        let text = v.text().await.unwrap_or_default();
        if status.as_u16() == 401 {
            return Err(AppError::Unauthorized(
                "refresh_token / access_token 无效，请重新获取".into(),
            ));
        }
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(AppError::upstream(format!(
                "阿里云盘校验失败：{}",
                str_at(&v, &["message"]).unwrap_or("HTTP 错误")
            )));
        }
        let name = str_at(&v, &["nick_name"])
            .or_else(|| str_at(&v, &["name"]))
            .unwrap_or("阿里云盘账号")
            .to_string();
        let avatar = str_at(&v, &["avatar"])
            .or_else(|| str_at(&v, &["avatar_url"]))
            .unwrap_or("")
            .to_string();
        Ok(AccountInfo {
            name,
            avatar,
            user_id: str_at(&v, &["user_id"]).unwrap_or("").to_string(),
        })
    }

    pub async fn ensure_share_token(&mut self, share: &mut ShareRef) -> AppResult<()> {
        if !share.share_token.is_empty() {
            return Ok(());
        }
        self.ensure_access_token().await?;
        let v = self
            .post(
                &format!("{API_BASE}/v2/share_link/get_share_token"),
                json!({ "share_id": share.share_id, "share_pwd": share.passcode }),
                None,
            )
            .await?;
        let token = str_at(&v, &["share_token"]).unwrap_or("");
        if token.is_empty() {
            let msg = str_at(&v, &["message"]).unwrap_or("未返回 share_token");
            let hint = if msg.to_lowercase().contains("sharelink") || msg.contains("不存在") {
                "（分享可能已失效或被取消）"
            } else if msg.to_lowercase().contains("password") {
                "（提取码不正确）"
            } else {
                ""
            };
            return Err(AppError::upstream(format!(
                "阿里云盘获取分享凭证失败：{msg}{hint}"
            )));
        }
        share.share_token = token.to_string();
        Ok(())
    }

    pub async fn list_share(
        &mut self,
        share: &mut ShareRef,
        dir_fid: &str,
        page: u32,
        size: u32,
    ) -> AppResult<(Vec<FileEntry>, i64)> {
        self.ensure_share_token(share).await?;
        let token = share.share_token.clone();
        let parent = if dir_fid.is_empty() || dir_fid == "0" {
            "root"
        } else {
            dir_fid
        };
        let want = if size == 0 { PAGE_SIZE } else { size };

        // page > 1 时先把前面页走完（阿里用 marker 游标）
        let mut marker = String::new();
        let mut skip = (page.saturating_sub(1)) * want;
        let mut out = Vec::new();
        for _ in 0..100 {
            let body = json!({
                "share_id": share.share_id,
                "parent_file_id": parent,
                "limit": want,
                "marker": marker,
                "all": false,
                "fields": "*",
                "url_expire_sec": 14400,
                "order_by": "name",
                "order_direction": "ASC",
                "image_thumbnail_process": "image/resize,w_160/format,jpeg",
                "video_thumbnail_process": "video/snapshot,t_1000,f_jpg,ar_auto,w_300",
            });
            let v = self
                .post(
                    &format!("{API_BASE}/adrive/v2/file/list_by_share"),
                    body,
                    Some(&token),
                )
                .await?;
            let items = v
                .get("items")
                .and_then(|i| i.as_array())
                .cloned()
                .unwrap_or_default();
            if items.is_empty() {
                break;
            }
            for it in &items {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                out.push(normalize_entry(it));
            }
            marker = str_at(&v, &["next_marker"]).unwrap_or("").to_string();
            if marker.is_empty() || out.len() >= want as usize {
                break;
            }
        }
        let total = out.len() as i64;
        Ok((out, total))
    }

    pub async fn download_links(
        &mut self,
        share: &mut ShareRef,
        entries: &[FileEntry],
    ) -> AppResult<Vec<DownloadLink>> {
        if entries.is_empty() {
            return Ok(vec![]);
        }
        self.ensure_share_token(share).await?;
        let token = share.share_token.clone();
        let profile = PanKind::Aliyun.profile();
        let mut out = Vec::new();
        let mut errors = Vec::new();

        for f in entries {
            let body = json!({
                "share_id": share.share_id,
                "file_id": f.fid,
                "expire_sec": 115200,
            });
            match self
                .post(
                    &format!("{API_BASE}/v2/file/get_share_link_download_url"),
                    body,
                    Some(&token),
                )
                .await
            {
                Ok(v) => {
                    let url = str_at(&v, &["url"])
                        .or_else(|| str_at(&v, &["download_url"]))
                        .or_else(|| str_at(&v, &["body", "url"]))
                        .unwrap_or("");
                    if url.is_empty() {
                        errors.push(format!("{}：未返回下载地址", f.name));
                        continue;
                    }
                    out.push(DownloadLink {
                        fid: f.fid.clone(),
                        name: f.name.clone(),
                        size: if f.size > 0 {
                            f.size
                        } else {
                            i64_at(&v, &["size"])
                        },
                        url: url.to_string(),
                        headers: vec![
                            ("User-Agent".to_string(), profile.dl_ua.to_string()),
                            ("Referer".to_string(), profile.referer.to_string()),
                            ("Accept".to_string(), "*/*".to_string()),
                        ],
                        md5: String::new(),
                        sha1: str_at(&v, &["content_hash"]).unwrap_or("").to_string(),
                    });
                }
                Err(e) => errors.push(format!("{}：{e}", f.name)),
            }
        }

        if out.is_empty() {
            return Err(AppError::upstream(format!(
                "阿里云盘取直链失败（该文件可能不允许免转存）：{}",
                errors.join("；")
            )));
        }
        Ok(out)
    }
}

fn normalize_entry(it: &Value) -> FileEntry {
    let ty = str_at(it, &["type"]).unwrap_or("");
    FileEntry {
        fid: str_at(it, &["file_id"]).unwrap_or("").to_string(),
        name: str_at(it, &["name"]).unwrap_or("").to_string(),
        size: i64_at(it, &["size"]),
        is_dir: ty.eq_ignore_ascii_case("folder"),
        token: str_at(it, &["file_id"]).unwrap_or("").to_string(),
        updated_at: str_at(it, &["updated_at"])
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.timestamp())
            .unwrap_or(0),
    }
}
