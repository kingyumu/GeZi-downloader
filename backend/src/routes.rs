// GeZi for fnOS —— HTTP 路由
// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::error::{AppError, AppResult};
use crate::pan::{Credential, FileEntry, PanKind, ShareRef, parse_share_input};
use crate::providers::PanClient;
use crate::state::{AppState, CachedShare, User};
use axum::Json;
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::Router;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio_util::io::ReaderStream;

pub fn api_router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/meta", get(meta))
        .route("/bootstrap", get(bootstrap))
        // 账号
        .route("/accounts", get(list_accounts).post(add_account))
        .route("/accounts/{id}", delete(delete_account))
        .route("/accounts/{id}/check", post(check_account))
        .route("/accounts/{id}/default", post(set_default_account))
        // 分享
        .route("/shares/parse", post(parse_share))
        .route("/shares/{key}/entries", get(list_entries))
        // 任务
        .route("/tasks", get(list_tasks).post(create_tasks))
        .route("/tasks/check-existing", post(check_existing))
        .route("/tasks/{id}", delete(remove_task))
        .route("/tasks/{id}/pause", post(pause_task))
        .route("/tasks/{id}/resume", post(resume_task))
        .route("/tasks/{id}/links", get(task_links))
        .route("/tasks/{id}/stream", get(stream_task))
        .route("/tasks/{id}/open", get(open_folder))
        // 设置 / 历史 / 目录
        .route("/settings", get(get_settings).put(save_settings))
        .route("/history", get(list_history).delete(clear_history))
        .route("/history/{id}", delete(delete_history))
        .route("/dirs", get(list_dirs))
        .route("/diag", get(diagnostics))
        .route("/favorites", get(list_favorites).post(add_favorite))
        .route("/favorites/{id}", delete(delete_favorite))
}

// ---------------- 基础 ----------------

async fn healthz() -> Json<Value> {
    Json(json!({ "ok": true }))
}

#[derive(Serialize)]
struct Meta {
    version: &'static str,
    app_name: &'static str,
    pans: Vec<Value>,
    fnos: bool,
    max_conns: usize,
}

async fn meta(State(st): State<Arc<AppState>>) -> Json<Meta> {
    Json(Meta {
        version: env!("CARGO_PKG_VERSION"),
        app_name: "si.diyu.gezi",
        pans: vec![
            json!({"kind":"quark","label":"夸克网盘","supported":true}),
            json!({"kind":"uc","label":"UC 网盘","supported":true}),
            json!({"kind":"aliyun","label":"阿里云盘","supported":true}),
        ],
        fnos: std::env::var_os("TRIM_APPDEST").is_some(),
        max_conns: st.engine.max_global,
    })
}

#[derive(Serialize)]
struct Bootstrap {
    user: Value,
    settings: Settings,
    accounts: Vec<AccountView>,
    tasks: Vec<crate::engine::TaskView>,
}

async fn bootstrap(State(st): State<Arc<AppState>>, user: User) -> AppResult<Json<Bootstrap>> {
    Ok(Json(Bootstrap {
        user: json!({ "uid": user.uid, "name": user.name, "is_admin": user.is_admin }),
        settings: load_settings(&st, user.uid)?,
        accounts: accounts_view(&st, user.uid)?,
        tasks: st.engine.list(user.uid),
    }))
}

// ---------------- 设置 ----------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    /// 每个网盘单文件连接数
    #[serde(default = "default_conns")]
    pub conns: HashMap<String, usize>,
    /// shared | sequential
    #[serde(default = "default_storage")]
    pub storage: String,
    /// 默认下载目录（NAS 绝对路径）；空 = 应用数据目录
    #[serde(default)]
    pub default_dir: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    /// 每个网盘选用的账号 id（空/缺省 = 用最早添加的那个）
    #[serde(default)]
    pub default_accounts: HashMap<String, String>,
    /// 全局限速（KB/s，0 = 不限）
    #[serde(default)]
    pub max_speed_kbps: u32,
    /// 阿里云盘：免转存失败时是否转存到自己网盘再取链（实验）
    #[serde(default)]
    pub aliyun_transfer: bool,
}

fn default_conns() -> HashMap<String, usize> {
    HashMap::from([
        ("quark".to_string(), 64),
        ("uc".to_string(), 48),
        ("aliyun".to_string(), 24),
    ])
}
fn default_storage() -> String {
    "auto".into()
}
fn default_theme() -> String {
    "auto".into()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            conns: default_conns(),
            storage: default_storage(),
            default_dir: String::new(),
            theme: default_theme(),
            default_accounts: HashMap::new(),
            max_speed_kbps: 0,
            aliyun_transfer: false,
        }
    }
}

