// GeZi for fnOS —— 应用状态
// SPDX-License-Identifier: AGPL-3.0-or-later
use crate::config::Config;
use crate::crypto::Cipher;
use crate::db::Db;
use crate::engine::Engine;
use crate::pan::ShareRef;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use dashmap::DashMap;
use std::sync::Arc;
use std::time::Duration;

pub struct CachedShare {
    pub uid: i64,
    pub share: ShareRef,
    pub created_at: std::time::Instant,
}

pub struct AppState {
    pub cfg: Arc<Config>,
    pub db: Arc<Db>,
    pub cipher: Arc<Cipher>,
    pub engine: Arc<Engine>,
    pub http: reqwest::Client,
    pub shares: DashMap<String, CachedShare>,
    pub version: &'static str,
}

impl AppState {
    pub fn prune_shares(&self) {
        let now = std::time::Instant::now();
        self.shares
            .retain(|_, v| now.duration_since(v.created_at) < Duration::from_secs(3600));
    }
}

/// 飞牛网关注入的用户身份。直连调试时退化为 uid 0（本机管理员）。
#[derive(Debug, Clone)]
pub struct User {
    pub uid: i64,
    pub name: String,
    pub is_admin: bool,
}

impl FromRequestParts<Arc<AppState>> for User {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        _state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let uid = parts
            .headers
            .get("x-trim-userid")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(0);
        let name = parts
            .headers
            .get("x-trim-username")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let is_admin = parts
            .headers
            .get("x-trim-isadmin")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.eq_ignore_ascii_case("true") || v == "1")
            .unwrap_or(uid == 0);
        Ok(User {
            uid,
            name,
            is_admin,
        })
    }
}
