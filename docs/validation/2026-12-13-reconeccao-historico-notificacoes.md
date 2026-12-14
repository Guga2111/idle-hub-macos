# Validação #263 — Reconexão automática espaçada, histórico local em SQLite e notificações macOS

**Data:** 13/12/2026  
**Tarefa Oriens:** #263 (Projeto 5 — Idle Hub para macOS, Objetivo 32)  
**SHA base:** `a250f40` (`main`)  
**Documentos de referência:**  
- [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md)  
- [Validação #260 — Isolamento, execução em segundo plano e orçamento do WebKit](./2026-12-13-webkit-isolamento-segundo-plano.md)  
- [Validação #261 — Abas, agrupamento por jogo e perfis isolados persistentes](./2026-12-13-abas-perfis-isolados.md)  
- [Validação #262 — Foco, grade, execução na barra de menus e navegação por teclado](./2026-12-13-foco-grade-barra-menus.md)

---

## 1. Resumo da entrega

O aplicativo nativo em `app/` (**Rust + AppKit + WebKit + SQLite**, binário `idle-hub`, `CFBundleIdentifier = com.idlehub.macos`) foi evoluído para detectar falhas de navegação, quedas do processo `WebContent` e exigência de novo login, executar reconexão automática espaçada no mesmo perfil, persistir o histórico local em SQLite, exibir estados e histórico na interface nativa, emitir notificações macOS e reavaliar sessões ao acordar da suspensão:

- **`app/src/recovery.rs`:** máquina de estados pura e determinística (`RecoveryManager`) cobrindo `Closed`, `Connecting`, `Active`, `Reconnecting` e `AttentionRequired` (`ReconnectExhausted` | `LoginRequired`), com:
  - Classificação de erros `WKNavigationDelegate` (`classify_wk_navigation_error`), ignorando cancelamentos normais (`NSURLErrorDomain -999` e `WebKitErrorDomain 102`) e tratando demais falhas e códigos HTTP `408`/`429`/`5xx` como recuperáveis.
  - Backoff espaçado configurável (`2 s`, `5 s`, `15 s` por padrão; personalizável via `--reconnect-backoff-ms` para testes), tokens monotônicos de timer para cancelamento imediato sem corrida e bloqueio de tentativas extras após esgotamento ou `login_required`.
  - Detecção de login necessário (`detect_login_required`) por HTTP `401`, redirecionamento para rotas de login (`/login`, `/signin`, `/auth/login`, `/session/expired`, etc.), formulário de senha visível em contexto de autenticação após sessão saudável e indicadores explícitos de sessão expirada — sanitizando query strings antes de persistir no SQLite e sem causar falsos positivos em jogos públicos (**Evolve Idle**, **Trimps**) nem expor comandos internos do hub para as páginas.
  - Reavaliação de todas as sessões ativas no evento de retomada (`on_system_wake` + `on_wake_probe_result`), sem recarregar sessões que permanecem saudáveis.
- **`app/src/model.rs`, `app/src/storage.rs` e `app/src/hub.rs`:** nova tabela `session_events` em SQLite (`PRAGMA user_version = 2`) com índices por data/conta e `ON DELETE CASCADE` vinculada a `account_profiles(id)` e `data_store_uuid`, persistindo apenas metadados e eventos locais (`disconnected`, `reconnect_attempt`, `recovered`, `reconnect_exhausted`, `reconnect_cancelled`, `login_required`, `wake_reevaluation`) — **sem armazenar cookies, tokens de query ou dados de jogo**.
- **`app/src/notifications.rs`:** camada de notificações nativas (`NotificationSink` + `MacOsNotificationCenter`, linkando `UserNotifications.framework` em `app/build.rs`):
  - Quando executado dentro de um bundle `.app` real (`Info.plist` em `Contents/Info.plist`), inicializa `UNUserNotificationCenter` com delegate para apresentação em primeiro plano, solicita autorização, consulta `UNAuthorizationStatus` e entrega `UNNotificationRequest`s registrando confirmação ou erro.
  - Quando executado fora de um bundle `.app` (ex.: binário direto `target/release/idle-hub`), evita a exceção `NSInternalInconsistencyException` (`bundleProxyForCurrentProcess is nil`) do `UNUserNotificationCenter`, usa fallback seguro (`NSUserNotificationCenter` quando disponível / registro local) e registra explicitamente o estado `permission_state = "unbundled_binary"` e o motivo de fallback na interface de histórico e no estado de diagnóstico.
- **`app/src/macos_app.rs` e `app/src/layout.rs`:**
  - Conformidade completa com `WKNavigationDelegate` em todas as `WKWebView`s (`didStartProvisionalNavigation:`, `decidePolicyForNavigationResponse:`, `didFinishNavigation:`, `didFailProvisionalNavigation:`, `didFailNavigation:`, `webViewWebContentProcessDidTerminate:`, `didReceiveAuthenticationChallenge:`), executando inspeção DOM somente leitura e sonda de conectividade na retomada no mundo isolado **`WKContentWorld::defaultClientWorld`** (sem tocar no namespace JS da página nem expor comandos do hub).
  - Agendamento de reconexão espaçada com `NSTimer` na thread principal reutilizando **exatamente a mesma `WKWebView` e o mesmo `WKWebsiteDataStore(forIdentifier:)`**, com invalidação imediata ao encerrar sessão (`close_session`), remover perfil (`delete_account`) ou sair do app (`Sair` / `⌘Q`).
  - Observador nativo de **`NSWorkspaceDidWakeNotification`** no `NSWorkspace.sharedWorkspace().notificationCenter()`, removido limpo no encerramento.
  - Interface nativa de estado e histórico sem poluir a área do jogo: indicadores de estado por conta na sidebar (`●`, `◔`, `↻ (1/3)`, `⚠ (login)`, `⚠ (atenção)`, `○`), bordas/badges nos quadros da grade, indicador de atenção na barra de menus (`IdleHub (N · !A)`), e painel nativo **Histórico de sessões** acessível pela sidebar, menu **Visualizar → Histórico de sessões (`⌘Y`)** e menu da barra de menus (ocultando todas as `WKWebView`s com `setHidden(true)` enquanto aberto e retornando limpo com `Esc`).
- **`app/scripts/validate_recovery_history_notifications.py`:** suíte ponta a ponta reproduzível com servidor HTTPS loopback controlado (certificado TLS efêmero + `--trust-loopback-tls-for-testing` restrito a `127.0.0.1`/`localhost`/`::1`) validando todos os critérios da #263 no binário real `idle-hub`.

---

## 2. Verificações de formatação, lint, testes unitários e build

Executadas a partir de `app/` no worktree da tarefa:

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cd app
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build
cargo build --release
```

| Verificação | Resultado | Detalhes |
| --- | --- | --- |
| `cargo fmt --check` | Passou (exit 0) | Formatação limpa em todos os arquivos Rust |
| `cargo clippy --all-targets -- -D warnings` | Passou (exit 0) | 0 warnings, 0 erros |
| `cargo test` | Passou (exit 0) | `37 passed; 0 failed` (`config`, `control`, `hub`, `layout`, `notifications`, `recovery`, `storage`, `url_policy`) |
| `cargo build` | Passou (exit 0) | Compilação `dev` limpa com `Info.plist` e `UserNotifications.framework` |
| `cargo build --release` | Passou (exit 0) | Binário `app/target/release/idle-hub` validado na suíte #263 e nas regressões #261 e #262 |

### Cobertura dos novos testes automatizados (`cargo test`)

- **Máquina de estados e backoff espaçado (`recovery::tests`):** verifica agendamento progressivo (`2000ms -> 5000ms -> 15000ms`), supressão de falhas duplicadas enquanto um timer aguarda, reutilização do mesmo perfil (`data_store_uuid`) e registro ordenado de `disconnected` → `reconnect_attempt` → `recovered`.
- **Cancelamento ao encerrar sessão (`recovery::tests`):** verifica invalidação de timer (`CancelTimer`), registro de `reconnect_cancelled`, incremento de `cancelled_retries_count` e descarte silencioso caso um token antigo dispare após o fechamento.
- **Esgotamento de tentativas e notificação (`recovery::tests`, `notifications::tests`):** verifica transição para `AttentionRequired(ReconnectExhausted)` após esgotar o cronograma, ausência de tentativa extra e disparo de `NotificationKind::ReconnectExhausted`.
- **Detecção de login necessário sem quebrar jogos públicos (`recovery::tests`):** confirma falso positivo zero em jogos públicos (**Evolve Idle**), detecção em HTTP `401`, redirecionamento para `/auth/login` com sanitização de query secreta, modal de senha em SPA após sessão saudável, texto explícito de sessão expirada, deduplicação de notificação e recuperação automática após re-login.
- **Reavaliação no evento de wake (`recovery::tests`):** valida disparo de `ProbeSessionHealth` apenas para sessões ativas (nunca encerradas), preservação de sessão saudável, recuperação de sessão degradada no sleep e gravação de `wake_reevaluation` + `disconnected` no SQLite.
- **Histórico em SQLite (`storage::tests`):** confirma esquema com apenas 4 tabelas de metadados/histórico do hub (`account_profiles`, `app_state`, `game_groups`, `session_events`), persistência e ordenação mais-recente-primeiro após reabertura, filtro por conta e limpeza em cascata ao remover perfil.
- **Configuração, atalhos e IPC (`config::tests`, `layout::tests`, `control::tests`):** valida `--reconnect-backoff-ms`, `--trust-loopback-tls-for-testing`, atalho `⌘Y` sem conflitos no menu principal e novos comandos de controle.

---

## 3. Validação ponta a ponta em execução real do app (suíte #263)

**Comando executado:**

```sh
python3 app/scripts/validate_recovery_history_notifications.py \
  --bin app/target/release/idle-hub \
  --out /tmp/validation_263_final.json
```

**Ambiente:** Apple Silicon (`arm64`), macOS 26.6, binário `app/target/release/idle-hub` (`CFBundleIdentifier = com.idlehub.macos`), `--scheduling-policy none`, `--reconnect-backoff-ms 700,1400,2200`, `--trust-loopback-tls-for-testing`, contra servidor HTTPS local controlado (`https://127.0.0.1:64954`).

### 3.1 Comprovação dos 3 critérios de aceite (Oriens #263)

#### Critério 1 — Recuperação automática espaçada na mesma sessão/perfil e histórico local em SQLite

- **Falha HTTP 503 controlada:** após abrir `Conta Recuperável` (`data_store_uuid = 51187f8a-408a-4eaf-8bf4-ce87104a7261`, `webview_instance_id = 1`) e gravar cookie, `localStorage` e `IndexedDB`, o servidor passou a responder `503` nas 2 primeiras requisições e `200` na 3ª.
  - O app detectou a queda, executou a tentativa `1/3` após **`0,728 s`** (backoff `700 ms`) e a tentativa `2/3` após **`1,422 s`** (backoff `1400 ms`), recuperando automaticamente para `active`.
  - Confirmados: **mesmo `webview_instance_id` (`1`)**, **mesmo `data_store_uuid`**, e preservação integral de cookie, `localStorage` e `IndexedDB`.
  - SQLite `session_events` registrou em ordem: `disconnected` → `reconnect_attempt` → `reconnect_attempt` → `recovered`.
- **Crash real do processo `com.apple.WebKit.WebContent`:** o processo `WebContent` da mesma conta (`PID 37155`) foi encerrado com `SIGKILL`, acionando o callback nativo `webViewWebContentProcessDidTerminate:`.
  - O app detectou o encerramento, agendou reconexão espaçada e recuperou automaticamente em novo processo `WebContent` (`PID 37167`) mantendo o **mesmo `webview_instance_id` (`1`)**, o **mesmo `data_store_uuid`** e os dados de perfil intactos.

#### Critério 2 — Cancelamento ao encerrar sessão e notificação macOS em esgotamento / login necessário

- **Esgotamento de tentativas (`Conta Esgotada`):** com o servidor em `503` permanente, o app executou exatamente as 3 tentativas espaçadas (`4` requisições no total: 1 queda inicial + 3 tentativas), entrou em `attention_required` (`reconnect_exhausted`), não realizou nenhuma 4ª tentativa nos `2,6 s` seguintes, gravou `disconnected → reconnect_attempt ×3 → reconnect_exhausted` no SQLite e disparou notificação macOS (`Idle Hub — Atenção necessária`).
- **Cancelamento ao encerrar (`Conta Cancelada`):** com a tentativa `2/3` (timer de `1400 ms`) pendente, `close_session` cancelou o timer imediatamente (`cancelled_retries_count = 1`), registrou `reconnect_cancelled` no SQLite e manteve **0 novas requisições** ao servidor durante `2,4 s` de observação pós-encerramento (`hits_at_close = 2`, `hits_after_2_4s_wait = 2`).
- **Login necessário (`Conta Login Redirect` e `Conta HTTP 401`):**
  - Redirecionamento `302 → /login?expired=1&token=secret_should_not_persist` com formulário de senha/banner de sessão expirada mudou o estado imediatamente para `attention_required` (`login_required`), emitiu notificação macOS (`Idle Hub — Login necessário`), não entrou em loop de reload e voltou automaticamente para `active` (`recovered`) após retorno à URL do jogo.
  - Resposta HTTP `401` direta também disparou `login_required` + notificação macOS imediatamente.
- **Notificações fora de bundle `.app` vs dentro de bundle `.app`:**
  - No binário direto (`app/target/release/idle-hub`): `bundle_is_app = false`, `permission_state = "unbundled_binary"`, fallback `ns_user_notification_center` com motivo claro registrado na UI e no JSON de diagnóstico, sem crash.
  - Em bundle temporário `Idle Hub.app` (`Contents/MacOS/idle-hub` + `Contents/Info.plist`): `bundle_is_app = true`, `backend = "user_notifications"` (`UNUserNotificationCenter`), `bundle_identifier = "com.idlehub.macos"`, registrando transparentemente o retorno de permissão do macOS (`permission_state = "not_determined"`, `UNErrorDomain erro 1` por não possuir assinatura/autorização de bundle instalado).

#### Critério 3 — Retomada após suspensão (`NSWorkspaceDidWakeNotification`) e painel nativo de histórico

- **Observador real de wake:** `workspace_wake_observer_installed = true`. Ao postar `NSWorkspaceDidWakeNotification` no `NSWorkspace.sharedWorkspace().notificationCenter()` com 3 sessões ativas simultâneas:
  - `Conta Recuperável` (servidor saudável): recebeu `wake_reevaluation` no SQLite e permaneceu `active` **sem recarregar**, preservando `window.__ih263_wake_nonce = "alive-across-wake"` em RAM.
  - `Conta Login Redirect` (simulada em falha `503` durante o sleep, voltando após 1 tentativa): sonda assíncrona em `WKContentWorld::defaultClientWorld` detectou a falha, disparou reconexão espaçada e recuperou automaticamente para `active`.
  - `Conta Wake Expirada` (simulada em HTTP `401` durante o sleep): sonda detectou `401` e marcou imediatamente `attention_required` (`login_required`) + notificação macOS.
- **Painel de Histórico (`⌘Y` / `Esc`) e higiene do SQLite:**
  - `⌘Y` abriu o painel nativo (`main_view_mode = "history"`, `showing_history = true`), ocultando 100% das `WKWebView`s (`visible_webview_account_ids = []`), e `Esc` retornou à visão do jogo sem recarregar.
  - Inspeção direta do arquivo `idle-hub.sqlite3` após encerramento confirmou apenas as 4 tabelas do hub (`account_profiles`, `app_state`, `game_groups`, `session_events`), **25 eventos** persistidos integralmente na reabertura do app (Run 2) e **0 vazamentos** de cookies, tokens de query (`secret_should_not_persist`) ou dados do jogo.

---

## 4. Regressão das suítes anteriores (#261 e #262)

Ambas as suítes ponta a ponta anteriores foram executadas sobre o mesmo binário `app/target/release/idle-hub` com jogos públicos reais (**Evolve Idle** e **Trimps**), comprovando ausência de regressões e zero falsos positivos na detecção de login:

| Suíte | Comando | Resultado |
| --- | --- | --- |
| Regressão #261 (abas, HTTPS, limite 4/4, isolamento e reinício) | `python3 app/scripts/validate_tabs_profiles.py --bin app/target/release/idle-hub --out /tmp/validation_261_regression.json` | **Passou (exit 0)** |
| Regressão #262 (foco, grade 2×2, barra de menus, minimizado/oculto, teclado e `⌘Q`) | `python3 app/scripts/validate_focus_grid_menubar.py --bin app/target/release/idle-hub --out /tmp/validation_262_regression.json` | **Passou (exit 0)** |
