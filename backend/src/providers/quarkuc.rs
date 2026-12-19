// GeZi for fnOS —— 夸克 / UC（同一套 clouddrive 协议，仅主机与几处细节不同）
// SPDX-License-Identifier: AGPL-3.0-or-later
use super::{bool_at, check_body, i64_at, str_at};
use crate::error::{AppError, AppResult};
use crate::pan::{AccountInfo, DownloadLink, FileEntry, PanKind, ShareRef};
use serde_json::{Value, json};
use std::time::Duration;

const PAGE_SIZE: u32 = 50;

pub struct QuarkUc {
    pan: PanKind,
    /// 会自动续期的 Cookie（__puus 过期时用 config 接口换新的）
    cookie: parking_lot::Mutex<String>,
    http: reqwest::Client,
}

impl QuarkUc {
    pub fn new(pan: PanKind, cookie: String, http: reqwest::Client) -> Self {
        Self {
            pan,
            cookie: parking_lot::Mutex::new(cookie),
            http,
        }
    }

    pub fn cookie_string(&self) -> String {
        self.cookie.lock().clone()
    }

    /// 用 config 接口刷新 `__puus`（服务端在 Set-Cookie 里下发新值）。
    /// 返回是否真的拿到了新 Cookie。
    pub async fn refresh_cookie(&self) -> AppResult<bool> {
        let p = self.profile();
        let url = match self.pan {
            PanKind::Uc => format!("{}/1/clouddrive/config?pr=UCBrowser&fr=pc", p.api_base),
            _ => format!("{}/1/clouddrive/config?pr=ucpro&fr=pc", p.api_base),
        };
        let current = self.cookie_string();
        let resp = self
            .http
            .get(&url)
            .header("User-Agent", p.api_ua)
            .header("Accept", "application/json, text/plain, */*")
            .header("Referer", p.referer)
            .header("Origin", p.origin)
            .header("Cookie", &current)
            .timeout(Duration::from_secs(15))
            .send()
            .await?;

        let mut new_puus: Option<String> = None;
        for value in resp.headers().get_all("set-cookie").iter() {
            let Ok(text) = value.to_str() else { continue };
            for part in text.split(';') {
                let part = part.trim();
                if let Some(v) = part.strip_prefix("__puus=") {
                    if !v.is_empty() {
                        new_puus = Some(v.to_string());
                    }
                }
            }
        }
        let Some(new_value) = new_puus else {
            return Ok(false);
        };

        // 合并进现有 Cookie 串（同名覆盖）
        let mut pairs: Vec<(String, String)> = Vec::new();
        for item in current.split(';') {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            let (k, v) = item.split_once('=').unwrap_or((item, ""));
            if k == "__puus" {
                continue;
            }
            pairs.push((k.to_string(), v.to_string()));
        }
        pairs.push(("__puus".to_string(), new_value));
        let merged = pairs
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        *self.cookie.lock() = merged;
        Ok(true)
    }

    fn profile(&self) -> crate::pan::Profile {
        self.pan.profile()
    }

    /// 带完整浏览器头（UA / Referer / Origin / Sec-Fetch-* 一套自洽身份）
    fn req(&self, method: reqwest::Method, url: &str) -> reqwest::RequestBuilder {
        let p = self.profile();
        let ua = self.pan.ua_for(url, true);
        let same_origin = url.contains("pan.quark.cn");
        // UC 网页域（drive.uc.cn）按 UA 分身份，不能同时带客户端 Sec-Ch-Ua，
        // 两者对不上反而更像伪造。
        let web_domain = self.pan == PanKind::Uc && url.contains("drive.uc.cn");
        let mut req = self
            .http
            .request(method, url)
            .header("User-Agent", ua)
            .header("Accept", "application/json, text/plain, */*")
            .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
            .header("Referer", p.referer)
            .header("Origin", p.origin)
            .header("DNT", "1")
            .header("Cache-Control", "no-cache")
            .header("Pragma", "no-cache")
            .header("Sec-Fetch-Dest", "empty")
            .header("Sec-Fetch-Mode", "cors")
            .header(
                "Sec-Fetch-Site",
                if same_origin { "same-origin" } else { "same-site" },
            )
            .header("Cookie", self.cookie_string())
            .timeout(Duration::from_secs(30));
        if !web_domain {
            if let Some(ch) = p.sec_ch_ua {
                req = req.header("Sec-Ch-Ua", ch);
                req = req
                    .header("Sec-Ch-Ua-Mobile", "?0")
                    .header("Sec-Ch-Ua-Platform", "\"Windows\"");
            }
        }
        req
    }

