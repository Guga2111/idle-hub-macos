# Validação #271 — Preparação local do deploy manual do servidor na VPS

**Data:** 14/12/2026  
**Tarefa Oriens:** #271 (Projeto 5 — Idle Hub para macOS, Objetivo 32)  
**SHA base:** `2f59986f0cffeb5e679ff2ab6cde52ce2ffb6500` (`main`)  
**Documentos de referência:**  
- [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md)  
- [Runbook de deploy na VPS](../runbooks/deploy-vps.md)  
- [Validação #264 — Serviço web de cadastro, login e recuperação sem e-mail](./2026-12-13-servidor-auth-recuperacao.md)  
- [Validação #265 — Vínculo do Mac pelo navegador padrão, Keychain e continuidade offline](./2026-12-13-vinculo-mac-navegador.md)

---

## 1. Resumo da entrega

Foi preparada toda a infraestrutura de código, containerização, automação de deploy manual e documentação operacional para publicar `server/` (**Axum + PostgreSQL**) na VPS a partir da `main`:

- **Identificação da versão pelo SHA e healthcheck nativo em `server/`:**
  - `server/src/config.rs`: adiciona `git_sha` ao `ServerConfig`, resolvendo `IDLE_HUB_GIT_SHA` em tempo de execução com fallback para o valor embutido em tempo de compilação (`option_env!("IDLE_HUB_GIT_SHA")`) e padrão `"unknown"`, validando tamanho e conjunto seguro de caracteres ASCII.
  - `server/src/web/mod.rs` e `server/src/web/api.rs`: propaga `git_sha` no `AppState` e inclui o campo `"git_sha"` em `GET /healthz` tanto no estado saudável (`200 OK`, `database: "ok"`) quanto degradado (`503 Service Unavailable`, `database: "error"`), mantendo `"version"` e os cabeçalhos de segurança.
  - `server/src/healthcheck.rs` e `server/src/main.rs`: adiciona os flags `--healthcheck [--expect-sha <sha>]` e `--version`, além de registrar `version` e `git_sha` no log estruturado de inicialização. O `--healthcheck` executa sonda HTTP loopback em `/healthz` sem depender de `curl`/`wget` dentro do container.
- **Containerização isolada e reproduzível:**
  - `server/Dockerfile`: build multi-stage com imagens base fixadas por digest multi-arquitetura (`rust:1.100.1-bookworm@sha256:e8e9a265...` → `debian:bookworm-slim@sha256:e67eeead...`), cache de dependências por `Cargo.lock`, embutimento de migrations (`sqlx::migrate!`) e assets (`include_str!`), cópia somente leitura de `migrations/` em `/app/migrations`, injeção de `IDLE_HUB_GIT_SHA` e verificação `--version | grep -F "(${IDLE_HUB_GIT_SHA})"` durante o próprio build, execução como usuário não-root `10001:10001`, rótulo OCI `org.opencontainers.image.revision` e `HEALTHCHECK CMD ["/usr/local/bin/idle-hub-server", "--healthcheck"]`.
  - `.dockerignore` e `server/.dockerignore`: excluem `.git`, `app/`, `docs/`, `target/`, `.env*`, testes e scripts do contexto de build.
  - `deploy/docker-compose.yml`: projeto próprio `name: idle-hub` com serviços dedicados `idle-hub-postgres` (`postgres:17.12-alpine@sha256:69bacad2...`) e `idle-hub-server`, rede estritamente privada `idle_hub_internal` (`internal: true`) sem expor a porta `5432` no host, rede `idle_hub_edge` com publicação restrita a `127.0.0.1:${IDLE_HUB_HOST_PORT:-3000}:3000`, volume nomeado dedicado `idle_hub_postgres_data`, `read_only: true`, `cap_drop: [ALL]`, `no-new-privileges:true`, limites de recursos e rotação de logs.
  - `deploy/.env.example`, `server/.env.example`, `deploy/nginx/idle-hub.conf.example` e `.gitignore`: todas as variáveis documentadas sem credenciais versionadas no Git, `.gitignore` bloqueando `deploy/.env*` (exceto `.env.example`) e modelo Nginx configurado com `X-Real-IP $remote_addr` / `X-Forwarded-For $remote_addr`, logs sem query string e HSTS.
- **Script de deploy e workflow manual no GitHub Actions:**
  - `scripts/deploy.sh`: subcomandos `build`, `publish` e `verify-https`, seguindo o padrão da software house (validação estrita de entradas, envio da imagem via `docker save | gzip | ssh vps 'gunzip | docker load'`, escrita remota de `.env.next` com `umask 077`, guarda contra divergência da tag `:latest`, `up -d --wait`, validação de `/healthz` + `git_sha` no container, em loopback e por HTTPS público, preservação de `idle-hub-server:previous` e `.previous-sha`, além de rollback automático opt-in via `ROLLBACK_COMPATIBLE_PAIR`).
  - `.github/workflows/deploy.yml`: acionamento exclusivo via `workflow_dispatch`, falha explícita fora de `refs/heads/main`, `concurrency` (`cancel-in-progress: false`), job `verify` com PostgreSQL 17 real executando `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings` e `CI_REQUIRE_POSTGRES=1 cargo test --locked`, e job `deploy` com SSH estrito (`StrictHostKeyChecking yes` + secret `VPS_KNOWN_HOSTS`) e limpeza de credenciais temporárias (`if: always()`).
- **Runbook operacional:**
  - [`docs/runbooks/deploy-vps.md`](../runbooks/deploy-vps.md): cobre pré-requisitos de infraestrutura, acionamento manual na `main`, conferência de versão/SHA por HTTPS, verificações de prontidão e persistência, backup (`pg_dump -Fc`) e restauração (`pg_restore --single-transaction`), e rollback seguro (compatível e com restauração de banco).

---

## 2. Verificações Rust (`server/`) e checagens estáticas

Executadas localmente em Apple Silicon (`arm64`), `rustc 1.100.1`, contra instância temporária de PostgreSQL `17.12-alpine` (`127.0.0.1:54339`):

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"

cargo fmt --manifest-path server/Cargo.toml --check
cargo clippy --manifest-path server/Cargo.toml --all-targets --locked -- -D warnings
TEST_DATABASE_URL="postgres://idlehub:idlehub_test_pw@127.0.0.1:54339/idlehub" \
  CI_REQUIRE_POSTGRES=1 cargo test --manifest-path server/Cargo.toml --locked
cargo build --manifest-path server/Cargo.toml --locked
```

| Verificação | Resultado | Detalhes |
| --- | --- | --- |
| `cargo fmt --check` | Passou (exit 0) | Formatação limpa em todo `server/` |
| `cargo clippy --all-targets --locked -- -D warnings` | Passou (exit 0) | 0 warnings, 0 erros |
| `cargo test --lib` (unitários `src/lib.rs`) | Passou (exit 0) | `30 passed; 0 failed` (inclui `config::tests::resolves_and_validates_git_sha` e 3 novos testes em `healthcheck::tests`) |
| `cargo test --test integration_postgres` (PostgreSQL 17 real) | Passou (exit 0) | `13 passed; 0 failed` (inclui verificação de `git_sha`, `version` e `healthcheck::run_healthcheck` em `healthz_and_security_headers`) |
| `cargo build --locked` | Passou (exit 0) | Compilação `dev` limpa |
| `bash -n scripts/deploy.sh` + guardas de entrada | Passou (exit 0) | Sintaxe válida; rejeitou SHA curto (`exit 1`) e URL `http://` em `verify-https` (`exit 1`) |
| Parse YAML `.github/workflows/deploy.yml` (`ruby -ryaml`) | Passou (exit 0) | Gatilho exclusivo `workflow_dispatch`, `concurrency` (`cancel-in-progress: false`), jobs `["verify", "deploy"]` |
| `docker compose --env-file deploy/.env.example -f deploy/docker-compose.yml config -q` | Passou (exit 0) | Schema Compose válido sem alertas |

---

## 3. Validação local completa do stack Docker Compose

**Ambiente:** Docker Engine `29.8.2` + Docker Compose `v5.5.0` (OrbStack `linux/arm64`), usando o fluxo idêntico ao de produção (`scripts/deploy.sh build` + `deploy/docker-compose.yml` + arquivo `.env` temporário em `/tmp/idle-hub-271.env` com `chmod 600` e senha gerada via `openssl rand -hex 24`, removido ao final).

### 3.1 Build das imagens Docker marcadas por SHA

Foram construídas duas imagens para validar também a transição de versão e rollback:

```sh
IMAGE_TAG=2f59986f0cffeb5e679ff2ab6cde52ce2ffb6500 ./scripts/deploy.sh build
IMAGE_TAG=1111111111111111111111111111111111111111 ./scripts/deploy.sh build
```

- **Achado corrigido durante a validação:** na primeira tentativa de build, o cache de dependências do Cargo manteve a marca de tempo mais recente do stub `fn main() {}` em relação aos arquivos copiados de `src/`. O `server/Dockerfile` foi corrigido com `cargo clean --release -p idle-hub-server`, `touch src/lib.rs src/main.rs` e verificação obrigatória `/workspace/server/target/release/idle-hub-server --version | grep -F "(${IDLE_HUB_GIT_SHA})"` no estágio `builder`.
- **Resultado após correção:**
  - `idle-hub-server:2f59986f0cffeb5e679ff2ab6cde52ce2ffb6500`: **146 MB**, `--version` → `idle-hub-server 0.1.0 (2f59986f0cffeb5e679ff2ab6cde52ce2ffb6500)`, rótulo OCI `org.opencontainers.image.revision` verificado, `HEALTHCHECK` do tipo `CMD`.
  - `idle-hub-server:1111111111111111111111111111111111111111`: **146 MB**, build incremental reutilizando o cache de dependências em **6,4 s**, `--version` → `idle-hub-server 0.1.0 (1111111111111111111111111111111111111111)`.

### 3.2 Isolamento, `/healthz` com `git_sha` e cabeçalhos de segurança

Com o stack subido via `IDLE_HUB_IMAGE_TAG=2f59986f... docker compose --env-file /tmp/idle-hub-271.env -f deploy/docker-compose.yml up -d --wait`:

- `idle-hub-postgres` ficou `healthy` em `6,4 s`; `idle-hub-server` ficou `healthy` em `11,3 s`.
- **Isolamento do banco:** `docker port idle-hub-postgres` retornou vazio (porta `5432` **não publicada** no host); container anexado exclusivamente à rede `idle_hub_internal` com `Internal = true`.
- **Isolamento da aplicação:** `docker port idle-hub-server` confirmou `3000/tcp -> 127.0.0.1:18085` (somente loopback); `Config.User = 10001:10001` (não-root); `HostConfig.ReadonlyRootfs = true`.
- **Sonda interna e `/healthz` HTTP:**
  - `docker exec idle-hub-server /usr/local/bin/idle-hub-server --healthcheck --expect-sha 2f59986f0cffeb5e679ff2ab6cde52ce2ffb6500` retornou exit `0`.
  - `GET http://127.0.0.1:18085/healthz` retornou `200 OK` com:
    ```json
    {
      "status": "ok",
      "service": "idle-hub-server",
      "database": "ok",
      "version": "0.1.0",
      "git_sha": "2f59986f0cffeb5e679ff2ab6cde52ce2ffb6500"
    }
    ```
  - Cabeçalhos de segurança confirmados (`X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, CSP sem `unsafe-inline`) e assets embutidos servidos com `200 OK` (`/assets/style.css` e `/assets/copy.js`).
- **Auditoria de logs:** log estruturado registrou `version="0.1.0" git_sha=2f59986f0cffeb5e679ff2ab6cde52ce2ffb6500` e **0 ocorrências** de `POSTGRES_PASSWORD` nos logs de todos os containers.

### 3.3 Cadastro + vínculo do Mac (PKCE S256) contra o stack containerizado

Contra `http://127.0.0.1:18085` (com `IDLE_HUB_TRUST_PROXY=true` e `X-Forwarded-For` simulando o proxy reverso):

1. Cadastro HTML via `GET /cadastro` + `POST /cadastro` (com token CSRF) para `jogadora.docker@example.com` retornou **`201 Created`** e exibiu o código de recuperação único (29 caracteres).
2. `POST /api/v1/device-links/start` com desafio PKCE `S256`, `state` e `redirect_uri` loopback (`http://127.0.0.1:49999/callback`) retornou `201 Created` apontando para `/vincular?...`.
3. `GET /vincular` exibiu CSP específica permitindo `form-action` loopback e `POST /vincular` (`action=approve` + CSRF) redirecionou `303` com `code` e `state`.
4. `POST /api/v1/device-links/exchange` com `code_verifier` retornou **`200 OK`** com token de dispositivo `ihd_...` (`device_id: a86f69d8-1211-41fc-a05e-52e5a60513f1`).
5. `GET /api/v1/devices/me` com `Authorization: Bearer ihd_...` retornou **`200 OK`** (`status: "active"`, `device_name: "MacBook Pro Compose Validation"`), e `GET /conta` listou o dispositivo vinculado.

### 3.4 Persistência do PostgreSQL entre reinícios

- Executado `docker compose restart` seguido de recriação completa dos containers sem remover volumes (`docker compose down` + `docker compose up -d --wait`).
- Após a recriação completa:
  - `GET /healthz` respondeu `200 OK` com `database: "ok"` e `git_sha: "2f59986f0cffeb5e679ff2ab6cde52ce2ffb6500"`;
  - `POST /api/v1/auth/login` da conta `jogadora.docker@example.com` retornou **`200 OK`**;
  - `GET /api/v1/devices/me` do Mac vinculado retornou **`200 OK`** (`status: "active"`).

### 3.5 Ensaio real de backup (`pg_dump`), restauração (`pg_restore`) e rollback

Executando exatamente os comandos documentados em [`docs/runbooks/deploy-vps.md`](../runbooks/deploy-vps.md):

- **Backup:** `pg_dump --format=custom --no-owner --no-privileges` gerou arquivo de **17.577 bytes** (`sha256: 5b71f97be6d2a12575fb30c7b3b61d3f6815c16fd64b163138a39cab52a9fde8`) com **36 entradas** verificadas em `pg_restore --list`.
- **Restauração:** após criar uma conta descartável pós-backup (`descartavel.pos.backup@example.com`, `201`), parar `idle-hub-server`, recriar o banco e restaurar com `pg_restore --single-transaction`:
  - `jogadora.docker@example.com` voltou a autenticar (`200 OK`);
  - o dispositivo Mac vinculado manteve-se ativo (`200 OK`);
  - `descartavel.pos.backup@example.com` deixou de existir (login retornou **`401 Unauthorized`**), provando reversão fiel ao ponto do backup.
- **Upgrade e Rollback de versão:**
  - Promoção para `1111111111111111111111111111111111111111` (`up -d --wait --force-recreate idle-hub-server`): `/healthz` passou a reportar `git_sha: "1111111111111111111111111111111111111111"` e `/api/v1/devices/me` manteve `200 OK`.
  - Rollback para `2f59986f0cffeb5e679ff2ab6cde52ce2ffb6500`: `/healthz` e `--healthcheck --expect-sha` voltaram a reportar `git_sha: "2f59986f0cffeb5e679ff2ab6cde52ce2ffb6500"` com `/api/v1/devices/me` em `200 OK`.
- **Limpeza local:** o stack temporário (`idle-hub-server`, `idle-hub-postgres`, redes `idle_hub_*`, volume `idle_hub_postgres_data`, imagens temporárias e `/tmp/idle-hub-271*`) foi removido ao fim do ensaio sem afetar nenhum outro container local em execução no Docker/OrbStack.

---

## 4. Pré-requisitos pendentes para o acionamento manual em produção

A parte preparatória local está 100% validada. Para concluir a publicação efetiva na VPS real e validar em produção por HTTPS, permanecem apenas os pré-requisitos externos de infraestrutura (fora do escopo de alterações locais sem credenciais):

1. **Repositório remoto no GitHub:** configurar o `git remote` oficial do projeto, enviar a branch `main` com estas alterações integradas e habilitar proteção da branch `main`.
2. **VPS, DNS e proxy HTTPS reverso:**
   - Definir o subdomínio HTTPS (ex.: `idlehub.<dominio>`) e apontar o registro DNS para a VPS;
   - Escolher porta loopback livre (`ss -tlnp`) e configurar o vhost Nginx a partir de [`deploy/nginx/idle-hub.conf.example`](../../deploy/nginx/idle-hub.conf.example) com certificado TLS via Certbot;
   - Provisionar diretório `~/projects/idle-hub` (`chmod 700`) e `~/backups/idle-hub` (`chmod 700`), chave SSH Ed25519 dedicada e `known_hosts` conferido pela fingerprint real da VPS.
3. **GitHub Environment `production`:** cadastrar os Secrets obrigatórios (`VPS_HOST`, `VPS_USER`, `VPS_SSH_KEY`, `VPS_KNOWN_HOSTS`, `POSTGRES_DB`, `POSTGRES_USER`, `POSTGRES_PASSWORD`) e a Variable `IDLE_HUB_PUBLIC_BASE_URL` (mais variáveis opcionais como `IDLE_HUB_HOST_PORT` e `VPS_PORT`, se aplicável).
4. **Acionamento manual e confirmação final em produção:** disparar **Actions → Deploy Server (VPS) → Run workflow (`main`)**, confirmar `GET https://<dominio>/healthz` retornando o SHA publicado da `main` e validar o fluxo real de cadastro + vínculo do app macOS sobre HTTPS.
