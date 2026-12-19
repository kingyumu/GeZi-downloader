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

/// 测试可注入的基址（生产环境恒为 https://api.aliyundrive.com）
fn api_base() -> String {
    std::env::var("GEZI_ALIYUN_API_BASE").unwrap_or_else(|_| API_BASE.to_string())
}

macro_rules! api_url {
    ($path:expr) => {
        format!("{}{}", api_base(), $path)
    };
}
const AUTH_BASE: &str = "https://auth.aliyundrive.com";
const OAUTH_BASE: &str = "https://open.aliyundrive.com";
/// 网页版 OAuth client_id（与上游 AliyunConstants.WebClientId 一致）
const WEB_CLIENT_ID: &str = "25dzX3vbYqktVxyX";
const PAGE_SIZE: u32 = 100;

pub struct AliyunClient {
    http: reqwest::Client,
    pub cred: Credential,
    /// 免转存失败时是否允许「转存到自己网盘再取链」
    transfer_enabled: bool,
}

impl AliyunClient {
    pub async fn new(
        http: reqwest::Client,
        cred: Credential,
        transfer_enabled: bool,
    ) -> AppResult<Self> {
        Ok(Self {
            http,
            cred,
            transfer_enabled,
        })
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
        self.post_with_device(url, body, share_token, None).await
    }

