// 只取一条真实直链并打印（开发期排查用）
// SPDX-License-Identifier: AGPL-3.0-or-later
use serde_json::{json, Value};
use std::time::Duration;

const API: &str = "https://drive-pc.quark.cn";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) quark-cloud-drive/3.14.2 Chrome/112.0.5615.165 Electron/24.1.3.8 Safari/537.36 Channel/pckk_other_ch";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cookie = std::env::var("GEZI_COOKIE")?;
    let c = reqwest::Client::builder().http1_only().build()?;
    let get = |url: &str| {
        c.get(url)
            .header("User-Agent", UA)
            .header("Accept", "application/json, text/plain, */*")
            .header("Referer", "https://pan.quark.cn/")
            .header("Origin", "https://pan.quark.cn")
            .header("Cookie", &cookie)
            .timeout(Duration::from_secs(30))
    };
    let v: Value = get(&format!("{API}/1/clouddrive/file/sort?pr=ucpro&fr=pc&pdir_fid=0&_page=1&_size=100&_fetch_total=1"))
        .send().await?.json().await?;
    let list = v["data"]["list"].as_array().cloned().unwrap_or_default();
    let target = list.iter().find(|x| !x["dir"].as_bool().unwrap_or(false)).ok_or_else(|| anyhow::anyhow!("没有文件"))?;
    let fid = target["fid"].as_str().unwrap();
    println!("file: {} {}", target["file_name"], target["size"]);
    let resp = c.post(format!("{API}/1/clouddrive/file/download?pr=ucpro&fr=pc&uc_param_str="))
        .header("User-Agent", UA)
        .header("Accept", "application/json, text/plain, */*")
        .header("Referer", "https://pan.quark.cn/")
        .header("Origin", "https://pan.quark.cn")
        .header("Cookie", &cookie)
        .json(&json!({ "fids": [fid] }))
        .timeout(Duration::from_secs(30))
        .send().await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        anyhow::bail!("{status}: {text}");
    }
    let v: Value = serde_json::from_str(&text)?;
    println!("URL={}", v["data"][0]["download_url"].as_str().unwrap_or(""));
    Ok(())
}