    /// 分享详情 URL：所有查询参数必须百分号编码。
    /// stoken 是 base64，里面会有 `+` / `=` / `/`，直接拼进 URL 会被服务端
    /// 当成空格解出「非法token」（实测踩过）。
    fn detail_url(&self, share: &ShareRef, dir: &str, page: u32, size: u32) -> String {
        let p = self.profile();
        let path = if self.pan == PanKind::Uc {
            "/1/clouddrive/share/sharepage/v2/detail"
        } else {
            "/1/clouddrive/share/sharepage/detail"
        };
        let mut u = url::Url::parse(&format!("{}{}", p.api_base, path))
            .expect("api base 一定是合法 URL");
        {
            let mut qp = u.query_pairs_mut();
            qp.append_pair("pr", p.query[0].1)
                .append_pair("fr", "pc")
                .append_pair("pwd_id", &share.share_id)
                .append_pair("stoken", &share.stoken)
                .append_pair("pdir_fid", dir)
                .append_pair("force", "0")
                .append_pair("_page", &page.to_string())
                .append_pair("_size", &size.to_string())
                .append_pair("_fetch_banner", "0")
                .append_pair("_fetch_share", "0")
                .append_pair("_fetch_total", "1")
                .append_pair("_sort", "file_type:asc,updated_at:desc")
                .append_pair("ver", "2")
                .append_pair("fetch_share_full_path", "0");
        }
        u.to_string()
    }

    async fn get_json(&self, url: &str, ctx: &str) -> AppResult<Value> {
        let mut refreshed = false;
        loop {
            let resp = self.req(reqwest::Method::GET, url).send().await?;
            let status = resp.status();
            let text = resp.text().await?;
            if status.as_u16() == 401 {
                if !refreshed && self.refresh_cookie().await.unwrap_or(false) {
                    refreshed = true;
                    continue;
                }
                return Err(AppError::Unauthorized(format!(
                    "{ctx}：登录态已失效，请到「账号」页重新导入 Cookie"
                )));
            }
            let v: Value = serde_json::from_str(&text).map_err(|e| {
                AppError::upstream(format!(
                    "{ctx}：返回内容无法解析（HTTP {status}，{e}）：{}",
                    text.chars().take(120).collect::<String>()
                ))
            })?;
            check_body(&v, ctx)?;
            return Ok(v);
        }
    }

    async fn post_json(&self, url: &str, body: Value, ctx: &str) -> AppResult<Value> {
        let mut refreshed = false;
        loop {
            let resp = self
                .req(reqwest::Method::POST, url)
                .json(&body)
                .send()
                .await?;
            let status = resp.status();
            let text = resp.text().await?;
            if status.as_u16() == 401 {
                if !refreshed && self.refresh_cookie().await.unwrap_or(false) {
                    refreshed = true;
                    continue;
                }
                return Err(AppError::Unauthorized(format!(
                    "{ctx}：登录态已失效，请到「账号」页重新导入 Cookie"
                )));
            }
            let v: Value = serde_json::from_str(&text).map_err(|e| {
                AppError::upstream(format!(
                    "{ctx}：返回内容无法解析（HTTP {status}，{e}）：{}",
                    text.chars().take(120).collect::<String>()
                ))
            })?;
            check_body(&v, ctx)?;
            return Ok(v);
        }
    }