    async fn post_with_device(
        &self,
        url: &str,
        body: Value,
        share_token: Option<&str>,
        device: Option<(&str, &str)>,
    ) -> AppResult<Value> {
        let mut req = self.base_req(reqwest::Method::POST, url).json(&body);
        if !self.cred.access_token.is_empty() {
            req = req.header("Authorization", self.auth_header());
        }
        if let Some(t) = share_token {
            req = req.header("x-share-token", t);
        }
        if let Some((id, sig)) = device {
            req = req.header("x-device-id", id).header("x-signature", sig);
        } else if !self.cred.device_id.is_empty() && !self.cred.device_signature.is_empty() {
            req = req
                .header("x-device-id", &self.cred.device_id)
                .header("x-signature", &self.cred.device_signature);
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
        self.ensure_access_token().await?;
        self.ensure_user_info().await?;
        Ok(AccountInfo {
            name: if self.cred.name.is_empty() {
                "阿里云盘账号".to_string()
            } else {
                self.cred.name.clone()
            },
            avatar: self.cred.avatar.clone(),
            user_id: self.cred.user_id.clone(),
        })
    }

    /// 取账号信息（user_id / drive_id / 昵称 / 头像），并缓存到 cred
    async fn ensure_user_info(&mut self) -> AppResult<()> {
        if !self.cred.user_id.is_empty() && !self.cred.drive_id.is_empty() {
            return Ok(());
        }
        let v = self
            .post(&api_url!("/v2/user/get"), json!({}), None)
            .await?;
        let uid = str_at(&v, &["user_id"]).unwrap_or("").to_string();
        if uid.is_empty() {
            return Err(AppError::upstream(
                "阿里云盘未返回账号标识（user_id），无法建立设备会话",
            ));
        }
        self.cred.user_id = uid;
        if let Some(did) = str_at(&v, &["default_drive_id"]) {
            if !did.is_empty() {
                self.cred.drive_id = did.to_string();
            }
        }
        if let Some(name) = str_at(&v, &["nick_name"]).or_else(|| str_at(&v, &["name"])) {
            self.cred.name = name.to_string();
        }
        if let Some(av) = str_at(&v, &["avatar"]).or_else(|| str_at(&v, &["avatar_url"])) {
            self.cred.avatar = av.to_string();
        }
        Ok(())
    }

    /// 建立/续期设备会话（secp256k1 签名，25 分钟有效）
    async fn ensure_device_session(&mut self) -> AppResult<()> {
        let now = Self::now();
        if !self.cred.device_signature.is_empty() && now < self.cred.device_expires_at - 60 {
            return Ok(());
        }
        self.ensure_access_token().await?;
        self.ensure_user_info().await?;
        if self.cred.device_private_key.is_empty() {
            self.cred.device_private_key = super::aliyun_sign::new_private_key();
        }
        if self.cred.device_id.is_empty() {
            use rand::RngCore;
            let mut buf = [0u8; 16];
            rand::rng().fill_bytes(&mut buf);
            self.cred.device_id = buf.iter().map(|b| format!("{b:02x}")).collect();
        }
        let (sig, pubkey) = super::aliyun_sign::sign(
            &self.cred.device_private_key,
            &self.cred.device_id,
            &self.cred.user_id,
            0,
        )
        .map_err(|e| AppError::upstream(format!("阿里设备签名失败：{e}")))?;
        let body = json!({
            "deviceName": "GeZi",
            "modelName": "Windows网页版",
            "pubKey": pubkey,
        });
        let v = self
            .post_with_device(
                &api_url!("/users/v1/users/device/create_session"),
                body,
                None,
                Some((&self.cred.device_id.clone(), &sig)),
            )
            .await?;
        if !v.get("result").and_then(|x| x.as_bool()).unwrap_or(false) {
            let msg = str_at(&v, &["message"]).unwrap_or("服务端未返回 result=true");
            return Err(AppError::upstream(format!(
                "阿里云盘设备会话创建失败：{msg}"
            )));
        }
        self.cred.device_signature = sig;
        self.cred.device_expires_at = now + 25 * 60;
        Ok(())
    }

    pub async fn ensure_share_token(&mut self, share: &mut ShareRef) -> AppResult<()> {
        if !share.share_token.is_empty() {
            return Ok(());
        }
        self.ensure_access_token().await?;
        let v = self
            .post(
                &api_url!("/v2/share_link/get_share_token"),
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
                    &api_url!("/adrive/v2/file/list_by_share"),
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
        let mut errors: Vec<String> = Vec::new();

        for f in entries {
            let mut url = String::new();
            let mut stored_folder = String::new();

            // 1) 免转存
            let body = json!({
                "share_id": share.share_id,
                "file_id": f.fid,
                "expire_sec": 115200,
            });
            let direct = self
                .post(
                    &api_url!("/v2/file/get_share_link_download_url"),
                    body,
                    Some(&token),
                )
                .await;
            let mut direct_err = String::new();
            match direct {
                Ok(v) => {
                    url = str_at(&v, &["url"])
                        .or_else(|| str_at(&v, &["download_url"]))
                        .or_else(|| str_at(&v, &["body", "url"]))
                        .unwrap_or("")
                        .to_string();
                    if url.is_empty() {
                        direct_err = "免转存未返回下载地址".into();
                    }
                }
                Err(e) => direct_err = format!("{e}"),
            }

            // 2) 转存兜底（实验开关）
            if url.is_empty() && self.transfer_enabled {
                match self.transfer_one(share, f).await {
                    Ok((u, folder)) => {
                        url = u;
                        stored_folder = folder;
                    }
                    Err(e) => errors.push(format!("{}：{direct_err}；转存也失败：{e}", f.name)),
                }
            }

            if url.is_empty() {
                if !self.transfer_enabled {
                    errors.push(format!("{}：{direct_err}", f.name));
                }
                continue;
            }

            out.push(DownloadLink {
                fid: f.fid.clone(),
                name: f.name.clone(),
                size: if f.size > 0 { f.size } else { 0 },
                url,
                headers: vec![
                    ("User-Agent".to_string(), profile.dl_ua.to_string()),
                    ("Referer".to_string(), profile.referer.to_string()),
                    ("Accept".to_string(), "*/*".to_string()),
                ],
                md5: String::new(),
                sha1: String::new(),
                stored_folder,
            });
        }

        if out.is_empty() {
            return Err(AppError::upstream(format!(
                "阿里云盘取直链失败：{}",
                if errors.is_empty() {
                    "服务端未返回下载地址".to_string()
                } else {
                    errors.join("；")
                }
            )));
        }
        Ok(out)
    }

    // ---------------- 转存到自己网盘 ----------------

    async fn own_list(&self, drive_id: &str, parent: &str) -> AppResult<Vec<Value>> {
        let v = self
            .post(
                &api_url!("/adrive/v3/file/list"),
                json!({
                    "drive_id": drive_id,
                    "parent_file_id": parent,
                    "limit": 100,
                    "order_by": "name",
                    "order_direction": "ASC",
                    "fields": "*",
                }),
                None,
            )
            .await?;
        Ok(v.get("items").and_then(|i| i.as_array()).cloned().unwrap_or_default())
    }

    async fn create_folder(&self, drive_id: &str, parent: &str, name: &str) -> AppResult<String> {
        let v = self
            .post(
                &api_url!("/adrive/v2/file/createWithFolders"),
                json!({
                    "drive_id": drive_id,
                    "parent_file_id": parent,
                    "name": name,
                    "type": "folder",
                    "check_name_mode": "refuse",
                }),
                None,
            )
            .await?;
        let fid = str_at(&v, &["file_id"]).unwrap_or("");
        if fid.is_empty() {
            let msg = str_at(&v, &["message"]).unwrap_or("未返回 file_id");
            return Err(AppError::upstream(format!("创建目录失败：{msg}")));
        }
        Ok(fid.to_string())
    }

    async fn ensure_root_folder(&mut self, drive_id: &str) -> AppResult<String> {
        for item in self.own_list(drive_id, "root").await? {
            if str_at(&item, &["name"]) == Some("GeZi")
                && str_at(&item, &["type"]) == Some("folder")
            {
                if let Some(id) = str_at(&item, &["file_id"]) {
                    return Ok(id.to_string());
                }
            }
        }
        match self.create_folder(drive_id, "root", "GeZi").await {
            Ok(id) => Ok(id),
            Err(_) => {
                // 并发下可能已被建好，再查一次
                for item in self.own_list(drive_id, "root").await? {
                    if str_at(&item, &["name"]) == Some("GeZi")
                        && str_at(&item, &["type"]) == Some("folder")
                    {
                        if let Some(id) = str_at(&item, &["file_id"]) {
                            return Ok(id.to_string());
                        }
                    }
                }
                Err(AppError::upstream("无法创建阿里中转目录 GeZi"))
            }
        }
    }

    /// 批量网关：/adrive/v4/batch，内层路径 + body
    async fn batch_call(
        &self,
        inner_path: &str,
        inner_body: Value,
        share_token: Option<&str>,
    ) -> AppResult<Value> {
        let body = json!({
            "resource": "file",
            "requests": [{
                "id": "0",
                "method": "POST",
                "url": inner_path,
                "headers": { "Content-Type": "application/json" },
                "body": inner_body,
            }],
        });
        let v = self
            .post(&api_url!("/adrive/v4/batch"), body, share_token)
            .await?;
        let reply = v
            .get("responses")
            .and_then(|r| r.as_array())
            .and_then(|a| a.first())
            .ok_or_else(|| AppError::upstream("阿里批量接口没有返回 responses"))?;
        let status = i64_at(reply, &["status"]);
        let inner = reply.get("body").cloned().unwrap_or(Value::Null);
        if !(200..300).contains(&status) {
            let msg = str_at(&inner, &["message"]).unwrap_or("批量操作失败");
            return Err(AppError::upstream(format!(
                "阿里批量操作失败（HTTP {status}）：{msg}"
            )));
        }
        // 异步任务要等
        if let Some(task_id) = str_at(&inner, &["async_task_id"]) {
            if !task_id.is_empty() {
                for _ in 0..40 {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    let t = self
                        .post(
                            &api_url!("/v2/async_task/get"),
                            json!({ "async_task_id": task_id }),
                            None,
                        )
                        .await?;
                    let st = str_at(&t, &["status"]).unwrap_or("");
                    if st == "succeed" || st == "Succeed" {
                        break;
                    }
                    if st == "failed" || st == "Failed" {
                        return Err(AppError::upstream(format!(
                            "阿里转存任务失败：{}",
                            str_at(&t, &["message"]).unwrap_or("未知原因")
                        )));
                    }
                }
            }
        }
        Ok(inner)
    }

    async fn get_own_download_url(&self, drive_id: &str, file_id: &str) -> AppResult<String> {
        let v = self
            .post(
                &api_url!("/v2/file/get_download_url"),
                json!({
                    "drive_id": drive_id,
                    "file_id": file_id,
                    "expire_sec": 115200,
                }),
                None,
            )
            .await?;
        let url = str_at(&v, &["url"])
            .or_else(|| str_at(&v, &["download_url"]))
            .unwrap_or("");
        if url.is_empty() {
            return Err(AppError::upstream(format!(
                "转存后未取到下载地址：{}",
                str_at(&v, &["message"]).unwrap_or("未知原因")
            )));
        }
        Ok(url.to_string())
    }

    async fn trash(&mut self, drive_id: &str, file_id: &str) -> AppResult<()> {
        self.post(
            &api_url!("/v2/recyclebin/trash"),
            json!({ "drive_id": drive_id, "file_id": file_id }),
            None,
        )
        .await
        .map(|_| ())
    }

    /// 转存一个分享文件，返回 (下载地址, 临时目录 id)
    async fn transfer_one(&mut self, share: &ShareRef, f: &FileEntry) -> AppResult<(String, String)> {
        self.ensure_device_session().await?;
        let drive_id = self.cred.drive_id.clone();
        if drive_id.is_empty() {
            return Err(AppError::upstream("阿里云盘缺少 drive_id，无法转存"));
        }
        let root = self.ensure_root_folder(&drive_id).await?;
        let folder_name = format!("task-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let folder = self.create_folder(&drive_id, &root, &folder_name).await?;
        let result = self.do_transfer(&drive_id, &folder, share, f).await;
        match result {
            Ok(url) => Ok((url, folder)),
            Err(e) => {
                // 转存失败别把临时目录留在用户网盘里
                let _ = self.trash(&drive_id, &folder).await;
                Err(e)
            }
        }
    }

    async fn do_transfer(
        &mut self,
        drive_id: &str,
        folder: &str,
        share: &ShareRef,
        f: &FileEntry,
    ) -> AppResult<String> {
        // 快照已有文件，之后只认新增的那个
        let before: Vec<String> = self
            .own_list(drive_id, folder)
            .await?
            .iter()
            .filter_map(|it| str_at(it, &["file_id"]).map(|s| s.to_string()))
            .collect();

        let copy_body = json!({
            "share_id": share.share_id,
            "file_id": f.fid,
            "to_drive_id": drive_id,
            "to_parent_file_id": folder,
            "auto_rename": true,
        });
        let copied = self
            .batch_call("/file/copy", copy_body, Some(&share.share_token))
            .await?;
        let saved_id = str_at(&copied, &["file_id"]).unwrap_or("").to_string();

        let mut final_id = String::new();
        let mut delay_ms = 120u64;
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            delay_ms = (delay_ms * 2).min(1000);
            let items = self.own_list(drive_id, folder).await?;
            for it in items {
                let id = str_at(&it, &["file_id"]).unwrap_or("");
                if id.is_empty() || before.iter().any(|b| b == id) {
                    continue;
                }
                let is_dir = str_at(&it, &["type"]) == Some("folder");
                if is_dir {
                    continue;
                }
                if !saved_id.is_empty() && id == saved_id {
                    final_id = id.to_string();
                    break;
                }
                if str_at(&it, &["name"]) == Some(f.name.as_str()) {
                    final_id = id.to_string();
                    break;
                }
            }
            if !final_id.is_empty() {
                break;
            }
        }
        if final_id.is_empty() {
            return Err(AppError::upstream("转存后 15 秒内没看到文件"));
        }
        self.get_own_download_url(drive_id, &final_id).await
    }

    /// 下载结束后清理临时目录（best-effort）
    pub async fn cleanup_folder(&mut self, folder_id: &str) -> AppResult<()> {
        if folder_id.is_empty() {
            return Ok(());
        }
        self.ensure_device_session().await?;
        let drive_id = self.cred.drive_id.clone();
        if drive_id.is_empty() {
            return Ok(());
        }
        self.trash(&drive_id, folder_id).await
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
