use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{COOKIE, SET_COOKIE};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use sqlx::postgres::PgConnectOptions;
use sqlx::PgPool;
use tokio::net::TcpListener;
use tokio::sync::Barrier;
use uuid::Uuid;

use idle_hub_server::build_app;
use idle_hub_server::config::{CryptoConfig, RateLimitConfig, ServerConfig};
use idle_hub_server::db;

struct TestApp {
    base_url: String,
    pool: PgPool,
    admin_url: String,
    db_name: String,
    server_handle: tokio::task::JoinHandle<()>,
}

impl TestApp {
    async fn start(
        rate_limits: RateLimitConfig,
        cookie_secure: bool,
        trust_proxy: bool,
    ) -> Option<Self> {
        let base_db_url = std::env::var("TEST_DATABASE_URL")
            .or_else(|_| std::env::var("DATABASE_URL"))
            .ok()
            .filter(|v| !v.trim().is_empty());

        let Some(base_db_url) = base_db_url else {
            if std::env::var("CI_REQUIRE_POSTGRES")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false)
            {
                panic!("CI_REQUIRE_POSTGRES está ativo, mas TEST_DATABASE_URL/DATABASE_URL não foi definido");
            }
            eprintln!(
                "Aviso: pulando teste de integração PostgreSQL (defina TEST_DATABASE_URL ou DATABASE_URL para executar)."
            );
            return None;
        };

        let db_name = format!("idle_hub_test_{}", Uuid::new_v4().simple());
        let admin_pool = PgPool::connect(&base_db_url)
            .await
            .expect("falha ao conectar no PostgreSQL de teste (verifique TEST_DATABASE_URL)");

        sqlx::query(&format!(r#"CREATE DATABASE "{db_name}""#))
            .execute(&admin_pool)
            .await
            .expect("falha ao criar banco isolado de teste");
        admin_pool.close().await;

        let connect_opts: PgConnectOptions = base_db_url
            .parse()
            .expect("DATABASE_URL inválida para parsing");
        let test_opts = connect_opts.database(&db_name);

        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(25)
            .acquire_timeout(Duration::from_secs(5))
            .connect_with(test_opts)
            .await
            .expect("falha ao conectar no banco isolado de teste");

        db::run_migrations(&pool)
            .await
            .expect("falha ao executar migrations no banco isolado de teste");

        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("falha ao abrir porta efêmera");
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");

        let config = ServerConfig {
            database_url: base_db_url.clone(),
            bind_addr: addr,
            public_base_url: base_url.clone(),
            cookie_secure,
            trust_proxy,
            session_ttl: Duration::from_secs(3600),
            max_db_connections: 25,
            crypto: CryptoConfig {
                // Mantém Argon2id real com salt por registro; m_cost reduzido apenas para agilizar a suíte.
                argon2_m_cost_kib: 8_192,
                argon2_t_cost: 1,
                argon2_p_cost: 1,
            },
            rate_limits,
        };

        let app = build_app(pool.clone(), &config).expect("falha ao montar router de teste");
        let server_handle = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .expect("erro no servidor Axum de teste");
        });

