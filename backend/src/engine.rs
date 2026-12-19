// GeZi for fnOS —— 下载引擎
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// 移植自桌面端 GeZi.DownloadEngine，保留以下要点：
//   · 多连接分片 + 定位写入（write_at），不重排 buffer
//   · 断点续传：分片完成区间落盘为 .gezi.parts，重启后可继续
//   · 失败不判死：连接类失败退避重试，直链过期自动换链
//   · 顺序写模式：机械盘保护，单连接顺序落盘
use crate::config::Config;
use crate::db::{Db, HistoryRow};
use crate::pan::{DownloadLink, PanKind};
use crate::providers::PanClient;
use futures::StreamExt;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

const MIN_CHUNK: u64 = 1 << 20; // 1 MiB
const MAX_CHUNK: u64 = 8 << 20; // 8 MiB
const MAX_RETRY: u32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
    Canceled,
}

impl TaskStatus {
    pub fn is_active(self) -> bool {
        matches!(self, TaskStatus::Queued | TaskStatus::Running)
    }
    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Queued => "queued",
            TaskStatus::Running => "running",
            TaskStatus::Paused => "paused",
            TaskStatus::Done => "done",
            TaskStatus::Failed => "failed",
            TaskStatus::Canceled => "canceled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StorageMode {
    /// 共写：多连接直接定位写入（固态盘最优）
    Shared,
    /// 顺序写：单连接顺序落盘（机械盘保护）
    Sequential,
}

#[derive(Debug, Serialize)]
pub struct TaskView {
    pub id: String,
    pub pan: PanKind,
    pub name: String,
    pub status: TaskStatus,
    pub total: u64,
    pub done: u64,
    pub speed: u64,
    pub error: String,
    pub dest_path: String,
    pub created_at: i64,
    pub finished_at: i64,
    pub conns: usize,
    pub storage: StorageMode,
    pub chunks_total: u32,
    pub chunks_done: u32,
    pub can_play: bool,
}

pub struct TaskHandle {
    pub id: String,
    pub uid: i64,
    pub pan: PanKind,
    pub name: String,
    pub dest_path: PathBuf,
    pub temp_path: PathBuf,
    parts_path: PathBuf,
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub status: RwLock<TaskStatus>,
    pub error: RwLock<String>,
    pub speed: AtomicU64,
    pub created_at: i64,
    pub finished_at: AtomicI64,
    pub conns: usize,
    pub storage: StorageMode,
    pub chunks_total: AtomicU32,
    pub chunks_done: AtomicU32,
    pub cancel: CancellationToken,
    pub paused: AtomicBool,
    /// 用于直链过期后重新取链
    pub refresher: RwLock<Option<Arc<LinkRefresher>>>,
    pub links: RwLock<Vec<DownloadLink>>,
}

pub struct LinkRefresher {
    pub account_id: String,
    pub share: crate::pan::ShareRef,
    pub entries: Vec<crate::pan::FileEntry>,
}

impl TaskHandle {
    pub fn view(&self) -> TaskView {
        let status = *self.status.read();
        TaskView {
            id: self.id.clone(),
            pan: self.pan,
            name: self.name.clone(),
            status,
            total: self.total.load(Ordering::Relaxed),
            done: self.done.load(Ordering::Relaxed),
            speed: self.speed.load(Ordering::Relaxed),
            error: self.error.read().clone(),
            dest_path: self.dest_path.display().to_string(),
            created_at: self.created_at,
            finished_at: self.finished_at.load(Ordering::Relaxed),
            conns: self.conns,
            storage: self.storage,
            chunks_total: self.chunks_total.load(Ordering::Relaxed),
            chunks_done: self.chunks_done.load(Ordering::Relaxed),
            can_play: self.can_play(),
        }
    }

    fn can_play(&self) -> bool {
        let done = self.done.load(Ordering::Relaxed);
        if done == 0 {
            return false;
        }
        // 机械盘顺序写时不做边下边播（与桌面端一致：避免顺序写被打乱）
        if self.storage == StorageMode::Sequential && *self.status.read() != TaskStatus::Done {
            return false;
        }
        true
    }
}

// ---------------- 续传记录 ----------------

#[derive(Serialize, Deserialize, Default)]
struct PartsState {
    total: u64,
    chunk: u64,
    /// 已完成区间 [start, end)
    done: Vec<(u64, u64)>,
}

fn load_parts(path: &Path) -> Option<PartsState> {
    let raw = std::fs::read(path).ok()?;
    serde_json::from_slice(&raw).ok()
}

