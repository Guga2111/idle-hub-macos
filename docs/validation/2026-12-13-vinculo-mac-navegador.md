# Validação #265 — Vínculo do Mac pelo navegador padrão, Keychain e continuidade offline

**Data:** 14/12/2026  
**Tarefa Oriens:** #265 (Projeto 5 — Idle Hub para macOS, Objetivo 32)  
**SHA base:** `b01dca7` (`main`)  
**Documentos de referência:**  
- [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md)  
- [Validação #264 — Serviço web de cadastro, login e recuperação sem e-mail](./2026-12-13-servidor-auth-recuperacao.md)  
- [Validação #261 — Abas, agrupamento por jogo e perfis isolados persistentes](./2026-12-13-abas-perfis-isolados.md)  
- [Validação #262 — Foco, grade, execução na barra de menus e navegação por teclado](./2026-12-13-foco-grade-barra-menus.md)  
- [Validação #263 — Reconexão automática espaçada, histórico local em SQLite e notificações macOS](./2026-12-13-reconeccao-historico-notificacoes.md)

---

## 1. Resumo da entrega

Foi implementado o fluxo completo de vínculo de dispositivos macOS pelo navegador padrão, revogação explícita e continuidade offline integrando `server/` (**Axum + PostgreSQL**) e `app/` (**Rust + AppKit + WebKit + Security.framework / Keychain**):

### No `server/` (Axum + PostgreSQL)
- **`server/migrations/0002_device_linking.sql`:** adiciona as tabelas `device_link_requests` (solicitações com `state`, desafio PKCE `S256` `code_challenge`, `redirect_uri` loopback, `expires_at`, `auth_code_hash` único, `code_expires_at`, `approved_at`, `consumed_at` e `denied_at`) e `linked_devices` (`link_request_id` único referenciando `device_link_requests`, `token_hash` único, `device_name`, `platform = 'macos'`, `last_seen_at` e `revoked_at`). Nenhum código de autorização ou token de dispositivo é armazenado em texto puro.
- **`server/src/crypto.rs` e `server/src/validation.rs`:**
  - Geração de códigos de autorização de uso único (256 bits, base64url sem padding) e credenciais de dispositivo (`ihd_<64 hex>`), armazenando no PostgreSQL somente hashes SHA-256 com separação de domínio (`idle-hub:device-code:v1:` e `idle-hub:device-token:v1:`).
  - Verificação PKCE `S256` validada contra o vetor oficial da RFC 7636 Appendix B, validação estrita de `redirect_uri` loopback (`http://127.0.0.1:<porta>/callback` ou `http://[::1]:<porta>/callback` com porta `>= 1024`, RFC 8252 §7.3) e validação segura do parâmetro `next` (`/vincular?...`) prevenindo Open Redirect.
- **`server/src/db.rs`, `server/src/service.rs` e `server/src/rate_limit.rs`:**
  - Consumo atômico do código de vínculo em transação PostgreSQL (`UPDATE device_link_requests SET consumed_at = NOW() WHERE id = $1 AND auth_code_hash = $2 AND state = $3 AND code_challenge = $4 ... AND consumed_at IS NULL AND expires_at > NOW() AND code_expires_at > NOW() RETURNING ...`), garantindo exatamente 1 dispositivo emitido sob requisições concorrentes.
  - Rate limiting por IP em `POST /api/v1/device-links/start` e por IP + `request_id` em `POST /api/v1/device-links/exchange` retornando `429 Too Many Requests` + `Retry-After`.
- **`server/src/web/` (`mod.rs`, `api.rs`, `pages.rs`, `templates.rs`) e `server/assets/style.css`:**
  - Fluxo web autenticado `GET/POST /vincular` (com redirecionamento automático para `/login?next=...` e preservação de `next` em `/cadastro` — mantendo a exibição única do código de recuperação — e `/recuperar`), CSP estrita permitindo `form-action 'self' http://127.0.0.1:* http://[::1]:*` apenas em `/vincular` (sem `unsafe-inline`).
  - Gestão real de dispositivos vinculados em `/conta` (listagem com status `Ativo` / `Revogado`, datas e revogação via `POST /conta/dispositivos/{id}/revogar` com CSRF) e API JSON completa (`POST /api/v1/device-links/start`, `POST /api/v1/device-links/exchange`, `GET /api/v1/devices/me`, `POST /api/v1/devices/me/revoke`, `GET /api/v1/devices`, `POST /api/v1/devices/{id}/revoke`, `DELETE /api/v1/devices/{id}`).
  - `GET /api/v1/devices/me` distingue explicitamente dispositivo ativo (`200 OK`, `status: "active"`), dispositivo revogado (`401 Unauthorized`, `error: "device_revoked"`, `revoked: true`, `revoked_at`) e token desconhecido (`401`, `error: "invalid_device_token"`, `revoked: false`).

### No `app/` (macOS — AppKit + WebKit + Keychain)
- **`app/src/keychain.rs` e `app/build.rs`:** linkagem com `Security.framework` e implementação real de `MacOsKeychainStore` (`SecItemAdd`, `SecItemCopyMatching`, `SecItemUpdate`, `SecItemDelete` em `kSecClassGenericPassword`, serviço padrão `com.idlehub.macos.device-link`), além de `InMemoryCredentialStore` para testes unitários determinísticos.
- **`app/src/hub_client.rs`:** cliente HTTP/HTTPS nativo via `NSURLSession` (`ephemeralSessionConfiguration`, timeouts curtos) e classificador puro `classify_device_me_response` que distingue estritamente revogação explícita da API (`401 device_revoked` / `invalid_device_token`) de qualquer erro de rede, timeout, `5xx`, `429` ou resposta não-API (tratados como `HubApiError::Unavailable`).
- **`app/src/device_link.rs`:** geração PKCE `S256` (SHA-256 FIPS 180-4 + `SecRandomCopyBytes`) + `state`, servidor HTTP loopback efêmero (`127.0.0.1:<porta>/callback`) rejeitando callbacks com `state`/`request_id` divergentes, e máquina de estados `ActivationManager` (`Unlinked`, `Linking`, `LinkedVerified`, `LinkedOffline`, `Revoked`).
- **`app/src/macos_app.rs`, `app/src/config.rs` e `app/src/control.rs`:**
  - Tela nativa de ativação no primeiro uso (com campos de servidor e nome do Mac) que abre a URL de autorização no navegador padrão via `NSWorkspace::sharedWorkspace().openURL(...)` (resolvendo o navegador padrão via `URLForApplicationToOpenURL`) e recebe o callback loopback sem bloquear a thread principal.
  - Rodapé de conta na sidebar e itens no menu `Idle Hub` (*Verificar vínculo do Mac* e *Desvincular este Mac*), exibindo claramente estado verificado (`✓`), modo local durante indisponibilidade (`◐ ... · Modo local`) e tela dedicada de revogação (`⚠ Vínculo deste Mac revogado`).
  - Na inicialização de um Mac já ativado, o app carrega a credencial diretamente das Chaves do macOS, restaura imediatamente todas as sessões de jogo sem bloquear em rede e faz a verificação de status de forma assíncrona em segundo plano — preservando funcionamento integral durante indisponibilidade do servidor.
- **`app/scripts/validate_device_linking.py`:** suíte ponta a ponta reproduzível executando `idle-hub-server` (com PostgreSQL) e `idle-hub` juntos no Mac.

---

## 2. Verificações de formatação, lint, testes automatizados e build

Executadas no worktree da tarefa (`Guga2111/feat-265-link-mac`), em Apple Silicon (`arm64`), macOS `26.6`, `rustc 1.100.1`, contra PostgreSQL `17-alpine` local (`127.0.0.1:54329`) e Keychain real do macOS:

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"

# server/
cd server
cargo fmt --check
cargo clippy --all-targets -- -D warnings
TEST_DATABASE_URL="postgres://idlehub:idlehub@127.0.0.1:54329/idlehub" CI_REQUIRE_POSTGRES=1 cargo test
cargo build
cargo build --release

# app/
cd ../app
cargo fmt --check
cargo clippy --all-targets -- -D warnings
CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test
cargo build
cargo build --release
```

| Pacote / Verificação | Resultado | Detalhes |
| --- | --- | --- |
| `server/` `cargo fmt --check` | Passou (exit 0) | Formatação limpa |
| `server/` `cargo clippy --all-targets -- -D warnings` | Passou (exit 0) | 0 warnings, 0 erros |
| `server/` `cargo test` (unitários `src/lib.rs`) | Passou (exit 0) | `26 passed; 0 failed` (`config`, `crypto`, `rate_limit`, `validation`, `web`, `web::templates`) |
| `server/` `cargo test` (integração PostgreSQL `tests/integration_postgres.rs`) | Passou (exit 0) | `13 passed; 0 failed` (8 da #264 + 5 novos de vínculo/PKCE/expiração/concorrência/revogação) |
| `server/` `cargo build` e `cargo build --release` | Passou (exit 0) | Binário `server/target/release/idle-hub-server` validado E2E |
| `app/` `cargo fmt --check` | Passou (exit 0) | Formatação limpa |
| `app/` `cargo clippy --all-targets -- -D warnings` | Passou (exit 0) | 0 warnings, 0 erros |
| `app/` `cargo test` (`CI_REQUIRE_MACOS_KEYCHAIN=1`) | Passou (exit 0) | `47 passed; 0 failed` (inclui `keychain::tests::macos_keychain_store_roundtrips_real_security_framework_item` gravando/lendo/atualizando/removendo item real no Keychain) |
| `app/` `cargo build` e `cargo build --release` | Passou (exit 0) | Binário `app/target/release/idle-hub` com `Info.plist`, `Security.framework` e `UserNotifications.framework` |

### Cobertura dos novos testes automatizados
- **Integração PostgreSQL em `server/tests/integration_postgres.rs` (5 novos testes):**
  - `device_link_full_browser_flow_register_approve_exchange_and_no_plaintext_in_db`: fluxo completo `/vincular` → `/login?next=...` → `/cadastro?next=...` → aprovação com CSRF → troca PKCE → `GET /api/v1/devices/me` (`200 OK`) → `/conta` listando o Mac → auditoria SQL com `0` segredos em texto puro.
  - `device_link_enforces_pkce_state_attempt_binding_single_use_and_denial`: rejeição de `code_verifier` errado, `state` divergente, troca de código entre tentativas distintas, reutilização (`401 device_link_already_used`) e recusa (`action=deny` → `error=access_denied` + `410 Gone`).
  - `device_link_expiration_blocks_approval_and_exchange`: expiração antes da aprovação (`410 Gone`) e expiração do código após aprovação (`401 device_link_expired`, 0 dispositivos emitidos).
  - `concurrent_device_link_exchange_allows_exactly_one_success`: **16 requisições paralelas** em `tokio::sync::Barrier` com o mesmo código resultando em **exatamente 1 `200 OK` e 15 `401 device_link_already_used`**, e 1 único registro em `linked_devices`.
  - `device_revocation_and_rate_limiting_work_explicitly`: bloqueio de revogação cruzada entre usuários (`404`), revogação via formulário HTML `/conta` com CSRF, resposta explícita `401 device_revoked` (`revoked: true`, `revoked_at`) vs `invalid_device_token` (`revoked: false`), e `429 Too Many Requests` + `Retry-After` em `start` e `exchange`.
- **Unitários e Keychain em `app/` (10 novos testes):**
  - `keychain::tests`: round-trip em memória e round-trip real no Keychain do macOS via `Security.framework` (`SecItemAdd`, `SecItemCopyMatching`, `SecItemUpdate`, `SecItemDelete`).
  - `hub_client::tests`: classificação estrita de `200 active`, `401 device_revoked`, `503`/`500`/`429` e `401` HTML de proxy (nunca confundindo indisponibilidade/proxy com revogação).
  - `device_link::tests`: vetor oficial RFC 7636 PKCE S256, validação de URL do hub e callback loopback, máquina de estados completa (rejeição de `state` divergente, salvamento no Keychain, sem vazamento de `device_token`/`code_verifier` no snapshot), continuidade offline preservando acesso e Keychain, revogação explícita removendo credencial do Keychain e ação de desvincular.
  - `config::tests` e `control::tests`: novas opções CLI (`--hub-url`, `--keychain-service`, `--device-name`) e novos comandos de controle IPC.

---

## 3. Validação ponta a ponta executando `idle-hub-server` e `idle-hub` juntos no Mac

**Ambiente:** Apple Silicon (`arm64`), macOS `26.6` (Build `25G72`), `rustc 1.100.1`, PostgreSQL `17-alpine` (`127.0.0.1:54329`, banco limpo `idlehub_e2e_265`), binários release `server/target/release/idle-hub-server` e `app/target/release/idle-hub`.

**Comando executado:**

```sh
python3 app/scripts/validate_device_linking.py \
  --server-bin server/target/release/idle-hub-server \
  --app-bin app/target/release/idle-hub \
  --database-url postgres://idlehub:idlehub@127.0.0.1:54329/idlehub_e2e_265 \
  --out /tmp/validation_265_e2e.json
```

### 3.1 Comprovação dos 3 critérios de aceite (Oriens #265)

#### Critério 1 — Vínculo pelo navegador padrão e credencial salva localmente nas Chaves do macOS (Keychain)

- Na primeira execução sem credencial no Keychain (`--keychain-service com.idlehub.macos.e2e.45caadf8be4b`), o `idle-hub` abriu na tela nativa de ativação (`main_view_mode = "activation"`, `activation.state = "unlinked"`, `allows_game_usage = false`), bloqueando abertura de jogos até o vínculo ser concluído.
- Ao iniciar o vínculo, `NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL` resolveu o navegador padrão real instalado no Mac (`default_browser_app_path = "/Applications/Brave Browser.app"`), iniciou a solicitação PKCE no `idle-hub-server` e abriu o listener loopback `127.0.0.1:<porta>/callback`.
- No fluxo web (`/vincular` → `303 /login?next=...` → `/cadastro?next=...` → código de recuperação único → `GET /vincular` autenticado → `POST /vincular` com `action=approve` + CSRF → `303` para o callback loopback do app), o `idle-hub` recebeu o retorno (`HTTP 200 OK` com página de confirmação PT-BR), trocou o código via PKCE, salvou a credencial nas **Chaves do macOS** (`keychain_backend = "macos_keychain"`, `has_keychain_credential = true`) e liberou o hub (`activation.state = "linked_verified"`, `main_view_mode = "new_tab"`).
- **Confirmação independente no macOS:** `/usr/bin/security find-generic-password -s com.idlehub.macos.e2e.45caadf8be4b -a device-credential` retornou **exit code `0`** confirmando o item real nas Chaves do macOS.
- **Higiene de segredos:** o token bruto (`ihd_...`) não apareceu no status IPC nem no SQLite (`idle-hub.sqlite3` manteve apenas as 4 tabelas `account_profiles`, `app_state`, `game_groups`, `session_events` e `0` ocorrências de `ihd_`).

#### Critério 2 — Expiração, uso único, PKCE/`state`, concorrência e revogação distinta de indisponibilidade

- **Proteção de `state` no callback loopback do app:** enviar um retorno com `state` adulterado diretamente ao listener loopback do `idle-hub` retornou **`HTTP 400`** e manteve a tentativa legítima protegida e intacta.
- **Uso único / reutilização rejeitada:** tentar trocar novamente o código já consumido em `POST /api/v1/device-links/exchange` retornou **`401 Unauthorized`**.
- **Corrida concorrente real contra o binário em execução:** **12 requisições HTTP paralelas** disparadas via `threading.Barrier` para `POST /api/v1/device-links/exchange` com o mesmo código produziram:
  - **`1`** resposta `200 OK`;
  - **`11`** respostas `401 Unauthorized` (`device_link_already_used`);
  - **`0`** erros `5xx`.
- **Expiração real do código (`IDLE_HUB_DEVICE_LINK_CODE_TTL_SECS=2`):** tentar trocar um código após `2,4 s` retornou **`401 Unauthorized`** com `error = "device_link_expired"`.
- **Auditoria direta no PostgreSQL (`psql` em `idlehub_e2e_265`):**
  - Migrations aplicadas: `1 | initial auth | t` e `2 | device linking | t`.
  - `device_link_requests`: 3 registros (`MacBook Pro E2E` aprovado+consumido, `Mac Corrida E2E` aprovado+consumido, `Mac Expiracao E2E` aprovado+não consumido), 100% com `auth_code_hash` SHA-256 de 64 caracteres.
  - `linked_devices`: 2 registros (`MacBook Pro E2E` com `revoked = t`, `Mac Corrida E2E` com `revoked = f`), 100% com `token_hash` SHA-256 de 64 caracteres e **`plaintext_token_prefix_hits = 0`**.
- **Revogação explícita na página `/conta` e tratamento no app:** após religar o servidor e confirmar retorno de `linked_offline` para `linked_verified`, a revogação em `POST /conta/dispositivos/4d8b80a7-f213-4b8d-ad55-ad78bc4cfefb/revogar` fez `GET /api/v1/devices/me` responder `401 device_revoked` (`revoked_at = 2026-12-14T10:16:02.203564Z`). O `idle-hub` transicionou explicitamente para `state = "revoked"` (`is_revoked = true`, `is_offline = false`, `allows_game_usage = false`), ocultou todas as `WKWebView`s (`visible_webview_account_ids = []`), exibiu a tela de vínculo revogado e removeu a credencial revogada do Keychain (`keychain_cleared_on_revocation = true`, confirmado por `/usr/bin/security`).

#### Critério 3 — Continuidade offline com o servidor do hub parado após ativação

- Após abrir 2 sessões de jogo no Mac vinculado e encerrar tanto o `idle-hub` (Run 1, exit `0`) quanto o **`idle-hub-server`** (`SIGTERM`, exit `0`, porta encerrada), o `idle-hub` foi relançado (Run 2) com o servidor do hub **completamente parado**:
  - Carregou a credencial das Chaves do macOS, manteve `allows_game_usage = true` e `has_keychain_credential = true` (não apagou a credencial);
  - Após a sonda assíncrona de segundo plano falhar com `"Não foi possível conectar ao servidor."`, registrou `activation.state = "linked_offline"` (`is_offline = true`, `is_revoked = false`) sem bloquear o uso;
  - Restaurou e carregou normalmente as **2 sessões de jogo salvas**, permitiu abrir uma **3ª nova aba** (`Conta Offline 3`) e alternar para a **visão em grade (`grid`)** enquanto o servidor permanecia 100% indisponível.
- Encerramento limpo em todas as execuções (`app_run1_exit = 0`, `app_run2_exit = 0`, `server_run1_exit = 0`, `server_run2_exit = 0`).

### 3.2 Regressão da suíte #264

Executada a suíte anterior de cadastro, login, recuperação e rate limiting sobre o binário atualizado `server/target/release/idle-hub-server`:

```sh
python3 server/scripts/validate_auth_recovery.py \
  --bin server/target/release/idle-hub-server \
  --database-url postgres://idlehub:idlehub@127.0.0.1:54329/idlehub_e2e_264_reg \
  --out /tmp/validation_264_reg.json
```

Resultado: **Passou (exit 0)** — 100% das verificações da #264 (CSP estrita em `/healthz`, fluxo HTML de cadastro/login/logout/recuperação, corrida de 12 recuperações concorrentes `1×200 / 11×401`, rate limiting `429` e encerramento limpo `SIGTERM`) seguem verdes sem regressão.
