pub mod catalog;
pub mod config;
pub mod crypto;
pub mod db;
pub mod healthcheck;
pub mod rate_limit;
pub mod service;
pub mod validation;
pub mod web;

use std::sync::Arc;

use axum::Router;
use sqlx::PgPool;

use crate::catalog::PublishedCatalog;
use crate::config::ServerConfig;
use crate::crypto::CryptoService;
use crate::rate_limit::RateLimiter;
use crate::service::AuthService;
use crate::web::AppState;

pub fn build_app(pool: PgPool, config: &ServerConfig) -> Result<Router, String> {
    let crypto = Arc::new(
        CryptoService::new(&config.crypto)
            .map_err(|err| format!("falha ao inicializar serviço criptográfico: {err}"))?,
    );
    let catalog = Arc::new(PublishedCatalog::embedded()?);
    let rate_limiter = Arc::new(RateLimiter::new(config.rate_limits.clone()));
    let auth = AuthService::new(
        pool,
        crypto,
        rate_limiter,
        config.session_ttl,
        config.device_link_request_ttl,
        config.device_link_code_ttl,
        config.public_base_url.clone(),
    );

    let state = AppState {
        auth,
        git_sha: Arc::from(config.git_sha.as_str()),
        cookie_secure: config.cookie_secure,
        trust_proxy: config.trust_proxy,
        expected_origin: config.expected_origin().map(Arc::from),
        catalog,
    };

    Ok(web::build_router(state))
}
