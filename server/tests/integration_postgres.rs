use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{AUTHORIZATION, COOKIE, SET_COOKIE};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode};
use serde_json::{json, Value};
use sqlx::postgres::PgConnectOptions;
use sqlx::PgPool;
use tokio::net::TcpListener;
use tokio::sync::Barrier;
use url::Url;
use uuid::Uuid;

use idle_hub_server::build_app;
use idle_hub_server::config::{CryptoConfig, RateLimitConfig, ServerConfig};
use idle_hub_server::crypto::compute_pkce_s256_challenge;
use idle_hub_server::{db, healthcheck};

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
            git_sha: "test-sha-0123456789abcdef0123456789abcdef".to_string(),
            cookie_secure,
            trust_proxy,
            session_ttl: Duration::from_secs(3600),
            device_link_request_ttl: Duration::from_secs(300),
            device_link_code_ttl: Duration::from_secs(120),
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
    rest[..end].replace("&amp;", "&")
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
        "same-origin"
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
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["git_sha"], "test-sha-0123456789abcdef0123456789abcdef");

    let addr_only = app
        .base_url
        .strip_prefix("http://")
        .expect("base_url de teste deve usar http://");
    let probe_addr = addr_only.to_string();
    let probe = tokio::task::spawn_blocking(move || {
        healthcheck::run_healthcheck(
            Some(&probe_addr),
            Some("test-sha-0123456789abcdef0123456789abcdef"),
        )
    })
    .await
    .unwrap()
    .expect("sonda --healthcheck deve confirmar /healthz e git_sha");
    assert_eq!(
        probe["git_sha"],
        "test-sha-0123456789abcdef0123456789abcdef"
    );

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
async fn catalog_is_public_json_and_revalidates_with_etag() {
    let Some(app) = TestApp::start(RateLimitConfig::default(), false, false).await else {
        return;
    };
    let client = no_redirect_client();
    let catalog_url = format!("{}/api/v1/catalog", app.base_url);

    // Sem cookie nem credencial: o catálogo é público.
    let resp = client.get(&catalog_url).send().await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let headers = resp.headers().clone();
    assert_eq!(headers.get("content-type").unwrap(), "application/json");
    assert_eq!(headers.get("cache-control").unwrap(), "public, max-age=300");
    assert!(headers.get("pragma").is_none());
    assert_eq!(headers.get("x-content-type-options").unwrap(), "nosniff");
    let etag = headers
        .get("etag")
        .expect("catálogo deve publicar ETag")
        .to_str()
        .unwrap()
        .to_string();
    assert!(etag.starts_with('"') && etag.ends_with('"') && etag.len() == 66);

    let body: Value = resp.json().await.unwrap();
    assert!(body["version"].as_str().is_some_and(|v| !v.is_empty()));
    let games = body["games"].as_array().expect("games deve ser lista");
    assert!(!games.is_empty());
    for game in games {
        let mut fields: Vec<&str> = game
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        fields.sort_unstable();
        assert_eq!(
            fields,
            [
                "category",
                "compatibility",
                "id",
                "name",
                "topidle_slug",
                "url"
            ]
        );
        assert!(game["url"].as_str().unwrap().starts_with("https://"));
        assert!(game["compatibility"]["status"].is_string());
    }
    let evolve = games
        .iter()
        .find(|g| g["id"] == "evolve-idle")
        .expect("Evolve Idle deve constar no catálogo inicial");
    assert_eq!(evolve["name"], "Evolve Idle");
    assert_eq!(evolve["url"], "https://pmotschmann.github.io/Evolve/");
    assert_eq!(evolve["compatibility"]["status"], "compativel");
    assert_eq!(evolve["compatibility"]["tested_at"], "2026-12-13");
    assert!(evolve["topidle_slug"].is_null());

    // Mesma versão publicada: 304 sem corpo, mantendo ETag e Cache-Control.
    for if_none_match in [etag.clone(), format!("W/{etag}"), format!("\"x\", {etag}")] {
        let not_modified = client
            .get(&catalog_url)
            .header("if-none-match", &if_none_match)
            .send()
            .await
            .unwrap();
        assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(not_modified.headers().get("etag").unwrap(), etag.as_str());
        assert_eq!(
            not_modified.headers().get("cache-control").unwrap(),
            "public, max-age=300"
        );
        assert!(not_modified.bytes().await.unwrap().is_empty());
    }

    // ETag de outra versão: corpo completo novamente.
    let changed = client
        .get(&catalog_url)
        .header("if-none-match", "\"versao-antiga\"")
        .send()
        .await
        .unwrap();
    assert_eq!(changed.status(), StatusCode::OK);
    assert_eq!(changed.headers().get("etag").unwrap(), etag.as_str());
    let changed_body: Value = changed.json().await.unwrap();
    assert_eq!(changed_body, body);

    // Somente leitura.
    let post = client.post(&catalog_url).send().await.unwrap();
    assert_eq!(post.status(), StatusCode::METHOD_NOT_ALLOWED);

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
        device_link_start_max_per_ip: 100,
        device_link_exchange_max_per_ip: 200,
        device_link_exchange_max_per_request: 100,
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
        device_link_start_max_per_ip: 10,
        device_link_exchange_max_per_ip: 10,
        device_link_exchange_max_per_request: 10,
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
        device_link_start_max_per_ip: 50,
        device_link_exchange_max_per_ip: 50,
        device_link_exchange_max_per_request: 50,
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

fn query_param(url_str: &str, key: &str) -> Option<String> {
    let parsed = Url::parse(url_str).ok()?;
    parsed
        .query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

async fn start_and_approve_device_link(
    app: &TestApp,
    browser_client: &Client,
    verifier: &str,
    state: &str,
    redirect_uri: &str,
    device_name: &str,
) -> (String, String) {
    let challenge = compute_pkce_s256_challenge(verifier);
    let start_resp = Client::new()
        .post(format!("{}/api/v1/device-links/start", app.base_url))
        .json(&json!({
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "state": state,
            "redirect_uri": redirect_uri,
            "device_name": device_name
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(start_resp.status(), StatusCode::CREATED);
    let start_body: Value = start_resp.json().await.unwrap();
    let request_id = start_body["request_id"].as_str().unwrap().to_string();
    let auth_url = start_body["authorization_url"]
        .as_str()
        .unwrap()
        .to_string();

    let page = browser_client.get(&auth_url).send().await.unwrap();
    assert_eq!(page.status(), StatusCode::OK);
    let html = page.text().await.unwrap();
    let csrf = extract_input_value(&html, "csrf_token");

    let approve = browser_client
        .post(format!("{}/vincular", app.base_url))
        .form(&[
            ("csrf_token", csrf.as_str()),
            ("request_id", request_id.as_str()),
            ("state", state),
            ("action", "approve"),
            ("device_name", device_name),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(approve.status(), StatusCode::SEE_OTHER);
    let location = approve
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(location.starts_with(redirect_uri));
    assert_eq!(query_param(&location, "state").as_deref(), Some(state));
    assert_eq!(
        query_param(&location, "request_id").as_deref(),
        Some(request_id.as_str())
    );
    let code = query_param(&location, "code").expect("código ausente no redirect de aprovação");
    (request_id, code)
}

#[tokio::test]
async fn device_link_full_browser_flow_register_approve_exchange_and_no_plaintext_in_db() {
    let Some(app) = TestApp::start(RateLimitConfig::default(), false, false).await else {
        return;
    };

    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = compute_pkce_s256_challenge(verifier);
    let state = "state_attempt_alpha_0123456789ABCDEF";
    let redirect_uri = "http://127.0.0.1:49210/callback";

    // 1) App inicia tentativa de vínculo com PKCE S256 e callback loopback
    let app_client = Client::new();
    let start_resp = app_client
        .post(format!("{}/api/v1/device-links/start", app.base_url))
        .json(&json!({
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "state": state,
            "redirect_uri": redirect_uri,
            "device_name": "MacBook Pro de Teste"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(start_resp.status(), StatusCode::CREATED);
    let start_body: Value = start_resp.json().await.unwrap();
    let request_id = start_body["request_id"].as_str().unwrap().to_string();
    let auth_url = start_body["authorization_url"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(auth_url.contains("/vincular?request_id="));

    // 2) Navegador sem sessão abre authorization_url -> redireciona para /login?next=...
    let browser = no_redirect_client();
    let unauth_link = browser.get(&auth_url).send().await.unwrap();
    assert_eq!(unauth_link.status(), StatusCode::SEE_OTHER);
    let login_location = unauth_link
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(login_location.starts_with("/login?next="));

    let login_page = browser
        .get(format!("{}{login_location}", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(login_page.status(), StatusCode::OK);
    let login_html = login_page.text().await.unwrap();
    let next_path = extract_input_value(&login_html, "next");
    assert!(next_path.starts_with("/vincular?request_id="));
    assert!(login_html.contains("/cadastro?next="));

    // 3) Usuário escolhe criar conta preservando `next`, vê código de recuperação e continua ao vínculo
    let reg_get = browser
        .get(format!(
            "{}/cadastro?next={}",
            app.base_url,
            url::form_urlencoded::byte_serialize(next_path.as_bytes()).collect::<String>()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(reg_get.status(), StatusCode::OK);
    let reg_csrf = extract_input_value(&reg_get.text().await.unwrap(), "csrf_token");

    let reg_post = browser
        .post(format!("{}/cadastro", app.base_url))
        .form(&[
            ("csrf_token", reg_csrf.as_str()),
            ("next", next_path.as_str()),
            ("email", "vinculo.novo@example.com"),
            ("password", "frase longa para vincular mac"),
            ("password_confirm", "frase longa para vincular mac"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(reg_post.status(), StatusCode::CREATED);
    let reg_success_html = reg_post.text().await.unwrap();
    let _recovery = extract_recovery_code_from_html(&reg_success_html);
    assert!(reg_success_html.contains("continuar vínculo do Mac"));

    // 4) Agora autenticado, /vincular exibe tela de aprovação com CSP permitindo loopback form-action
    let approve_page = browser.get(&auth_url).send().await.unwrap();
    assert_eq!(approve_page.status(), StatusCode::OK);
    let link_csp = approve_page
        .headers()
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(link_csp.contains("http://127.0.0.1:*"));
    assert!(!link_csp.contains("unsafe-inline"));
    let approve_html = approve_page.text().await.unwrap();
    assert!(approve_html.contains("MacBook Pro de Teste"));
    assert!(approve_html.contains("vinculo.novo@example.com"));
    let approve_csrf = extract_input_value(&approve_html, "csrf_token");

    // 5) Aprovação redireciona 303 para callback loopback com código de uso único e state
    let approve_post = browser
        .post(format!("{}/vincular", app.base_url))
        .form(&[
            ("csrf_token", approve_csrf.as_str()),
            ("request_id", request_id.as_str()),
            ("state", state),
            ("action", "approve"),
            ("device_name", "MacBook Pro do Escritório"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(approve_post.status(), StatusCode::SEE_OTHER);
    let callback_location = approve_post
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(callback_location.starts_with(redirect_uri));
    assert_eq!(
        query_param(&callback_location, "state").as_deref(),
        Some(state)
    );
    let raw_code = query_param(&callback_location, "code").unwrap();

    // 6) App troca código + PKCE verifier pela credencial do Mac
    let exchange = app_client
        .post(format!("{}/api/v1/device-links/exchange", app.base_url))
        .json(&json!({
            "request_id": request_id,
            "code": raw_code,
            "state": state,
            "code_verifier": verifier
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(exchange.status(), StatusCode::OK);
    let exchange_body: Value = exchange.json().await.unwrap();
    let device_token = exchange_body["device_token"].as_str().unwrap().to_string();
    assert!(device_token.starts_with("ihd_"));
    assert_eq!(
        exchange_body["device"]["device_name"],
        "MacBook Pro do Escritório"
    );
    assert_eq!(exchange_body["device"]["status"], "active");
    assert_eq!(exchange_body["user"]["email"], "vinculo.novo@example.com");

    // 7) GET /api/v1/devices/me confirma vínculo ativo
    let me = app_client
        .get(format!("{}/api/v1/devices/me", app.base_url))
        .header(AUTHORIZATION, format!("Bearer {device_token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(me.status(), StatusCode::OK);
    let me_body: Value = me.json().await.unwrap();
    assert_eq!(me_body["status"], "active");
    assert_eq!(me_body["user"]["email"], "vinculo.novo@example.com");

    // 8) Auditoria SQL: 0 segredos em texto puro (code, verifier, device_token) no PostgreSQL
    let plaintext_hits: i64 = sqlx::query_scalar(
        r#"
        SELECT (
            (SELECT COUNT(*) FROM device_link_requests
             WHERE auth_code_hash LIKE '%' || $1 || '%'
                OR code_challenge LIKE '%' || $2 || '%')
            + (SELECT COUNT(*) FROM linked_devices
               WHERE token_hash LIKE '%' || $3 || '%')
        )::BIGINT
        "#,
    )
    .bind(&raw_code)
    .bind(verifier)
    .bind(&device_token)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(plaintext_hits, 0);

    // 9) Página /conta exibe o Mac vinculado
    let conta = browser
        .get(format!("{}/conta", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(conta.status(), StatusCode::OK);
    let conta_html = conta.text().await.unwrap();
    assert!(conta_html.contains("MacBook Pro do Escritório"));
    assert!(conta_html.contains("Revogar vínculo"));

    app.teardown().await;
}

#[tokio::test]
async fn device_link_enforces_pkce_state_attempt_binding_single_use_and_denial() {
    let Some(app) = TestApp::start(RateLimitConfig::default(), false, false).await else {
        return;
    };

    let browser = no_redirect_client();
    let reg = browser
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .json(&json!({
            "email": "seguranca.pkce@example.com",
            "password": "senha segura de teste pkce"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::CREATED);

    let verifier_a = "verifier_attempt_A_0123456789abcdefghijklmnopqrstuvwxyz";
    let state_a = "state_attempt_A_0123456789ABCDEF";
    let (req_a, code_a) = start_and_approve_device_link(
        &app,
        &browser,
        verifier_a,
        state_a,
        "http://127.0.0.1:49221/callback",
        "Mac A",
    )
    .await;

    // Cria tentativa B para validar que o código da tentativa A não serve na tentativa B
    let verifier_b = "verifier_attempt_B_0123456789abcdefghijklmnopqrstuvwxyz";
    let state_b = "state_attempt_B_0123456789ABCDEF";
    let (req_b, _code_b) = start_and_approve_device_link(
        &app,
        &browser,
        verifier_b,
        state_b,
        "http://127.0.0.1:49222/callback",
        "Mac B",
    )
    .await;

    let app_client = Client::new();

    // Verifier PKCE incorreto -> 401
    let bad_pkce = app_client
        .post(format!("{}/api/v1/device-links/exchange", app.base_url))
        .json(&json!({
            "request_id": req_a,
            "code": code_a,
            "state": state_a,
            "code_verifier": verifier_b
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_pkce.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        bad_pkce.json::<Value>().await.unwrap()["error"],
        "invalid_device_link"
    );

    // State incorreto -> 401
    let bad_state = app_client
        .post(format!("{}/api/v1/device-links/exchange", app.base_url))
        .json(&json!({
            "request_id": req_a,
            "code": code_a,
            "state": state_b,
            "code_verifier": verifier_a
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_state.status(), StatusCode::UNAUTHORIZED);

    // Código da tentativa A usado na tentativa B -> 401
    let cross_attempt = app_client
        .post(format!("{}/api/v1/device-links/exchange", app.base_url))
        .json(&json!({
            "request_id": req_b,
            "code": code_a,
            "state": state_b,
            "code_verifier": verifier_b
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(cross_attempt.status(), StatusCode::UNAUTHORIZED);

    // Troca legítima da tentativa A funciona 1 única vez
    let ok = app_client
        .post(format!("{}/api/v1/device-links/exchange", app.base_url))
        .json(&json!({
            "request_id": req_a,
            "code": code_a,
            "state": state_a,
            "code_verifier": verifier_a
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), StatusCode::OK);

    // Reutilização do mesmo código A é rejeitada com 401 device_link_already_used
    let replay = app_client
        .post(format!("{}/api/v1/device-links/exchange", app.base_url))
        .json(&json!({
            "request_id": req_a,
            "code": code_a,
            "state": state_a,
            "code_verifier": verifier_a
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(replay.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        replay.json::<Value>().await.unwrap()["error"],
        "device_link_already_used"
    );

    // Recusa explícita pelo usuário no navegador
    let verifier_c = "verifier_attempt_C_0123456789abcdefghijklmnopqrstuvwxyz";
    let state_c = "state_attempt_C_0123456789ABCDEF";
    let start_c = app_client
        .post(format!("{}/api/v1/device-links/start", app.base_url))
        .json(&json!({
            "code_challenge": compute_pkce_s256_challenge(verifier_c),
            "code_challenge_method": "S256",
            "state": state_c,
            "redirect_uri": "http://127.0.0.1:49223/callback",
            "device_name": "Mac Recusado"
        }))
        .send()
        .await
        .unwrap();
    let start_c_body: Value = start_c.json().await.unwrap();
    let req_c = start_c_body["request_id"].as_str().unwrap();
    let auth_c = start_c_body["authorization_url"].as_str().unwrap();

    let page_c = browser.get(auth_c).send().await.unwrap();
    let csrf_c = extract_input_value(&page_c.text().await.unwrap(), "csrf_token");
    let deny = browser
        .post(format!("{}/vincular", app.base_url))
        .form(&[
            ("csrf_token", csrf_c.as_str()),
            ("request_id", req_c),
            ("state", state_c),
            ("action", "deny"),
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(deny.status(), StatusCode::SEE_OTHER);
    let deny_loc = deny.headers().get("location").unwrap().to_str().unwrap();
    assert_eq!(
        query_param(deny_loc, "error").as_deref(),
        Some("access_denied")
    );

    // Tentar aprovar novamente após recusa retorna 410 Gone
    let reapprove = browser.get(auth_c).send().await.unwrap();
    assert_eq!(reapprove.status(), StatusCode::GONE);

    app.teardown().await;
}

#[tokio::test]
async fn device_link_expiration_blocks_approval_and_exchange() {
    let Some(app) = TestApp::start(RateLimitConfig::default(), false, false).await else {
        return;
    };

    let browser = no_redirect_client();
    let reg = browser
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .json(&json!({
            "email": "expiracao.link@example.com",
            "password": "senha longa de expiracao valida"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::CREATED);

    let app_client = Client::new();

    // 1) Solicitação expirada antes da aprovação -> GET /vincular retorna 410 Gone
    let verifier1 = "verifier_expired_before_approval_0123456789abcdefghijk";
    let state1 = "state_expired_1_0123456789ABCDEF";
    let start1 = app_client
        .post(format!("{}/api/v1/device-links/start", app.base_url))
        .json(&json!({
            "code_challenge": compute_pkce_s256_challenge(verifier1),
            "code_challenge_method": "S256",
            "state": state1,
            "redirect_uri": "http://127.0.0.1:49231/callback",
            "device_name": "Mac Expirado 1"
        }))
        .send()
        .await
        .unwrap();
    let start1_body: Value = start1.json().await.unwrap();
    let req1_id = Uuid::parse_str(start1_body["request_id"].as_str().unwrap()).unwrap();
    let auth1_url = start1_body["authorization_url"].as_str().unwrap();

    sqlx::query(
        "UPDATE device_link_requests SET expires_at = NOW() - INTERVAL '10 seconds' WHERE id = $1",
    )
    .bind(req1_id)
    .execute(&app.pool)
    .await
    .unwrap();

    let expired_page = browser.get(auth1_url).send().await.unwrap();
    assert_eq!(expired_page.status(), StatusCode::GONE);
    assert!(expired_page.text().await.unwrap().contains("expirou"));

    // 2) Código expirado após aprovação -> POST /api/v1/device-links/exchange retorna 401 device_link_expired
    let verifier2 = "verifier_expired_after_approval_0123456789abcdefghijk";
    let state2 = "state_expired_2_0123456789ABCDEF";
    let (req2, code2) = start_and_approve_device_link(
        &app,
        &browser,
        verifier2,
        state2,
        "http://127.0.0.1:49232/callback",
        "Mac Expirado 2",
    )
    .await;

    let req2_uuid = Uuid::parse_str(&req2).unwrap();
    sqlx::query(
        "UPDATE device_link_requests SET code_expires_at = NOW() - INTERVAL '10 seconds' WHERE id = $1",
    )
    .bind(req2_uuid)
    .execute(&app.pool)
    .await
    .unwrap();

    let exchange_expired = app_client
        .post(format!("{}/api/v1/device-links/exchange", app.base_url))
        .json(&json!({
            "request_id": req2,
            "code": code2,
            "state": state2,
            "code_verifier": verifier2
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(exchange_expired.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        exchange_expired.json::<Value>().await.unwrap()["error"],
        "device_link_expired"
    );

    let device_count: i64 = sqlx::query_scalar("SELECT COUNT(*)::BIGINT FROM linked_devices")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(device_count, 0);

    app.teardown().await;
}

#[tokio::test]
async fn concurrent_device_link_exchange_allows_exactly_one_success() {
    let high_limits = RateLimitConfig {
        window: Duration::from_secs(60),
        login_max_per_email: 100,
        login_max_per_ip: 200,
        recovery_max_per_email: 100,
        recovery_max_per_ip: 200,
        register_max_per_ip: 100,
        device_link_start_max_per_ip: 100,
        device_link_exchange_max_per_ip: 200,
        device_link_exchange_max_per_request: 100,
    };
    let Some(app) = TestApp::start(high_limits, false, false).await else {
        return;
    };

    let browser = no_redirect_client();
    let reg = browser
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .json(&json!({
            "email": "corrida.vinculo@example.com",
            "password": "senha longa corrida de vinculo"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reg.status(), StatusCode::CREATED);

    let verifier = "verifier_concurrent_race_0123456789abcdefghijklmnopqr";
    let state = "state_concurrent_race_0123456789";
    let (request_id, code) = start_and_approve_device_link(
        &app,
        &browser,
        verifier,
        state,
        "http://127.0.0.1:49240/callback",
        "Mac Concorrente",
    )
    .await;

    let parallelism = 16usize;
    let barrier = Arc::new(Barrier::new(parallelism));
    let mut handles = Vec::with_capacity(parallelism);

    for _ in 0..parallelism {
        let barrier = Arc::clone(&barrier);
        let url = format!("{}/api/v1/device-links/exchange", app.base_url);
        let req_id = request_id.clone();
        let code_clone = code.clone();
        handles.push(tokio::spawn(async move {
            let worker = Client::new();
            barrier.wait().await;
            let resp = worker
                .post(&url)
                .json(&json!({
                    "request_id": req_id,
                    "code": code_clone,
                    "state": state,
                    "code_verifier": verifier
                }))
                .send()
                .await
                .unwrap();
            let status = resp.status();
            let body: Value = resp.json().await.unwrap();
            (status, body)
        }));
    }

    let mut successes = Vec::new();
    let mut rejected = 0usize;
    for handle in handles {
        let (status, body) = handle.await.unwrap();
        match status {
            StatusCode::OK => successes.push(body),
            StatusCode::UNAUTHORIZED => {
                assert_eq!(body["error"], "device_link_already_used");
                rejected += 1;
            }
            other => panic!("status inesperado na corrida de vínculo: {other} ({body})"),
        }
    }

    assert_eq!(
        successes.len(),
        1,
        "exatamente uma troca concorrente deve ser aceita"
    );
    assert_eq!(rejected, parallelism - 1);

    let devices_count: i64 = sqlx::query_scalar("SELECT COUNT(*)::BIGINT FROM linked_devices")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(devices_count, 1);

    let winning_token = successes[0]["device_token"].as_str().unwrap();
    let me = Client::new()
        .get(format!("{}/api/v1/devices/me", app.base_url))
        .header(AUTHORIZATION, format!("Bearer {winning_token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(me.status(), StatusCode::OK);

    app.teardown().await;
}

#[tokio::test]
async fn device_revocation_and_rate_limiting_work_explicitly() {
    let tight_limits = RateLimitConfig {
        window: Duration::from_secs(60),
        login_max_per_email: 20,
        login_max_per_ip: 20,
        recovery_max_per_email: 20,
        recovery_max_per_ip: 20,
        register_max_per_ip: 20,
        device_link_start_max_per_ip: 4,
        device_link_exchange_max_per_ip: 5,
        device_link_exchange_max_per_request: 2,
    };
    let Some(app) = TestApp::start(tight_limits, false, true).await else {
        return;
    };

    let browser1 = no_redirect_client();
    let reg1 = browser1
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .header("x-forwarded-for", "198.51.100.1")
        .json(&json!({
            "email": "dono.mac@example.com",
            "password": "senha segura dono do mac"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reg1.status(), StatusCode::CREATED);

    let browser2 = no_redirect_client();
    let reg2 = browser2
        .post(format!("{}/api/v1/auth/register", app.base_url))
        .header("x-forwarded-for", "198.51.100.2")
        .json(&json!({
            "email": "outro.usuario@example.com",
            "password": "senha segura outro usuario"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(reg2.status(), StatusCode::CREATED);

    let verifier1 = "verifier_revocation_mac1_0123456789abcdefghijklmnop";
    let state1 = "state_revocation_mac1_0123456789";
    let (req1, code1) = start_and_approve_device_link(
        &app,
        &browser1,
        verifier1,
        state1,
        "http://127.0.0.1:49251/callback",
        "Mac Principal",
    )
    .await;

    let app_client = Client::new();
    let ex1 = app_client
        .post(format!("{}/api/v1/device-links/exchange", app.base_url))
        .header("x-forwarded-for", "198.51.100.10")
        .json(&json!({
            "request_id": req1,
            "code": code1,
            "state": state1,
            "code_verifier": verifier1
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ex1.status(), StatusCode::OK);
    let ex1_body: Value = ex1.json().await.unwrap();
    let device1_id = ex1_body["device"]["id"].as_str().unwrap().to_string();
    let device1_token = ex1_body["device_token"].as_str().unwrap().to_string();

    // Outro usuário não consegue revogar o Mac do dono (404)
    let cross_revoke = browser2
        .post(format!(
            "{}/api/v1/devices/{device1_id}/revoke",
            app.base_url
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(cross_revoke.status(), StatusCode::NOT_FOUND);

    // Dono revoga pela página /conta com CSRF
    let conta = browser1
        .get(format!("{}/conta", app.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(conta.status(), StatusCode::OK);
    let conta_html = conta.text().await.unwrap();
    assert!(conta_html.contains("Mac Principal"));
    let csrf = extract_input_value(&conta_html, "csrf_token");

    let revoke_html = browser1
        .post(format!(
            "{}/conta/dispositivos/{device1_id}/revogar",
            app.base_url
        ))
        .form(&[("csrf_token", csrf.as_str())])
        .send()
        .await
        .unwrap();
    assert_eq!(revoke_html.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        revoke_html.headers().get("location").unwrap(),
        "/conta?device_revoked=1"
    );

    // API reconhece explicitamente vínculo revogado (401 + error=device_revoked + revoked=true)
    let me_revoked = app_client
        .get(format!("{}/api/v1/devices/me", app.base_url))
        .header(AUTHORIZATION, format!("Bearer {device1_token}"))
        .send()
        .await
        .unwrap();
    assert_eq!(me_revoked.status(), StatusCode::UNAUTHORIZED);
    let revoked_body: Value = me_revoked.json().await.unwrap();
    assert_eq!(revoked_body["error"], "device_revoked");
    assert_eq!(revoked_body["revoked"], true);
    assert!(revoked_body["revoked_at"].as_str().is_some());

    // Token desconhecido retorna invalid_device_token com revoked=false
    let me_unknown = app_client
        .get(format!("{}/api/v1/devices/me", app.base_url))
        .header(
            AUTHORIZATION,
            "Bearer ihd_0000000000000000000000000000000000000000000000000000000000000000",
        )
        .send()
        .await
        .unwrap();
    assert_eq!(me_unknown.status(), StatusCode::UNAUTHORIZED);
    let unknown_body: Value = me_unknown.json().await.unwrap();
    assert_eq!(unknown_body["error"], "invalid_device_token");
    assert_eq!(unknown_body["revoked"], false);

    // Rate limit em /api/v1/device-links/exchange (limite por request_id = 2)
    let fake_req = Uuid::new_v4();
    for idx in 1..=2 {
        let resp = app_client
            .post(format!("{}/api/v1/device-links/exchange", app.base_url))
            .header("x-forwarded-for", format!("203.0.113.{idx}"))
            .json(&json!({
                "request_id": fake_req,
                "code": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "state": "state_rl_test_0123456789ABCDEF",
                "code_verifier": verifier1
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
    let exchange_429 = app_client
        .post(format!("{}/api/v1/device-links/exchange", app.base_url))
        .header("x-forwarded-for", "203.0.113.99")
        .json(&json!({
            "request_id": fake_req,
            "code": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "state": "state_rl_test_0123456789ABCDEF",
            "code_verifier": verifier1
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(exchange_429.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(exchange_429.headers().contains_key("retry-after"));

    // Rate limit em /api/v1/device-links/start (limite por IP = 4)
    for _ in 0..4 {
        let resp = app_client
            .post(format!("{}/api/v1/device-links/start", app.base_url))
            .header("x-forwarded-for", "203.0.113.200")
            .json(&json!({
                "code_challenge": compute_pkce_s256_challenge(verifier1),
                "code_challenge_method": "S256",
                "state": "state_rl_start_0123456789ABCDEF",
                "redirect_uri": "http://127.0.0.1:49255/callback",
                "device_name": "Mac RL"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
    }
    let start_429 = app_client
        .post(format!("{}/api/v1/device-links/start", app.base_url))
        .header("x-forwarded-for", "203.0.113.200")
        .json(&json!({
            "code_challenge": compute_pkce_s256_challenge(verifier1),
            "code_challenge_method": "S256",
            "state": "state_rl_start_0123456789ABCDEF",
            "redirect_uri": "http://127.0.0.1:49255/callback",
            "device_name": "Mac RL"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(start_429.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(start_429.headers().contains_key("retry-after"));

    app.teardown().await;
}