fn load_settings(st: &AppState, uid: i64) -> AppResult<Settings> {
    let raw = st.db.get_settings(uid)?;
    Ok(raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

async fn get_settings(State(st): State<Arc<AppState>>, user: User) -> AppResult<Json<Settings>> {
    Ok(Json(load_settings(&st, user.uid)?))
}

async fn save_settings(
    State(st): State<Arc<AppState>>,
    user: User,
    Json(s): Json<Settings>,
) -> AppResult<Json<Settings>> {
    st.db.save_settings(user.uid, &serde_json::to_string(&s)?)?;
    st.engine.set_rate_limit(s.max_speed_kbps as u64 * 1024);
    Ok(Json(s))
}

// ---------------- 账号 ----------------

#[derive(Serialize)]
struct AccountView {
    id: String,
    pan: PanKind,
    name: String,
    avatar: String,
    updated_at: i64,
}

fn accounts_view(st: &AppState, uid: i64) -> AppResult<Vec<AccountView>> {
    Ok(st
        .db
        .list_accounts(uid)?
        .into_iter()
        .map(|a| AccountView {
            id: a.id,
            pan: PanKind::from_str(&a.pan).unwrap_or(PanKind::Quark),
            name: a.name,
            avatar: a.avatar,
            updated_at: a.updated_at,
        })
        .collect())
}

async fn list_accounts(
    State(st): State<Arc<AppState>>,
    user: User,
) -> AppResult<Json<Vec<AccountView>>> {
    Ok(Json(accounts_view(&st, user.uid)?))
}

#[derive(Deserialize)]
struct AddAccountBody {
    pan: String,
    #[serde(default)]
    cookie: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    name: String,
}

async fn add_account(
    State(st): State<Arc<AppState>>,
    user: User,
    Json(body): Json<AddAccountBody>,
) -> AppResult<Json<AccountView>> {
    let pan = PanKind::from_str(&body.pan)?;
    let mut cred = Credential::default();
    match pan {
        PanKind::Quark | PanKind::Uc => {
            let cookie = body.cookie.trim();
            if cookie.is_empty() {
                return Err(AppError::bad("请填写 Cookie"));
            }
            cred.cookie = cookie.to_string();
        }
        PanKind::Aliyun => {
            if body.refresh_token.trim().is_empty() && body.access_token.trim().is_empty() {
                return Err(AppError::bad("请填写 refresh_token（推荐）或 access_token"));
            }
            cred.refresh_token = body.refresh_token.trim().to_string();
            cred.access_token = body.access_token.trim().to_string();
        }
    }

    let mut client =
        PanClient::new(pan, cred.clone(), st.http.clone(), crate::providers::PanOptions::default())
            .await?;
    let info = client
        .account_info()
        .await
        .map_err(|e| AppError::bad(format!("校验失败：{e}")))?;
    cred.name = info.name.clone();
    cred.avatar = info.avatar.clone();
    cred.user_id = info.user_id.clone();
    if let Some(updated) = client.updated_credential() {
        cred.refresh_token = updated.refresh_token.clone();
        cred.access_token = updated.access_token.clone();
        cred.expires_at = updated.expires_at;
        cred.drive_id = updated.drive_id.clone();
    }

    let encrypted = st.cipher.encrypt(&serde_json::to_string(&cred)?)?;
    let now = crate::engine::now();
    let id = format!("{}-{}", pan.as_str(), uuid::Uuid::new_v4().simple());
    let row = crate::db::AccountRow {
        id: id.clone(),
        pan: pan.as_str().to_string(),
        name: if body.name.trim().is_empty() {
            cred.name.clone()
        } else {
            body.name.trim().to_string()
        },
        avatar: cred.avatar.clone(),
        credential: encrypted,
        created_at: now,
        updated_at: now,
    };
    st.db.upsert_account(user.uid, &row)?;
    Ok(Json(AccountView {
        id,
        pan,
        name: row.name,
        avatar: row.avatar,
        updated_at: now,
    }))
}

async fn delete_account(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    st.db.delete_account(user.uid, &id)?;
    Ok(Json(json!({ "ok": true })))
}

async fn check_account(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let acc = st
        .db
        .get_account(user.uid, &id)?
        .ok_or_else(|| AppError::NotFound("账号不存在".into()))?;
    let cred: Credential = serde_json::from_str(&st.cipher.decrypt(&acc.credential)?)?;
    let pan = PanKind::from_str(&acc.pan)?;
    let mut client =
        PanClient::new(pan, cred, st.http.clone(), crate::providers::PanOptions::default()).await?;
    let info = client.account_info().await?;
    persist_client_credential(&st, user.uid, &id, &client)?;
    Ok(Json(json!({ "ok": true, "name": info.name, "avatar": info.avatar })))
}

async fn set_default_account(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let acc = st
        .db
        .get_account(user.uid, &id)?
        .ok_or_else(|| AppError::NotFound("账号不存在".into()))?;
    let mut settings = load_settings(&st, user.uid)?;
    settings.default_accounts.insert(acc.pan.clone(), id.clone());
    st.db
        .save_settings(user.uid, &serde_json::to_string(&settings)?)?;
    Ok(Json(json!({ "ok": true, "id": id })))
}

/// 取某网盘的一条可用账号，构造客户端
async fn client_for(
    st: &AppState,
    uid: i64,
    pan: PanKind,
) -> AppResult<(PanClient, String)> {
    let accounts = st.db.list_accounts(uid)?;
    let candidates: Vec<_> = accounts
        .into_iter()
        .filter(|a| a.pan == pan.as_str())
        .collect();
    if candidates.is_empty() {
        return Err(AppError::bad(format!(
            "还没有添加{}账号，请先到「账号」页导入",
            pan.label()
        )));
    }
    let settings = load_settings(st, uid).unwrap_or_default();
    let preferred = settings.default_accounts.get(pan.as_str()).cloned();
    let acc = preferred
        .and_then(|id| candidates.iter().find(|a| a.id == id).cloned())
        .unwrap_or_else(|| candidates[0].clone());
    let cred: Credential = serde_json::from_str(&st.cipher.decrypt(&acc.credential)?)?;
    let client = PanClient::new(
        pan,
        cred,
        st.http.clone(),
        crate::providers::PanOptions {
            aliyun_transfer: settings.aliyun_transfer,
        },
    )
    .await?;
    Ok((client, acc.id))
}

// ---------------- 分享解析 ----------------

#[derive(Deserialize)]
struct ParseBody {
    input: String,
}

#[derive(Serialize)]
struct ParseResult {
    share_key: String,
    pan: PanKind,
    pan_label: String,
    share_id: String,
    entries: Vec<FileEntry>,
    total: i64,
    passcode_required: bool,
    dir_fid: String,
}

async fn parse_share(
    State(st): State<Arc<AppState>>,
    user: User,
    Json(body): Json<ParseBody>,
) -> AppResult<Json<ParseResult>> {
    st.prune_shares();
    let (pan, share_id, passcode, start_fid) = parse_share_input(&body.input)?;
    let (mut client, acc_id) = client_for(&st, user.uid, pan).await?;
    let mut share = ShareRef::new(pan, share_id.clone(), passcode.clone());
    // 需要提取码的分享会在「换分享凭证」这一步就失败；此时不要直接报错，
    // 而是回一个 passcode_required，让前端弹出提取码输入框。
    if let Err(e) = client.ensure_share_token(&mut share).await {
        if passcode.is_empty() {
            return Ok(Json(ParseResult {
                share_key: String::new(),
                pan,
                pan_label: pan.label().into(),
                share_id,
                entries: vec![],
                total: 0,
                passcode_required: true,
                dir_fid: start_fid.clone(),
            }));
        }
        return Err(e);
    }

    // 分享本身可能自带子目录（链接里带 32 位 fid）
    let dir = if start_fid.is_empty() {
        "0".to_string()
    } else {
        start_fid
    };
    let (entries, total) = match client.list_share(&mut share, &dir, 1, 100).await {
        Ok(v) => v,
        Err(e) => {
            if passcode.is_empty() {
                return Ok(Json(ParseResult {
                    share_key: String::new(),
                    pan,
                    pan_label: pan.label().into(),
                    share_id,
                    entries: vec![],
                    total: 0,
                    passcode_required: true,
                    dir_fid: dir,
                }));
            }
            return Err(e);
        }
    };

    persist_client_credential(&st, user.uid, &acc_id, &client)?;
    let key = uuid::Uuid::new_v4().simple().to_string();
    st.shares.insert(
        key.clone(),
        CachedShare {
            uid: user.uid,
            share: share.clone(),
            created_at: std::time::Instant::now(),
        },
    );
    let _ = st.db.prune_shares(2 * 3600);
    let _ = st
        .db
        .save_share(&key, user.uid, &serde_json::to_string(&share)?);
    Ok(Json(ParseResult {
        share_key: key,
        pan,
        pan_label: pan.label().into(),
        share_id,
        entries,
        total,
        passcode_required: false,
        dir_fid: dir,
    }))
}

#[derive(Deserialize)]
struct EntriesQuery {
    #[serde(default)]
    dir: String,
    #[serde(default = "one")]
    page: u32,
    #[serde(default = "hundred")]
    size: u32,
}
fn one() -> u32 {
    1
}
fn hundred() -> u32 {
    100
}

#[derive(Serialize)]
struct EntriesResult {
    entries: Vec<FileEntry>,
    total: i64,
    page: u32,
    size: u32,
}

async fn list_entries(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(key): Path<String>,
    Query(q): Query<EntriesQuery>,
) -> AppResult<Json<EntriesResult>> {
    // 先看内存；服务重启后回落到数据库（2 小时内有效）
    let share = if let Some(cached) = st.shares.get(&key) {
        if cached.uid != user.uid {
            return Err(AppError::NotFound("分享会话不存在".into()));
        }
        cached.share.clone()
    } else if let Some(json) = st.db.load_share(&key, user.uid)? {
        let share: ShareRef = serde_json::from_str(&json)?;
        st.shares.insert(
            key.clone(),
            CachedShare {
                uid: user.uid,
                share: share.clone(),
                created_at: std::time::Instant::now(),
            },
        );
        share
    } else {
        return Err(AppError::NotFound(
            "分享会话已过期，请重新解析链接".into(),
        ));
    };
    let mut share = share;

    let (mut client, acc_id) = client_for(&st, user.uid, share.pan).await?;
    let dir = if q.dir.is_empty() { "0" } else { q.dir.as_str() };
    let (entries, total) = client.list_share(&mut share, dir, q.page, q.size).await?;
    persist_client_credential(&st, user.uid, &acc_id, &client)?;
    Ok(Json(EntriesResult {
        entries,
        total,
        page: q.page,
        size: q.size,
    }))
}

// ---------------- 任务 ----------------

#[derive(Deserialize)]
struct CreateTaskBody {
    share_key: String,
    files: Vec<FileEntry>,
    #[serde(default)]
    dest_dir: String,
    #[serde(default)]
    conns: Option<usize>,
    #[serde(default)]
    storage: Option<String>,
    /// 磁盘空间不足时，用户确认后强制开始
    #[serde(default)]
    force: bool,
    /// 目标文件已存在时的处理策略
    #[serde(default)]
    on_exists: crate::engine::OnExists,
}

#[derive(Deserialize)]
struct CheckExistingBody {
    files: Vec<FileEntry>,
    #[serde(default)]
    dest_dir: String,
}

#[derive(Serialize)]
struct CheckExistingResult {
    existing: Vec<crate::engine::ExistingFile>,
    /// 额外需要的磁盘空间（跳过已存在且大小一致的文件后）
    need_bytes: u64,
}

#[derive(Serialize)]
struct CreateTaskResult {
    tasks: Vec<crate::engine::TaskView>,
}

/// 解析目标目录：空则用设置里的默认目录（再空则用应用数据目录）
fn resolve_dest_dir(st: &AppState, settings: &Settings, dest_raw: &str) -> AppResult<PathBuf> {
    let dest_raw = if dest_raw.trim().is_empty() {
        settings.default_dir.clone()
    } else {
        dest_raw.trim().to_string()
    };
    let dir = if dest_raw.is_empty() {
        st.cfg.user_downloads(0) // 调用方会用真实 uid 覆盖
    } else {
        if !dest_raw.starts_with('/') {
            return Err(AppError::bad("下载目录必须是绝对路径"));
        }
        PathBuf::from(dest_raw)
    };
    Ok(dir)
}

/// 检查这些文件在目标目录是否已存在，供前端提示用户选择策略
async fn check_existing(
    State(st): State<Arc<AppState>>,
    user: User,
    Json(body): Json<CheckExistingBody>,
) -> AppResult<Json<CheckExistingResult>> {
    let settings = load_settings(&st, user.uid)?;
    let mut dir = resolve_dest_dir(&st, &settings, &body.dest_dir)?;
    if settings.default_dir.is_empty() && body.dest_dir.trim().is_empty() {
        dir = st.cfg.user_downloads(user.uid);
    }
    let mut existing = Vec::new();
    let mut need_bytes = 0u64;
    for f in body.files.iter().filter(|f| !f.is_dir) {
        let remote = f.size.max(0) as u64;
        if let Some(e) = crate::engine::existing_file(&dir, &f.name, remote) {
            existing.push(e);
            if !existing.last().unwrap().same_size {
                // 大小不一致：另存一份需要额外空间
                need_bytes += remote;
            }
        } else {
            need_bytes += remote;
        }
    }
    Ok(Json(CheckExistingResult {
        existing,
        need_bytes,
    }))
}

async fn create_tasks(
    State(st): State<Arc<AppState>>,
    user: User,
    Json(body): Json<CreateTaskBody>,
) -> AppResult<Json<CreateTaskResult>> {
    if body.files.is_empty() {
        return Err(AppError::bad("请先选择要下载的文件"));
    }
    let cached = st
        .shares
        .get(&body.share_key)
        .ok_or_else(|| AppError::NotFound("分享会话已过期，请重新解析链接".into()))?;
    if cached.uid != user.uid {
        return Err(AppError::NotFound("分享会话不存在".into()));
    }
    let mut share = cached.share.clone();
    drop(cached);

    let settings = load_settings(&st, user.uid)?;
    let mut dest_dir = resolve_dest_dir(&st, &settings, &body.dest_dir)?;
    if settings.default_dir.is_empty() && body.dest_dir.trim().is_empty() {
        dest_dir = st.cfg.user_downloads(user.uid);
    }
    std::fs::create_dir_all(&dest_dir)?;
    if !is_writable(&dest_dir) {
        return Err(AppError::bad(format!(
            "目录不可写：{}",
            dest_dir.display()
        )));
    }

    st.engine
        .set_rate_limit(settings.max_speed_kbps as u64 * 1024);
    let storage = match body.storage.unwrap_or(settings.storage).as_str() {
        "sequential" => crate::engine::StorageMode::Sequential,
        "auto" => crate::engine::detect_storage_mode(&dest_dir),
        _ => crate::engine::StorageMode::Shared,
    };
    // 下载前空间检查：只算真正需要新写入的字节。
    // 已存在且大小一致的文件会被跳过，不重复占用空间。
    let need: u64 = body
        .files
        .iter()
        .filter(|f| !f.is_dir)
        .map(|f| {
            let remote = f.size.max(0) as u64;
            let skipped = crate::engine::existing_file(&dest_dir, &f.name, remote)
                .map(|e| e.same_size)
                .unwrap_or(false);
            if skipped {
                0
            } else {
                remote
            }
        })
        .sum();
    if !body.force && need > 0 {
        if let Ok(free) = fs2::available_space(&dest_dir) {
            if need + 32 * 1024 * 1024 > free {
                return Err(AppError::bad(format!(
                    "磁盘空间不足：需要 {}，目标目录可用 {}。确认空间足够可以强制开始。",
                    fmt_size(need),
                    fmt_size(free)
                )));
            }
        }
    }

    let conns = body
        .conns
        .or_else(|| settings.conns.get(share.pan.as_str()).copied())
        .unwrap_or(share.pan.default_conns())
        .clamp(1, 128);

    let (mut client, acc_id) = client_for(&st, user.uid, share.pan).await?;
    let links = client.download_links(&mut share, &body.files).await?;
    persist_client_credential(&st, user.uid, &acc_id, &client)?;
    if links.is_empty() {
        return Err(AppError::upstream("服务端没有返回下载地址"));
    }
    // 只保留选中的文件对应的链接
    let selected: Vec<_> = links
        .iter()
        .filter(|l| body.files.iter().any(|f| f.fid == l.fid))
        .cloned()
        .collect();
    let links = if selected.is_empty() { links } else { selected };

    let mut views = Vec::new();
    for f in &body.files {
        let file_links: Vec<_> = links
            .iter()
            .filter(|l| l.fid == f.fid)
            .cloned()
            .collect();
        let links_for_task = if file_links.is_empty() {
            links.clone()
        } else {
            file_links
        };
        let task = st.engine.spawn(
            user.uid,
            share.pan,
            f.name.clone(),
            dest_dir.clone(),
            vec![f.clone()],
            links_for_task,
            acc_id.clone(),
            share.clone(),
            conns,
            storage,
            body.on_exists,
        );
        views.push(task.view());
    }
    Ok(Json(CreateTaskResult { tasks: views }))
}

async fn list_tasks(
    State(st): State<Arc<AppState>>,
    user: User,
) -> AppResult<Json<Vec<crate::engine::TaskView>>> {
    Ok(Json(st.engine.list(user.uid)))
}

async fn pause_task(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let task = st
        .engine
        .get(&id)
        .filter(|t| t.uid == user.uid)
        .ok_or_else(|| AppError::NotFound("任务不存在".into()))?;
    task.paused.store(true, std::sync::atomic::Ordering::Relaxed);
    *task.status.write() = crate::engine::TaskStatus::Paused;
    Ok(Json(json!({ "ok": true })))
}

async fn resume_task(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let task = st
        .engine
        .get(&id)
        .filter(|t| t.uid == user.uid)
        .ok_or_else(|| AppError::NotFound("任务不存在".into()))?;
    st.engine.resume(&task);
    Ok(Json(json!({ "ok": true })))
}

async fn remove_task(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> AppResult<Json<Value>> {
    let task = st
        .engine
        .get(&id)
        .filter(|t| t.uid == user.uid)
        .ok_or_else(|| AppError::NotFound("任务不存在".into()))?;
    task.cancel.cancel();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    st.engine.remove(&id);
    let _ = st.db.delete_task_row(&id);
    if q.get("delete_file").map(|v| v == "true").unwrap_or(false) {
        let _ = std::fs::remove_file(&task.temp_path);
        let _ = std::fs::remove_file(&task.dest_path);
    }
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct LinkQuery {
    #[serde(default)]
    fmt: String,
}

async fn task_links(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
    Query(q): Query<LinkQuery>,
) -> AppResult<Response> {
    let task = st
        .engine
        .get(&id)
        .filter(|t| t.uid == user.uid)
        .ok_or_else(|| AppError::NotFound("任务不存在".into()))?;
    let links = task.links.read().clone();
    let link = links
        .first()
        .ok_or_else(|| AppError::NotFound("没有可用直链".into()))?;
    let sh = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let text = match q.fmt.as_str() {
        "curl" => {
            let mut out = format!(
                "curl -L -o {} \\\n",
                sh(&task.name)
            );
            for (k, v) in &link.headers {
                if k.eq_ignore_ascii_case("accept-encoding") {
                    continue;
                }
                out.push_str(&format!("  -H {} \\\n", sh(&format!("{k}: {v}"))));
            }
            out.push_str(&format!("  {}\n", sh(&link.url)));
            out
        }
        "aria2" => {
            let mut out = format!("{}\n", link.url);
            out.push_str(&format!(
                "  dir={}\n  out={}\n",
                task.dest_path
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                task.name
            ));
            for (k, v) in &link.headers {
                if k.eq_ignore_ascii_case("accept-encoding") {
                    continue;
                }
                out.push_str(&format!("  header={k}: {v}\n"));
            }
            out
        }
        _ => {
            let mut out = format!("{}\n", link.url);
            for (k, v) in &link.headers {
                out.push_str(&format!("{k}: {v}\n"));
            }
            out
        }
    };
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"links.txt\"",
            ),
        ],
        text,
    )
        .into_response())
}

