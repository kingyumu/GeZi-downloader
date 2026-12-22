// GeZi for fnOS —— 下载引擎集成测试
// 用本地 mock HTTP 服务器验证：分片并发、定位写入、sha256 一致、暂停/续传路径。
// SPDX-License-Identifier: AGPL-3.0-or-later
use gezi_backend::config::Config;
use gezi_backend::crypto::Cipher;
use gezi_backend::db::Db;
use gezi_backend::engine::{OnExists, Engine, StorageMode, TaskStatus};
use gezi_backend::pan::{DownloadLink, FileEntry, PanKind, ShareRef};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// 极简 HTTP/1.1 服务器：只支持 GET + Range
async fn spawn_mock_server(data: Arc<Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                continue;
            };
            let data = data.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = match sock.read(&mut buf).await {
                    Ok(n) if n > 0 => n,
                    _ => return,
                };
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let mut range: Option<(u64, u64)> = None;
                for line in req.lines() {
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range:") {
                        let v = v.trim();
                        if let Some(spec) = v.strip_prefix("bytes=") {
                            if let Some((a, b)) = spec.split_once('-') {
                                let start: u64 = a.trim().parse().unwrap_or(0);
                                let end: u64 = b
                                    .trim()
                                    .parse()
                                    .unwrap_or(data.len() as u64 - 1)
                                    .min(data.len() as u64 - 1);
                                range = Some((start, end));
                            }
                        }
                    }
                }
                let total = data.len() as u64;
                let (start, end) = range.unwrap_or((0, total - 1));
                let slice = &data[start as usize..=(end as usize)];
                let head = if range.is_some() {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        slice.len(), start, end, total
                    )
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                        slice.len()
                    )
                };
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(slice).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/file.bin")
}

