// GeZi for fnOS —— 运行环境与路径
// SPDX-License-Identifier: AGPL-3.0-or-later
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub socket_path: Option<PathBuf>,
    pub port: u16,
    pub gateway_prefix: String,
    pub static_dir: Option<PathBuf>,
    /// 所有用户数据的根目录（飞牛上通常是 /vol1/@appshare/si.diyu.gezi）
    pub data_root: PathBuf,
    /// 密钥等私密文件目录
    pub etc_dir: PathBuf,
    /// 程序安装目录（只读模板、内置资源）
    pub app_dest: PathBuf,
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let app_dest = env_path("TRIM_APPDEST").unwrap_or_else(|| PathBuf::from("."));
        let pkg_var = env_path("TRIM_PKGVAR").unwrap_or_else(|| PathBuf::from("data"));

        // 数据目录：优先用飞牛分配的共享目录；没有就退回包内 var 目录
        let data_root = std::env::var("TRIM_DATA_SHARE_PATHS")
            .ok()
            .and_then(|v| v.split(':').find(|s| !s.is_empty()).map(PathBuf::from))
            .unwrap_or_else(|| pkg_var.join("data"));
        std::fs::create_dir_all(&data_root)?;

        let etc_dir = env_path("TRIM_PKGETC").unwrap_or_else(|| pkg_var.join("etc"));
        std::fs::create_dir_all(&etc_dir)?;

        let static_dir = env_path("STATIC_DIR").or_else(|| {
            let p = app_dest.join("www");
            if p.join("index.html").is_file() {
                Some(p)
            } else if PathBuf::from("../frontend/dist/index.html").is_file() {
                Some(PathBuf::from("../frontend/dist"))
            } else if PathBuf::from("frontend/dist/index.html").is_file() {
                Some(PathBuf::from("frontend/dist"))
            } else {
                None
            }
        });

        let gateway_prefix = std::env::var("GATEWAY_PREFIX")
            .unwrap_or_else(|_| "/app/si-diyu-gezi".into())
            .trim_end_matches('/')
            .to_string();

        Ok(Self {
            socket_path: env_path("SOCKET_PATH"),
            port: std::env::var("PORT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(8788),
            gateway_prefix,
            static_dir,
            data_root,
            etc_dir,
            app_dest,
        })
    }

    pub fn user_root(&self, uid: i64) -> PathBuf {
        self.data_root.join("users").join(uid.to_string())
    }

    pub fn user_downloads(&self, uid: i64) -> PathBuf {
        self.user_root(uid).join("downloads")
    }
}