async fn open_folder(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let task = st
        .engine
        .get(&id)
        .filter(|t| t.uid == user.uid)
        .ok_or_else(|| AppError::NotFound("任务不存在".into()))?;
    Ok(Json(json!({
        "path": task.dest_path.display().to_string(),
        "exists": task.dest_path.exists(),
    })))
}

/// 边下边播：按 HTTP Range 输出本地文件（下载中的 .gezi-part 也能播）
async fn stream_task(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> AppResult<Response> {
    let task = st
        .engine
        .get(&id)
        .filter(|t| t.uid == user.uid)
        .ok_or_else(|| AppError::NotFound("任务不存在".into()))?;
    let path = if task.dest_path.exists() {
        task.dest_path.clone()
    } else {
        task.temp_path.clone()
    };
    if !path.exists() {
        return Err(AppError::NotFound("文件尚未开始写入".into()));
    }

    let mut file = tokio::fs::File::open(&path).await?;
    let len = file.metadata().await?.len();
    // 下载中的临时文件叫 xxx.mp4.gezi-part，MIME 必须按最终文件名判断，
    // 否则浏览器拿到 application/octet-stream 会拒绝播放。
    let mime = mime_for(&task.dest_path);

    // 解析 Range
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| parse_range(v, len));

    match range {
        Some((start, end)) => {
            let take = end - start + 1;
            file.seek(std::io::SeekFrom::Start(start)).await?;
            let reader = file.take(take);
            let body = Body::from_stream(ReaderStream::new(reader));
            let mut resp = Response::new(body);
            *resp.status_mut() = StatusCode::PARTIAL_CONTENT;
            resp.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
            resp.headers_mut().insert(
                header::CONTENT_RANGE,
                HeaderValue::from_str(&format!("bytes {start}-{end}/{len}"))
                    .unwrap_or(HeaderValue::from_static("")),
            );
            resp.headers_mut().insert(
                header::ACCEPT_RANGES,
                HeaderValue::from_static("bytes"),
            );
            resp.headers_mut().insert(
                header::CONTENT_LENGTH,
                HeaderValue::from_str(&take.to_string()).unwrap(),
            );
            Ok(resp)
        }
        None => {
            let body = Body::from_stream(ReaderStream::new(file));
            let mut resp = Response::new(body);
            resp.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
            resp.headers_mut().insert(
                header::ACCEPT_RANGES,
                HeaderValue::from_static("bytes"),
            );
            resp.headers_mut().insert(
                header::CONTENT_LENGTH,
                HeaderValue::from_str(&len.to_string()).unwrap(),
            );
            Ok(resp)
        }
    }
}

