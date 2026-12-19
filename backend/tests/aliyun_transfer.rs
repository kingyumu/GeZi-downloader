// 阿里转存链路的 mock 集成测试（无需真实账号）
// 覆盖：设备会话签名、建目录、批量转存、轮询、取自有直链、清理。
// SPDX-License-Identifier: AGPL-3.0-or-later
use gezi_backend::pan::{Credential, FileEntry, PanKind, ShareRef};
use gezi_backend::providers::aliyun::AliyunClient;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Default)]
struct State {
    copied: AtomicBool,
    trash_calls: AtomicUsize,
    session_calls: AtomicUsize,
    saw_device_headers: AtomicBool,
}

async fn mock_server() -> (String, Arc<State>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(State::default());
    let st = state.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { continue };
            let st = st.clone();
            tokio::spawn(async move {
                // 读到 header 结束
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let n = sock.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 { return; }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..pos]).to_string();
                        let clen = head.lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        while buf.len() < pos + 4 + clen {
                            let n = sock.read(&mut tmp).await.unwrap_or(0);
                            if n == 0 { break; }
                            buf.extend_from_slice(&tmp[..n]);
                        }
                        let head_lower = head.to_ascii_lowercase();
                        if head_lower.contains("x-device-id") && head_lower.contains("x-signature") {
                            st.saw_device_headers.store(true, Ordering::SeqCst);
                        }
                        let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                        let body = if clen > 0 { buf[pos + 4..(pos + 4 + clen).min(buf.len())].to_vec() } else { vec![] };
                        let (status, json) = route(&path, &body, &st);
                        let payload = json.as_bytes();
                        let resp = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            payload.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                        let _ = sock.write_all(payload).await;
                        let _ = sock.shutdown().await;
                        return;
                    }
                }
            });
        }
    });
    (format!("http://{addr}"), state)
}

fn route(path: &str, _body: &[u8], st: &State) -> (u16, String) {
    match path {
        "/v2/user/get" => (200, r#"{"user_id":"u1","default_drive_id":"d1","nick_name":"阿里测试"}"#.into()),
        "/users/v1/users/device/create_session" => {
            st.session_calls.fetch_add(1, Ordering::SeqCst);
            (200, r#"{"result":true}"#.into())
        }
        "/v2/file/get_share_link_download_url" => {
            (403, r#"{"message":"免转存不可用"}"#.into())
        }
        "/adrive/v3/file/list" => {
            if st.copied.load(Ordering::SeqCst) {
                (200, r#"{"items":[{"file_id":"copied-1","name":"movie.mp4","type":"file","size":10}]}"#.into())
            } else {
                // 根目录只返回 GeZi 目录；子目录返回空
                (200, r#"{"items":[{"file_id":"folder-gezi","name":"GeZi","type":"folder"}]}"#.into())
            }
        }
        "/adrive/v2/file/createWithFolders" => (200, r#"{"file_id":"folder-task"}"#.into()),
        "/adrive/v4/batch" => {
            st.copied.store(true, Ordering::SeqCst);
            (200, r#"{"responses":[{"status":200,"body":{"file_id":"copied-1"}}]}"#.into())
        }
        "/v2/file/get_download_url" => {
            (200, r#"{"url":"http://127.0.0.1:9/file.bin"}"#.into())
        }
        "/v2/recyclebin/trash" => {
            st.trash_calls.fetch_add(1, Ordering::SeqCst);
            (200, "{}".into())
        }
        _ => (404, r#"{"message":"not found"}"#.into()),
    }
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn aliyun_transfer_falls_back_and_cleans_up() {
    let (base, state) = mock_server().await;
    // SAFETY: 测试二进制里只有这一个用例，设置环境变量不会与其他用例竞争
    unsafe {
        std::env::set_var("GEZI_ALIYUN_API_BASE", &base);
    }

    let cred = Credential {
        access_token: "at".into(),
        refresh_token: "rt".into(),
        expires_at: chrono::Utc::now().timestamp() + 3600,
        user_id: "u1".into(),
        drive_id: "d1".into(),
        ..Default::default()
    };
    let mut client = AliyunClient::new(reqwest::Client::new(), cred, true)
        .await
        .expect("client");
    let mut share = ShareRef::new(PanKind::Aliyun, "share-1".into(), String::new());
    share.share_token = "st".into();

    let entry = FileEntry {
        fid: "fid-1".into(),
        name: "movie.mp4".into(),
        size: 10,
        is_dir: false,
        token: String::new(),
        updated_at: 0,
    };
    let links = client
        .download_links(&mut share, &[entry])
        .await
        .expect("转存应成功");
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].stored_folder, "folder-task");
    assert_eq!(links[0].url, "http://127.0.0.1:9/file.bin");
    assert_eq!(state.session_calls.load(Ordering::SeqCst), 1);
    assert!(state.saw_device_headers.load(Ordering::SeqCst), "设备签名头没有发出去");
    // 设备私钥/签名应回填到 cred，供上层持久化
    assert!(!client.cred.device_private_key.is_empty());
    assert_eq!(client.cred.device_signature.len(), 130);

    client.cleanup_folder("folder-task").await.expect("清理应成功");
    assert_eq!(state.trash_calls.load(Ordering::SeqCst), 1);
}
