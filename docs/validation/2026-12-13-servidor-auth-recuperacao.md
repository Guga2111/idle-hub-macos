# Validação #264 — Serviço web de cadastro, login e recuperação sem e-mail

**Data:** 13/12/2026  
**Tarefa Oriens:** #264 (Projeto 5 — Idle Hub para macOS, Objetivo 32)  
**SHA base:** `8a14b6d` (`main`)  
**Documentos de referência:**  
- [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md)  
- [Validação #263 — Reconexão automática espaçada, histórico local em SQLite e notificações macOS](./2026-12-13-reconeccao-historico-notificacoes.md)

---

## 1. Resumo da entrega

Foi criado o serviço web em `server/` (**Rust + Axum 0.8 + SQLx 0.8 + PostgreSQL**, binário `idle-hub-server`), com migrations SQL automáticas, páginas HTML em PT-BR servidas pelo próprio binário, API JSON correspondente em `/api/v1/auth/*` e endpoint operacional `/healthz`, preparado para extensão com o vínculo de dispositivos macOS (#265) e o deploy manual na VPS (#271):

- **`server/migrations/0001_initial_auth.sql`:** esquema relacional no PostgreSQL composto por `users`, `recovery_codes` e `web_sessions`, com restrição `CHECK` garantindo e-mail normalizado em minúsculas/sem espaços nas pontas, índice parcial único `idx_recovery_codes_active_user` assegurando no máximo um código de recuperação ativo por usuário (`WHERE used_at IS NULL AND revoked_at IS NULL`) e armazenamento exclusivo de hashes (nenhuma senha, código de recuperação ou token de sessão em texto puro).
- **`server/src/validation.rs`:**
  - Normalização (`trim` + `lowercase`) e validação estrutural do e-mail tratado estritamente como identificador (sem confirmação de posse e sem envio de e-mails).
  - Validação de senha alinhada às diretrizes **NIST SP 800-63B / 800-63-4**: comprimento mínimo de 12 caracteres e máximo de 128 caracteres sem truncamento silencioso; aceitação de frases com espaços e caracteres Unicode; ausência de regras arbitrárias de composição (maiúsculas/números/símbolos); rejeição de caracteres de controle, sequências repetitivas, senhas comuns conhecidas e senhas iguais ao e-mail ou à parte local.
- **`server/src/crypto.rs`:**
  - Hash de senhas com **Argon2id v19** (`m=19456 KiB`, `t=2`, `p=1` por padrão, conforme recomendação OWASP) e salt aleatório de 128 bits (`OsRng`) por registro, executado em `tokio::task::spawn_blocking`.
  - Geração de **códigos de recuperação de uso único** com 120 bits de entropia (`OsRng`) em Crockford Base32 (`XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`), normalização tolerante na entrada (ignora espaços/hífens, aceita maiúsculas/minúsculas e equivalências `I`/`L`→`1`, `O`→`0`) e persistência apenas do hash **Argon2id** com separação de domínio (`idle-hub:recovery:v1:`).
  - Verificação contra hash Argon2id dummy quando o e-mail ou o código não existe, reduzindo diferença de tempo contra enumeração de contas.
  - Tokens opacos de sessão web e CSRF com 256 bits (`OsRng`), armazenando no banco somente o hash SHA-256 com separação de domínio (`idle-hub:session:v1:`).
- **`server/src/db.rs` e `server/src/service.rs`:**
  - Cadastro atômico (`create_user_with_recovery_and_session`) criando usuário, código de recuperação e sessão inicial em uma única transação SQL e exibindo o código de recuperação **uma única vez**.
  - Recuperação atômica de uso único (`consume_recovery_code_and_rotate_atomically`): valida o hash Argon2id fora do lock SQL e executa em transação PostgreSQL `UPDATE recovery_codes SET used_at = NOW() WHERE id = $1 AND user_id = $2 AND used_at IS NULL AND revoked_at IS NULL RETURNING id`, atualizando `users.password_hash`, revogando todas as `web_sessions` ativas do usuário e inserindo o novo hash de código substituto. Se outra requisição concorrente já tiver consumido o código, o `UPDATE ... RETURNING` retorna 0 linhas, a transação sofre rollback e a requisição é rejeitada (`401`).
- **`server/src/rate_limit.rs`:** limitador de janela deslizante por **IP** e por **identificador de e-mail** (chaveado por SHA-256 em memória com poda automática) aplicado antes do Argon2id em login, recuperação e cadastro, retornando `429 Too Many Requests` com cabeçalho `Retry-After` e orientação clara em PT-BR.
- **`server/src/web/` e `server/assets/`:**
  - Páginas HTML em PT-BR servidas diretamente pelo Axum (`/`, `/cadastro`, `/login`, `/recuperar`, `/conta`, `/logout`), CSS/JS estáticos embutidos (`/assets/style.css`, `/assets/copy.js`), proteção CSRF por token em cookie `HttpOnly` + campo oculto verificado em tempo constante (`subtle`), verificação de `Sec-Fetch-Site` / `Origin`, cookies de sessão `HttpOnly`, `SameSite=Lax` e `Secure` configurável (`IDLE_HUB_COOKIE_SECURE` ou inferido por `IDLE_HUB_PUBLIC_BASE_URL=https://...`), além de cabeçalhos de segurança (`CSP` sem `unsafe-inline`, `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`).
  - Endpoints JSON equivalentes (`/healthz`, `POST /api/v1/auth/register`, `POST /api/v1/auth/login`, `POST /api/v1/auth/recover`, `GET /api/v1/auth/me`, `POST /api/v1/auth/logout`).
- **`server/scripts/validate_auth_recovery.py`:** script reproduzível de validação ponta a ponta do binário real contra PostgreSQL.

---

## 2. Verificações de formatação, lint, testes automatizados e build

Executadas no worktree da tarefa contra uma instância local de **PostgreSQL 17** (`postgres:17-alpine` em Docker/OrbStack na porta loopback `127.0.0.1:54329`):

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cd server
cargo fmt --check
cargo clippy --all-targets -- -D warnings
TEST_DATABASE_URL="postgres://idlehub:idlehub@127.0.0.1:54329/idlehub" CI_REQUIRE_POSTGRES=1 cargo test
cargo build
cargo build --release
```

| Verificação | Resultado | Detalhes |
| --- | --- | --- |
| `cargo fmt --check` | Passou (exit 0) | Formatação limpa em todos os arquivos Rust de `server/` |
| `cargo clippy --all-targets -- -D warnings` | Passou (exit 0) | 0 warnings, 0 erros (lib, bin e testes de integração) |
| `cargo test` (unitários `src/lib.rs`) | Passou (exit 0) | `21 passed; 0 failed` (`config`, `crypto`, `rate_limit`, `validation`, `web`, `web::templates`) |
| `cargo test` (integração PostgreSQL `tests/integration_postgres.rs`) | Passou (exit 0) | `8 passed; 0 failed`, cada teste isolado em banco próprio com migrations reais |
| `cargo build` | Passou (exit 0) | Compilação `dev` limpa |
| `cargo build --release` | Passou (exit 0) | Binário `server/target/release/idle-hub-server` validado ponta a ponta |

### Cobertura dos testes automatizados (`29 passed; 0 failed`)

- **Unitários (`21` testes):**
  - `config::tests`: obrigatoriedade de `DATABASE_URL`, inferência automática de `cookie_secure` por `http://` vs `https://`, override explícito (`IDLE_HUB_COOKIE_SECURE`, `IDLE_HUB_TRUST_PROXY`) e rejeição de custo Argon2id abaixo do mínimo.
  - `validation::tests`: normalização de e-mail (`trim` + `lowercase`), rejeição de e-mails inválidos/quebras de linha, aceitação de frases NIST SP 800-63B apenas em minúsculas com espaços e Unicode (`12` a `128` caracteres) e rejeição de senhas curtas, maiores que `128`, repetitivas, comuns ou iguais ao e-mail.
  - `crypto::tests`: hash Argon2id com salt único por senha, geração/normalização Crockford Base32 de códigos de recuperação + hash Argon2id, hash SHA-256 de tokens de sessão e comparação em tempo constante.
  - `rate_limit::tests`: bloqueio por e-mail entre IPs distintos com liberação após janela, bloqueio por IP entre e-mails distintos e bloqueio em recuperação.
  - `web::tests` e `web::templates::tests`: atributos `HttpOnly`/`SameSite=Lax`/`Secure` nos cookies, proteção contra spoofing de `X-Forwarded-For` quando `trust_proxy=false`, bloqueio de `Sec-Fetch-Site: cross-site` e `Origin` divergente, e escape estrito de payloads XSS nos templates HTML.
- **Integração contra PostgreSQL 17 real (`8` testes em `tests/integration_postgres.rs`):**
  - `healthz_and_security_headers`: `/healthz` `200 OK` com `database: "ok"`, cabeçalhos de segurança (`CSP` sem `unsafe-inline`, `nosniff`, `DENY`, `no-referrer`, `no-store`) e assets estáticos.
  - `html_register_login_session_account_and_logout_flow`: cadastro HTML sem e-mail com frase NIST, proteção CSRF (`403` em token inválido), exibição do código único, `/conta`, `POST /logout` revogando a sessão no PostgreSQL, bloqueio de replay do cookie antigo, re-login com variação de maiúsculas/minúsculas e rejeição de cadastro duplicado (`409`).
  - `database_never_stores_plaintext_passwords_codes_or_session_tokens`: consulta direta às tabelas `users`, `recovery_codes` e `web_sessions` comprovando hashes `$argon2id$v=19$`, hash SHA-256 de sessão e **0 ocorrências** de senha, código ou token em texto puro.
  - `recovery_replaces_code_revokes_sessions_and_rejects_reuse`: preservação do código quando nova senha viola NIST (`400`), consumo do código em formato livre (minúsculas/sem hífens), revogação de 2 sessões web simultâneas, emissão de código substituto, rejeição de reutilização (`401`) e nova recuperação usando o código substituto.
  - `concurrent_recovery_attempts_allow_exactly_one_success`: **16 requisições paralelas** sincronizadas em `tokio::sync::Barrier` com o mesmo código de recuperação resultando em **exatamente 1 sucesso (`200 OK`) e 15 rejeições (`401 invalid_recovery_code`)**, com 1 código usado e 1 código substituto ativo no PostgreSQL.
  - `rate_limiting_on_login_and_recovery_returns_429`: bloqueio `429 Too Many Requests` + `Retry-After` em login (por e-mail e por IP) e recuperação (por e-mail e por IP, tanto JSON quanto HTML `/recuperar`).
  - `html_recovery_page_and_secure_cookie_flag`: recuperação via formulário HTML `/recuperar` com CSRF e confirmação do atributo `Secure` no cookie quando `cookie_secure = true`.
  - `expired_session_rejected_and_concurrent_duplicate_register_safe`: rejeição de sessão expirada (`expires_at < NOW()`) em `/api/v1/auth/me` (`401`) e `/conta` (`303 -> /login`), além de corrida de 8 cadastros paralelos com o mesmo e-mail resultando em 1 `201 Created` e 7 `409 Conflict`.

---

## 3. Validação ponta a ponta do servidor em execução real

**Ambiente:** Apple Silicon (`arm64`), `rustc 1.100.1`, PostgreSQL `17-alpine` em Docker/OrbStack (`127.0.0.1:54329`, banco limpo `idlehub_e2e`), binário `server/target/release/idle-hub-server` com custos Argon2id de produção (`m=19456 KiB, t=2, p=1`).

**Comando executado:**

```sh
python3 server/scripts/validate_auth_recovery.py \
  --bin server/target/release/idle-hub-server \
  --database-url postgres://idlehub:idlehub@127.0.0.1:54329/idlehub_e2e \
  --out /tmp/validation_264_e2e.json
```

### 3.1 Comprovação dos 3 critérios de aceite (Oriens #264)

#### Critério 1 — Cadastro e login por e-mail e senha sem envio de mensagens (páginas web + PostgreSQL)

- `GET /healthz` retornou `200 OK` com `{"status":"ok","service":"idle-hub-server","database":"ok","version":"0.1.0"}` e CSP estrita (`default-src 'none'; style-src 'self'; script-src 'self'; img-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'`).
- Cadastro HTML via `GET /cadastro` + `POST /cadastro` com e-mail `"  E2E.Jogadora@Example.COM  "` e frase NIST SP 800-63B `"cafe com leite quentinho"` retornou **`201 Created`**, exibiu o código de recuperação de uso único uma única vez e emitiu cookie `idle_hub_session` com `HttpOnly` e `SameSite=Lax`, sem nenhum envio de e-mail.
- `GET /conta` retornou `200 OK` exibindo o identificador normalizado `e2e.jogadora@example.com`; `POST /logout` revogou a sessão e redirecionou `303` para `/login?logged_out=1`; o replay manual do cookie revogado foi bloqueado (`303 -> /login`).
- Novo login HTML via `POST /login` redirecionou `303 -> /conta` com nova sessão ativa.

#### Critério 2 — Recuperação aceita código uma vez, emite código substituto e rejeita reutilização e usos concorrentes

- Recuperação HTML via `POST /recuperar` com o código inicial retornou `200 OK`, revogou a sessão web anterior (`GET /api/v1/auth/me` com o cookie antigo passou a responder `401`) e emitiu um novo código substituto distinto.
- A reutilização do código anterior em `POST /api/v1/auth/recover` foi rejeitada com **`401 Unauthorized`** (`invalid_recovery_code`); a senha antiga falhou (`401`) e a nova senha autenticou (`200 OK`).
- **Corrida real de concorrência contra o binário em execução:** **12 requisições HTTP paralelas** disparadas simultaneamente via `threading.Barrier` para `POST /api/v1/auth/recover` com o mesmo código de recuperação da conta `e2e.corrida@example.com` produziram:
  - **`1`** resposta `200 OK` (cuja nova senha autenticou com `200 OK` e cujo código substituto funcionou na recuperação seguinte com `200 OK`);
  - **`11`** respostas `401 Unauthorized` (`invalid_recovery_code`);
  - **`0`** erros internos (`5xx`).

#### Critério 3 — Hashes no PostgreSQL (sem texto puro) e rate limiting em login e recuperação

- **Auditoria direta no PostgreSQL (`psql` sobre `idlehub_e2e`):**
  - Migration aplicada: `version = 1 | description = initial auth | success = t`.
  - Índice parcial único confirmado: `CREATE UNIQUE INDEX idx_recovery_codes_active_user ON public.recovery_codes USING btree (user_id) WHERE ((used_at IS NULL) AND (revoked_at IS NULL))`.
  - `users`: 2 contas normalizadas (`e2e.corrida@example.com`, `e2e.jogadora@example.com`), ambas com `password_hash` no formato `$argon2id$v=19$m=19456,t=2,p=1$...` (97 caracteres).
  - `recovery_codes`: `e2e.corrida@example.com` (`3` registros totais, `2` com `used_at`, `1` ativo) e `e2e.jogadora@example.com` (`2` totais, `1` usado, `1` ativo), 100% com `code_hash` no formato `$argon2id$v=19$m=19456,t=2,p=1$...`.
  - `web_sessions`: `e2e.corrida@example.com` (`2` sessões, `2` revogadas, `0` ativas) e `e2e.jogadora@example.com` (`3` sessões, `2` revogadas, `1` ativa), 100% com `token_hash` SHA-256 hexadecimal de 64 caracteres.
  - Busca direta por texto puro no banco: **`plaintext_password_hits = 0`**.
- **Rate limiting no binário em execução (Execução 2 com `IDLE_HUB_RATE_LIMIT_WINDOW_SECS=120`, `LOGIN_MAX_PER_EMAIL=3`, `RECOVERY_MAX_PER_EMAIL=2`):**
  - Login: sequência de tentativas retornou `[401, 401, 401, 429]` com `Retry-After: 120`.
  - Recuperação: sequência de tentativas retornou `[401, 401, 429]` com `Retry-After: 120`.
- **Encerramento limpo:** ambas as execuções encerraram com código de saída **`0`** ao receber `SIGTERM`.
