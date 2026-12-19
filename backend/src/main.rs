// GeZi for fnOS —— 服务入口
// SPDX-License-Identifier: AGPL-3.0-or-later
use gezi_backend::{config, crypto, db, engine, routes, state};

use axum::Router;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::routing::get;
use state::AppState;
use std::path::PathBuf;
use std::sync::Arc;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::trace::TraceLayer;

fn build_app(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin([
            "http://127.0.0.1:5173".parse::<HeaderValue>().unwrap(),
            "http://localhost:5173".parse::<HeaderValue>().unwrap(),
        ])
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([
            header::CONTENT_TYPE,
            header::ACCEPT,
            header::RANGE,
            header::COOKIE,
            header::HeaderName::from_static("x-trim-userid"),
            header::HeaderName::from_static("x-trim-isadmin"),
            header::HeaderName::from_static("x-trim-username"),
        ])
        .allow_credentials(true);

    let api = routes::api_router();
    let prefix = state.cfg.gateway_prefix.clone();

    let mut app = Router::new()
        .nest("/api", api.clone())
        .route("/healthz", get(|| async { "ok" }));

    if !prefix.is_empty() {
        app = app
            .nest(&format!("{prefix}/api"), api)
            .route(&format!("{prefix}/healthz"), get(|| async { "ok" }));
    }

    if let Some(dir) = &state.cfg.static_dir {
        let index = dir.join("index.html");
        let www = ServeDir::new(dir.clone()).not_found_service(ServeFile::new(index));
        if !prefix.is_empty() {
            app = app.nest_service(&prefix, www.clone());
        }
        app = app.fallback_service(www);
    } else {
        app = app.fallback(|| async {
            (
                StatusCode::NOT_FOUND,
                "前端未构建：请执行 `npm run build` 或设置 STATIC_DIR",
            )
        });
    }

    app.layer(cors)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cfg = Arc::new(config::Config::from_env()?);
    let db = Arc::new(db::Db::open(&cfg.etc_dir.join("gezi.db"))?);
    let cipher = Arc::new(crypto::Cipher::new(&cfg.etc_dir)?);
    let http = reqwest::Client::builder()
        .pool_max_idle_per_host(64)
        .tcp_nodelay(true)
        .user_agent(cfg_gateway_ua())
        .build()?;
    let engine = Arc::new(engine::Engine::new(
        cfg.clone(),
        db.clone(),
        http.clone(),
        cipher.clone(),
        256,
    ));

    let restored = engine.restore();
    if restored > 0 {
        tracing::info!("恢复了 {restored} 个未完成任务（已暂停，等待用户继续）");
    }

    let state = Arc::new(AppState {
        cfg: cfg.clone(),
        db,
        cipher,
        engine,
        http,
        shares: dashmap::DashMap::new(),
        version: env!("CARGO_PKG_VERSION"),
    });

    let app = build_app(state);

    if let Ok(socket_path) = std::env::var("SOCKET_PATH") {
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            let path = PathBuf::from(&socket_path);
            if path.exists() {
                if let Ok(meta) = std::fs::metadata(&path) {
                    if meta.file_type().is_socket() || meta.is_file() {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            tracing::info!(
                "GeZi 后端监听 Unix Socket {}（网关 {}）",
                socket_path,
                cfg.gateway_prefix
            );
            let listener = tokio::net::UnixListener::bind(&path)?;
            axum::serve(listener, app).await?;
            return Ok(());
        }
        #[cfg(not(unix))]
        anyhow::bail!("SOCKET_PATH 仅支持 Unix");
    }

    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], cfg.port));
    tracing::info!("GeZi 后端监听 http://{addr}（网关 {}）", cfg.gateway_prefix);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

fn cfg_gateway_ua() -> String {
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) quark-cloud-drive/3.14.2 Chrome/112.0.5615.165 Electron/24.1.3.8 Safari/537.36 Channel/pckk_other_ch".to_string()
}