    pub async fn account_info(&self) -> AppResult<AccountInfo> {
        // 1) 用需要登录态的接口做真实校验（account/info 对游客也返回 200 空对象，
        //    不能用它判断登录态；member 在未登录时明确回 401）
        let p = self.profile();
        let member_url = format!(
            "{}/1/clouddrive/member?pr={}&fr=pc",
            p.api_base,
            p.query[0].1
        );
        let resp = self
            .req(reqwest::Method::GET, &member_url)
            .timeout(Duration::from_secs(20))
            .send()
            .await?;
        let status = resp.status();
        if status.as_u16() == 401 {
            return Err(AppError::Unauthorized(
                "Cookie 无效或已过期（网盘返回未登录），请重新复制".into(),
            ));
        }
        let text = resp.text().await.unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if let Err(e) = check_body(&v, "校验登录态") {
            return Err(AppError::Unauthorized(format!(
                "Cookie 校验未通过：{e}"
            )));
        }

        // 2) 昵称 / 头像（游客也可能空着，失败不影响登录结论）
        let mut name = String::new();
        let mut avatar = String::new();
        if let Ok(resp) = self
            .req(reqwest::Method::GET, p.account_url)
            .timeout(Duration::from_secs(15))
            .send()
            .await
        {
            if let Ok(txt) = resp.text().await {
                let av: Value = serde_json::from_str(&txt).unwrap_or(Value::Null);
                let data = av.get("data").cloned().unwrap_or(Value::Null);
                name = ["nickname", "nickName", "name", "userName"]
                    .iter()
                    .find_map(|k| data.get(*k).and_then(|x| x.as_str()))
                    .unwrap_or("")
                    .to_string();
                avatar = ["avatarUri", "avatarUrl", "avatar"]
                    .iter()
                    .find_map(|k| data.get(*k).and_then(|x| x.as_str()))
                    .unwrap_or("")
                    .to_string();
            }
        }
        Ok(AccountInfo {
            name: if name.is_empty() {
                format!("{}账号", self.pan.label())
            } else {
                name
            },
            avatar,
            user_id: String::new(),
        })
    }

    pub async fn ensure_share_token(&mut self, share: &mut ShareRef) -> AppResult<()> {
        if !share.stoken.is_empty() {
            return Ok(());
        }
        let url = format!(
            "{}/1/clouddrive/share/sharepage/token?pr={}&fr=pc",
            self.profile().api_base,
            self.profile().query[0].1
        );
        let v = self
            .post_json(
                &url,
                json!({ "pwd_id": share.share_id, "passcode": share.passcode }),
                "获取分享凭证",
            )
            .await?;
        let stoken = str_at(&v, &["data", "stoken"]).unwrap_or("").to_string();
        if stoken.is_empty() {
            return Err(AppError::upstream(
                "分享链接无效或提取码错误（未取到分享凭证）",
            ));
        }
        share.stoken = stoken;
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
        let dir = if dir_fid.is_empty() { "0" } else { dir_fid };
        let size = if size == 0 { PAGE_SIZE } else { size };

        let url = self.detail_url(share, dir, page, size);
        let v = if self.pan == PanKind::Uc {
            let body = json!({
                "pwd_id": share.share_id,
                "stoken": share.stoken,
                "pdir_fid": dir,
                "force": 0,
                "_page": page,
                "_size": size,
                "_fetch_banner": 0,
                "_fetch_share": 0,
                "_fetch_total": 1,
                "_sort": "file_type:asc,updated_at:desc",
                "ver": 2,
                "fetch_share_full_path": 0,
            });
            self.post_json(&url, body, "读取分享列表").await?
        } else {
            self.get_json(&url, "读取分享列表").await?
        };

        let list = v
            .get("data")
            .and_then(|d| d.get("list"))
            .and_then(|l| l.as_array())
            .cloned()
            .unwrap_or_default();
        let total = i64_at(&v, &["metadata", "_total"]);
        let entries = list.iter().map(normalize_entry).collect();
        Ok((entries, total))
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
        let fids: Vec<&str> = entries.iter().map(|e| e.fid.as_str()).collect();
        let tokens: Vec<&str> = entries.iter().map(|e| e.token.as_str()).collect();
        let p = self.profile();

        let attempts: [Vec<(&str, &str)>; 3] = [
            vec![("entry", "ft")],
            vec![("uc_param_str", "")],
            vec![("uc_param_str", ""), ("fr", "android")],
        ];

        let mut last_err: Option<AppError> = None;
        for qs in attempts {
            let mut pairs: Vec<String> = p
                .query
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            for (k, v) in &qs {
                pairs.retain(|x| !x.starts_with(&format!("{k}=")));
                pairs.push(format!("{k}={v}"));
            }
            let url = format!(
                "{}/1/clouddrive/file/download?{}",
                p.api_base,
                pairs.join("&")
            );
            let body = json!({
                "fids": fids,
                "fids_token": tokens,
                "pwd_id": share.share_id,
                "stoken": share.stoken,
            });
            match self.post_json(&url, body, "获取分享直链").await {
                Ok(v) => {
                    let links = parse_links(&v, self.pan, &self.cookie_string());
                    if !links.is_empty() {
                        return Ok(links);
                    }
                }
                Err(e) => last_err = Some(e),
            }
        }
        Err(last_err.unwrap_or_else(|| AppError::upstream("获取直链失败（服务端未返回下载地址）")))
    }
}

