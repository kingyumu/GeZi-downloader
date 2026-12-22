// 真实环境验证：用真实账号从「我的网盘」取一个文件直链，下载到 NAS 目录。
// 这是开发期验证工具，不参与应用运行时。
//
// 用法：
//   GEZI_COOKIE='...' GEZI_DEST=/vol1/@appshare/si.diyu.gezi/verify \
//     cargo run --example nas_download
// SPDX-License-Identifier: AGPL-3.0-or-later
use gezi_backend::config::Config;
use gezi_backend::crypto::Cipher;
use gezi_backend::db::Db;
use gezi_backend::engine::{OnExists, Engine, StorageMode, TaskStatus};
use gezi_backend::pan::{DownloadLink, FileEntry, PanKind, ShareRef};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const API: &str = "https://drive-pc.quark.cn";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) quark-cloud-drive/3.14.2 Chrome/112.0.5615.165 Electron/24.1.3.8 Safari/537.36 Channel/pckk_other_ch";

fn req(client: &reqwest::Client, method: reqwest::Method, url: &str, cookie: &str) -> reqwest::RequestBuilder {
    client
        .request(method, url)
        .header("User-Agent", UA)
        .header("Accept", "application/json, text/plain, */*")
        .header("Referer", "https://pan.quark.cn/")
        .header("Origin", "https://pan.quark.cn")
        .header("Cookie", cookie)
        .timeout(Duration::from_secs(30))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cookie = std::env::var("GEZI_COOKIE").expect("需要 GEZI_COOKIE");
    let dest = std::env::var("GEZI_DEST").unwrap_or_else(|_| "/vol1/@appshare/si.diyu.gezi/verify".into());
    let client = reqwest::Client::new();

    // 1. 列「我的网盘」根目录，挑一个不超过 200MB 的文件
    let url = format!(
        "{API}/1/clouddrive/file/sort?pr=ucpro&fr=pc&pdir_fid=0&_page=1&_size=100&_fetch_total=1&_sort=file_type:asc,updated_at:desc"
    );
    let v: Value = req(&client, reqwest::Method::GET, &url, &cookie).send().await?.json().await?;
    let list = v
        .get("data")
        .and_then(|d| d.get("list"))
        .and_then(|l| l.as_array())
        .cloned()
        .unwrap_or_default();
    println!("网盘根目录条目数：{}", list.len());

    let mut candidates: Vec<(String, String, i64)> = list
        .iter()
        .filter(|it| !it.get("dir").and_then(|d| d.as_bool()).unwrap_or(false))
        .filter_map(|it| {
            let fid = it.get("fid")?.as_str()?.to_string();
            let name = it.get("file_name")?.as_str()?.to_string();
            let size = it.get("size").and_then(|s| s.as_i64()).unwrap_or(0);
            Some((fid, name, size))
        })
        .filter(|(_, _, size)| *size > 0 && *size < 500 * 1024 * 1024)
        .collect();
    candidates.sort_by_key(|c| c.2);
    if let Ok(want) = std::env::var("GEZI_FILE") {
        if let Some(hit) = candidates.iter().find(|c| c.1.contains(&want)) {
            let pick = hit.clone();
            candidates.retain(|c| c.0 == pick.0);
        }
    }
    if candidates.is_empty() {
        anyhow::bail!("根目录里没有符合条件的文件");
    }
    let (fid, name, size) = candidates[0].clone();
    println!("选中文件：{name}（{size} 字节）");

    // 2. 取直链
    let dl_url = format!("{API}/1/clouddrive/file/download?pr=ucpro&fr=pc&uc_param_str=");
    let v: Value = req(&client, reqwest::Method::POST, &dl_url, &cookie)
        .json(&json!({ "fids": [fid] }))
        .send()
        .await?
        .json()
        .await?;
    let link_url = v
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.get("download_url"))
        .and_then(|u| u.as_str())
        .ok_or_else(|| anyhow::anyhow!("取直链失败：{}", v))?;
    println!("直链获取成功（域：{}）", link_url.split('/').nth(2).unwrap_or("?"));

    // 3. 用产品同款引擎下载到 NAS 目录
    let dest = PathBuf::from(&dest);
    std::fs::create_dir_all(&dest)?;
    let tmp = tempfile::tempdir()?;
    let cfg = Arc::new(Config {
        socket_path: None,
        port: 0,
        gateway_prefix: "/app/si-diyu-gezi".into(),
        static_dir: None,
        data_root: tmp.path().join("data"),
        etc_dir: tmp.path().join("etc"),
        app_dest: tmp.path().to_path_buf(),
    });
    let db = Arc::new(Db::open(&cfg.etc_dir.join("gezi.db"))?);
    let cipher = Arc::new(Cipher::new(&cfg.etc_dir)?);
    let engine = Arc::new(Engine::new(cfg, db, reqwest::Client::new(), cipher, 64));

    let entry = FileEntry {
        fid: fid.clone(),
        name: name.clone(),
        size,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let link = DownloadLink {
        fid,
        name: name.clone(),
        size,
        url: link_url.to_string(),
        headers: vec![
            ("User-Agent".into(), UA.into()),
            ("Referer".into(), "https://pan.quark.cn/".into()),
            ("Origin".into(), "https://pan.quark.cn".into()),
            ("Cookie".into(), cookie.clone()),
        ],
        md5: String::new(),
        sha1: String::new(),
        stored_folder: String::new(),
    };
    let task = engine.spawn(
        1000,
        PanKind::Quark,
        name.clone(),
        dest.clone(),
        vec![entry],
        vec![link],
        "verify".into(),
        ShareRef::new(PanKind::Quark, "own".into(), String::new()),
        std::env::var("GEZI_CONNS").ok().and_then(|v| v.parse().ok()).unwrap_or(16),
        StorageMode::Shared,
        OnExists::default(),
    );

    let mut last = 0u64;
    let mut done = false;
    for _ in 0..900 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let st = *task.status.read();
        let d = task.done.load(std::sync::atomic::Ordering::Relaxed);
        if d != last {
            print!("\r进度 {:.1}%  {}/{} 速度 {}/s        ",
                d as f64 / size as f64 * 100.0, d, size, task.speed.load(std::sync::atomic::Ordering::Relaxed));
            use std::io::Write;
            let _ = std::io::stdout().flush();
            last = d;
        }
        match st {
            TaskStatus::Done => { done = true; break }
            TaskStatus::Failed => anyhow::bail!("下载失败：{}", task.error.read()),
            _ => {}
        }
    }
    println!();
    if !done {
        anyhow::bail!("下载超时");
    }

    let path = task.dest_path.clone();
    let meta = std::fs::metadata(&path)?;
    println!("落盘路径：{}", path.display());
    println!("文件大小：{} 字节（期望 {}）", meta.len(), size);
    if meta.len() != size as u64 {
        anyhow::bail!("大小不一致，下载可能损坏");
    }
    println!("✅ 真实账号下载到 NAS 验证通过");
    Ok(())
}