fn parse_range(raw: &str, len: u64) -> Option<(u64, u64)> {
    let spec = raw.strip_prefix("bytes=")?;
    let (s, e) = spec.split_once('-')?;
    let start: u64 = s.trim().parse().ok()?;
    if start >= len {
        return None;
    }
    let end = if e.trim().is_empty() {
        len - 1
    } else {
        e.trim().parse::<u64>().unwrap_or(len - 1).min(len - 1)
    };
    Some((start, end))
}

fn mime_for(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "m4a" => "audio/mp4",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

// ---------------- 历史 ----------------

async fn list_history(
    State(st): State<Arc<AppState>>,
    user: User,
) -> AppResult<Json<Vec<crate::db::HistoryRow>>> {
    Ok(Json(st.db.list_history(user.uid, 200)?))
}

async fn clear_history(
    State(st): State<Arc<AppState>>,
    user: User,
) -> AppResult<Json<Value>> {
    st.db.clear_history(user.uid)?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_history(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    st.db.delete_history(user.uid, &id)?;
    Ok(Json(json!({ "ok": true })))
}

// ---------------- 目录浏览 ----------------

#[derive(Deserialize)]
struct DirQuery {
    #[serde(default)]
    path: String,
}

#[derive(Serialize)]
struct DirEntry {
    name: String,
    path: String,
    is_dir: bool,
}

async fn list_dirs(
    State(st): State<Arc<AppState>>,
    user: User,
    Query(q): Query<DirQuery>,
) -> AppResult<Json<Value>> {
    let base = if q.path.trim().is_empty() {
        st.cfg.user_downloads(user.uid)
    } else {
        std::path::PathBuf::from(q.path.trim())
    };
    let base_str = base.to_string_lossy().to_string();
    let data_root = st.cfg.data_root.to_string_lossy().to_string();
    if !base_str.starts_with("/vol") && !base_str.starts_with(&data_root) {
        return Err(AppError::bad("只能浏览 /vol* 下的目录"));
    }
    let mut entries = Vec::new();
    if let Ok(mut rd) = tokio::fs::read_dir(&base).await {
        while let Ok(Some(e)) = rd.next_entry().await {
            let meta = match e.metadata().await {
                Ok(m) => m,
                Err(_) => continue,
            };
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            entries.push(DirEntry {
                name,
                path: e.path().display().to_string(),
                is_dir: meta.is_dir(),
            });
        }
    }
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
    let parent = base
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    Ok(Json(json!({
        "path": base.display().to_string(),
        "parent": parent,
        "entries": entries,
        "default": st.cfg.user_downloads(user.uid).display().to_string(),
    })))
}

fn is_writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(".gezi-write-test");
    match std::fs::write(&probe, b"ok") {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// 阿里云盘会轮换 refresh_token：任何一次请求后都要把最新凭证回写，
/// 否则下次用旧 token 刷新会被判 invalid_grant。
fn persist_client_credential(
    st: &AppState,
    uid: i64,
    account_id: &str,
    client: &PanClient,
) -> AppResult<()> {
    let Some(cred) = client.updated_credential() else {
        return Ok(());
    };
    let Some(mut row) = st.db.get_account(uid, account_id)? else {
        return Ok(());
    };
    let old: Credential = serde_json::from_str(&st.cipher.decrypt(&row.credential)?)?;
    let changed = old.refresh_token != cred.refresh_token
        || old.access_token != cred.access_token
        || old.cookie != cred.cookie
        || old.device_id != cred.device_id
        || old.device_signature != cred.device_signature
        || (cred.expires_at > 0 && (cred.expires_at - old.expires_at).abs() > 60);
    if !changed {
        return Ok(());
    }
    row.credential = st.cipher.encrypt(&serde_json::to_string(&cred)?)?;
    if !cred.name.is_empty() {
        row.name = cred.name.clone();
    }
    if !cred.avatar.is_empty() {
        row.avatar = cred.avatar.clone();
    }
    row.updated_at = crate::engine::now();
    st.db.upsert_account(uid, &row)?;
    Ok(())
}

fn fmt_size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

// ---------------- 诊断包 ----------------

async fn diagnostics(
    State(st): State<Arc<AppState>>,
    user: User,
) -> AppResult<Response> {
    use std::io::Write;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut put = |name: &str, data: &str| -> anyhow::Result<()> {
            zip.start_file(name, opts)?;
            zip.write_all(data.as_bytes())?;
            Ok(())
        };

        let meta = json!({
            "version": st.version,
            "arch": std::env::consts::ARCH,
            "os": std::env::consts::OS,
            "gateway_prefix": st.cfg.gateway_prefix,
            "data_root": st.cfg.data_root.display().to_string(),
            "etc_dir": st.cfg.etc_dir.display().to_string(),
            "max_conns": st.engine.max_global,
            "rate_limit": st.engine.rate_limit(),
            "uid": user.uid,
        });
        put("meta.json", &serde_json::to_string_pretty(&meta)?)?;

        let settings = load_settings(&st, user.uid)?;
        put("settings.json", &serde_json::to_string_pretty(&settings)?)?;

        // 账号只导出摘要，绝不包含凭证
        let accounts: Vec<Value> = st
            .db
            .list_accounts(user.uid)?
            .into_iter()
            .map(|a| {
                json!({
                    "pan": a.pan,
                    "name": a.name,
                    "updated_at": a.updated_at,
                    "has_credential": !a.credential.is_empty(),
                })
            })
            .collect();
        put("accounts.json", &serde_json::to_string_pretty(&accounts)?)?;

        let tasks = st.engine.list(user.uid);
        put("tasks.json", &serde_json::to_string_pretty(&tasks)?)?;

        let mut sys = String::new();
        if let Ok(load) = std::fs::read_to_string("/proc/loadavg") {
            sys.push_str(&format!("loadavg: {load}"));
        }
        if let Ok(mem) = std::fs::read_to_string("/proc/meminfo") {
            for line in mem.lines().filter(|l| {
                l.starts_with("MemTotal") || l.starts_with("MemAvailable") || l.starts_with("SwapTotal")
            }) {
                sys.push_str(line);
                sys.push('\n');
            }
        }
        if let Ok(free) = fs2::available_space(&st.cfg.data_root) {
            sys.push_str(&format!("data_root_free_bytes: {free}\n"));
        }
        put("system.txt", &sys)?;

        // 日志只取末尾，且做一次简单脱敏
        let log_path = std::env::var("TRIM_PKGVAR")
            .map(std::path::PathBuf::from)
            .map(|p| p.join("app.log"))
            .unwrap_or_else(|_| st.cfg.etc_dir.join("app.log"));
        let mut log_text = String::new();
        if let Ok(text) = std::fs::read_to_string(&log_path) {
            let tail: Vec<&str> = text.lines().rev().take(2000).collect();
            for line in tail.into_iter().rev() {
                let masked = line
                    .split_whitespace()
                    .map(|w| {
                        if w.contains("__puus=") || w.to_lowercase().contains("cookie:") {
                            "[redacted]"
                        } else {
                            w
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                log_text.push_str(&masked);
                log_text.push('\n');
            }
        }
        put("app.log", &log_text)?;
        put(
            "README.txt",
            "鸽子下载诊断包\n包含：版本与路径、设置、账号摘要（不含凭证）、任务快照、系统负载、日志末尾 2000 行。\n分享给开发者前请自行确认无敏感信息。\n",
        )?;
        zip.finish()?;
    }

    let filename = format!(
        "gezi-diag-{}.zip",
        chrono::Local::now().format("%Y%m%d-%H%M%S")
    );
    let mut resp = Response::new(Body::from(buf.into_inner()));
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")).unwrap(),
    );
    Ok(resp)
}

// ---------------- 收藏 ----------------

#[derive(Serialize)]
struct FavoriteView {
    id: String,
    url: String,
    title: String,
    created_at: i64,
}

async fn list_favorites(
    State(st): State<Arc<AppState>>,
    user: User,
) -> AppResult<Json<Vec<FavoriteView>>> {
    let conn = st.db.conn();
    let mut stmt = conn.prepare(
        "SELECT id, url, title, created_at FROM favorites WHERE uid=?1 ORDER BY created_at DESC LIMIT 100",
    )?;
    let rows = stmt
        .query_map(rusqlite::params![user.uid], |r| {
            Ok(FavoriteView {
                id: r.get(0)?,
                url: r.get(1)?,
                title: r.get(2)?,
                created_at: r.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct AddFavoriteBody {
    url: String,
    #[serde(default)]
    title: String,
}

async fn add_favorite(
    State(st): State<Arc<AppState>>,
    user: User,
    Json(body): Json<AddFavoriteBody>,
) -> AppResult<Json<Value>> {
    let url = body.url.trim();
    if !url.starts_with("http") {
        return Err(AppError::bad("收藏的链接格式不正确"));
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let conn = st.db.conn();
    conn.execute(
        "INSERT INTO favorites (id, uid, url, title, created_at) VALUES (?1,?2,?3,?4,?5)",
        rusqlite::params![id, user.uid, url, body.title.trim(), crate::engine::now()],
    )?;
    Ok(Json(json!({ "ok": true, "id": id })))
}

async fn delete_favorite(
    State(st): State<Arc<AppState>>,
    user: User,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let conn = st.db.conn();
    conn.execute(
        "DELETE FROM favorites WHERE id=?1 AND uid=?2",
        rusqlite::params![id, user.uid],
    )?;
    Ok(Json(json!({ "ok": true })))
}