fn test_config(root: &std::path::Path) -> Arc<Config> {
    Arc::new(Config {
        socket_path: None,
        port: 0,
        gateway_prefix: "/app/si-diyu-gezi".into(),
        static_dir: None,
        data_root: root.join("data"),
        etc_dir: root.join("etc"),
        app_dest: root.join("app"),
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn downloads_multipart_file_with_correct_bytes() {
    // 3.5 MiB 随机数据，足以切成多个分片
    let size = 3 * 1024 * 1024 + 12345;
    let mut data = vec![0u8; size];
    for (i, b) in data.iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    let data = Arc::new(data);
    let url = spawn_mock_server(data.clone()).await;

    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let http = reqwest::Client::new();
    let engine = Arc::new(Engine::new(cfg.clone(), db, http, cipher, 32));

    let link = DownloadLink {
        fid: "f1".into(),
        name: "test.bin".into(),
        size: size as i64,
        url,
        headers: vec![],
        md5: String::new(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let entry = FileEntry {
        fid: "f1".into(),
        name: "test.bin".into(),
        size: size as i64,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let dest = tmp.path().join("out");
    let task = engine.spawn(
        0,
        PanKind::Quark,
        "test.bin".into(),
        dest.clone(),
        vec![entry],
        vec![link],
        "acc".into(),
        ShareRef::new(PanKind::Quark, "share".into(), String::new()),
        8,
        StorageMode::Shared,
        OnExists::default(),
    );

    let mut ok = false;
    for _ in 0..300 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let st = *task.status.read();
        if st == TaskStatus::Done {
            ok = true;
            break;
        }
        if st == TaskStatus::Failed {
            panic!("任务失败: {}", task.error.read());
        }
    }
    assert!(ok, "任务超时未完成");

    let written = tokio::fs::read(dest.join("test.bin")).await.unwrap();
    assert_eq!(written.len(), data.len(), "文件长度不一致");
    assert_eq!(written, data.as_ref().to_vec(), "文件内容不一致");
}

/// 顺序写模式：单连接也要能正确落盘
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sequential_mode_writes_correct_file() {
    let size = 2 * 1024 * 1024 + 7;
    let data = Arc::new((0..size).map(|i| (i % 97) as u8).collect::<Vec<_>>());
    let url = spawn_mock_server(data.clone()).await;

    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let engine = Arc::new(Engine::new(cfg, db, reqwest::Client::new(), cipher, 16));

    let link = DownloadLink {
        fid: "f".into(),
        name: "seq.bin".into(),
        size: size as i64,
        url,
        headers: vec![],
        md5: String::new(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let entry = FileEntry {
        fid: "f".into(),
        name: "seq.bin".into(),
        size: size as i64,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let dest = tmp.path().join("out2");
    let task = engine.spawn(
        0,
        PanKind::Uc,
        "seq.bin".into(),
        dest.clone(),
        vec![entry],
        vec![link],
        "acc".into(),
        ShareRef::new(PanKind::Uc, "s".into(), String::new()),
        8,
        StorageMode::Sequential,
        OnExists::default(),
    );

    for _ in 0..300 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        match *task.status.read() {
            TaskStatus::Done => break,
            TaskStatus::Failed => panic!("任务失败: {}", task.error.read()),
            _ => {}
        }
    }
    assert_eq!(*task.status.read(), TaskStatus::Done);
    let written = tokio::fs::read(dest.join("seq.bin")).await.unwrap();
    assert_eq!(written, data.as_ref().to_vec());
}

/// 失败不判死：直链一开始返回 500，重试后恢复（这里用坏链接验证会进入 failed 而非 panic）
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bad_link_fails_gracefully() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let engine = Arc::new(Engine::new(cfg, db, reqwest::Client::new(), cipher, 8));
    engine.set_retry_delay(0);

    let link = DownloadLink {
        fid: "f".into(),
        name: "bad.bin".into(),
        size: 1024,
        url: "http://127.0.0.1:1/not-exists".into(),
        headers: vec![],
        md5: String::new(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let entry = FileEntry {
        fid: "f".into(),
        name: "bad.bin".into(),
        size: 1024,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let task = engine.spawn(
        0,
        PanKind::Quark,
        "bad.bin".into(),
        tmp.path().join("out3"),
        vec![entry],
        vec![link],
        "acc".into(),
        ShareRef::new(PanKind::Quark, "s".into(), String::new()),
        2,
        StorageMode::Shared,
        OnExists::default(),
    );
    for _ in 0..600 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let st = *task.status.read();
        if st == TaskStatus::Failed {
            assert!(!task.error.read().is_empty(), "失败应有原因");
            return;
        }
        if st == TaskStatus::Done {
            panic!("坏链接不应成功");
        }
    }
    panic!("坏链接应当以 failed 结束，而不是一直挂着");
}

#[allow(dead_code)]
fn _unused(_: PathBuf) {}

/// 慢速服务器：用于验证暂停能在缓冲区粒度内生效
async fn spawn_slow_server(data: Arc<Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                continue;
            };
            let data = data.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = match sock.read(&mut buf).await {
                    Ok(n) if n > 0 => n,
                    _ => return,
                };
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let mut range: Option<(u64, u64)> = None;
                for line in req.lines() {
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("range:") {
                        if let Some(spec) = v.trim().strip_prefix("bytes=") {
                            if let Some((a, b)) = spec.split_once('-') {
                                let start: u64 = a.trim().parse().unwrap_or(0);
                                let end: u64 = b
                                    .trim()
                                    .parse()
                                    .unwrap_or(data.len() as u64 - 1)
                                    .min(data.len() as u64 - 1);
                                range = Some((start, end));
                            }
                        }
                    }
                }
                let total = data.len() as u64;
                let (start, end) = range.unwrap_or((0, total - 1));
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                    end - start + 1,
                    start,
                    end,
                    total
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let mut pos = start as usize;
                while pos <= end as usize {
                    let upto = (pos + 16384).min(end as usize + 1);
                    if sock.write_all(&data[pos..upto]).await.is_err() {
                        return;
                    }
                    let _ = sock.flush().await;
                    pos = upto;
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/slow.bin")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pause_stops_progress_and_resume_finishes() {
    let size = 2 * 1024 * 1024;
    let data = Arc::new((0..size).map(|i| (i % 113) as u8).collect::<Vec<_>>());
    let url = spawn_slow_server(data.clone()).await;

    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let engine = Arc::new(Engine::new(cfg, db, reqwest::Client::new(), cipher, 8));

    let link = DownloadLink {
        fid: "p".into(),
        name: "pause.bin".into(),
        size: size as i64,
        url,
        headers: vec![],
        md5: String::new(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let entry = FileEntry {
        fid: "p".into(),
        name: "pause.bin".into(),
        size: size as i64,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let task = engine.spawn(
        0,
        PanKind::Quark,
        "pause.bin".into(),
        tmp.path().join("out4"),
        vec![entry],
        vec![link],
        "acc".into(),
        ShareRef::new(PanKind::Quark, "s".into(), String::new()),
        1,
        StorageMode::Shared,
        OnExists::default(),
    );

    // 等它真正开始写入
    let mut started = false;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if task.done.load(std::sync::atomic::Ordering::Relaxed) > 0 {
            started = true;
            break;
        }
    }
    assert!(started, "任务没有开始写入");

    // 暂停
    task.paused.store(true, std::sync::atomic::Ordering::Relaxed);
    *task.status.write() = TaskStatus::Paused;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let d1 = task.done.load(std::sync::atomic::Ordering::Relaxed);
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    let d2 = task.done.load(std::sync::atomic::Ordering::Relaxed);
    assert!(
        d2.saturating_sub(d1) < 512 * 1024,
        "暂停后仍在大量写入：{d1} -> {d2}"
    );
    assert_eq!(*task.status.read(), TaskStatus::Paused);

    // 继续
    task.paused.store(false, std::sync::atomic::Ordering::Relaxed);
    *task.status.write() = TaskStatus::Running;
    let mut done = false;
    for _ in 0..600 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        match *task.status.read() {
            TaskStatus::Done => {
                done = true;
                break;
            }
            TaskStatus::Failed => panic!("继续后失败: {}", task.error.read()),
            _ => {}
        }
    }
    assert!(done, "继续后没有完成");
    let written = tokio::fs::read(tmp.path().join("out4").join("pause.bin"))
        .await
        .unwrap();
    assert_eq!(written, data.as_ref().to_vec(), "暂停续传后文件内容不一致");
}

/// 服务端忽略 Range（恒返回 200 整份）：引擎应自动降级为单连接，而不是报错。
async fn spawn_no_range_server(data: Arc<Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { continue };
            let data = data.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                if sock.read(&mut buf).await.unwrap_or(0) == 0 {
                    return;
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: none\r\nConnection: close\r\n\r\n",
                    data.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&data).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    format!("http://{addr}/norange.bin")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn falls_back_when_server_ignores_range() {
    let size = 1024 * 1024 + 321;
    let data = Arc::new((0..size).map(|i| (i % 211) as u8).collect::<Vec<_>>());
    let url = spawn_no_range_server(data.clone()).await;

    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let engine = Arc::new(Engine::new(cfg, db, reqwest::Client::new(), cipher, 16));

    let link = DownloadLink {
        fid: "n".into(),
        name: "norange.bin".into(),
        size: size as i64,
        url,
        headers: vec![],
        md5: String::new(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let entry = FileEntry {
        fid: "n".into(),
        name: "norange.bin".into(),
        size: size as i64,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let dest = tmp.path().join("out5");
    let task = engine.spawn(
        0,
        PanKind::Quark,
        "norange.bin".into(),
        dest.clone(),
        vec![entry],
        vec![link],
        "acc".into(),
        ShareRef::new(PanKind::Quark, "s".into(), String::new()),
        16,
        StorageMode::Shared,
        OnExists::default(),
    );

    for _ in 0..300 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        match *task.status.read() {
            TaskStatus::Done => break,
            TaskStatus::Failed => panic!("不支持 Range 时不应失败: {}", task.error.read()),
            _ => {}
        }
    }
    assert_eq!(*task.status.read(), TaskStatus::Done);
    let written = tokio::fs::read(dest.join("norange.bin")).await.unwrap();
    assert_eq!(written, data.as_ref().to_vec());
}

/// P0-2：把任务写进数据库后，新建引擎 restore 出来能继续下完
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restores_paused_task_from_db_and_resumes() {
    use gezi_backend::engine::TaskSpec;
    use gezi_backend::task_store::TaskRow;

    let size = 512 * 1024 + 77;
    let data = Arc::new((0..size).map(|i| (i % 89) as u8).collect::<Vec<_>>());
    let url = spawn_mock_server(data.clone()).await;

    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let dest_dir = tmp.path().join("restored");
    std::fs::create_dir_all(&dest_dir).unwrap();
    let dest_path = dest_dir.join("restored.bin");

    let link = DownloadLink {
        fid: "r".into(),
        name: "restored.bin".into(),
        size: size as i64,
        url,
        headers: vec![],
        md5: String::new(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let entry = FileEntry {
        fid: "r".into(),
        name: "restored.bin".into(),
        size: size as i64,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let spec = TaskSpec {
        files: vec![entry],
        links: vec![link],
        account_id: "acc".into(),
        share: ShareRef::new(PanKind::Quark, "s".into(), String::new()),
        conns: 4,
        storage: StorageMode::Shared,
        name: "restored.bin".into(),
        dest_dir: dest_dir.display().to_string(),
        dest_path: dest_path.display().to_string(),
        cleanup_folders: vec![],
    };
    // 先造一行"上次没下完"的记录
    db.upsert_task(&TaskRow {
        id: "restore-1".into(),
        uid: 0,
        pan: "quark".into(),
        name: "restored.bin".into(),
        dest_dir: dest_dir.display().to_string(),
        spec: serde_json::to_string(&spec).unwrap(),
        status: "paused".into(),
        total: size as i64,
        done: 0,
        created_at: 1,
        updated_at: 1,
    })
    .unwrap();

    // 新引擎（模拟进程重启）
    let engine = Arc::new(Engine::new(cfg, db.clone(), reqwest::Client::new(), cipher, 8));
    engine.set_retry_delay(0);
    assert_eq!(engine.restore(), 1);
    let task = engine.get("restore-1").expect("恢复后应有任务");
    assert_eq!(*task.status.read(), TaskStatus::Paused);

    engine.resume(&task);
    let mut done = false;
    for _ in 0..300 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        match *task.status.read() {
            TaskStatus::Done => {
                done = true;
                break;
            }
            TaskStatus::Failed => panic!("恢复任务失败: {}", task.error.read()),
            _ => {}
        }
    }
    assert!(done, "恢复任务没有完成");
    let written = tokio::fs::read(&dest_path).await.unwrap();
    assert_eq!(written, data.as_ref().to_vec());
}

/// P0-4：前一轮彻底失败后，按重试轮次自动再来一次
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn auto_retries_after_failure() {
    use std::sync::atomic::{AtomicU32, Ordering};
    let size = 256 * 1024;
    let data = Arc::new((0..size).map(|i| (i % 77) as u8).collect::<Vec<_>>());
    // 前 8 次请求失败（超过分片内部 MAX_RETRY=6），之后成功
    let hits = Arc::new(AtomicU32::new(0));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let data2 = data.clone();
    let hits2 = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { continue };
            let data = data2.clone();
            let n = hits2.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 2048];
                let _ = sock.read(&mut buf).await;
                if n < 8 {
                    let _ = sock
                        .write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    let _ = sock.shutdown().await;
                    return;
                }
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes 0-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                    data.len(),
                    data.len() - 1,
                    data.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&data).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    let url = format!("http://{addr}/retry.bin");

    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let engine = Arc::new(Engine::new(cfg, db, reqwest::Client::new(), cipher, 8));
    engine.set_retry_delay(0);

    let link = DownloadLink {
        fid: "x".into(),
        name: "retry.bin".into(),
        size: size as i64,
        url,
        headers: vec![],
        md5: String::new(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let entry = FileEntry {
        fid: "x".into(),
        name: "retry.bin".into(),
        size: size as i64,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let dest = tmp.path().join("retryout");
    let task = engine.spawn(
        0,
        PanKind::Quark,
        "retry.bin".into(),
        dest.clone(),
        vec![entry],
        vec![link],
        "acc".into(),
        ShareRef::new(PanKind::Quark, "s".into(), String::new()),
        2,
        StorageMode::Shared,
        OnExists::default(),
    );
    let mut ok = false;
    for _ in 0..600 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        match *task.status.read() {
            TaskStatus::Done => {
                ok = true;
                break;
            }
            TaskStatus::Failed => panic!("自动重试后仍失败: {}", task.error.read()),
            _ => {}
        }
    }
    assert!(ok, "自动重试没有生效");
    let written = tokio::fs::read(dest.join("retry.bin")).await.unwrap();
    assert_eq!(written, data.as_ref().to_vec());
}

/// 目标文件已存在且大小一致时，按 Auto 策略应跳过下载，不产生新文件
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn skips_existing_file_with_same_size() {
    let size = 4096u64;
    let dir = tempfile::tempdir().unwrap();
    let dest_dir = dir.path().to_path_buf();
    // 预先放一个"已下载完整"的文件
    let existing = dest_dir.join("movie.bin");
    std::fs::write(&existing, vec![7u8; size as usize]).unwrap();

    let cfg = test_config(dir.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let engine = Arc::new(Engine::new(cfg, db, reqwest::Client::new(), cipher, 8));

    let link = DownloadLink {
        fid: "s".into(),
        name: "movie.bin".into(),
        size: size as i64,
        url: "http://127.0.0.1:1/unused".into(), // 不会真的去请求
        headers: vec![],
        md5: String::new(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let entry = FileEntry {
        fid: "s".into(),
        name: "movie.bin".into(),
        size: size as i64,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let task = engine.spawn(
        0,
        PanKind::Quark,
        "movie.bin".into(),
        dest_dir.clone(),
        vec![entry],
        vec![link],
        "acc".into(),
        ShareRef::new(PanKind::Quark, "s".into(), String::new()),
        4,
        StorageMode::Shared,
        OnExists::Auto,
    );

    // 应立即为 Done，且 skipped=true
    assert_eq!(*task.status.read(), TaskStatus::Done);
    assert!(task.view().skipped, "应标记为跳过");
    assert_eq!(task.view().done, size);
    // 不该出现 (1) 副本
    assert!(!dest_dir.join("movie (1).bin").exists(), "不应生成副本");
    // 原文件内容未被改动
    let content = std::fs::read(&existing).unwrap();
    assert_eq!(content, vec![7u8; size as usize]);
}

/// 同名但大小不一致时，另存为 (1)，不覆盖原文件
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn renames_existing_file_with_different_size() {
    let dir = tempfile::tempdir().unwrap();
    let dest_dir = dir.path().to_path_buf();
    let existing = dest_dir.join("movie.bin");
    std::fs::write(&existing, vec![1u8; 100]).unwrap(); // 本地 100 字节，远端 4096

    let cfg = test_config(dir.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let engine = Arc::new(Engine::new(cfg, db, reqwest::Client::new(), cipher, 8));

    // 只验证路径解析，不起下载
    let (dest, skipped) = gezi_backend::engine::resolve_dest_path(&dest_dir, "movie.bin", 4096, OnExists::Auto);
    assert!(!skipped, "大小不一致不应跳过");
    assert_eq!(dest.file_name().unwrap(), "movie (1).bin");
    assert_eq!(std::fs::read(&existing).unwrap().len(), 100, "原文件不应被改动");
}

/// 收尾阶段失败（哈希校验不过）不应触发整份重新下载：
/// 进度应保留在 parts 中，重试只重复收尾，不重发文件数据。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn finalization_failure_does_not_redownload() {
    use std::sync::atomic::{AtomicU64, Ordering as AOrd};

    let size = 2 * 1024 * 1024 + 777;
    let data = Arc::new((0..size).map(|i| (i % 199) as u8).collect::<Vec<u8>>());
    let served = Arc::new(AtomicU64::new(0));

    // 自定义 mock：统计实际发出的字节数
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    {
        let data = data.clone();
        let served = served.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    continue;
                };
                let data = data.clone();
                let served = served.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = match sock.read(&mut buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let mut range: Option<(u64, u64)> = None;
                    for line in req.lines() {
                        if let Some(v) = line.to_ascii_lowercase().strip_prefix("range:") {
                            let v = v.trim();
                            if let Some(spec) = v.strip_prefix("bytes=") {
                                if let Some((a, b)) = spec.split_once('-') {
                                    let start: u64 = a.trim().parse().unwrap_or(0);
                                    let end: u64 = b
                                        .trim()
                                        .parse()
                                        .unwrap_or(data.len() as u64 - 1)
                                        .min(data.len() as u64 - 1);
                                    range = Some((start, end));
                                }
                            }
                        }
                    }
                    let total = data.len() as u64;
                    let (start, end) = range.unwrap_or((0, total - 1));
                    let slice = &data[start as usize..=(end as usize)];
                    let head = if range.is_some() {
                        format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            slice.len(), start, end, total
                        )
                    } else {
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            slice.len()
                        )
                    };
                    served.fetch_add(slice.len() as u64, AOrd::Relaxed);
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(slice).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
    }
    let url = format!("http://{addr}/file.bin");

    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let engine = Arc::new(Engine::new(cfg, db, reqwest::Client::new(), cipher, 32));
    engine.set_retry_delay(0);

    let link = DownloadLink {
        fid: "f1".into(),
        name: "test.bin".into(),
        size: size as i64,
        url,
        headers: vec![],
        // 故意给错误的 md5，让收尾阶段的哈希校验必然失败
        md5: "00000000000000000000000000000000".into(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let entry = FileEntry {
        fid: "f1".into(),
        name: "test.bin".into(),
        size: size as i64,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let dest = tmp.path().join("out");
    let task = engine.spawn(
        0,
        PanKind::Quark,
        "test.bin".into(),
        dest.clone(),
        vec![entry],
        vec![link],
        "acc".into(),
        ShareRef::new(PanKind::Quark, "share".into(), String::new()),
        4,
        StorageMode::Shared,
        OnExists::default(),
    );

    let mut failed = false;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if *task.status.read() == TaskStatus::Failed {
            failed = true;
            break;
        }
        if *task.status.read() == TaskStatus::Done {
            break;
        }
    }
    assert!(
        failed,
        "哈希校验失败后应最终进入 Failed, status={:?}, error={:?}",
        *task.status.read(),
        task.error.read().clone()
    );
    let total_served = served.load(AOrd::Relaxed);
    // 若发生整份重下，会接近 3×size（首次 + 2 次自动重试）；正常应只有 1×size + 探测请求
    assert!(
        total_served < size * 3 / 2,
        "收尾失败后不应重下整份文件：served={total_served}, size={size}"
    );
}

/// 续传状态显示已完成，但临时文件被外部删除时：
/// 不能悄悄重建空文件并标记完成，也不能整份重下。
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn missing_temp_with_complete_parts_is_not_marked_done() {
    let size = 2 * 1024 * 1024 + 123;
    let data = Arc::new(vec![0u8; size as usize]);
    let url = spawn_mock_server(data.clone()).await;

    let tmp = tempfile::tempdir().unwrap();
    let cfg = test_config(tmp.path());
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db")).unwrap());
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir).unwrap());
    let engine = Arc::new(Engine::new(cfg, db, reqwest::Client::new(), cipher, 32));
    engine.set_retry_delay(0);

    let dest = tmp.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    let name = "test.bin";
    // 伪造续传状态：已全部完成，但对应的 .gezi-part 临时文件不存在
    let parts_path = dest.join("test.gezi.parts");
    std::fs::write(
        &parts_path,
        format!(r#"{{"total":{size},"chunk":{size},"done":[[0,{size}]],"partial":[]}}"#),
    )
    .unwrap();

    let link = DownloadLink {
        fid: "f1".into(),
        name: name.into(),
        size: size as i64,
        url,
        headers: vec![],
        md5: String::new(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let entry = FileEntry {
        fid: "f1".into(),
        name: name.into(),
        size: size as i64,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let task = engine.spawn(
        0,
        PanKind::Quark,
        name.into(),
        dest.clone(),
        vec![entry],
        vec![link],
        "acc".into(),
        ShareRef::new(PanKind::Quark, "share".into(), String::new()),
        1,
        StorageMode::Shared,
        OnExists::default(),
    );

    let mut failed = false;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        if *task.status.read() == TaskStatus::Failed {
            failed = true;
            break;
        }
        if *task.status.read() == TaskStatus::Done {
            break;
        }
    }
    assert!(
        failed,
        "临时文件丢失时不应标记完成, status={:?}, error={:?}",
        *task.status.read(),
        task.error.read().clone()
    );
    let err = task.error.read().clone();
    assert!(err.contains("续传临时文件"), "error={err}");
    assert!(!dest.join(name).exists(), "不应生成目标文件");
}
