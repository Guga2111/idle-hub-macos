# Validação #280 — Preparação da distribuição pós-MVP (`0.2.0`) e validação de catálogo/TopIdle

**Data:** 16/12/2026  
**Tarefa Oriens:** [#280](https://oriens.luisgosampaio.com/tasks?task=280) (Projeto 5 — Idle Hub para macOS)  
**SHA base:** `dbb7967a75c270b6433d8fc0caef38fa72a231dd` (`main`)  
**Ambiente local:** Apple Silicon (`arm64`), macOS 26.6 (`25G72`), `rustc 1.100.1`, `cargo 1.100.1`, Docker `postgres:17.12-alpine@sha256:69bacad2...`  
**Documentos de referência:**  
- [Notas da release (`.dmg`)](../release/mvp-dmg.md)  
- [Runbook de release `.dmg`](../runbooks/release-dmg.md) · [Runbook de deploy na VPS](../runbooks/deploy-vps.md)  
- [Validação #266 — empacotamento `.dmg`](./2026-12-14-empacotamento-dmg.md) · [Validação #267 parte 1/2 — catálogo no servidor](./2026-12-15-catalogo-servidor.md) · [Validação #267 parte 2/2 — catálogo no app](./2026-12-15-catalogo-app.md) · [Validação #268 — TopIdle](./2026-12-15-topidle-votacao.md)

---

## 1. Inventário de releases e decisão de versão (`0.2.0`)

Consultado o inventário de releases e tags do repositório (`gh release list`, `gh release view v0.1.0`, `git tag -l`):

| Item | Valor observado |
| --- | --- |
| Única release publicada | `v0.1.0` — *Idle Hub v0.1.0 (macOS Apple Silicon)* (Pre-release, publicada em `2026-12-15T01:58:59Z`) |
| Commit da `v0.1.0` | `fcaa90dffc738597538437ebff82c5fa32b7a086` (`fcaa90d`) |
| Ativos da `v0.1.0` | `Idle-Hub-0.1.0-macos-arm64.dmg` (1.175.077 bytes, `sha256:3799e3c68f85109e6add8047cddbe237fed7b9265cfd088f07edd8bce5c43ea3`) e `.sha256` |
| Metadados do bundle `v0.1.0` | `CFBundleIdentifier = com.idlehub.macos`, `CFBundleShortVersionString = 0.1.0`, `CFBundleVersion = 3` |

Como apenas a `v0.1.0` existe publicada e a `main` acumula catálogo curado (`#267`), votação/ranking no TopIdle com Foliary (`#268`), cofre local de logins (`#269`), painel lateral de lives (`#270`), redesign de Foco/Grade/barra lateral (`#273`–`#278`) e consumo de memória por aba (`#279`), a próxima distribuição cumulativa foi preparada como **`0.2.0`**:

- `app/Cargo.toml` e `app/Cargo.lock`: `idle-hub` atualizado de `0.1.0` para **`0.2.0`**.
- `app/Info.plist`: `CFBundleShortVersionString = 0.2.0`, `CFBundleVersion = 2` (sobrescrito por `GITHUB_RUN_NUMBER` no CI/release), mantendo **`CFBundleIdentifier = com.idlehub.macos`**.
- `app/src/hub_client.rs`: cabeçalho `User-Agent` passou de literal `IdleHub-macOS/0.1.0` para constante derivada de `CARGO_PKG_VERSION` (`IdleHub-macOS/0.2.0`), com teste unitário `user_agent_matches_cargo_package_version`.
- `docs/release/mvp-dmg.md`: notas cumulativas da `0.2.0` (novidades pós-MVP, atualização a partir da `v0.1.0`, atalhos completos e matriz de compatibilidade com Evolve Idle, Trimps e Foliary), mantendo o mesmo caminho consumido por `.github/workflows/release-dmg.yml`.
- `docs/runbooks/release-dmg.md`, `docs/runbooks/deploy-vps.md` e `README.md`: documentação de checagem de versão/bundle/checksum, lista de rechecagem nos artefatos pós-merge, checks pós-deploy de `/api/v1/catalog` e sequência `deploy → verificação → release`.
- `server/` não foi alterado nesta tarefa (o catálogo `2026-12-15.2` com Foliary já está na `main`).

### Preservação de identidade e dados do usuário

- `CFBundleIdentifier`: mantido em `com.idlehub.macos`.
- Diretório de estado e SQLite: mantido em `~/Library/Application Support/IdleHub/idle-hub.sqlite3` (migração aditiva `user_version` 2 → 3).
- Serviços nas Chaves do macOS: mantidos em `com.idlehub.macos.device-link` e `com.idlehub.macos.game-login`.
- Perfis WebKit (`WKWebsiteDataStore`): preservados pelos mesmos `data_store_uuid` no banco SQLite.

---

## 2. Verificações automatizadas em `app/`

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

plutil -lint app/Info.plist app/entitlements.plist
bash -n scripts/package-dmg.sh && bash -n scripts/deploy.sh

cd app
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test --locked
cargo build --release --locked
```

| Verificação | Resultado | Detalhes |
| --- | --- | --- |
| `plutil -lint app/Info.plist app/entitlements.plist` | Passou (exit 0) | Ambos válidos |
| `bash -n scripts/package-dmg.sh` e `scripts/deploy.sh` | Passou (exit 0) | Sintaxe válida |
| `app/` `cargo fmt --check` | Passou (exit 0) | Formatação limpa |
| `app/` `cargo clippy --all-targets --locked -- -D warnings` | Passou (exit 0) | 0 warnings |
| `app/` `CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test --locked` | Passou (exit 0) | **106 passed; 0 failed** (inclui `user_agent_matches_cargo_package_version` e round-trips reais no Security.framework) |
| `app/` `cargo build --release --locked` | Passou (exit 0) | Binário release gerado em `app/target/release/idle-hub` |

---

## 3. Empacotamento e validação do `.dmg` local `0.2.0`

Comando executado (reaproveitando o fluxo local existente `scripts/package-dmg.sh`):

```sh
./scripts/package-dmg.sh \
  --unsigned-local \
  --build-number 2 \
  --default-hub-url "https://idlehub.luisgosampaio.com" \
  --git-sha "dbb7967a75c270b6433d8fc0caef38fa72a231dd" \
  --output-dir dist
```

### Comparação de versão do binário, do bundle e checksum (no `.dmg` montado)

| Verificação | Valor observado | Status |
| --- | --- | --- |
| Arquivo `.dmg` | `dist/Idle-Hub-0.2.0-macos-arm64.dmg` (**1.413.468 bytes**, ~1,35 MiB) | OK |
| `shasum -a 256 -c Idle-Hub-0.2.0-macos-arm64.dmg.sha256` | `9f9810999132a5a71ec966fc30e9239435531b48997ea839e207c5a7436ed67e  Idle-Hub-0.2.0-macos-arm64.dmg: OK` | OK |
| `hdiutil verify` | `checksum ... is VALID` | OK |
| Raiz do volume montado | `Idle Hub.app` e symlink `Applications -> /Applications` | OK |
| `Info.plist` (`plutil -lint`) | `CFBundleIdentifier = com.idlehub.macos`, `CFBundleShortVersionString = 0.2.0`, `CFBundleVersion = 2`, `LSMinimumSystemVersion = 14.0` | OK |
| Binário `Contents/MacOS/idle-hub --version` | `idle-hub 0.2.0 (dbb7967a75c270b6433d8fc0caef38fa72a231dd)` (alinha com `0.2.0` do bundle) | OK |
| Arquitetura (`lipo -archs`) e tamanho | `arm64`, 2.936.016 bytes | OK |
| Assinatura (`codesign --verify --deep --strict`) | `valid on disk`, `satisfies its Designated Requirement`, `Signature=adhoc`, `Runtime Version=15.2.0`, entitlements `allow-jit`, `network.client`, `network.server` | OK |
| Execução direta do bundle montado (`--state-dir` limpo, sem `--hub-url`) | `app_version = "0.2.0"`, `hub_url = "https://idlehub.luisgosampaio.com"`, `bundle_identifier = "com.idlehub.macos"`, `bundle_is_app = true`, `exit_code = 0` | OK |

O diretório temporário `dist/` foi removido após a validação.

### O que será rechecado nos artefatos pós-merge (CI / GitHub Release)

Porque o squash merge na `main` gera um novo SHA e `GITHUB_RUN_NUMBER` próprio, os artefatos produzidos pós-merge e pela release `v0.2.0` devem rechecar os pontos documentados em [`docs/runbooks/release-dmg.md` § 5.1](../runbooks/release-dmg.md#51-o-que-rechecar-nos-artefatos-pós-merge-e-após-publicar-a-release):

1. SHA de merge na `main` idêntico ao reportado em `idle-hub --version`, nas notas da release e em `/healthz` após o deploy.
2. Checksum `.sha256` batendo com o asset publicado no GitHub Releases (`shasum -a 256 -c`).
3. Metadados do `.dmg` publicado montado: `CFBundleIdentifier == com.idlehub.macos`, `CFBundleShortVersionString == 0.2.0`, `CFBundleVersion == <GITHUB_RUN_NUMBER>` (monotônico acima de `3`, build da `v0.1.0`), `lipo -archs == arm64` e `codesign --verify --deep --strict`.
4. `IDLE_HUB_DEFAULT_URL` embutido resolvendo para `https://idlehub.luisgosampaio.com`.
5. Notas da release (`release-notes.md`) montadas corretamente a partir de `docs/release/mvp-dmg.md`.

---

## 4. Teste isolado de substituição (`v0.1.0` → `0.2.0`)

Sem tocar em `/Applications` nem no estado ou Keychain real do usuário, baixamos o `.dmg` oficial publicado da **`v0.1.0`** (`gh release download v0.1.0`) em um diretório temporário `/tmp/idle-hub-upgrade-test-*` com pasta `Applications/`, `--state-dir` e `--keychain-service` próprios:

1. **Instalação e uso da `v0.1.0` oficial:** `Idle-Hub-0.1.0-macos-arm64.dmg` validado via `.sha256`, `Idle Hub.app` copiado para `Applications/` isolada (`idle-hub 0.1.0 (fcaa90dffc738597538437ebff82c5fa32b7a086)`). Criadas 2 contas descartáveis (*Upgrade Evolve 1* e *Upgrade Trimps 1*) e modo de visualização alternado para `grid`. Encerramento limpo (`exit 0`).
   - Estado do SQLite após `v0.1.0`: `PRAGMA user_version = 2`, tabelas `['account_profiles', 'app_state', 'game_groups', 'session_events']`, 2 grupos, 2 contas.
2. **Substituição por `0.2.0`:** removido `Applications/Idle Hub.app` (`v0.1.0`) e copiado `Idle Hub.app` do `.dmg` local `0.2.0` via `ditto`, mantendo intactos o mesmo `--state-dir` e o mesmo `--keychain-service`.
3. **Abertura na `0.2.0`:**
   - `app_version = "0.2.0"`, `CFBundleIdentifier = "com.idlehub.macos"`.
   - `view_mode = "grid"` preservado automaticamente.
   - Banco migrado de forma aditiva: `PRAGMA user_version = 3`, tabela `catalog_snapshot` criada e preenchida com `version = "2026-12-15.2"`.
   - Os 2 grupos, as 2 contas e os respectivos `data_store_uuid` da `v0.1.0` permaneceram 100% intactos.
   - Nova conta *Upgrade Foliary 1* adicionada diretamente pelo catálogo sobre o banco migrado (total: 3 grupos, 3 contas), encerramento limpo (`exit 0`).
   - Diretório temporário completamente removido ao final.

---

## 5. Validação local de catálogo e TopIdle (contas descartáveis)

### 5.1 Suíte ponta a ponta (`validate_catalog.py` com build release `0.2.0`)

```sh
python3 app/scripts/validate_catalog.py --bin app/target/release/idle-hub --out /tmp/validate-catalog-020.json
```

- **Resultado:** **29/29 verificações passaram** (exit 0), com estado temporário e Keychain isolados:
  - Primeira consulta sem `If-None-Match` (`200`) grava `version = "2026-12-15.2"`, os 3 jogos de `server/assets/catalog.json` (`evolve-idle`, `trimps`, `foliary`) e o `ETag`;
  - Ao abrir o painel, revalida com `If-None-Match` (`304`) mantendo a lista e atualizando `checked_at`;
  - **Foliary** expõe exclusivamente `https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b?votar=1` (esquema `https`, host `topidle.com`, apenas `votar=1`, sem dados de conta, perfil, dispositivo ou usuário); **Evolve Idle** e **Trimps** não oferecem **Votar no TopIdle** e voto neles é recusado;
  - **Adicionar conta** no Foliary abre a URL oficial `https://foliary.com.br/` no grupo *Foliary*;
  - **Adicionar conta** em Evolve Idle abre 4/4 sessões no mesmo grupo; a 5ª é bloqueada com a mesma mensagem do fluxo manual (`Limite de 4 sessões simultâneas atingido para "Evolve Idle" (4/4 ativas)...`); Trimps segue liberado;
  - **Ranking mensal do TopIdle** entrega `https://topidle.com/jogos-idle-lancados`;
  - Cache offline: com serviço em `503` e após reabrir o app com o serviço desligado, a última lista permanece consultável com motivo de indisponibilidade, e **Adicionar conta** e **Votar no TopIdle** seguem funcionando offline.

### 5.2 Servidor real `idle-hub-server` + app `0.2.0` (`200`/`ETag`/`304`/`W/`)

`idle-hub-server` compilado da `main` e iniciado em `127.0.0.1:3928` contra um container PostgreSQL `17.12-alpine` descartável (removido ao final):

| Verificação | Resultado observado |
| --- | --- |
| `GET /healthz` | `200 OK`, `database: "ok"`, `git_sha: "dbb7967a75c270b6433d8fc0caef38fa72a231dd"` |
| `HEAD /api/v1/catalog` | `200 OK`, `content-type: application/json`, `etag: "2d767153af6e5396bf9a05bac3be69f9a53e3c7a51e16c531730b64d366138c7"`, `cache-control: public, max-age=300`, `content-length: 1115`, cabeçalhos de segurança (`nosniff`, `DENY`, `same-origin`, CSP) |
| `If-None-Match` forte (`$ETAG`) | `304` |
| `If-None-Match` fraco (`W/$ETAG`, caso `gzip` do Nginx) | `304` |
| `If-None-Match` antigo (`"antigo"`) | `200` |
| `POST /api/v1/catalog` | `405` |
| SHA-256 do corpo × `ETag` | Idênticos (`2d767153af6e5396bf9a05bac3be69f9a53e3c7a51e16c531730b64d366138c7`) |
| JSON × `server/assets/catalog.json` | Idêntico: `version = "2026-12-15.2"`, `games = ['evolve-idle', 'trimps', 'foliary']` |
| App `0.2.0` consultando o `idle-hub-server` real | `200` → grava `ETag` → revalidação `304` → `vote_on_topidle(foliary)` retorna `https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b?votar=1` |

### 5.3 Teclado, árvore de acessibilidade (AX), `User-Agent` e ranking sem cache

Executado no binário release `0.2.0` com janela visível, estado/Keychain isolados e serviço local retornando `W/"..."` no `304`:

- **Atalhos e foco:** com uma conta ativa em foco (`webview:<id>`), **`⌘K`** abre o painel **Catálogo de jogos** e coloca `first_responder = catalog_close_button` (**Voltar ao jogo**); **`Esc`** fecha o painel e devolve o foco ao jogo selecionado (`webview:<id>`).
- **Árvore de acessibilidade real (`System Events`, como o VoiceOver lê):** confirmados no painel visível os botões rotulados `Atualizar`, `Voltar ao jogo`, `Ranking mensal do TopIdle ↗` (help `Abrir o ranking mensal completo no navegador padrão (https://topidle.com/jogos-idle-lancados)`), exatamente **3** botões `Adicionar conta` (Evolve Idle, Trimps, Foliary), exatamente **1** botão `Votar no TopIdle` (help `Abrir a votação de Foliary no TopIdle pelo navegador padrão`) e o botão da barra superior `Catálogo` (`Comando K`).
- **`User-Agent`:** todas as requisições ao catálogo registraram `User-Agent: IdleHub-macOS/0.2.0`.
- **Ranking offline sem catálogo salvo:** iniciado em estado limpo sem cache com serviço inacessível (`127.0.0.1:9`), **Ranking mensal do TopIdle** seguiu funcional retornando `https://topidle.com/jogos-idle-lancados`.

### 5.4 Abertura da tela oficial de votação no TopIdle (sem votar) e ranking

- `HEAD https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b?votar=1` → `HTTP/2 200`.
- `HEAD https://topidle.com/jogos-idle-lancados` → `HTTP/2 200`.
- Aberta `https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b?votar=1` em aba limpa do navegador embutido (sem sessão autenticada e **sem clicar em nenhum botão de voto**):
  - Título: `Foliary: jogar online e avaliações | TopIdle`;
  - O TopIdle removeu `?votar=1` da barra de endereço (`https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b`) e abriu imediatamente o diálogo **`Entrar no TopIdle`** (*"Entre para votar. É a conta que garante um voto por pessoa — é o que mantém o ranking honesto."*), aguardando ação humana, sem nenhum dado da conta do jogo ou do hub preenchido ou transmitido.
- Aberto `https://topidle.com/jogos-idle-lancados` na mesma aba antes de fechá-la: `canonical = https://topidle.com/jogos-idle-lancados`, link verificado do Foliary (`https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b`) presente na lista. Nenhum voto foi enviado.

### 5.5 O que ainda depende do `.dmg` público e do deploy em produção

- Instalação real do `Idle-Hub-0.2.0-macos-arm64.dmg` baixado do GitHub Releases (com atributo `com.apple.quarantine` e Gatekeeper real) em Mac limpo e teste de substituição interativa de `v0.1.0` em `/Applications` com vínculo real no Keychain (incluindo eventual prompt de acesso ao Keychain em build ad-hoc).
- Consulta do catálogo pelo app empacotado apontando diretamente para `https://idlehub.luisgosampaio.com/api/v1/catalog` após o deploy do servidor na VPS.
- Conferência auditiva manual com VoiceOver (`⌘F5`) e confirmação humana de voto no TopIdle (se desejado em conta pessoal).

---

## 6. Estado atual de produção (somente `GET`/`HEAD`) e etapas pendentes

### 6.1 Leitura atual dos endpoints públicos (`16/12/2026 17:51 UTC`)

Executadas exclusivamente consultas `GET` e `HEAD` em `https://idlehub.luisgosampaio.com`:

| Requisição | Status | Resposta observada |
| --- | --- | --- |
| `GET https://idlehub.luisgosampaio.com/healthz` | `200 OK` | `{"status":"ok","service":"idle-hub-server","database":"ok","version":"0.1.0","git_sha":"782f34136dbfdd6fe2098314628e2620f5f14722"}` |
| `HEAD https://idlehub.luisgosampaio.com/api/v1/catalog` | `404 Not Found` | Cabeçalhos de segurança do `idle-hub-server` atrás do Nginx; endpoint ausente porque produção ainda roda `782f341` |
| `GET https://idlehub.luisgosampaio.com/api/v1/catalog` | `404 Not Found` | Corpo vazio (`Content-Length: 0`) |

Confirmado: produção continua no commit `782f341` (anterior a `ed482b5`, que criou `/api/v1/catalog`, e a `efa699d`, que adicionou o Foliary em `2026-12-15.2`).

### 6.2 Sequência sugerida e etapas pendentes (fora de escopo desta tarefa)

Ordem recomendada: **`merge do PR → deploy na VPS → verificação em produção → publicação da release v0.2.0 → conferência pós-release`**:

1. **Aprovação e squash merge do PR na `main`** (orquestrador) com CI verde em `server/` e `app/`. Anotar `<MAIN_SHA>` (`git rev-parse origin/main`).
2. **Deploy manual do servidor na VPS** (responsável autorizado): acionar **Actions → Deploy Server (VPS)** (`.github/workflows/deploy.yml`, branch `main`).
3. **Verificação em produção (checks exatos pós-deploy, somente `GET`/`HEAD`):**
   ```sh
   BASE="https://idlehub.luisgosampaio.com"

   # 1. Confirmar novo SHA da main em /healthz
   curl -fsS -D - "$BASE/healthz"
   # Esperado: HTTP 200, "database":"ok", "git_sha":"<MAIN_SHA>"

   # 2. Confirmar /api/v1/catalog com 200, ETag, 304 (forte e fraco W/) e conteúdo 2026-12-15.2
   curl -fsS -I "$BASE/api/v1/catalog"
   ETAG="$(curl -fsS -I "$BASE/api/v1/catalog" | awk -F': ' 'tolower($1)=="etag"{print $2}' | tr -d '\r')"
   curl -sS -o /dev/null -w 'strong_etag=%{http_code}\n' -H "If-None-Match: $ETAG" "$BASE/api/v1/catalog"        # 304
   curl -sS -o /dev/null -w 'weak_etag=%{http_code}\n' -H "If-None-Match: W/${ETAG#W/}" "$BASE/api/v1/catalog"  # 304
   curl -fsS "$BASE/api/v1/catalog" | python3 -m json.tool
   # Esperado: version "2026-12-15.2", games: evolve-idle, trimps, foliary (topidle_slug "foliary-a-colonia-ganha-vida-ba190b")
   ```
4. **Publicação da release `v0.2.0` do app macOS** (responsável autorizado): acionar `.github/workflows/release-dmg.yml` a partir da `main` (via tag `v0.2.0` ou `workflow_dispatch` com `publish_release=true` após opcional dry-run `publish_release=false`).
5. **Conferência pós-release dos artefatos públicos:** executar [`docs/runbooks/release-dmg.md` § 4.3, § 5.1 e § 6](../runbooks/release-dmg.md#43-como-checar-versão-bundle-assinatura-e-checksum-do-dmg) sobre o `Idle-Hub-0.2.0-macos-arm64.dmg` publicado no GitHub Releases.
