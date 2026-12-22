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
const MAX_CHUNK: u64 = 16 << 20; // 16 MiB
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

/// 目标文件已存在时的处理策略
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OnExists {
    /// 大小一致则跳过，否则另存为 (1)（默认，最安全）
    Auto,
    /// 一律跳过已存在文件
    Skip,
    /// 覆盖已存在文件
    Overwrite,
    /// 一律另存为 (n)
    Rename,
}

impl Default for OnExists {
    fn default() -> Self {
        OnExists::Auto
    }
}

/// 已存在文件的信息（供前端提示用户选择）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExistingFile {
    pub name: String,
    pub local_size: u64,
    pub remote_size: u64,
    /// 本地大小与远端大小是否一致
    pub same_size: bool,
    pub path: String,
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
    /// 因目标文件已存在而跳过（未实际下载）
    pub skipped: bool,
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
    /// 持久化用的任务描述（重启恢复）
    pub spec: RwLock<Option<TaskSpec>>,
    pub started: AtomicBool,
    /// 从数据库恢复的任务：第一次开跑前必须先换链
    pub needs_refresh: AtomicBool,
    pub retry_rounds: AtomicU32,
    /// 服务端 ETag（用于 If-Range，防止换链后拼错版本）
    pub etag: RwLock<Option<String>>,
    /// 已提前取到 moov（未下完也能播）
    pub moov_ready: AtomicBool,
    /// 阿里转存临时目录（结束后清理）
    pub cleanup_folders: RwLock<Vec<String>>,
    /// 因目标文件已存在而跳过（未实际下载）
    pub skipped: AtomicBool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TaskSpec {
    pub files: Vec<crate::pan::FileEntry>,
    pub links: Vec<DownloadLink>,
    pub account_id: String,
    pub share: crate::pan::ShareRef,
    pub conns: usize,
    pub storage: StorageMode,
    pub name: String,
    pub dest_dir: String,
    pub dest_path: String,
    /// 阿里转存留下的临时目录（下载结束后清理）
    #[serde(default)]
    pub cleanup_folders: Vec<String>,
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
            skipped: self.skipped.load(Ordering::Relaxed),
        }
    }

    fn can_play(&self) -> bool {
        let done = self.done.load(Ordering::Relaxed);
        if done == 0 && !self.moov_ready.load(Ordering::Relaxed) {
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

#[derive(Serialize, Deserialize, Default, Debug)]
struct PartsState {
    total: u64,
    chunk: u64,
    /// 已完成区间 [start, end)
    done: Vec<(u64, u64)>,
    /// 未完成分片已写入到的位置：(chunk_start, next_offset)
    #[serde(default)]
    partial: Vec<(u64, u64)>,
}

/// 读取续传状态。区分「文件不存在」（全新任务）与「读取/解析失败」：
/// 读取失败必须报错，绝不能当成没有进度而触发整份重下。
fn load_parts_checked(path: &Path) -> anyhow::Result<Option<PartsState>> {
    match std::fs::read(path) {
        Ok(raw) => match serde_json::from_slice::<PartsState>(&raw) {
            Ok(st) => Ok(Some(st)),
            Err(e) => Err(anyhow::anyhow!(
                "续传状态文件损坏（{}）：{e}",
                path.display()
            )),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(anyhow::anyhow!(
            "读取续传状态文件失败（{}）：{e}",
            path.display()
        )),
    }
}

/// 校验续传时已有的临时文件确实存在且不短于记录的进度。
/// 临时文件被外部删除或截断时，不能悄悄重建后把残缺文件当成完成。
fn check_resume_temp(path: &Path, parts: &PartsState) -> anyhow::Result<()> {
    let need = parts
        .done
        .iter()
        .map(|(_, e)| *e)
        .chain(parts.partial.iter().map(|(_, o)| *o))
        .max()
        .unwrap_or(0);
    if need == 0 {
        return Ok(());
    }
    match std::fs::metadata(path) {
        Ok(meta) if meta.len() >= need => Ok(()),
        Ok(meta) => anyhow::bail!(
            "续传临时文件长度不足（{}）：按进度应至少 {need} 字节，实际 {} 字节（文件可能被截断）",
            path.display(),
            meta.len()
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => anyhow::bail!(
            "续传临时文件不存在（{}），已保留任务状态，不会自动重下或重建；请删除该任务后重新下载",
            path.display()
        ),
        Err(e) => anyhow::bail!("读取续传临时文件失败（{}）：{e}", path.display()),
    }
}

/// 收尾长度核对：读取失败时短暂重试，避免瞬时 I/O 波动被误判；
/// 长度不一致或文件不存在则明确失败（不会清空进度/整份重下）。
fn verify_final_len(path: &Path, expected: u64) -> anyhow::Result<()> {
    let mut last_err: Option<std::io::Error> = None;
    for attempt in 0..3u64 {
        match std::fs::metadata(path) {
            Ok(meta) => {
                if meta.len() == expected {
                    return Ok(());
                }
                anyhow::bail!(
                    "收尾长度核对失败：长度不一致（应有 {expected} 字节，实际 {} 字节，{}）",
                    meta.len(),
                    path.display()
                );
            }
            Err(e) => {
                last_err = Some(e);
                if attempt < 2 {
                    std::thread::sleep(Duration::from_millis(150 * (attempt + 1)));
                }
            }
        }
    }
    let e = last_err.unwrap();
    if e.kind() == std::io::ErrorKind::NotFound {
        anyhow::bail!("收尾长度核对失败：临时文件不存在（{}）", path.display());
    }
    anyhow::bail!("收尾长度核对读取失败（{}）：{e}", path.display());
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
    /// 全局限速（字节/秒，0 = 不限制）
    rate_limit: AtomicU64,
    rate_state: parking_lot::Mutex<(std::time::Instant, u64)>,
    retry_delay_secs: AtomicU64,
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
            rate_limit: AtomicU64::new(0),
            rate_state: parking_lot::Mutex::new((std::time::Instant::now(), 0)),
            retry_delay_secs: AtomicU64::new(
                std::env::var("GEZI_RETRY_DELAY_SECS")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(180),
            ),
            tasks: Arc::new(dashmap::DashMap::new()),
            user_concurrency: max_conns,
        }
    }

    /// 测试用：改自动重试间隔
    pub fn set_retry_delay(&self, secs: u64) {
        self.retry_delay_secs.store(secs, Ordering::Relaxed);
    }

    pub fn set_rate_limit(&self, bytes_per_sec: u64) {
        self.rate_limit.store(bytes_per_sec, Ordering::Relaxed);
    }

    pub fn rate_limit(&self) -> u64 {
        self.rate_limit.load(Ordering::Relaxed)
    }

    /// 简单匀速闸门：按 1 秒窗口统计，超出配额就睡够差值
    async fn throttle(&self, bytes: u64) {
        let limit = self.rate_limit.load(Ordering::Relaxed);
        if limit == 0 || bytes == 0 {
            return;
        }
        let wait = {
            let mut st = self.rate_state.lock();
            if st.0.elapsed() >= Duration::from_secs(1) {
                *st = (std::time::Instant::now(), 0);
            }
            st.1 += bytes;
            if st.1 > limit {
                let over = st.1 - limit;
                Some(Duration::from_secs_f64(over as f64 / limit as f64))
            } else {
                None
            }
        };
        if let Some(d) = wait {
            tokio::time::sleep(d.min(Duration::from_secs(2))).await;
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
        on_exists: OnExists,
    ) -> Arc<TaskHandle> {
        let id = uuid::Uuid::new_v4().to_string();
        let safe_name = sanitize_filename(&name);
        let total: u64 = links
            .iter()
            .map(|l| l.size.max(0) as u64)
            .max()
            .unwrap_or(0)
            .max(entries.iter().map(|e| e.size.max(0) as u64).max().unwrap_or(0));
        // 先检查目标文件是否已存在，按用户策略决定跳过/覆盖/另存
        let (dest_path, skipped) = resolve_dest_path(&dest_dir, &safe_name, total, on_exists);
        let conns = conns.clamp(1, 128);

        let cleanup_folders: Vec<String> = links
            .iter()
            .map(|l| l.stored_folder.clone())
            .filter(|f| !f.is_empty())
            .collect();
        let spec = TaskSpec {
            files: entries.clone(),
            links: links.clone(),
            account_id,
            share,
            conns,
            storage,
            name: safe_name.clone(),
            dest_dir: dest_dir.display().to_string(),
            dest_path: dest_path.display().to_string(),
            cleanup_folders: cleanup_folders.clone(),
        };
        let handle = Arc::new(TaskHandle {
            id: id.clone(),
            uid,
            pan,
            name: safe_name,
            dest_path: dest_path.clone(),
            temp_path: temp_path_for(&dest_path),
            parts_path: parts_path_for(&dest_path),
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
                account_id: spec.account_id.clone(),
                share: spec.share.clone(),
                entries: spec.files.clone(),
            }))),
            links: RwLock::new(links),
            spec: RwLock::new(Some(spec)),
            started: AtomicBool::new(false),
            needs_refresh: AtomicBool::new(false),
            retry_rounds: AtomicU32::new(0),
            etag: RwLock::new(None),
            moov_ready: AtomicBool::new(false),
            cleanup_folders: RwLock::new(cleanup_folders),
            skipped: AtomicBool::new(skipped),
        });

        self.tasks.insert(id, handle.clone());
        if skipped {
            // 文件已存在且大小一致：标记为已完成，不启动下载线程，不预分配
            *handle.status.write() = TaskStatus::Done;
            handle.done.store(total, Ordering::Relaxed);
            handle.finished_at.store(now(), Ordering::Relaxed);
            *handle.error.write() = "目标文件已存在且大小一致，已跳过下载".into();
            let _ = self.db.add_history(
                handle.uid,
                &HistoryRow {
                    id: handle.id.clone(),
                    pan: handle.pan.as_str().into(),
                    name: handle.name.clone(),
                    size: total as i64,
                    path: handle.dest_path.display().to_string(),
                    finished_at: now(),
                },
            );
            // 不落库为待恢复任务（它是终态），但仍插入列表供前端展示
            self.persist(&handle);
            return handle;
        }
        self.persist(&handle);
        self.start(handle.clone());
        handle
    }

    /// 启动执行；已启动则忽略（恢复任务的「继续」也走这里）
    fn start(self: &Arc<Self>, task: Arc<TaskHandle>) {
        if task.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let engine = self.clone();
        tokio::spawn(async move {
            let delay = engine.retry_delay_secs.load(Ordering::Relaxed);
            loop {
                let res = engine.clone().run(task.clone()).await;
                match res {
                    Ok(()) => {
                        if *task.status.read() == TaskStatus::Done {
                            let _ = engine.db.delete_task_row(&task.id);
                        }
                        engine.persist(&task);
                        break;
                    }
                    Err(e) => {
                        let msg = format!("{e}");
                        if task.cancel.is_cancelled() {
                            break;
                        }
                        let round = task.retry_rounds.fetch_add(1, Ordering::SeqCst) + 1;
                        if !is_fatal_error(&msg) && round <= 2 {
                            *task.status.write() = TaskStatus::Queued;
                            *task.error.write() =
                                format!("{msg}（{delay} 秒后自动重试 {round}/2）");
                            engine.persist(&task);
                            tokio::time::sleep(Duration::from_secs(delay)).await;
                            if task.cancel.is_cancelled() {
                                break;
                            }
                            continue;
                        }
                        *task.status.write() = TaskStatus::Failed;
                        *task.error.write() = msg.clone();
                        task.finished_at.store(now(), Ordering::Relaxed);
                        tracing::warn!("任务 {} 失败: {msg}", task.id);
                        engine.persist(&task);
                        break;
                    }
                }
            }
            task.started.store(false, Ordering::SeqCst);
            engine.cleanup_transferred(&task).await;
        });
    }

    /// 阿里转存副本清理：任务终态后删掉临时目录，避免留在用户网盘
    async fn cleanup_transferred(self: &Arc<Self>, task: &TaskHandle) {
        let folders = task.cleanup_folders.read().clone();
        if folders.is_empty() {
            return;
        }
        let account_id = task
            .refresher
            .read()
            .as_ref()
            .map(|r| r.account_id.clone())
            .unwrap_or_default();
        if account_id.is_empty() {
            return;
        }
        let acc = match self.db.get_account(task.uid, &account_id) {
            Ok(Some(a)) => a,
            _ => return,
        };
        let cred = match self
            .cipher
            .decrypt(&acc.credential)
            .ok()
            .and_then(|j| serde_json::from_str::<crate::pan::Credential>(&j).ok())
        {
            Some(c) => c,
            None => return,
        };
        let mut client = match PanClient::new(
            task.pan,
            cred,
            self.http.clone(),
            crate::providers::PanOptions::default(),
        )
        .await
        {
            Ok(c) => c,
            Err(_) => return,
        };
        for f in &folders {
            if client.cleanup_folder(f).await.is_ok() {
                tracing::info!("已清理阿里转存目录 {f}");
            }
        }
        task.cleanup_folders.write().clear();
        if let Some(spec) = task.spec.write().as_mut() {
            spec.cleanup_folders.clear();
        }
        self.persist(task);
    }

    /// 把任务当前状态写进数据库（终态不写）
    pub fn persist(&self, task: &TaskHandle) {
        let Some(spec) = task.spec.read().clone() else {
            return;
        };
        let status = *task.status.read();
        if matches!(status, TaskStatus::Done | TaskStatus::Canceled) {
            let _ = self.db.delete_task_row(&task.id);
            return;
        }
        let row = crate::task_store::TaskRow {
            id: task.id.clone(),
            uid: task.uid,
            pan: task.pan.as_str().to_string(),
            name: task.name.clone(),
            dest_dir: spec.dest_dir.clone(),
            spec: serde_json::to_string(&spec).unwrap_or_default(),
            status: status.as_str().to_string(),
            total: task.total.load(Ordering::Relaxed) as i64,
            done: task.done.load(Ordering::Relaxed) as i64,
            created_at: task.created_at,
            updated_at: now(),
        };
        let _ = self.db.upsert_task(&row);
    }

    /// 进程启动时恢复未完成任务为「已暂停」，由用户点继续
    pub fn restore(self: &Arc<Self>) -> usize {
        let rows = match self.db.list_restorable_tasks() {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("读取待恢复任务失败: {e}");
                return 0;
            }
        };
        let mut count = 0;
        for row in rows {
            let Ok(spec) = serde_json::from_str::<TaskSpec>(&row.spec) else {
                let _ = self.db.delete_task_row(&row.id);
                continue;
            };
            let pan = crate::pan::PanKind::from_str(&row.pan).unwrap_or(crate::pan::PanKind::Quark);
            let cleanup_folders = spec.cleanup_folders.clone();
            let dest_path = PathBuf::from(&spec.dest_path);
            let handle = Arc::new(TaskHandle {
                id: row.id.clone(),
                uid: row.uid,
                pan,
                name: row.name.clone(),
                temp_path: temp_path_for(&dest_path),
                parts_path: parts_path_for(&dest_path),
                dest_path,
                total: AtomicU64::new(row.total.max(0) as u64),
                done: AtomicU64::new(row.done.max(0) as u64),
                status: RwLock::new(TaskStatus::Paused),
                error: RwLock::new(String::new()),
                speed: AtomicU64::new(0),
                created_at: row.created_at,
                finished_at: AtomicI64::new(0),
                conns: spec.conns,
                storage: spec.storage,
                chunks_total: AtomicU32::new(0),
                chunks_done: AtomicU32::new(0),
                cancel: CancellationToken::new(),
                paused: AtomicBool::new(true),
                refresher: RwLock::new(Some(Arc::new(LinkRefresher {
                    account_id: spec.account_id.clone(),
                    share: spec.share.clone(),
                    entries: spec.files.clone(),
                }))),
                links: RwLock::new(spec.links.clone()),
                spec: RwLock::new(Some(spec)),
                started: AtomicBool::new(false),
                needs_refresh: AtomicBool::new(true),
                retry_rounds: AtomicU32::new(0),
                etag: RwLock::new(None),
                moov_ready: AtomicBool::new(false),
                cleanup_folders: RwLock::new(cleanup_folders),
                skipped: AtomicBool::new(false),
            });
            self.tasks.insert(row.id, handle);
            count += 1;
        }
        count
    }

    /// 继续任务（必要时重新拉起重试循环）
    pub fn resume(self: &Arc<Self>, task: &Arc<TaskHandle>) {
        task.paused.store(false, Ordering::SeqCst);
        *task.status.write() = TaskStatus::Running;
        self.persist(task);
        if !task.started.load(Ordering::SeqCst) {
            self.start(task.clone());
        }
    }

    async fn run(self: Arc<Self>, task: Arc<TaskHandle>) -> anyhow::Result<()> {
        // 排队：拿不到任务槽位时保持 Queued，进度为 0，前端会显示「排队中」
        let _slot = self.task_slots.clone().acquire_owned().await?;
        while task.paused.load(Ordering::Relaxed) {
            if task.cancel.is_cancelled() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        if task.cancel.is_cancelled() {
            return Ok(());
        }
        *task.status.write() = TaskStatus::Running;
        self.persist(&task);
        // 从数据库恢复的任务：直链早就过期了，开跑前先换一次
        if task.needs_refresh.swap(false, Ordering::SeqCst) {
            // 换链失败时如果手里还有旧链接，先试旧的；完全没有才判失败
            if let Err(e) = self.refresh_links(&task).await {
                if task.links.read().is_empty() {
                    return Err(e);
                }
                tracing::warn!("任务 {} 换链失败，改用已有链接: {e}", task.id);
            }
        }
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
        let (range_ok, etag) = probe_range(&self.http, &link).await;
        if etag.is_some() {
            *task.etag.write() = etag;
        }
        // 顺序写也走多连接：每个分片先落自己的 part 文件，下完按顺序合并。
        // 这样机械盘拿到的是「大量顺序写 + 一次性合并」，而不是单连接龟速。
        let sequential_parts = task.storage == StorageMode::Sequential && range_ok;
        let conns = if !range_ok { 1 } else { task.conns };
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
        let mut parts = match load_parts_checked(&task.parts_path)? {
            Some(p) if p.total == total && p.chunk == chunk => p,
            Some(p) => {
                tracing::warn!(
                    "任务 {} 的续传状态与当前分片参数不匹配（{}/{} vs {}/{}），重新开始",
                    task.id,
                    p.total,
                    p.chunk,
                    total,
                    chunk
                );
                PartsState {
                    total,
                    chunk,
                    done: vec![],
                    partial: vec![],
                }
            }
            None => PartsState {
                total,
                chunk,
                done: vec![],
                partial: vec![],
            },
        };
        parts.done.sort_by_key(|r| r.0);
        parts.partial.retain(|(s, o)| *o > *s && *o <= total);
        // 重跑（自动重试 / 重启恢复）时进度必须以 parts 为准，
        // 否则会把上次已算过的字节再加一遍（实测出现过 3394/1697）。
        task.done.store(0, Ordering::Relaxed);
        task.chunks_done.store(0, Ordering::Relaxed);
        for (s, e) in &parts.done {
            task.chunks_done.fetch_add(1, Ordering::Relaxed);
            task.done.fetch_add(e - s, Ordering::Relaxed);
        }
        for (s, o) in &parts.partial {
            task.done.fetch_add(o - s, Ordering::Relaxed);
        }

        if let Some(parent) = task.dest_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let file = if sequential_parts {
            // 状态文件里记录过的分片要保留；没下完的清掉重来
            for i in 0..nchunks {
                let p = part_path(&task.temp_path, i);
                let start = i * chunk;
                let end = (start + chunk).min(total);
                let covered = parts.done.iter().any(|(s, e)| *s <= start && end <= *e);
                if !covered {
                    let _ = std::fs::remove_file(&p);
                }
            }
            let _ = std::fs::File::create(&task.temp_path)?;
            None
        } else {
            // 不预分配：文件长度随实际写入增长，用户能直接从大小看出进度，
            // 中断残留也不会出现「看着完整其实没下完」的假象。
            // 分片用 write_at 定位写入，稀疏文件的空洞在最后一片写完时自然填满。
            // 有续传进度时必须确认临时文件仍在且长度足够；不能 create 重建后误判完成。
            let has_progress = !parts.done.is_empty() || !parts.partial.is_empty();
            if has_progress {
                check_resume_temp(&task.temp_path, &parts)?;
            }
            let f = OpenOptions::new()
                .create(!has_progress)
                .read(true)
                .write(true)
                .truncate(!has_progress)
                .open(&task.temp_path)?;
            Some(Arc::new(f))
        };

        // 3.5 边下边播：先把 moov 取回来写进目标文件（非 faststart 的 MP4）
        if !sequential_parts && range_ok {
            if let Some(f) = file.clone() {
                // 异步预取，别挡住分片下载（否则前几秒速度是 0）
                let http = self.http.clone();
                let link2 = link.clone();
                let task2 = task.clone();
                tokio::spawn(async move {
                    if prefetch_moov(&http, &link2, &f, total).await {
                        task2.moov_ready.store(true, Ordering::Relaxed);
                        tracing::info!("任务 {} 已预取 moov，可边下边播", task2.id);
                    }
                });
            }
        }

        // 4. 分片并发下载
        let mut pending: Vec<(u64, u64, u64)> = Vec::new();
        for i in 0..nchunks {
            let start = i * chunk;
            let end = (start + chunk).min(total);
            let covered = parts.done.iter().any(|(s, e)| *s <= start && end <= *e);
            if covered {
                continue;
            }
            let resume = parts
                .partial
                .iter()
                .find(|(s, _)| *s == start)
                .map(|(_, o)| *o)
                .unwrap_or(start);
            pending.push((start, end, resume));
        }

        // 连接爬坡：先开 8 条，每 1.5 秒加一条，直到目标并发。
        // 一次性开满容易被 CDN 判成异常，也更容易触发限流。
        let start_conns = conns.min(8).max(1);
        let sem = Arc::new(tokio::sync::Semaphore::new(start_conns));
        let ramp_task = if conns > start_conns {
            let sem2 = sem.clone();
            let cancel = task.cancel.clone();
            Some(tokio::spawn(async move {
                let mut added = start_conns;
                loop {
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(Duration::from_millis(1500)) => {}
                    }
                    if added >= conns {
                        break;
                    }
                    sem2.add_permits(1);
                    added += 1;
                }
            }))
        } else {
            None
        };
        let mut joins = Vec::new();
        let progress = Arc::new(ProgressCtx {
            parts: std::sync::Mutex::new(parts),
            parts_path: task.parts_path.clone(),
            last_save: std::sync::Mutex::new(std::time::Instant::now()),
        });

        for (start, end, resume) in pending {
            let task = task.clone();
            let file = file.clone();
            let part = if sequential_parts {
                Some(part_path(&task.temp_path, start / chunk))
            } else {
                None
            };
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
                    .download_chunk(task, file, part, start, resume, end, progress)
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
                            let inst = cur.saturating_sub(last);
                            // 3 秒滑动平均，避免速度数字乱跳
                            let prev = task.speed.load(Ordering::Relaxed);
                            task.speed.store((prev * 3 + inst) / 4, Ordering::Relaxed);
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
        if let Some(r) = ramp_task {
            r.abort();
        }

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

        // 5. 收尾：合并（顺序写）/ fsync + 改名 + 历史
        if sequential_parts {
            let temp = task.temp_path.clone();
            let nchunks_u = nchunks;
            let chunk_u = chunk;
            let total_u = total;
            tokio::task::spawn_blocking(move || merge_parts(&temp, total_u, nchunks_u, chunk_u))
                .await??;
        } else if let Some(f) = &file {
            f.sync_all()?;
        }
        drop(file);
        // 收尾前核对实际落盘长度：宁可明确失败，也不能把被截断/丢失的文件改成完成
        verify_final_len(&task.temp_path, total)?;
        if !link.md5.is_empty() || !link.sha1.is_empty() {
            let path = task.temp_path.clone();
            let md5 = link.md5.clone();
            let sha1 = link.sha1.clone();
            tokio::task::spawn_blocking(move || verify_hash(&path, &md5, &sha1)).await??;
        }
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

    #[allow(clippy::too_many_arguments)]
    async fn download_chunk(
        self: Arc<Self>,
        task: Arc<TaskHandle>,
        file: Option<Arc<std::fs::File>>,
        part: Option<PathBuf>,
        start: u64,
        start_at: u64,
        end: u64,
        progress: Arc<ProgressCtx>,
    ) -> anyhow::Result<()> {
        use std::os::unix::fs::FileExt;
        // 顺序写模式：先落自己的 part 文件，最后按顺序合并
        let part_file = match &part {
            Some(p) => Some(
                OpenOptions::new()
                    .create(true)
                    .read(true)
                    .write(true)
                    .truncate(true)
                    .open(p)?,
            ),
            None => None,
        };
        let mut offset = start_at.max(start).min(end);
        let mut counted: u64 = 0; // 本分片已计入 done 的字节（重试时回退）
        let mut ck_bytes = 0u64;
        let mut last_ck = std::time::Instant::now();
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
            // 有 ETag 时带上 If-Range：服务端发现文件变了会回 200 整份，
            // 我们据此失败而不是把两个版本拼在一起。
            if offset > start {
                if let Some(etag) = task.etag.read().as_deref() {
                    req = req.header("If-Range", etag);
                }
            }
            for (k, v) in &link.headers {
                req = req.header(k, v);
            }

            match req.send().await {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if status == 200 && offset > 0 {
                        anyhow::bail!("服务端不支持断点续传（Range）");
                    }
                    if !(status == 200 || status == 206) {
                        attempts += 1;
                        // 412 是夸克/UC CDN 的「身份或凭证不一致」，通常意味着
                        // Cookie / 直链过期，换链后重试。
                        if status == 403 || status == 410 || status == 404 || status == 412 {
                            self.refresh_links(&task).await?;
                        }
                        if attempts >= MAX_RETRY {
                            anyhow::bail!("分片 {}..{} 多次请求失败（HTTP {status}）", start, end);
                        }
                        tokio::time::sleep(Duration::from_millis(300 * attempts as u64)).await;
                        continue;
                    }

                    // 慢连接看门狗：3 秒内几乎没有进展就换一条连接重试
                    let mut last_check = std::time::Instant::now();
                    let mut bytes_since = 0u64;
                    let mut watchdog_hit = false;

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
                                let take = ((end - offset) as usize).min(buf.len());
                                let chunk_bytes = &buf[..take];
                                if let Some(f) = &file {
                                    f.write_at(chunk_bytes, offset)?;
                                } else if let Some(pf) = &part_file {
                                    pf.write_at(chunk_bytes, offset - start)?;
                                }
                                offset += take as u64;
                                bytes_since += take as u64;
                                counted += take as u64;
                                task.done.fetch_add(take as u64, Ordering::Relaxed);
                                if file.is_some() {
                                    ck_bytes += take as u64;
                                    if last_ck.elapsed() >= Duration::from_secs(2)
                                        || ck_bytes >= 8 * 1024 * 1024
                                    {
                                        progress.checkpoint(start, offset);
                                        last_ck = std::time::Instant::now();
                                        ck_bytes = 0;
                                    }
                                }
                                self.throttle(take as u64).await;

                                if last_check.elapsed() >= Duration::from_secs(3) {
                                    if bytes_since < 12 * 1024 {
                                        watchdog_hit = true;
                                        ok = false;
                                        break;
                                    }
                                    last_check = std::time::Instant::now();
                                    bytes_since = 0;
                                }
                                if offset >= end {
                                    break;
                                }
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
                        // 顺序写的 part 文件从本分片开头重来（计数同步回退）
                        if let Some(pf) = &part_file {
                            pf.set_len(0)?;
                            task.done.fetch_sub(counted.min(task.done.load(Ordering::Relaxed)), Ordering::Relaxed);
                            counted = 0;
                            offset = start;
                        }
                        if attempts >= MAX_RETRY {
                            anyhow::bail!(
                                "分片 {}..{} 读取中断{}",
                                start,
                                end,
                                if watchdog_hit { "（慢连接已放弃）" } else { "" }
                            );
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
        // 记录完成区间（同时清掉该分片的 partial 记录）
        progress.complete(start, end);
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
                md5: String::new(),
                sha1: String::new(),
                stored_folder: String::new(),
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
        let mut client = PanClient::new(
            task.pan,
            cred,
            self.http.clone(),
            crate::providers::PanOptions::default(),
        )
        .await?;
        // 先续期 __puus（直链过期常常是 Cookie 也过期了）
        let _ = client.refresh_web_cookie().await;
        let mut share = r.share.clone();
        let links = client.download_links(&mut share, &r.entries).await?;
        // 阿里会轮换 refresh_token：换链顺带拿到的新凭证必须回写
        if let Some(updated) = client.updated_credential() {
            let mut row = acc;
            if let Ok(enc) = self.cipher.encrypt(&serde_json::to_string(&updated)?) {
                row.credential = enc;
                row.updated_at = now();
                let _ = self.db.upsert_account(task.uid, &row);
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
    last_save: std::sync::Mutex<std::time::Instant>,
}

impl ProgressCtx {
    /// 每 2 秒或 8MB 落一次盘，进程被杀时最多重下这点量
    fn checkpoint(&self, start: u64, offset: u64) {
        let mut st = self.parts.lock().unwrap();
        st.partial.retain(|(s, _)| *s != start);
        st.partial.push((start, offset));
        let mut last = self.last_save.lock().unwrap();
        if last.elapsed() >= Duration::from_secs(2) {
            save_parts(&self.parts_path, &st);
            *last = std::time::Instant::now();
        }
    }

    fn complete(&self, start: u64, end: u64) {
        let mut st = self.parts.lock().unwrap();
        st.partial.retain(|(s, _)| *s != start);
        st.done.push((start, end));
        save_parts(&self.parts_path, &st);
    }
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

/// 目标文件是否已存在且大小一致（远端大小未知时视为不一致，不做静默跳过）
pub fn existing_file(dir: &Path, name: &str, remote_size: u64) -> Option<ExistingFile> {
    let safe = sanitize_filename(name);
    let candidate = dir.join(&safe);
    let meta = std::fs::metadata(&candidate).ok()?;
    if !meta.is_file() {
        return None;
    }
    let local_size = meta.len();
    Some(ExistingFile {
        name: safe,
        local_size,
        remote_size,
        same_size: remote_size > 0 && local_size == remote_size,
        path: candidate.display().to_string(),
    })
}

/// 根据策略决定最终落盘路径。返回 (最终路径, 是否跳过下载)。
/// - 无同名文件：原路径，下载
/// - 同名存在：按 on_exists 策略处理
pub fn resolve_dest_path(
    dir: &Path,
    name: &str,
    remote_size: u64,
    on_exists: OnExists,
) -> (PathBuf, bool) {
    let candidate = dir.join(name);
    let exists = std::fs::metadata(&candidate)
        .map(|m| m.is_file())
        .unwrap_or(false);
    if !exists {
        return (candidate, false);
    }
    let same_size = remote_size > 0
        && std::fs::metadata(&candidate)
            .map(|m| m.len() == remote_size)
            .unwrap_or(false);
    match on_exists {
        // 大小一致说明之前已经下完整了，直接跳过，不重复占空间
        OnExists::Auto if same_size => (candidate, true),
        OnExists::Skip => (candidate, true),
        OnExists::Overwrite => (candidate, false),
        // 大小不一致（或未知）：另存为 (n)，绝不静默覆盖用户已有文件
        OnExists::Auto | OnExists::Rename => (unique_path(dir, name), false),
    }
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
async fn probe_range(http: &reqwest::Client, link: &DownloadLink) -> (bool, Option<String>) {
    let mut req = http
        .get(&link.url)
        .header("Range", "bytes=0-0")
        .header("Accept-Encoding", "identity")
        .timeout(Duration::from_secs(20));
    for (k, v) in &link.headers {
        req = req.header(k, v);
    }
    match req.send().await {
        Ok(r) => {
            let ok = r.status().as_u16() == 206;
            let etag = r
                .headers()
                .get("etag")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string());
            (ok, etag)
        }
        // 探测失败不阻断下载，按支持 Range 处理
        Err(_) => (true, None),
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

fn temp_path_for(dest: &Path) -> PathBuf {
    dest.with_extension(format!(
        "{}.gezi-part",
        dest.extension().and_then(|e| e.to_str()).unwrap_or("")
    ))
}

fn parts_path_for(dest: &Path) -> PathBuf {
    dest.with_extension("gezi.parts")
}

/// 这些错误重试也没用（等再久也不会自己变好）
fn is_fatal_error(msg: &str) -> bool {
    [
        "磁盘",
        "空间不足",
        "不存在",
        "没有可用的下载地址",
        "长度不一致",
        "长度不足",
        "续传状态文件损坏",
    ]
        .iter()
        .any(|k| msg.contains(k))
}

fn part_path(temp: &Path, index: u64) -> PathBuf {
    let ext = temp.extension().and_then(|e| e.to_str()).unwrap_or("part");
    temp.with_extension(format!("{ext}.part{index}"))
}

/// 顺序写模式：把分片文件按顺序拼成目标文件
fn merge_parts(temp: &Path, total: u64, nchunks: u64, _chunk: u64) -> anyhow::Result<()> {
    use std::io::{Read, Write};
    let out = std::fs::File::create(temp)?;
    let mut out = std::io::BufWriter::new(out);
    let mut written = 0u64;
    for i in 0..nchunks {
        let p = part_path(temp, i);
        let mut f = std::fs::File::open(&p)
            .map_err(|e| anyhow::anyhow!("缺少分片文件 {}: {e}", p.display()))?;
        let mut buf = vec![0u8; 1024 * 256];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])?;
            written += n as u64;
        }
    }
    out.flush()?;
    if written != total {
        anyhow::bail!("合并后长度不一致：{written}/{total}");
    }
    drop(out);
    for i in 0..nchunks {
        let _ = std::fs::remove_file(part_path(temp, i));
    }
    Ok(())
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn verify_hash(path: &Path, md5_expect: &str, sha1_expect: &str) -> anyhow::Result<()> {
    use sha1::Digest;
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 256 * 1024];
    if !sha1_expect.is_empty() {
        let mut h = sha1::Sha1::new();
        f = std::fs::File::open(path)?;
        loop {
            let n = std::io::Read::read(&mut f, &mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        let got = hex_lower(&h.finalize());
        if !got.eq_ignore_ascii_case(sha1_expect) {
            anyhow::bail!("SHA1 校验失败（期望 {sha1_expect}，实际 {got}）");
        }
        return Ok(());
    }
    if !md5_expect.is_empty() {
        let mut h = md5::Md5::new();
        loop {
            let n = std::io::Read::read(&mut f, &mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
        }
        let got = hex_lower(&h.finalize());
        if !got.eq_ignore_ascii_case(md5_expect) {
            anyhow::bail!("MD5 校验失败（期望 {md5_expect}，实际 {got}）");
        }
    }
    Ok(())
}

/// 目标目录所在磁盘是否机械盘（机械盘 → 建议顺序写）
pub fn detect_storage_mode(dir: &Path) -> StorageMode {
    let target = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let mut best: Option<(usize, String)> = None;
    for line in mounts.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let mp = parts[1].replace("\\040", " ");
        if target.to_string_lossy().starts_with(&mp)
            && best.as_ref().map(|(l, _)| mp.len() > *l).unwrap_or(true)
        {
            best = Some((mp.len(), parts[0].to_string()));
        }
    }
    let Some((_, dev)) = best else {
        return StorageMode::Shared;
    };
    let base = dev.rsplit('/').next().unwrap_or("").to_string();
    let disk = if base.starts_with("dm-") || base.starts_with("loop") || base.starts_with("md") {
        base.clone()
    } else if base.starts_with("nvme") {
        base.split('p').next().unwrap_or(&base).to_string()
    } else if base.chars().last().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        base.trim_end_matches(|c: char| c.is_ascii_digit()).to_string()
    } else {
        base
    };
    let rotational = std::fs::read_to_string(format!("/sys/block/{disk}/queue/rotational"))
        .map(|v| v.trim() == "1")
        .unwrap_or(false);
    if rotational {
        StorageMode::Sequential
    } else {
        StorageMode::Shared
    }
}

/// 解析顶层盒子，找 moov 的 (offset, size)；返回 (是否 faststart, Option<(off,size)>)
fn find_moov(buf: &[u8], base: u64) -> (bool, Option<(u64, u64)>) {
    let mut i = 0usize;
    let mut seen_mdat = false;
    while i + 8 <= buf.len() {
        let size32 = u32::from_be_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]) as u64;
        let typ = &buf[i + 4..i + 8];
        let mut size = size32;
        let mut header = 8usize;
        if size32 == 1 {
            if i + 16 > buf.len() {
                break;
            }
            size = u64::from_be_bytes([
                buf[i + 8], buf[i + 9], buf[i + 10], buf[i + 11],
                buf[i + 12], buf[i + 13], buf[i + 14], buf[i + 15],
            ]);
            header = 16;
        } else if size32 == 0 {
            size = buf.len() as u64 - i as u64; // 到文件末尾
        }
        if size < header as u64 {
            break;
        }
        if typ == b"moov" {
            // moov 在 mdat 之前 = faststart，浏览器可以直接播
            return (!seen_mdat, Some((base + i as u64, size)));
        }
        if typ == b"mdat" {
            seen_mdat = true;
        }
        if size32 == 0 {
            break;
        }
        i += size as usize;
    }
    (false, None)
}

/// 取一段字节（Range）
async fn fetch_range(
    http: &reqwest::Client,
    link: &DownloadLink,
    start: u64,
    end: u64,
) -> Option<Vec<u8>> {
    let mut req = http
        .get(&link.url)
        .header("Range", format!("bytes={}-{}", start, end))
        .header("Accept-Encoding", "identity")
        .timeout(Duration::from_secs(30));
    for (k, v) in &link.headers {
        req = req.header(k, v);
    }
    let resp = req.send().await.ok()?;
    if !(resp.status().is_success()) {
        return None;
    }
    resp.bytes().await.ok().map(|b| b.to_vec())
}

/// 预取 moov：先看头部是否 faststart；否则从尾部找，再单独拉 moov 写进文件
async fn prefetch_moov(
    http: &reqwest::Client,
    link: &DownloadLink,
    file: &std::fs::File,
    total: u64,
) -> bool {
    use std::os::unix::fs::FileExt;
    let name_lower = link.name.to_lowercase();
    if !(name_lower.ends_with(".mp4") || name_lower.ends_with(".m4v") || name_lower.ends_with(".mov")) {
        return false;
    }
    if total < 64 * 1024 {
        return false;
    }
    let head_len = (512 * 1024).min(total) as u64;
    if let Some(head) = fetch_range(http, link, 0, head_len - 1).await {
        let (faststart, moov) = find_moov(&head, 0);
        if faststart {
            return true;
        }
        if let Some((off, size)) = moov {
            if let Some(data) = fetch_range(http, link, off, off + size - 1).await {
                return file.write_at(&data, off).is_ok();
            }
            return false;
        }
    }
    // 尾部找 moov
    let tail_len = (512 * 1024).min(total) as u64;
    let tail_start = total - tail_len;
    if let Some(tail) = fetch_range(http, link, tail_start, total - 1).await {
        let (_, moov) = find_moov(&tail, tail_start);
        if let Some((off, size)) = moov {
            if let Some(data) = fetch_range(http, link, off, off + size - 1).await {
                return file.write_at(&data, off).is_ok();
            }
        }
    }
    false
}

#[cfg(test)]
mod moov_tests {
    use super::find_moov;

    fn box_(typ: &[u8; 4], payload: usize) -> Vec<u8> {
        let size = (8 + payload) as u32;
        let mut v = size.to_be_bytes().to_vec();
        v.extend_from_slice(typ);
        v.extend(std::iter::repeat(0u8).take(payload));
        v
    }

    #[test]
    fn detects_faststart_moov() {
        let mut buf = box_(b"ftyp", 16);
        buf.extend(box_(b"moov", 8));
        let (fast, found) = find_moov(&buf, 0);
        assert!(fast);
        assert_eq!(found.unwrap().0, 24);
    }

    #[test]
    fn finds_trailing_moov_by_base_offset() {
        let mut buf = box_(b"mdat", 40);
        let mdat_len = buf.len() as u64;
        buf.extend(box_(b"moov", 8));
        let (fast, found) = find_moov(&buf, 1_000_000);
        assert!(!fast);
        assert_eq!(found.unwrap(), (1_000_000 + mdat_len, 16));
    }
}

#[cfg(test)]
mod parts_tests {
    use super::*;

    #[test]
    fn partial_and_done_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.parts");
        let ctx = ProgressCtx {
            parts: std::sync::Mutex::new(PartsState {
                total: 100,
                chunk: 50,
                done: vec![],
                partial: vec![],
            }),
            parts_path: path.clone(),
            // 让 checkpoint 立即落盘
            last_save: std::sync::Mutex::new(
                std::time::Instant::now() - std::time::Duration::from_secs(5),
            ),
        };
        ctx.checkpoint(0, 20);
        ctx.checkpoint(50, 80);
        ctx.complete(50, 100);

        let st = load_parts_checked(&path)
            .expect("parts 应可读回")
            .expect("parts 文件应存在");
        assert_eq!(st.total, 100);
        assert_eq!(st.done, vec![(50, 100)]);
        assert_eq!(st.partial, vec![(0, 20)]);
    }

    #[test]
    fn missing_parts_is_none_but_corrupt_parts_is_error() {
        let dir = tempfile::tempdir().unwrap();
        // 文件不存在：全新任务，返回 None
        assert!(load_parts_checked(&dir.path().join("missing.parts"))
            .unwrap()
            .is_none());
        // 文件存在但内容损坏：必须报错，不能当成全新任务整份重下
        let corrupt = dir.path().join("corrupt.parts");
        std::fs::write(&corrupt, b"{not json").unwrap();
        let err = load_parts_checked(&corrupt).unwrap_err().to_string();
        assert!(err.contains("续传状态文件损坏"), "err={err}");
    }

    #[test]
    fn resume_temp_missing_or_truncated_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("file.bin.gezi-part");
        let parts = PartsState {
            total: 100,
            chunk: 100,
            done: vec![],
            partial: vec![(0, 60)],
        };
        // 无进度时不需要临时文件
        let empty = PartsState {
            total: 100,
            chunk: 100,
            done: vec![],
            partial: vec![],
        };
        assert!(check_resume_temp(&temp, &empty).is_ok());
        // 文件不存在
        let err = check_resume_temp(&temp, &parts).unwrap_err().to_string();
        assert!(err.contains("续传临时文件不存在"), "err={err}");
        // 文件被截断
        std::fs::write(&temp, vec![0u8; 20]).unwrap();
        let err = check_resume_temp(&temp, &parts).unwrap_err().to_string();
        assert!(err.contains("长度不足"), "err={err}");
        // 长度足够
        std::fs::write(&temp, vec![0u8; 60]).unwrap();
        assert!(check_resume_temp(&temp, &parts).is_ok());
    }

    #[test]
    fn final_length_check_accepts_exact_and_rejects_mismatch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("final.bin");
        std::fs::write(&path, vec![1u8; 10]).unwrap();
        assert!(verify_final_len(&path, 10).is_ok());
        let err = verify_final_len(&path, 11).unwrap_err().to_string();
        assert!(err.contains("长度不一致"), "err={err}");
        let missing = dir.path().join("missing.bin");
        let err = verify_final_len(&missing, 10).unwrap_err().to_string();
        assert!(err.contains("不存在"), "err={err}");
    }
}
