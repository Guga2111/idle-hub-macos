use std::net::SocketAddr;
use std::process::ExitCode;

use tokio::net::TcpListener;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use idle_hub_server::config::ServerConfig;
use idle_hub_server::{build_app, db};

#[tokio::main]
async fn main() -> ExitCode {
    init_tracing();

    let config = match ServerConfig::from_env() {
        Ok(cfg) => cfg,
        Err(err) => {
            error!("configuração inválida: {err}");
            eprintln!("Erro de configuração: {err}");
            return ExitCode::from(2);
        }
    };

    let pool = match db::create_pool(&config.database_url, config.max_db_connections).await {
        Ok(pool) => pool,
        Err(err) => {
            error!("falha ao conectar ao PostgreSQL: {err}");
            eprintln!("Erro ao conectar ao PostgreSQL: {err}");
            return ExitCode::FAILURE;
        }
    };

    if let Err(err) = db::run_migrations(&pool).await {
        error!("falha ao executar migrations SQL: {err}");
        eprintln!("Erro ao executar migrations SQL: {err}");
        return ExitCode::FAILURE;
    }

    let app = match build_app(pool, &config) {
        Ok(app) => app,
        Err(err) => {
            error!("{err}");
            eprintln!("Erro ao inicializar servidor: {err}");
            return ExitCode::FAILURE;
        }
    };

    let listener = match TcpListener::bind(config.bind_addr).await {
        Ok(listener) => listener,
        Err(err) => {
            error!("falha ao escutar em {}: {err}", config.bind_addr);
            eprintln!("Erro ao abrir porta {}: {err}", config.bind_addr);
            return ExitCode::FAILURE;
        }
    };

    let local_addr = listener.local_addr().unwrap_or(config.bind_addr);
    info!(
        bind_addr = %local_addr,
        public_base_url = %config.public_base_url,
        cookie_secure = config.cookie_secure,
        trust_proxy = config.trust_proxy,
        "Idle Hub server iniciado"
    );

    if let Err(err) = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    {
        error!("erro ao encerrar servidor HTTP: {err}");
        return ExitCode::FAILURE;
    }

    info!("Idle Hub server encerrado com sucesso");
    ExitCode::SUCCESS
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("idle_hub_server=info,tower_http=info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