/// 夸克/UC 的时间字段有时是毫秒（13 位），有时是秒；统一成秒。
fn to_secs(v: i64) -> i64 {
    if v > 1_000_000_000_000 { v / 1000 } else { v }
}

fn normalize_entry(it: &Value) -> FileEntry {
    FileEntry {
        fid: it
            .get("fid")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        name: it
            .get("file_name")
            .or_else(|| it.get("name"))
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        size: i64_at(it, &["size"]),
        is_dir: bool_at(it, &["dir"]),
        token: it
            .get("share_fid_token")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        updated_at: to_secs(i64_at(it, &["updated_at"])),
    }
}

fn parse_links(v: &Value, pan: PanKind, cookie: &str) -> Vec<DownloadLink> {
    let arr = match v.get("data").and_then(|d| d.as_array()) {
        Some(a) => a,
        None => return vec![],
    };
    let p = pan.profile();
    arr.iter()
        .filter_map(|it| {
            let url = it
                .get("download_url")
                .or_else(|| it.get("url"))
                .and_then(|x| x.as_str())?;
            if url.is_empty() {
                return None;
            }
            // 夸克/UC 的 CDN 会校验「取链身份」与「下载身份」一致：
            // 少了 Cookie 会直接 412（实测），所以下载请求必须带上同一份 Cookie。
            let mut headers = vec![
                ("User-Agent".to_string(), p.dl_ua.to_string()),
                ("Referer".to_string(), p.referer.to_string()),
                ("Origin".to_string(), p.origin.to_string()),
                ("Cookie".to_string(), cookie.to_string()),
                ("Accept".to_string(), "*/*".to_string()),
                ("Accept-Language".to_string(), "zh-CN,zh;q=0.9,en;q=0.8".to_string()),
                ("Cache-Control".to_string(), "no-cache".to_string()),
                ("Pragma".to_string(), "no-cache".to_string()),
                ("Sec-Fetch-Dest".to_string(), "empty".to_string()),
                ("Sec-Fetch-Mode".to_string(), "cors".to_string()),
                ("Sec-Fetch-Site".to_string(), "same-site".to_string()),
                ("Accept-Encoding".to_string(), "identity".to_string()),
            ];
            if let Some(ch) = p.sec_ch_ua {
                headers.push(("Sec-Ch-Ua".to_string(), ch.to_string()));
                headers.push(("Sec-Ch-Ua-Mobile".to_string(), "?0".to_string()));
                headers.push(("Sec-Ch-Ua-Platform".to_string(), "\"Windows\"".to_string()));
            }
            Some(DownloadLink {
                fid: it
                    .get("fid")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                name: it
                    .get("file_name")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string(),
                size: i64_at(it, &["size"]),
                url: url.to_string(),
                headers,
                // 实测：夸克 /file/download 返回的 md5/sha1 不是文件明文哈希
                // （同一份正确文件算 448d…，接口字段是 c3b4…），不能拿来判失败。
                md5: String::new(),
                sha1: String::new(),
                stored_folder: String::new(),
            })
        })
        .collect()
}