        Some(Self {
            base_url,
            pool,
            admin_url: base_db_url,
            db_name,
            server_handle,
        })
    }

    async fn teardown(self) {
        self.server_handle.abort();
        self.pool.close().await;
        if let Ok(admin_pool) = PgPool::connect(&self.admin_url).await {
            let _ = sqlx::query(
                r#"
                SELECT pg_terminate_backend(pid)
                FROM pg_stat_activity
                WHERE datname = $1 AND pid <> pg_backend_pid()
                "#,
            )
            .bind(&self.db_name)
            .execute(&admin_pool)
            .await;
            let _ = sqlx::query(&format!(r#"DROP DATABASE IF EXISTS "{}""#, self.db_name))
                .execute(&admin_pool)
                .await;
            admin_pool.close().await;
        }
    }
}

fn no_redirect_client() -> Client {
    Client::builder()
        .cookie_store(true)
        .redirect(Policy::none())
        .build()
        .unwrap()
}

fn extract_input_value(html: &str, name: &str) -> String {
    let marker = format!(r#"name="{name}" value=""#);
    let start = html
        .find(&marker)
        .unwrap_or_else(|| panic!("campo '{name}' não encontrado no HTML"))
        + marker.len();
    let rest = &html[start..];
    let end = rest
        .find('"')
        .expect("fim do atributo value não encontrado");
    rest[..end].to_string()
}

fn extract_recovery_code_from_html(html: &str) -> String {
    let marker = r#"id="recovery-code-value" class="recovery-code">"#;
    let start = html
        .find(marker)
        .expect("bloco recovery-code-value não encontrado")
        + marker.len();
    let rest = &html[start..];
    let end = rest
        .find("</code>")
        .expect("fechamento </code> não encontrado");
    rest[..end].trim().to_string()
}

fn extract_cookie_pair(headers: &reqwest::header::HeaderMap, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    for val in headers.get_all(SET_COOKIE) {
        let Ok(raw) = val.to_str() else {
            continue;
        };
        if let Some(first_part) = raw.split(';').next() {
            if first_part.starts_with(&prefix) {
                return Some(first_part.to_string());
            }
        }
    }
    None
}

#[tokio::test]
async fn healthz_and_security_headers() {
    let Some(app) = TestApp::start(RateLimitConfig::default(), false, false).await else {
        return;
    };

    let client = no_redirect_client();
    let resp = client
        .get(format!("{}/healthz", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        resp.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    assert_eq!(resp.headers().get("x-frame-options").unwrap(), "DENY");
    assert_eq!(
        resp.headers().get("referrer-policy").unwrap(),
        "no-referrer"
    );
    assert!(resp
        .headers()
        .get("cache-control")
        .unwrap()
        .to_str()
        .unwrap()
        .contains("no-store"));
    let csp = resp
        .headers()
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(!csp.contains("unsafe-inline"));

    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["status"], "ok");
    assert_eq!(body["database"], "ok");
    assert_eq!(body["service"], "idle-hub-server");

    let css = client
        .get(format!("{}/assets/style.css", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(css.status(), StatusCode::OK);
    assert!(css
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .contains("text/css"));

    app.teardown().await;
}

#[tokio::test]
async fn html_register_login_session_account_and_logout_flow() {
    let Some(app) = TestApp::start(RateLimitConfig::default(), false, false).await else {
        return;
    };
    let client = no_redirect_client();

    // Raiz redireciona para /login sem sessão
    let root = client
        .get(format!("{}/", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(root.status(), StatusCode::SEE_OTHER);
    assert_eq!(root.headers().get("location").unwrap(), "/login");

    // GET /cadastro entrega formulário HTML e cookie CSRF
    let reg_page = client
        .get(format!("{}/cadastro", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(reg_page.status(), StatusCode::OK);
    let reg_html = reg_page.text().await.unwrap();
    let csrf = extract_input_value(&reg_html, "csrf_token");

    // Rejeita CSRF inválido
    let bad_csrf = client
        .post(format!("{}/cadastro", app.base_url))
        .form(&[
            ("csrf_token", "invalido"),
            ("email", "jogadora@example.com"),
            ("password", "cafe com leite quente"),
            ("password_confirm", "cafe com leite quente"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(bad_csrf.status(), StatusCode::FORBIDDEN);

    // Cadastro válido com frase NIST SP 800-63B (apenas minúsculas e espaços) e e-mail com maiúsculas/espaços
    let reg_resp = client
        .post(format!("{}/cadastro", app.base_url))
        .form(&[
            ("csrf_token", csrf.as_str()),
            ("email", "  Jogadora.Teste@Example.COM  "),
            ("password", "cafe com leite quente"),
            ("password_confirm", "cafe com leite quente"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg_resp.status(), StatusCode::CREATED);

    let set_cookie_header = reg_resp
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("idle_hub_session="))
        .expect("cookie de sessão ausente")
        .to_string();
    assert!(set_cookie_header.contains("HttpOnly"));
    assert!(set_cookie_header.contains("SameSite=Lax"));
    assert!(!set_cookie_header.contains("Secure"));
    let old_session_cookie = extract_cookie_pair(reg_resp.headers(), "idle_hub_session").unwrap();

    let success_html = reg_resp.text().await.unwrap();
    let recovery_code = extract_recovery_code_from_html(&success_html);
    assert_eq!(recovery_code.len(), 29);

    // Painel autenticado /conta mostra e-mail normalizado
    let conta = client
        .get(format!("{}/conta", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(conta.status(), StatusCode::OK);
    let conta_html = conta.text().await.unwrap();
    assert!(conta_html.contains("jogadora.teste@example.com"));
    let logout_csrf = extract_input_value(&conta_html, "csrf_token");

    // Logout revoga sessão no banco e limpa cookie
    let logout = client
        .post(format!("{}/logout", app.base_url))
        .form(&[("csrf_token", logout_csrf.as_str())])
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        logout.headers().get("location").unwrap(),
        "/login?logged_out=1"
    );

    // Reutilizar o cookie antigo manualmente após logout falha (redireciona para /login)
    let raw_client = Client::builder().redirect(Policy::none()).build().unwrap();
    let replay = raw_client
        .get(format!("{}/conta", app.base_url))
        .header(COOKIE, old_session_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(replay.status(), StatusCode::SEE_OTHER);
    assert_eq!(replay.headers().get("location").unwrap(), "/login");

    // Login novamente usando e-mail com outra capitalização
    let login_get = client
        .get(format!("{}/login", app.base_url))
        .send()
        .await
        .unwrap();
    let login_csrf = extract_input_value(&login_get.text().await.unwrap(), "csrf_token");

    let login_post = client
        .post(format!("{}/login", app.base_url))
        .form(&[
            ("csrf_token", login_csrf.as_str()),
            ("email", "JOGADORA.TESTE@EXAMPLE.COM"),
            ("password", "cafe com leite quente"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(login_post.status(), StatusCode::SEE_OTHER);
    assert_eq!(login_post.headers().get("location").unwrap(), "/conta");

    let conta_again = client
        .get(format!("{}/conta", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(conta_again.status(), StatusCode::OK);
    assert!(conta_again
        .text()
        .await
        .unwrap()
        .contains("jogadora.teste@example.com"));

    // Cadastro duplicado com o mesmo e-mail (via API) retorna 409 Conflict
    let dup = raw_client
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .json(&json!({
            "email": "jogadora.teste@example.com",
            "password": "outra senha longa valida"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(dup.status(), StatusCode::CONFLICT);

    app.teardown().await;
}

#[tokio::test]
async fn database_never_stores_plaintext_passwords_codes_or_session_tokens() {
    let Some(app) = TestApp::start(RateLimitConfig::default(), false, false).await else {
        return;
    };
    let client = no_redirect_client();
    let plaintext_password = "meu segredo unico de teste";

    let resp = client
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .json(&json!({
            "email": "HashCheck@Example.com",
            "password": plaintext_password
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let raw_cookie_pair = extract_cookie_pair(resp.headers(), "idle_hub_session").unwrap();
    let raw_session_token = raw_cookie_pair
        .strip_prefix("idle_hub_session=")
        .unwrap()
        .to_string();

    let body: Value = resp.json().await.unwrap();
    let recovery_code = body["recovery_code"].as_str().unwrap().to_string();
    let recovery_code_canonical = recovery_code.replace('-', "");

    let (stored_email, stored_password_hash): (String, String) =
        sqlx::query_as("SELECT email, password_hash FROM users")
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(stored_email, "hashcheck@example.com");
    assert!(stored_password_hash.starts_with("$argon2id$v=19$"));
    assert!(!stored_password_hash.contains(plaintext_password));

    let stored_code_hash: String = sqlx::query_scalar("SELECT code_hash FROM recovery_codes")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert!(stored_code_hash.starts_with("$argon2id$v=19$"));
    assert!(!stored_code_hash.contains(&recovery_code));
    assert!(!stored_code_hash.contains(&recovery_code_canonical));

    let stored_session_hash: String = sqlx::query_scalar("SELECT token_hash FROM web_sessions")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(stored_session_hash.len(), 64);
    assert_ne!(stored_session_hash, raw_session_token);
    assert!(!stored_session_hash.contains(&raw_session_token));

    // Verificação direta no PostgreSQL procurando qualquer ocorrência de texto puro
    let plaintext_hits: i64 = sqlx::query_scalar(
        r#"
        SELECT (
            (SELECT COUNT(*) FROM users WHERE password_hash LIKE '%' || $1 || '%' OR email LIKE '%' || $1 || '%')
            + (SELECT COUNT(*) FROM recovery_codes WHERE code_hash LIKE '%' || $2 || '%' OR code_hash LIKE '%' || $3 || '%')
            + (SELECT COUNT(*) FROM web_sessions WHERE token_hash LIKE '%' || $4 || '%')
        )::BIGINT
        "#,
    )
    .bind(plaintext_password)
    .bind(&recovery_code)
    .bind(&recovery_code_canonical)
    .bind(&raw_session_token)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(plaintext_hits, 0);

    app.teardown().await;
}

#[tokio::test]
async fn recovery_replaces_code_revokes_sessions_and_rejects_reuse() {
    let Some(app) = TestApp::start(RateLimitConfig::default(), false, false).await else {
        return;
    };

    let client1 = no_redirect_client();
    let client2 = no_redirect_client();
    let email = "recupera@example.com";
    let pass1 = "primeira frase secreta valida";
    let pass2 = "segunda frase secreta valida";
    let pass3 = "terceira frase secreta valida";

    // Cadastro cria sessão 1 e emite código 1
    let reg = client1
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .json(&json!({ "email": email, "password": pass1 }))
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::CREATED);
    let code1 = reg.json::<Value>().await.unwrap()["recovery_code"]
        .as_str()
        .unwrap()
        .to_string();

    // Segundo login cria sessão 2
    let login2 = client2
        .post(format!("{}/api/v1/auth/login", app.base_url))
        .json(&json!({ "email": email, "password": pass1 }))
        .send()
        .await
        .unwrap();
    assert_eq!(login2.status(), StatusCode::OK);

    // Ambas as sessões estão ativas
    let me1 = client1
        .get(format!("{}/api/v1/auth/me", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(me1.status(), StatusCode::OK);
    assert_eq!(me1.json::<Value>().await.unwrap()["active_sessions"], 2);

    // Tentativa com nova senha fraca retorna 400 e NÃO consome code1
    let weak = client1
        .post(format!("{}/api/v1/auth/recover", app.base_url))
        .json(&json!({
            "email": email,
            "recovery_code": code1,
            "new_password": "curta"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(weak.status(), StatusCode::BAD_REQUEST);

    // Recuperação válida com code1 (em minúsculas e sem hífens) troca senha, revoga 2 sessões e emite code2
    let rec1 = client1
        .post(format!("{}/api/v1/auth/recover", app.base_url))
        .json(&json!({
            "email": email,
            "recovery_code": code1.to_lowercase().replace('-', " "),
            "new_password": pass2
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(rec1.status(), StatusCode::OK);
    let rec1_body: Value = rec1.json().await.unwrap();
    assert_eq!(rec1_body["recovered"], true);
    assert_eq!(rec1_body["sessions_revoked"], 2);
    let code2 = rec1_body["recovery_code"].as_str().unwrap().to_string();
    assert_ne!(code1, code2);

    // Ambas as sessões antigas foram revogadas
    assert_eq!(
        client1
            .get(format!("{}/api/v1/auth/me", app.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client2
            .get(format!("{}/api/v1/auth/me", app.base_url))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    // Senha antiga falha e nova senha funciona
    assert_eq!(
        client1
            .post(format!("{}/api/v1/auth/login", app.base_url))
            .json(&json!({ "email": email, "password": pass1 }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        client1
            .post(format!("{}/api/v1/auth/login", app.base_url))
            .json(&json!({ "email": email, "password": pass2 }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // Reutilizar code1 é rejeitado com 401
    let reuse = client2
        .post(format!("{}/api/v1/auth/recover", app.base_url))
        .json(&json!({
            "email": email,
            "recovery_code": code1,
            "new_password": pass3
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reuse.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        reuse.json::<Value>().await.unwrap()["error"],
        "invalid_recovery_code"
    );

    // Código substituto code2 funciona e gera code3
    let rec2 = client2
        .post(format!("{}/api/v1/auth/recover", app.base_url))
        .json(&json!({
            "email": email,
            "recovery_code": code2,
            "new_password": pass3
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(rec2.status(), StatusCode::OK);
    let code3 = rec2.json::<Value>().await.unwrap()["recovery_code"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(code3, code2);
    assert_ne!(code3, code1);

    // Novo login com pass3 funciona
    assert_eq!(
        client2
            .post(format!("{}/api/v1/auth/login", app.base_url))
            .json(&json!({ "email": email, "password": pass3 }))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    app.teardown().await;
}

#[tokio::test]
async fn concurrent_recovery_attempts_allow_exactly_one_success() {
    // Limites altos neste teste para garantir que todas as 16 requisições concorrentes
    // cheguem simultaneamente ao PostgreSQL e testem a atomicidade SQL de fato.
    let high_limits = RateLimitConfig {
        window: Duration::from_secs(60),
        login_max_per_email: 100,
        login_max_per_ip: 200,
        recovery_max_per_email: 100,
        recovery_max_per_ip: 200,
        register_max_per_ip: 100,
    };
    let Some(app) = TestApp::start(high_limits, false, false).await else {
        return;
    };

    let client = no_redirect_client();
    let email = "concorrencia@example.com";
    let reg = client
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .json(&json!({
            "email": email,
            "password": "senha inicial de concorrencia"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::CREATED);
    let code1 = reg.json::<Value>().await.unwrap()["recovery_code"]
        .as_str()
        .unwrap()
        .to_string();

    let parallelism = 16usize;
    let barrier = Arc::new(Barrier::new(parallelism));
    let mut handles = Vec::with_capacity(parallelism);

    for idx in 0..parallelism {
        let barrier = Arc::clone(&barrier);
        let url = format!("{}/api/v1/auth/recover", app.base_url);
        let code = code1.clone();
        let candidate_password = format!("nova senha concorrente {idx:02}");
        handles.push(tokio::spawn(async move {
            let worker_client = Client::new();
            barrier.wait().await;
            let resp = worker_client
                .post(&url)
                .json(&json!({
                    "email": email,
                    "recovery_code": code,
                    "new_password": candidate_password
                }))
                .send()
                .await
                .unwrap();
            let status = resp.status();
            let body: Value = resp.json().await.unwrap();
            (status, candidate_password, body)
        }));
    }

    let mut successes = Vec::new();
    let mut unauthorized_count = 0usize;
    for handle in handles {
        let (status, password, body) = handle.await.unwrap();
        match status {
            StatusCode::OK => successes.push((password, body)),
            StatusCode::UNAUTHORIZED => {
                assert_eq!(body["error"], "invalid_recovery_code");
                unauthorized_count += 1;
            }
            other => panic!("status inesperado na corrida de recuperação: {other} ({body})"),
        }
    }

    assert_eq!(
        successes.len(),
        1,
        "exatamente uma requisição concorrente deve ter sucesso"
    );
    assert_eq!(unauthorized_count, parallelism - 1);

    // Conferência no PostgreSQL: exatamente 1 código usado e 1 código substituto ativo
    let (used_count, active_count): (i64, i64) = sqlx::query_as(
        r#"
        SELECT
            COUNT(*) FILTER (WHERE used_at IS NOT NULL)::BIGINT,
            COUNT(*) FILTER (WHERE used_at IS NULL AND revoked_at IS NULL)::BIGINT
        FROM recovery_codes
        "#,
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(used_count, 1);
    assert_eq!(active_count, 1);

    // Apenas a senha vencedora faz login e o código substituto dela funciona
    let (winning_password, winning_body) = &successes[0];
    let winning_code = winning_body["recovery_code"].as_str().unwrap();

    let login_ok = client
        .post(format!("{}/api/v1/auth/login", app.base_url))
        .json(&json!({
            "email": email,
            "password": winning_password
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(login_ok.status(), StatusCode::OK);

    let follow_up_recover = client
        .post(format!("{}/api/v1/auth/recover", app.base_url))
        .json(&json!({
            "email": email,
            "recovery_code": winning_code,
            "new_password": "senha final apos concorrencia"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(follow_up_recover.status(), StatusCode::OK);

    app.teardown().await;
}

#[tokio::test]
async fn rate_limiting_on_login_and_recovery_returns_429() {
    let tight_limits = RateLimitConfig {
        window: Duration::from_secs(60),
        login_max_per_email: 3,
        login_max_per_ip: 5,
        recovery_max_per_email: 2,
        recovery_max_per_ip: 4,
        register_max_per_ip: 10,
    };
    let Some(app) = TestApp::start(tight_limits, false, true).await else {
        return;
    };

    let client = no_redirect_client();
    let email = "ratelimit@example.com";

    let reg = client
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .header("x-forwarded-for", "198.51.100.1")
        .json(&json!({
            "email": email,
            "password": "senha correta bem longa"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::CREATED);

    // 1) Rate limit de login por e-mail (mesmo variando IP)
    for idx in 1..=3 {
        let resp = client
            .post(format!("{}/api/v1/auth/login", app.base_url))
            .header("x-forwarded-for", format!("198.51.100.{idx}"))
            .json(&json!({
                "email": email,
                "password": "senha incorreta qualquer"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    let login_email_429 = client
        .post(format!("{}/api/v1/auth/login", app.base_url))
        .header("x-forwarded-for", "198.51.100.99")
        .json(&json!({
            "email": email,
            "password": "senha correta bem longa"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(login_email_429.status(), StatusCode::TOO_MANY_REQUESTS);
    let retry_after: u64 = login_email_429
        .headers()
        .get("retry-after")
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&retry_after));
    let body: Value = login_email_429.json().await.unwrap();
    assert_eq!(body["error"], "rate_limited");
    assert!(body["message"].as_str().unwrap().contains("Aguarde"));

    // 2) Rate limit de login por IP (variando e-mails)
    for idx in 1..=5 {
        let resp = client
            .post(format!("{}/api/v1/auth/login", app.base_url))
            .header("x-forwarded-for", "203.0.113.50")
            .json(&json!({
                "email": format!("outro{idx}@example.com"),
                "password": "senha incorreta qualquer"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    let login_ip_429 = client
        .post(format!("{}/api/v1/auth/login", app.base_url))
        .header("x-forwarded-for", "203.0.113.50")
        .json(&json!({
            "email": "outro99@example.com",
            "password": "senha incorreta qualquer"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(login_ip_429.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(login_ip_429.headers().contains_key("retry-after"));

    // 3) Rate limit de recuperação por e-mail (JSON e HTML)
    for idx in 1..=2 {
        let resp = client
            .post(format!("{}/api/v1/auth/recover", app.base_url))
            .header("x-forwarded-for", format!("192.0.2.{idx}"))
            .json(&json!({
                "email": email,
                "recovery_code": "0000-0000-0000-0000-0000-0000",
                "new_password": "outra senha longa valida"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    let rec_email_429 = client
        .post(format!("{}/api/v1/auth/recover", app.base_url))
        .header("x-forwarded-for", "192.0.2.99")
        .json(&json!({
            "email": email,
            "recovery_code": "0000-0000-0000-0000-0000-0000",
            "new_password": "outra senha longa valida"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(rec_email_429.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(rec_email_429.headers().contains_key("retry-after"));

    // Também verifica resposta HTML 429 na página /recuperar
    let rec_page = client
        .get(format!("{}/recuperar", app.base_url))
        .header("x-forwarded-for", "192.0.2.88")
        .send()
        .await
        .unwrap();
    let rec_csrf = extract_input_value(&rec_page.text().await.unwrap(), "csrf_token");
    let rec_html_429 = client
        .post(format!("{}/recuperar", app.base_url))
        .header("x-forwarded-for", "192.0.2.88")
        .form(&[
            ("csrf_token", rec_csrf.as_str()),
            ("email", email),
            ("recovery_code", "0000-0000-0000-0000-0000-0000"),
            ("new_password", "outra senha longa valida"),
            ("new_password_confirm", "outra senha longa valida"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(rec_html_429.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(rec_html_429.headers().contains_key("retry-after"));
    assert!(rec_html_429
        .text()
        .await
        .unwrap()
        .contains("Muitas tentativas"));

    // 4) Rate limit de recuperação por IP
    for idx in 1..=4 {
        let resp = client
            .post(format!("{}/api/v1/auth/recover", app.base_url))
            .header("x-forwarded-for", "203.0.113.77")
            .json(&json!({
                "email": format!("rec{idx}@example.com"),
                "recovery_code": "0000-0000-0000-0000-0000-0000",
                "new_password": "outra senha longa valida"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    let rec_ip_429 = client
        .post(format!("{}/api/v1/auth/recover", app.base_url))
        .header("x-forwarded-for", "203.0.113.77")
        .json(&json!({
            "email": "rec99@example.com",
            "recovery_code": "0000-0000-0000-0000-0000-0000",
            "new_password": "outra senha longa valida"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(rec_ip_429.status(), StatusCode::TOO_MANY_REQUESTS);

    app.teardown().await;
}

#[tokio::test]
async fn html_recovery_page_and_secure_cookie_flag() {
    let Some(app) = TestApp::start(RateLimitConfig::default(), true, false).await else {
        return;
    };

    let raw_client = Client::builder().redirect(Policy::none()).build().unwrap();

    // Verifica que cookie_secure = true adiciona atributo Secure no Set-Cookie
    let reg = raw_client
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .json(&json!({
            "email": "secureflag@example.com",
            "password": "senha segura com espacos"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::CREATED);
    let set_cookie = reg
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("idle_hub_session="))
        .unwrap()
        .to_string();
    assert!(set_cookie.contains("Secure"));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));

    let code1 = reg.json::<Value>().await.unwrap()["recovery_code"]
        .as_str()
        .unwrap()
        .to_string();

    // Executa recuperação pela página HTML /recuperar enviando cookie CSRF explicitamente
    // (cookie_store do reqwest não reenvia cookies Secure em http:// loopback).
    let rec_get = raw_client
        .get(format!("{}/recuperar", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(rec_get.status(), StatusCode::OK);
    let csrf_cookie = extract_cookie_pair(rec_get.headers(), "idle_hub_csrf").unwrap();
    let rec_csrf = extract_input_value(&rec_get.text().await.unwrap(), "csrf_token");

    let rec_post = raw_client
        .post(format!("{}/recuperar", app.base_url))
        .header(COOKIE, &csrf_cookie)
        .form(&[
            ("csrf_token", rec_csrf.as_str()),
            ("email", "secureflag@example.com"),
            ("recovery_code", code1.as_str()),
            ("new_password", "nova senha via formulario html"),
            ("new_password_confirm", "nova senha via formulario html"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(rec_post.status(), StatusCode::OK);
    let rec_html = rec_post.text().await.unwrap();
    let code2 = extract_recovery_code_from_html(&rec_html);
    assert_eq!(code2.len(), 29);
    assert_ne!(code1, code2);

    // Nova senha funciona no login
    let login = raw_client
        .post(format!("{}/api/v1/auth/login", app.base_url))
        .json(&json!({
            "email": "secureflag@example.com",
            "password": "nova senha via formulario html"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), StatusCode::OK);

    app.teardown().await;
}

#[tokio::test]
async fn expired_session_rejected_and_concurrent_duplicate_register_safe() {
    let high_limits = RateLimitConfig {
        window: Duration::from_secs(60),
        login_max_per_email: 50,
        login_max_per_ip: 50,
        recovery_max_per_email: 50,
        recovery_max_per_ip: 50,
        register_max_per_ip: 50,
    };
    let Some(app) = TestApp::start(high_limits, false, false).await else {
        return;
    };

    // 1) Corrida de cadastro com o mesmo e-mail (variações de caixa) -> 1 sucesso (201) e 7 conflitos (409)
    let parallelism = 8usize;
    let barrier = Arc::new(Barrier::new(parallelism));
    let mut handles = Vec::with_capacity(parallelism);

    for idx in 0..parallelism {
        let barrier = Arc::clone(&barrier);
        let url = format!("{}/api/v1/auth/register", app.base_url);
        let email = if idx % 2 == 0 {
            "duplicado.corrida@example.com"
        } else {
            "DUPLICADO.CORRIDA@EXAMPLE.COM"
        };
        handles.push(tokio::spawn(async move {
            let client = no_redirect_client();
            barrier.wait().await;
            let resp = client
                .post(&url)
                .json(&json!({
                    "email": email,
                    "password": "pão de queijo quentinho"
                }))
                .send()
                .await
                .unwrap();
            let status = resp.status();
            let cookie = extract_cookie_pair(resp.headers(), "idle_hub_session");
            (status, cookie)
        }));
    }

    let mut created_cookies = Vec::new();
    let mut conflict_count = 0usize;
    for handle in handles {
        let (status, cookie) = handle.await.unwrap();
        match status {
            StatusCode::CREATED => created_cookies.push(cookie.expect("cookie de sessão")),
            StatusCode::CONFLICT => conflict_count += 1,
            other => panic!("status inesperado na corrida de cadastro: {other}"),
        }
    }
    assert_eq!(created_cookies.len(), 1);
    assert_eq!(conflict_count, parallelism - 1);

    // 2) Expiração de sessão: após expires_at no passado, /api/v1/auth/me retorna 401 e /conta redireciona para /login
    let session_cookie = &created_cookies[0];
    let raw_client = Client::builder().redirect(Policy::none()).build().unwrap();

    let me_before = raw_client
        .get(format!("{}/api/v1/auth/me", app.base_url))
        .header(COOKIE, session_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(me_before.status(), StatusCode::OK);

    sqlx::query("UPDATE web_sessions SET expires_at = NOW() - INTERVAL '5 minutes'")
        .execute(&app.pool)
        .await
        .unwrap();

    let me_after = raw_client
        .get(format!("{}/api/v1/auth/me", app.base_url))
        .header(COOKIE, session_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(me_after.status(), StatusCode::UNAUTHORIZED);

    let conta_after = raw_client
        .get(format!("{}/conta", app.base_url))
        .header(COOKIE, session_cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(conta_after.status(), StatusCode::SEE_OTHER);
    assert_eq!(conta_after.headers().get("location").unwrap(), "/login");

    app.teardown().await;
}
