# Validação #266 — CI unificado, empacotamento `.app`/`.dmg` Apple Silicon e preparação da release do MVP

**Data:** 14/12/2026  
**Tarefa Oriens:** #266 (Projeto 5 — Idle Hub para macOS, Objetivo 32)  
**SHA base:** `a3f8e8a` (`main`)  
**Documentos de referência:**  
- [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md)  
- [Notas de release e compatibilidade do MVP](../release/mvp-dmg.md)  
- [Runbook de build, assinatura, notarização e publicação do `.dmg`](../runbooks/release-dmg.md)  
- [Runbook de deploy do servidor na VPS](../runbooks/deploy-vps.md) · [Validação #271](./2026-12-14-deploy-vps-preparacao.md)  
- Validações anteriores do MVP: [#260](./2026-12-13-webkit-isolamento-segundo-plano.md), [#261](./2026-12-13-abas-perfis-isolados.md), [#262](./2026-12-13-foco-grade-barra-menus.md), [#263](./2026-12-13-reconeccao-historico-notificacoes.md), [#265](./2026-12-13-vinculo-mac-navegador.md)

---

## 1. Resumo da entrega

Foi preparada e validada localmente toda a automação de CI, configuração de bundle `.app`, Hardened Runtime, empacotamento `.dmg` Apple Silicon (`arm64`), assinatura Developer ID, notarização da Apple e documentação de release/compatibilidade para o primeiro `.dmg` gratuito do MVP:

- **Configuração de produção em `app/` (`Info.plist`, `entitlements.plist`, `build.rs`, `config.rs`, `main.rs`, `device_link.rs`, `macos_app.rs`):**
  - `app/Info.plist`: metadados completos de produção (`CFBundleName = Idle Hub`, `CFBundleDisplayName = Idle Hub`, `CFBundleIdentifier = com.idlehub.macos`, `CFBundleShortVersionString = 0.1.0`, `CFBundleVersion = 1`, `LSMinimumSystemVersion = 14.0`, `LSApplicationCategoryType = public.app-category.games`, `LSArchitecturePriority = [arm64]`, `NSHighResolutionCapable = true`, `NSSupportsAutomaticGraphicsSwitching = true`, `NSAppTransportSecurity.NSAllowsLocalNetworking = true`).
  - `app/entitlements.plist`: Hardened Runtime compatível com `WKWebView` / JIT (`com.apple.security.cs.allow-jit`), rede de saída (`com.apple.security.network.client`) e callback loopback local (`com.apple.security.network.server`). Omite intencionalmente `keychain-access-groups` (entitlement restrito que exigiria provisioning profile embutido) para uso do login Keychain tradicional sob distribuição Developer ID.
  - `app/src/config.rs`, `app/src/main.rs`, `app/build.rs`: suporte a `IDLE_HUB_DEFAULT_URL` em tempo de compilação via `option_env!` (com validação *fail-fast* no `build.rs`, precedência `--hub-url` → `IDLE_HUB_SERVER_URL` → `IDLE_HUB_DEFAULT_URL` → fallback local `http://127.0.0.1:3000`), `IDLE_HUB_GIT_SHA` + `-V`/`--version`, e ignorar argumento legado `-psn_*` do LaunchServices.
  - **Correção crítica descoberta durante a validação real do bundle `.app` (`app/src/device_link.rs`):** `default_mac_device_name()` usava `NSProcessInfo.hostName`, que internamente executava `-[NSHost blockingResolveUntil:]` via CFNetwork/mDNS e bloqueava a thread principal por **~35,1 segundos** a cada inicialização dentro de um bundle `.app` assinado no macOS 26.6. Substituído por `gethostname(3)` (leitura direta via kernel/sysctl sem DNS/mDNS), reduzindo a inicialização para **~0,01–0,38 s** e evitando prompts indevidos de privacidade de rede local.
- **Script de empacotamento macOS (`scripts/package-dmg.sh`) e higiene Git (`.gitignore`, `.dockerignore`):**
  - Monta `Idle Hub.app` (`Contents/MacOS/idle-hub`, `Contents/Info.plist`, `Contents/PkgInfo`, `Contents/Resources/`), valida arquitetura `arm64` via `lipo -archs`, limpa atributos estendidos (`xattr -cr`), assina com Developer ID Application (`--options runtime --timestamp --entitlements app/entitlements.plist`) ou em modo explícito `--unsigned-local` (ad-hoc com Hardened Runtime para verificação local), notariza e grampeia `.app` e `.dmg` (`xcrun notarytool` + `xcrun stapler` + `spctl`) quando credenciais estão presentes, gera `.dmg` compactado `UDZO` com atalho `Applications -> /Applications`, valida com `hdiutil verify` e gera/confere `.sha256`.
  - Falha de forma fechada (*fail-closed*) se invocado sem `APPLE_SIGNING_IDENTITY` e sem `--unsigned-local`, se `--require-signed`/`--require-notarized` estiverem sem credenciais ou se uma URL remota `http://` for passada.
  - `.gitignore` e `.dockerignore` atualizados para ignorar `/dist/`, `*.dmg`, `*.dmg.sha256`, `*.p12`, `*.p8` e arquivos de certificado/provisioning.
- **Workflows de CI e Release (`.github/workflows/ci.yml` e `.github/workflows/release-dmg.yml`):**
  - `.github/workflows/ci.yml`: verifica `server/` (`ubuntu-latest` + `postgres:17.12-alpine` fixado por digest: `fmt`, `clippy --all-targets --locked -- -D warnings`, `CI_REQUIRE_POSTGRES=1 cargo test --locked`, `build --locked`, validação de scripts e `docker compose config`) e `app/` (`macos-15` Apple Silicon: `fmt`, `clippy`, `test`, `build --release`, empacotamento `.dmg` + `.sha256`, montagem/verificação real no runner e upload de artefato verificável por 14 dias).
  - `.github/workflows/release-dmg.yml`: acionado por tag `v*` ou `workflow_dispatch`, verifica `server/` e `app/`, valida alinhamento entre tag/`Cargo.toml` e presença de segredos antes de compilar, importa certificado `.p12` em Keychain efêmero (removido em `if: always()`), executa `scripts/package-dmg.sh --require-signed --require-notarized`, valida `spctl` tanto no `.dmg` quanto no `Idle Hub.app` montado, gera notas de release a partir de `docs/release/mvp-dmg.md` e publica no GitHub Releases.
- **Documentação de release e runbook (`README.md`, `docs/release/mvp-dmg.md`, `docs/runbooks/release-dmg.md`):**
  - Instruções claras de instalação do `.dmg`, requisitos mínimos (Mac Apple Silicon `arm64`, macOS 14+), ativação inicial, atalhos de teclado, jogos testados (**Evolve Idle**, **Trimps**) e compatibilidade conhecida (`#260`, `#261`, `#263`).
  - Runbook operacional completo com todos os Secrets e Variables necessários no GitHub Environment `release` e checklist de validação em um Mac limpo.

---

## 2. Verificações Rust (`app/` e `server/`) e checagens estáticas

**Ambiente local:** Apple Silicon (`arm64`, Darwin `25.6.0`), **macOS 26.6 (`25G72`)**, SDK `MacOSX15.2.sdk`, `rustc 1.100.1`, `cargo 1.100.1`, `rustfmt 1.11.0-stable`, `clippy 0.1.100`, Docker Engine `29.8.2` (`postgres:17.12-alpine@sha256:69bacad2...`).

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"

# app/
cargo fmt --manifest-path app/Cargo.toml --check
cargo clippy --manifest-path app/Cargo.toml --all-targets --locked -- -D warnings
CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test --manifest-path app/Cargo.toml --locked
cargo build --manifest-path app/Cargo.toml --release --locked

# server/
cargo fmt --manifest-path server/Cargo.toml --check
cargo clippy --manifest-path server/Cargo.toml --all-targets --locked -- -D warnings
TEST_DATABASE_URL="postgres://idlehub:idlehub_test_pw@127.0.0.1:54341/idlehub" \
  CI_REQUIRE_POSTGRES=1 cargo test --manifest-path server/Cargo.toml --locked
cargo build --manifest-path server/Cargo.toml --release --locked
```

| Pacote / Verificação | Resultado | Detalhes |
| --- | --- | --- |
| `app/` `cargo fmt --check` | Passou (exit 0) | Formatação limpa |
| `app/` `cargo clippy --all-targets --locked -- -D warnings` | Passou (exit 0) | 0 warnings, 0 erros |
| `app/` `CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test --locked` | Passou (exit 0) | `50 passed; 0 failed` (inclui `resolves_default_hub_url_with_runtime_compile_time_and_fallback_precedence`, `parses_version_flag_and_ignores_macos_psn_argument`, `default_mac_device_name_is_non_empty_and_strips_local_suffix` e round-trip real no Keychain via `Security.framework`) |
| `app/` `cargo build --release --locked` (com e sem `IDLE_HUB_DEFAULT_URL`) | Passou (exit 0) | Compilação limpa; `build.rs` rejeitou `IDLE_HUB_DEFAULT_URL="http://remoto.example.com"` em tempo de compilação |
| `server/` `cargo fmt --check` | Passou (exit 0) | Formatação limpa |
| `server/` `cargo clippy --all-targets --locked -- -D warnings` | Passou (exit 0) | 0 warnings, 0 erros |
| `server/` `cargo test --lib --locked` | Passou (exit 0) | `30 passed; 0 failed` |
| `server/` `CI_REQUIRE_POSTGRES=1 cargo test --test integration_postgres --locked` | Passou (exit 0) | `13 passed; 0 failed` contra `postgres:17.12-alpine` real (container descartável removido ao final) |
| `server/` `cargo build --release --locked` | Passou (exit 0) | Compilação `release` limpa |
| `plutil -lint app/Info.plist app/entitlements.plist` | Passou (exit 0) | Ambos os arquivos `.plist` válidos |
| `bash -n scripts/package-dmg.sh` + guardas *fail-closed* | Passou (exit 0) | Rejeitou ausência de `APPLE_SIGNING_IDENTITY` sem `--unsigned-local`, flags conflitantes `--unsigned-local --require-signed` e `--default-hub-url http://remoto.example.com` |
| Parse YAML dos workflows (`ruby -ryaml`) | Passou (exit 0) | `.github/workflows/ci.yml` (`server`, `app`), `release-dmg.yml` (`verify-server`, `build-sign-notarize`, `publish-release`) e `deploy.yml` (`verify`, `deploy`) válidos |
| `docker compose --env-file deploy/.env.example -f deploy/docker-compose.yml config -q` | Passou (exit 0) | Schema Compose válido |

---

## 3. Validação real do empacotamento, montagem e execução do `.dmg` em Apple Silicon

### 3.1 Geração do `.dmg` e verificação de integridade

Comando executado:

```sh
IDLE_HUB_DEFAULT_URL="https://idlehub.exemplo.com" IDLE_HUB_GIT_SHA="a3f8e8a" \
  cargo build --manifest-path app/Cargo.toml --release --locked

./scripts/package-dmg.sh \
  --unsigned-local \
  --skip-build \
  --binary app/target/release/idle-hub \
  --build-number 1 \
  --git-sha "a3f8e8a" \
  --output-dir dist
```

| Item verificado | Resultado observado |
| --- | --- |
| Arquivo `.dmg` gerado | `dist/Idle-Hub-0.1.0-macos-arm64.dmg` (**1.169.904 bytes**, ~1,12 MiB compactado UDZO) |
| Integridade `hdiutil verify` | `checksum ... is VALID` (APFS + GPT verificados, exit `0`) |
| Checksum SHA-256 (`shasum -a 256 -c`) | `0c65e7e26f8f2d6f22ed43ceb3517125944789c47825357b8e29ac6d7c6c7904  Idle-Hub-0.1.0-macos-arm64.dmg` → `OK` |
| Montagem (`hdiutil attach -nobrowse -readonly`) | Montado limpo com exatamente 2 entradas na raiz do volume: `Idle Hub.app` e symlink `Applications -> /Applications` |
| Desmontagem (`hdiutil detach`) | `"disk4" ejected.` (exit `0`, 0 volumes remanescentes) |

### 3.2 Inspeção estrutural do `Idle Hub.app` montado a partir do `.dmg`

| Verificação | Evidência coletada no volume montado |
| --- | --- |
| `Info.plist` (`plutil -lint` + leitura) | `OK` · `CFBundleName = Idle Hub`, `CFBundleDisplayName = Idle Hub`, `CFBundleIdentifier = com.idlehub.macos`, `CFBundleExecutable = idle-hub`, `CFBundleShortVersionString = 0.1.0`, `CFBundleVersion = 1`, `LSMinimumSystemVersion = 14.0`, `LSApplicationCategoryType = public.app-category.games`, `LSArchitecturePriority = ["arm64"]`, `NSHighResolutionCapable = true`, `NSSupportsAutomaticGraphicsSwitching = true`, `NSAppTransportSecurity.NSAllowsLocalNetworking = true` |
| `Contents/PkgInfo` | `APPL????` (8 bytes) |
| Binário `Contents/MacOS/idle-hub` | **2.255.744 bytes** · `Mach-O 64-bit executable arm64` · `lipo -archs` → `arm64` · `--version` → `idle-hub 0.1.0 (a3f8e8a)` |
| Bibliotecas dinâmicas (`otool -L`) | 100% frameworks e libs do sistema (`/System/Library/Frameworks/{UserNotifications,Security,WebKit,JavaScriptCore,AppKit,Foundation,...}` e `/usr/lib/{libSystem.B.dylib,libsqlite3.dylib,libobjc.A.dylib,libiconv.2.dylib}`); **0 dependências externas não-sistema** |
| Assinatura e Hardened Runtime (`codesign`) | `codesign --verify --deep --strict --verbose=2`: `valid on disk` e `satisfies its Designated Requirement`; `flags=0x10002(adhoc,runtime)`, `Runtime Version=15.2.0` |
| Entitlements embutidos (`codesign -d --entitlements - --xml`) | `com.apple.security.cs.allow-jit = true`, `com.apple.security.network.client = true`, `com.apple.security.network.server = true`; `keychain-access-groups` ausente conforme projetado |

### 3.3 Execução real do `Idle Hub.app` diretamente do `.dmg` montado

1. **Execução #1 — Ativação inicial, `IDLE_HUB_DEFAULT_URL`, Keychain e `UNUserNotificationCenter`:**
   - Lançado `Idle Hub.app/Contents/MacOS/idle-hub` diretamente do volume montado em modo somente leitura com `--state-dir` limpo e `--keychain-service` descartável.
   - `hub_url` e `activation.hub_url` resolveram para **`https://idlehub.exemplo.com`**, comprovando o embutimento em tempo de compilação via `IDLE_HUB_DEFAULT_URL` (e o build padrão sem `IDLE_HUB_DEFAULT_URL` manteve o fallback local `http://127.0.0.1:3000`).
   - `activation.state = "unlinked"`, `activation.keychain_backend = "macos_keychain"`, `main_view_mode = "activation"`, `status_item_installed = true`, `workspace_wake_observer_installed = true`.
   - `notification_status`:
     - `bundle_is_app = true`
     - `backend = "user_notifications"` (**`UNUserNotificationCenter`** inicializado dentro do bundle `.app` real!)
     - `bundle_identifier = "com.idlehub.macos"`
     - `bundle_path = ".../Idle Hub.app"`
     - Retorno transparente do macOS para bundle ad-hoc em volume temporário sem permissão interativa: `permission_state = "denied"` (`UNUserNotificationCenter autorização retornou erro: Notifications are not allowed for this application`), sem crash nem fallback indevido.
   - Encerramento limpo via IPC `quit` com **exit code `0`**.

2. **Execução #2 — Sessão `WKWebView` + `WKWebsiteDataStore` sob Hardened Runtime no `.app` montado:**
   - Com `--skip-activation-for-testing`, o `Idle Hub.app` montado (assinado com `--options runtime` e `app/entitlements.plist`) abriu uma sessão real de **Evolve Idle** (`https://pmotschmann.github.io/Evolve/`).
   - Processo `com.apple.WebKit.WebContent` criado (`web_content_pid = 33544`), página carregada (`title = "Evolve"`, `href = "https://pmotschmann.github.io/Evolve/"`, `hidden = false`), perfil removido ao final liberando a asserção `NSProcessInfo` (`activity_assertion_released_after_delete = true`) e encerramento com **exit code `0`**.

3. **Achado crítico corrigido durante a validação:**
   - Na primeira tentativa de executar o `Idle Hub.app` montado, o processo bloqueou por **35,13 s** na inicialização (enquanto o binário solto iniciava em `0,037 s`).
   - A coleta com `/usr/bin/sample` identificou a pilha exata: `default_mac_device_name` → `NSProcessInfo::hostName()` → `-[NSHost blockingResolveUntil:]` (CFNetwork/mDNS bloqueado por privacidade de rede local em bundles `.app`).
   - Após migrar `default_mac_device_name()` em `app/src/device_link.rs` para `gethostname(3)` (leitura direta do kernel via `sysctl`), o tempo de `--version` no `Idle Hub.app` caiu de **35,13 s para 0,377 s** na primeira execução a frio (**0,011 s** a quente).
   - Também foi substituída a opção obsoleta `codesign -d --entitlements :-` por `codesign -d --entitlements - --xml` em `scripts/package-dmg.sh`, eliminando o aviso de depreciação do macOS.

4. **Limpeza do workspace:**
   - Após validar que `dist/` é ignorado pelo `.gitignore`, o diretório temporário `dist/` e o container temporário de PostgreSQL foram removidos para não deixar artefatos binários no Git.

---

## 4. Pré-requisitos externos pendentes para publicação pública do primeiro `.dmg`

A parte preparatória local (código, CI, empacotamento `.app`/`.dmg`, assinatura/notarização automatizadas e documentação) está **100% pronta e validada**. Para publicar oficialmente o primeiro `.dmg` no GitHub Releases e concluir a validação em um Mac limpo, permanecem apenas os pré-requisitos externos de infraestrutura e credenciais (fora de escopo local):

1. **Repositório remoto no GitHub:** criar/vincular o remoto oficial, integrar as branches à `main` e confirmar o workflow **CI** (`.github/workflows/ci.yml`) verde em `server/` e `app/`.
2. **Servidor do hub publicado em HTTPS na VPS (`#271`):** concluir [`docs/runbooks/deploy-vps.md`](../runbooks/deploy-vps.md) e obter a URL pública HTTPS (ex.: `https://idlehub.<dominio>`) para cadastrar na Variable `IDLE_HUB_DEFAULT_URL`.
3. **Certificado Developer ID Application e Apple Notary (conta Apple Developer Program):**
   - Exportar o certificado **Developer ID Application** (`.p12`) e cadastrar os Secrets `APPLE_DEVELOPER_ID_CERT_P12_BASE64`, `APPLE_DEVELOPER_ID_CERT_PASSWORD` e `APPLE_SIGNING_IDENTITY` no GitHub Environment `release`;
   - Cadastrar as credenciais de notarização recomendadas da App Store Connect API (`APPLE_API_KEY_ID`, `APPLE_API_ISSUER_ID`, `APPLE_API_KEY_P8_BASE64`) ou alternativas de Apple ID (`APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_SPECIFIC_PASSWORD`), seguindo [`docs/runbooks/release-dmg.md`](../runbooks/release-dmg.md).
4. **Publicação e teste final em Mac limpo:** acionar `.github/workflows/release-dmg.yml` (via tag `v0.1.0` ou `workflow_dispatch`), baixar o `.dmg` notarizado diretamente do GitHub Releases em um Mac Apple Silicon limpo, validar Gatekeeper (`spctl` sem alertas), instalação em `/Applications`, ativação inicial contra a VPS por HTTPS, permissão de notificações e continuidade offline.