fn save_parts(path: &Path, st: &PartsState) {
    if let Ok(raw) = serde_json::to_vec(st) {
        let tmp = path.with_extension("parts.tmp");
        if std::fs::write(&tmp, raw).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

// ---------------- 引擎 ----------------

pub struct Engine {
    pub cfg: Arc<Config>,
    pub db: Arc<Db>,
    pub http: reqwest::Client,
    pub cipher: Arc<crate::crypto::Cipher>,
    /// 全局同时在飞的分片上限（跨任务）。NAS 上不设上限会被 63 个任务 × 64 连接打爆。
    global_sem: Arc<tokio::sync::Semaphore>,
    /// 同时处于下载态的任务数上限（其余排队），避免一次勾 63 个文件就起 63 个任务
    task_slots: Arc<tokio::sync::Semaphore>,
    pub max_global: usize,
    tasks: Arc<dashmap::DashMap<String, Arc<TaskHandle>>>,
    pub user_concurrency: usize,
}

impl Engine {
    pub fn new(
        cfg: Arc<Config>,
        db: Arc<Db>,
        http: reqwest::Client,
        cipher: Arc<crate::crypto::Cipher>,
        max_conns: usize,
    ) -> Self {
        let max_global = std::env::var("GEZI_MAX_CONNS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(192)
            .max(8);
        let max_tasks = std::env::var("GEZI_MAX_TASKS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(3)
            .clamp(1, 32);
        Self {
            cfg,
            db,
            http,
            cipher,
            global_sem: Arc::new(tokio::sync::Semaphore::new(max_global)),
            task_slots: Arc::new(tokio::sync::Semaphore::new(max_tasks)),
            max_global,
            tasks: Arc::new(dashmap::DashMap::new()),
            user_concurrency: max_conns,
        }
    }

    pub fn list(&self, uid: i64) -> Vec<TaskView> {
        let mut v: Vec<TaskView> = self
            .tasks
            .iter()
            .filter(|t| t.uid == uid)
            .map(|t| t.value().view())
            .collect();
        v.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        v
    }

    pub fn get(&self, id: &str) -> Option<Arc<TaskHandle>> {
        self.tasks.get(id).map(|t| t.value().clone())
    }

    pub fn remove(&self, id: &str) -> Option<Arc<TaskHandle>> {
        self.tasks.remove(id).map(|(_, v)| v)
    }

    /// 新建任务并启动下载
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        self: &Arc<Self>,
        uid: i64,
        pan: PanKind,
        name: String,
        dest_dir: PathBuf,
        entries: Vec<crate::pan::FileEntry>,
        links: Vec<DownloadLink>,
        account_id: String,
        share: crate::pan::ShareRef,
        conns: usize,
        storage: StorageMode,
    ) -> Arc<TaskHandle> {
        let id = uuid::Uuid::new_v4().to_string();
        let safe_name = sanitize_filename(&name);
        let dest_path = unique_path(&dest_dir, &safe_name);
        let temp_path = dest_path.with_extension(format!(
            "{}.gezi-part",
            dest_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
        ));
        let parts_path = dest_path.with_extension("gezi.parts");
        let total: u64 = links
            .iter()
            .map(|l| l.size.max(0) as u64)
            .max()
            .unwrap_or(0)
            .max(entries.iter().map(|e| e.size.max(0) as u64).max().unwrap_or(0));
        let conns = conns.clamp(1, 128);

        let handle = Arc::new(TaskHandle {
            id: id.clone(),
            uid,
            pan,
            name: safe_name,
            dest_path: dest_path.clone(),
            temp_path,
            parts_path,
            total: AtomicU64::new(total),
            done: AtomicU64::new(0),
            status: RwLock::new(TaskStatus::Queued),
            error: RwLock::new(String::new()),
            speed: AtomicU64::new(0),
            created_at: now(),
            finished_at: AtomicI64::new(0),
            conns,
            storage,
            chunks_total: AtomicU32::new(0),
            chunks_done: AtomicU32::new(0),
            cancel: CancellationToken::new(),
            paused: AtomicBool::new(false),
            refresher: RwLock::new(Some(Arc::new(LinkRefresher {
                account_id,
                share,
                entries,
            }))),
            links: RwLock::new(links),
        });

        self.tasks.insert(id, handle.clone());
        let engine = self.clone();
        let h = handle.clone();
        tokio::spawn(async move {
            if let Err(e) = engine.run(h.clone()).await {
                let mut st = h.status.write();
                if *st != TaskStatus::Canceled {
                    *st = TaskStatus::Failed;
                    *h.error.write() = format!("{e}");
                }
                h.finished_at.store(now(), Ordering::Relaxed);
                tracing::warn!("任务 {} 失败: {e}", h.id);
            }
        });
        handle
    }

    async fn run(self: Arc<Self>, task: Arc<TaskHandle>) -> anyhow::Result<()> {
        // 排队：拿不到任务槽位时保持 Queued，进度为 0，前端会显示「排队中」
        let _slot = self.task_slots.clone().acquire_owned().await?;
        *task.status.write() = TaskStatus::Running;
        let link = task
            .links
            .read()
            .first()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("没有可用的下载地址"))?;

        // 1. 探测大小（取链接口没给 size 时）
        let mut total = task.total.load(Ordering::Relaxed);
        if total == 0 {
            total = probe_size(&self.http, &link).await.unwrap_or(0);
            task.total.store(total, Ordering::Relaxed);
        }
        if total == 0 {
            anyhow::bail!("无法获取文件大小，可能是直链已失效");
        }

        // 2. 规划分片
        // 探测服务端是否真的支持 Range：不支持时只能单连接顺序下，
        // 否则每个分片都拿到整份文件（原桌面端也有这条降级路径）。
        let range_ok = probe_range(&self.http, &link).await;
        let conns = if task.storage == StorageMode::Sequential || !range_ok {
            1
        } else {
            task.conns
        };
        if !range_ok {
            *task.status.write() = TaskStatus::Running;
            tracing::info!("任务 {} 的服务端不支持 Range，降级为单连接顺序下载", task.id);
        }
        let chunk = if !range_ok {
            total
        } else {
            (total / conns.max(1) as u64).clamp(MIN_CHUNK, MAX_CHUNK)
        };
        let nchunks = total.div_ceil(chunk);
        task.chunks_total.store(nchunks as u32, Ordering::Relaxed);

        // 3. 续传
        let mut parts = load_parts(&task.parts_path)
            .filter(|p| p.total == total && p.chunk == chunk)
            .unwrap_or(PartsState {
                total,
                chunk,
                done: vec![],
            });
        parts.done.sort_by_key(|r| r.0);
        for (s, e) in &parts.done {
            task.chunks_done.fetch_add(1, Ordering::Relaxed);
            task.done.fetch_add(e - s, Ordering::Relaxed);
        }

        if let Some(parent) = task.dest_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&task.temp_path)?;
        file.set_len(total)?;
        let file = Arc::new(file);

        // 4. 分片并发下载
        let mut pending: Vec<(u64, u64)> = Vec::new();
        for i in 0..nchunks {
            let start = i * chunk;
            let end = (start + chunk).min(total);
            let covered = parts.done.iter().any(|(s, e)| *s <= start && end <= *e);
            if !covered {
                pending.push((start, end));
            }
        }

        let sem = Arc::new(tokio::sync::Semaphore::new(conns));
        let mut joins = Vec::new();
        let progress = Arc::new(ProgressCtx {
            parts: std::sync::Mutex::new(parts),
            parts_path: task.parts_path.clone(),
        });

        for (start, end) in pending {
            let task = task.clone();
            let file = file.clone();
            let engine = self.clone();
            let progress = progress.clone();
            let sem = sem.clone();
            joins.push(tokio::spawn(async move {
                // 先占全局配额，再占本任务配额：保证多任务并存时总量受控，
                // 又不会让某个任务把全局名额全吃光（顺序固定，不会互相死锁）。
                let _global = engine
                    .global_sem
                    .clone()
                    .acquire_owned()
                    .await
                    .map_err(|_| anyhow::anyhow!("全局连接配额已关闭"))?;
                let _permit = sem
                    .clone()
                    .acquire_owned()
                    .await
                    .map_err(|_| anyhow::anyhow!("任务连接配额已关闭"))?;
                engine
                    .download_chunk(task, file, start, end, progress)
                    .await
            }));
        }

        // 进度与限速监视
        let speed_task = {
            let task = task.clone();
            let cancel = task.cancel.clone();
            tokio::spawn(async move {
                let mut last = 0u64;
                loop {
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(Duration::from_secs(1)) => {
                            let cur = task.done.load(Ordering::Relaxed);
                            task.speed.store(cur.saturating_sub(last), Ordering::Relaxed);
                            last = cur;
                        }
                    }
                }
                task.speed.store(0, Ordering::Relaxed);
            })
        };

        for j in joins {
            j.await??;
        }
        speed_task.abort();

        if *task.status.read() == TaskStatus::Canceled {
            let _ = tokio::fs::remove_file(&task.temp_path).await;
            let _ = tokio::fs::remove_file(&task.parts_path).await;
            return Ok(());
        }
        if task.done.load(Ordering::Relaxed) < total {
            anyhow::bail!(
                "下载未完成：{}/{} 字节",
                task.done.load(Ordering::Relaxed),
                total
            );
        }

        // 5. 收尾：fsync + 改名 + 历史
        file.sync_all()?;
        drop(file);
        tokio::fs::rename(&task.temp_path, &task.dest_path).await?;
        let _ = tokio::fs::remove_file(&task.parts_path).await;
        *task.status.write() = TaskStatus::Done;
        task.finished_at.store(now(), Ordering::Relaxed);
        let _ = self.db.add_history(
            task.uid,
            &HistoryRow {
                id: task.id.clone(),
                pan: task.pan.as_str().into(),
                name: task.name.clone(),
                size: total as i64,
                path: task.dest_path.display().to_string(),
                finished_at: now(),
            },
        );
        Ok(())
    }

    async fn download_chunk(
        self: Arc<Self>,
        task: Arc<TaskHandle>,
        file: Arc<std::fs::File>,
        start: u64,
        end: u64,
        progress: Arc<ProgressCtx>,
    ) -> anyhow::Result<()> {
        use std::os::unix::fs::FileExt;
        let mut offset = start;
        let mut attempts = 0u32;
        while offset < end {
            if task.cancel.is_cancelled() {
                return Ok(());
            }
            while task.paused.load(Ordering::Relaxed) {
                if task.cancel.is_cancelled() {
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }

            let link = self.current_link(&task);
            let range = format!("bytes={}-{}", offset, end - 1);
            let mut req = self
                .http
                .get(&link.url)
                .header("Range", &range)
                .header("Accept-Encoding", "identity")
                .timeout(Duration::from_secs(60));
            for (k, v) in &link.headers {
                req = req.header(k, v);
            }

            match req.send().await {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if status == 200 && offset > 0 {
                        // 服务端不支持 Range：退化为单连接从 0 下载
                        anyhow::bail!("服务端不支持断点续传（Range）");
                    }
                    if !(status == 200 || status == 206) {
                        attempts += 1;
                        // 412 是夸克/UC CDN 的「身份或凭证不一致」，通常意味着
                        // Cookie / 直链过期，换链后重试。
                        if status == 403 || status == 410 || status == 404 || status == 412 {
                            // 直链过期：换链后立刻重试
                            self.refresh_links(&task).await?;
                        }
                        if attempts >= MAX_RETRY {
                            anyhow::bail!("分片 {}..{} 多次请求失败（HTTP {status}）", start, end);
                        }
                        tokio::time::sleep(Duration::from_millis(300 * attempts as u64)).await;
                        continue;
                    }
                    let mut stream = resp.bytes_stream();
                    let mut ok = true;
                    while let Some(item) = stream.next().await {
                        if task.cancel.is_cancelled() {
                            return Ok(());
                        }
                        // 暂停要能在一个缓冲区粒度内生效：断开本条连接，
                        // 外层循环会等待并从未写入的位置重新发起 Range 请求。
                        if task.paused.load(Ordering::Relaxed) {
                            break;
                        }
                        match item {
                            Ok(buf) => {
                                if buf.is_empty() {
                                    continue;
                                }
                                if offset + buf.len() as u64 > end {
                                    let take = (end - offset) as usize;
                                    file.write_at(&buf[..take], offset)?;
                                    offset = end;
                                    task.done.fetch_add(take as u64, Ordering::Relaxed);
                                    break;
                                }
                                file.write_at(&buf, offset)?;
                                offset += buf.len() as u64;
                                task.done.fetch_add(buf.len() as u64, Ordering::Relaxed);
                            }
                            Err(_) => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    if offset >= end {
                        break;
                    }
                    if !ok {
                        attempts += 1;
                        if attempts >= MAX_RETRY {
                            anyhow::bail!("分片 {}..{} 读取中断", start, end);
                        }
                        tokio::time::sleep(Duration::from_millis(500 * attempts as u64)).await;
                    }
                }
                Err(e) => {
                    attempts += 1;
                    if attempts >= MAX_RETRY {
                        return Err(anyhow::anyhow!("分片请求失败: {e}"));
                    }
                    tokio::time::sleep(Duration::from_millis(400 * attempts as u64)).await;
                }
            }
        }
        // 记录完成区间
        {
            let mut st = progress.parts.lock().unwrap();
            st.done.push((start, end));
            save_parts(&progress.parts_path, &st);
        }
        task.chunks_done.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn current_link(&self, task: &TaskHandle) -> DownloadLink {
        let links = task.links.read();
        links
            .first()
            .cloned()
            .unwrap_or(DownloadLink {
                fid: String::new(),
                name: String::new(),
                size: 0,
                url: String::new(),
                headers: vec![],
            })
    }

    async fn refresh_links(&self, task: &TaskHandle) -> anyhow::Result<()> {
        let refresher = task.refresher.read().clone();
        let Some(r) = refresher else {
            anyhow::bail!("直链已失效，且无法重新取链");
        };
        let acc = self
            .db
            .get_account(task.uid, &r.account_id)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .ok_or_else(|| anyhow::anyhow!("账号已删除，无法重新取链"))?;
        let cred: crate::pan::Credential =
            serde_json::from_str(&self.db_cipher().decrypt(&acc.credential)?)?;
        let mut client = PanClient::new(task.pan, cred, self.http.clone()).await?;
        let mut share = r.share.clone();
        let links = client.download_links(&mut share, &r.entries).await?;
        // 阿里会轮换 refresh_token：换链顺带拿到的新凭证必须回写
        if let Some(updated) = client.updated_credential() {
            if !updated.refresh_token.is_empty() {
                let mut row = acc;
                if let Ok(enc) = self.cipher.encrypt(&serde_json::to_string(&updated)?) {
                    row.credential = enc;
                    row.updated_at = now();
                    let _ = self.db.upsert_account(task.uid, &row);
                }
            }
        }
        if links.is_empty() {
            anyhow::bail!("重新取链失败：服务端未返回下载地址");
        }
        *task.links.write() = links;
        Ok(())
    }

    fn db_cipher(&self) -> &crate::crypto::Cipher {
        &self.cipher
    }
}

// ---------------- 辅助 ----------------

struct ProgressCtx {
    parts: std::sync::Mutex<PartsState>,
    parts_path: PathBuf,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 文件名清洗：去掉路径分隔符、控制字符与 Windows 保留名影响
pub fn sanitize_filename(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();
    out = out.trim().trim_matches('.').to_string();
    if out.is_empty() {
        out = "未命名文件".into();
    }
    if out.len() > 200 {
        out = out.chars().take(200).collect();
    }
    out
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
    for i in 1..1000 {
        let n = if ext.is_empty() {
            format!("{stem} ({i})")
        } else {
            format!("{stem} ({i}).{ext}")
        };
        let p = dir.join(n);
        if !p.exists() {
            return p;
        }
    }
    dir.join(name)
}

/// 服务端是否按 Range 返回 206
async fn probe_range(http: &reqwest::Client, link: &DownloadLink) -> bool {
    let mut req = http
        .get(&link.url)
        .header("Range", "bytes=0-0")
        .header("Accept-Encoding", "identity")
        .timeout(Duration::from_secs(20));
    for (k, v) in &link.headers {
        req = req.header(k, v);
    }
    match req.send().await {
        Ok(r) => r.status().as_u16() == 206,
        Err(_) => true, // 探测失败不阻断下载，按支持 Range 处理
    }
}

async fn probe_size(http: &reqwest::Client, link: &DownloadLink) -> Option<u64> {
    let mut req = http
        .head(&link.url)
        .timeout(Duration::from_secs(20))
        .header("Accept-Encoding", "identity");
    for (k, v) in &link.headers {
        req = req.header(k, v);
    }
    if let Ok(resp) = req.send().await {
        if let Some(len) = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok())
        {
            if len > 0 {
                return Some(len);
            }
        }
    }
    // 有些 CDN 不认 HEAD，退回 Range 探测
    let mut req = http
        .get(&link.url)
        .header("Range", "bytes=0-0")
        .header("Accept-Encoding", "identity")
        .timeout(Duration::from_secs(20));
    for (k, v) in &link.headers {
        req = req.header(k, v);
    }
    let resp = req.send().await.ok()?;
    let cr = resp.headers().get("content-range")?.to_str().ok()?;
    cr.rsplit('/').next()?.parse::<u64>().ok()
}
