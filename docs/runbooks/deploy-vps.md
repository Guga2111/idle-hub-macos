# Runbook Operacional — Deploy Manual do Servidor Idle Hub na VPS

**Referência:** [Oriens #271](https://oriens.luisgosampaio.com/tasks?task=271) · [Oriens #280](https://oriens.luisgosampaio.com/tasks?task=280) · [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md)  
**Componentes cobertos:** `server/` (`idle-hub-server`, Rust + Axum + SQLx), `deploy/docker-compose.yml` (`idle-hub-server` + `idle-hub-postgres`), `scripts/deploy.sh`, `.github/workflows/deploy.yml` e proxy HTTPS reverso existente na VPS.

---

## 1. Visão geral da arquitetura de deploy

O servidor do Idle Hub é publicado na VPS por meio de um **workflow exclusivamente manual** (`.github/workflows/deploy.yml`, gatilho `workflow_dispatch`), restrito à branch `main`:

1. **Verificação obrigatória (`verify`):** falha imediatamente se disparado fora de `refs/heads/main`, executa `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`, todos os testes unitários e de integração contra PostgreSQL 17 real (`CI_REQUIRE_POSTGRES=1 cargo test --locked`), além de checar a sintaxe de `scripts/deploy.sh` e `deploy/docker-compose.yml`.
2. **Build reproduzível marcado pelo SHA (`deploy`):** constrói a imagem multi-stage `idle-hub-server:<github.sha>` a partir de `server/Dockerfile`, embutindo `IDLE_HUB_GIT_SHA=<github.sha>` no binário Rust e registrando o rótulo OCI `org.opencontainers.image.revision=<github.sha>`.
3. **Publicação via SSH com `known_hosts` estrito:** transmite a imagem compactada por SSH (`StrictHostKeyChecking yes`), grava `.env` na VPS com permissão `0600` (fora do Git) e aplica `deploy/docker-compose.yml` com `up -d --wait`.
4. **Verificação em três camadas:**
   - Saúde interna do container (`idle-hub-server --healthcheck --expect-sha <SHA>`);
   - Porta loopback na VPS (`http://127.0.0.1:<IDLE_HUB_HOST_PORT>/healthz`);
   - Endpoint público por HTTPS (`https://<dominio>/healthz`) a partir do runner do GitHub Actions, confirmando `status: "ok"`, `database: "ok"` e `git_sha == <SHA>`.

### Isolamento na VPS (coexistência com outros projetos)

Para não interferir em serviços já hospedados na mesma VPS (como Oriens ou outros stacks):

- **Projeto Compose próprio:** `name: idle-hub` com containers dedicados (`idle-hub-server`, `idle-hub-postgres`).
- **Rede privada do banco:** `idle-hub-postgres` participa exclusivamente da rede `idle_hub_internal` (`internal: true`) e **nunca expõe a porta `5432`** no host.
- **Exposição apenas em loopback:** `idle-hub-server` publica `127.0.0.1:${IDLE_HUB_HOST_PORT:-3000}:3000` exclusivamente para o proxy reverso local (Nginx).
- **Volume nomeado dedicado:** `idle_hub_postgres_data`, sem compartilhar diretórios ou bancos com outros projetos.
- **Endurecimento do container da aplicação:** usuário não-root (`10001:10001`), sistema de arquivos somente leitura (`read_only: true`), `cap_drop: [ALL]`, `no-new-privileges:true`, limites de CPU/memória e rotação de logs (`10m × 3`).

---

## 2. Pré-requisitos de infraestrutura (configuração única)

Antes do primeiro acionamento manual em produção, concluir todos os itens abaixo:

### 2.1 Repositório remoto no GitHub e proteção da `main`

1. Criar/vincular o repositório remoto no GitHub e enviar a branch `main`.
2. Ativar proteção na branch `main` (exigir revisão/checagens antes do merge, bloquear force-push e deleção).
3. Criar o GitHub Environment **`production`** (opcionalmente com *Required reviewers* para exigir aprovação humana antes de o job `deploy` acessar os secrets).

### 2.2 Preparação da VPS

Conectar na VPS com sua conta administrativa e verificar:

```sh
# 1. Confirmar Docker Engine e plugin Docker Compose instalados
docker --version
docker compose version

# 2. Verificar portas loopback já ocupadas na VPS (evitar colisão com Oriens/outros serviços)
ss -tlnp | grep 127.0.0.1

# 3. Criar diretório dedicado do projeto e diretório local de backups com permissão restrita
install -d -m 700 ~/projects/idle-hub
install -d -m 700 ~/backups/idle-hub
```

> [!IMPORTANT]
> Escolha para `IDLE_HUB_HOST_PORT` uma porta loopback livre confirmada no `ss -tlnp` (por exemplo `3000` ou `8085`). O Oriens utiliza normalmente `8080`.

### 2.3 Chave SSH dedicada e verificação estrita de `known_hosts`

1. Gerar um par de chaves Ed25519 dedicado exclusivamente ao deploy do Idle Hub (em máquina segura):
   ```sh
   ssh-keygen -t ed25519 -C "github-actions-idle-hub-deploy" -f ./idle-hub-deploy-key -N ""
   ```
2. Adicionar o conteúdo de `idle-hub-deploy-key.pub` em `~/.ssh/authorized_keys` do usuário de deploy na VPS (usuário com permissão no grupo `docker`).
3. Obter a chave pública do host **conferindo a fingerprint real diretamente na VPS**:
   - Na VPS:
     ```sh
     ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub
     ```
   - Na máquina de administração:
     ```sh
     ssh-keyscan -p <PORTA_SSH> -t ed25519 <VPS_HOST> > /tmp/vps_known_hosts
     ssh-keygen -lf /tmp/vps_known_hosts
     ```
   - Confirmar que as duas fingerprints coincidem **exatamente** antes de salvar o conteúdo de `/tmp/vps_known_hosts` no secret `VPS_KNOWN_HOSTS`.

### 2.4 DNS, Nginx reverso e certificado HTTPS

1. Configurar o registro DNS (`A` e, se aplicável, `AAAA`) do domínio escolhido (ex.: `idlehub.seudominio.com`) apontando para o IP público da VPS.
2. Copiar o modelo [`deploy/nginx/idle-hub.conf.example`](../../deploy/nginx/idle-hub.conf.example) para `/etc/nginx/sites-available/idle-hub.conf`, ajustando:
   - `server_name` com o domínio real;
   - `proxy_pass http://127.0.0.1:<IDLE_HUB_HOST_PORT>;` com a porta definida;
   - caminhos de certificado TLS gerados pelo Certbot.
3. Habilitar o vhost, emitir/renovar o certificado e recarregar o Nginx:
   ```sh
   sudo ln -s /etc/nginx/sites-available/idle-hub.conf /etc/nginx/sites-enabled/idle-hub.conf
   sudo certbot --nginx -d idlehub.seudominio.com
   sudo nginx -t
   sudo systemctl reload nginx
   ```

> [!WARNING]
> Mantenha `proxy_set_header X-Real-IP $remote_addr;` e `proxy_set_header X-Forwarded-For $remote_addr;` no vhost Nginx de borda. Isso garante que clientes externos não possam forjar `X-Forwarded-For` para contornar o rate limiting quando `IDLE_HUB_TRUST_PROXY=true`. Não duplique um cabeçalho `Content-Security-Policy` global no Nginx para não conflitar com a CSP específica da rota `/vincular`.

### 2.5 Secrets e Variables no GitHub (Environment `production`)

Nenhuma credencial deve ser versionada no Git (use [`deploy/.env.example`](../../deploy/.env.example) apenas como referência). Configure no GitHub em **Settings → Environments → `production`**:

#### Secrets obrigatórios

| Secret | Descrição | Como gerar / obter |
| --- | --- | --- |
| `VPS_HOST` | Hostname ou IP público da VPS | Infraestrutura da VPS |
| `VPS_USER` | Usuário SSH com acesso ao Docker na VPS | Infraestrutura da VPS |
| `VPS_SSH_KEY` | Chave privada Ed25519 dedicada ao deploy | `idle-hub-deploy-key` (seção 2.3) |
| `VPS_KNOWN_HOSTS` | Linha `known_hosts` verificada da VPS | `ssh-keyscan` conferido por fingerprint (seção 2.3) |
| `POSTGRES_DB` | Nome do banco PostgreSQL dedicado (ex.: `idlehub`) | Apenas `[a-zA-Z0-9_-]` |
| `POSTGRES_USER` | Usuário dedicado do PostgreSQL (ex.: `idlehub`) | Apenas `[a-zA-Z0-9_-]` |
| `POSTGRES_PASSWORD` | Senha forte do PostgreSQL (mín. 24 chars, URL-safe) | `openssl rand -hex 24` |

#### Variables (Environment `production`)

| Variable | Obrigatória | Padrão | Descrição |
| --- | --- | --- | --- |
| `IDLE_HUB_PUBLIC_BASE_URL` | Sim | — | URL pública HTTPS sem barra final (ex.: `https://idlehub.seudominio.com`) |
| `IDLE_HUB_HOST_PORT` | Não | `3000` | Porta loopback na VPS (`127.0.0.1:<porta>`) usada pelo Nginx |
| `IDLE_HUB_REMOTE_DIR` | Não | `projects/idle-hub` | Diretório relativo à home do usuário SSH na VPS |
| `VPS_PORT` | Não | `22` | Porta SSH da VPS |
| `IDLE_HUB_COOKIE_SECURE` | Não | `true` | Atributo `Secure` nos cookies de sessão e CSRF (manter `true` em HTTPS) |
| `IDLE_HUB_TRUST_PROXY` | Não | `true` | Confiança nos cabeçalhos de IP do proxy reverso local |
| `RUST_LOG` | Não | `idle_hub_server=info,tower_http=info` | Nível de log estruturado do servidor |
| `IDLE_HUB_DOCKER_PLATFORM` | Não | *(nativo do runner)* | Opcional; definir (ex.: `linux/arm64`) somente se a VPS não for `linux/amd64` |
| `ROLLBACK_COMPATIBLE_PAIR` | Não | *(vazio)* | Opcional: `<sha_candidato>:<sha_anterior>` para autorizar rollback automático se a nova imagem falhar na subida sem migration incompatível |

---

## 3. Como disparar o deploy manual a partir da `main`

### 3.1 Antes de disparar

1. Confirmar que o código desejado já foi revisado e integrado à branch `main`.
2. Anotar o SHA completo de 40 caracteres que será publicado:
   ```sh
   git rev-parse origin/main
   ```
3. Se o deploy incluir uma nova migration SQL em `server/migrations/`, executar um **backup preventivo do PostgreSQL** na VPS (seção 5) antes de acionar o workflow.

### 3.2 Acionamento no GitHub Actions

- **Pela interface web:** abrir **Actions → Deploy Server (VPS) → Run workflow**, selecionar **Use workflow from: Branch `main`** e confirmar.
- **Pela CLI do GitHub:**
  ```sh
  gh workflow run deploy.yml --ref main
  gh run watch
  ```

> [!NOTE]
> Se o workflow for disparado por engano em qualquer branch diferente de `main`, o job `verify` falha imediatamente com erro explícito e o job `deploy` não é executado. Caso dois acionamentos ocorram ao mesmo tempo, o grupo de concorrência `deploy-idle-hub-production` enfileira o segundo sem cancelar o deploy em andamento.

### 3.3 Conferência da versão/SHA e validação por HTTPS

Após o workflow finalizar com sucesso, conferir independentemente:

```sh
# 1. Conferir /healthz, versão e SHA exato por HTTPS
curl -fsS -D - https://idlehub.seudominio.com/healthz
```

Saída esperada:
- HTTP `200 OK`;
- Cabeçalhos `strict-transport-security`, `content-security-policy` (sem `unsafe-inline`), `x-frame-options: DENY`, `x-content-type-options: nosniff`, `referrer-policy: no-referrer`, `cache-control: no-store, max-age=0`;
- Corpo JSON:
  ```json
  {
    "status": "ok",
    "service": "idle-hub-server",
    "database": "ok",
    "version": "0.1.0",
    "git_sha": "<SHA completo de 40 caracteres da main>"
  }
  ```

```sh
# 2. Conferir páginas web e assets embutidos por HTTPS
curl -fsS -I https://idlehub.seudominio.com/login
curl -fsS -I https://idlehub.seudominio.com/assets/style.css

# 3. Conferir o catálogo público (/api/v1/catalog), ETag, revalidação 304 (forte e fraco) e conteúdo
BASE="https://idlehub.seudominio.com"
curl -fsS -I "$BASE/api/v1/catalog"
ETAG="$(curl -fsS -I "$BASE/api/v1/catalog" | awk -F': ' 'tolower($1)=="etag"{print $2}' | tr -d '\r')"
echo "ETag=$ETAG"
curl -sS -o /dev/null -w 'strong_etag=%{http_code}\n' -H "If-None-Match: $ETAG" "$BASE/api/v1/catalog"          # esperado: 304
curl -sS -o /dev/null -w 'weak_etag=%{http_code}\n' -H "If-None-Match: W/${ETAG#W/}" "$BASE/api/v1/catalog"    # esperado: 304
curl -fsS "$BASE/api/v1/catalog" | python3 -m json.tool
```

Saída esperada para `/api/v1/catalog`:
- `HEAD` e `GET` respondem `200 OK` com `content-type: application/json`, `cache-control: public, max-age=300` e `etag` não vazio (pode aparecer como `W/"..."` se o Nginx aplicar `gzip`).
- Revalidação com `If-None-Match: $ETAG` e com a forma fraca `W/"..."` responde `304 Not Modified` sem corpo.
- O JSON contém `version` igual a `server/assets/catalog.json` (em `0.2.0`: `"2026-12-15.2"` com `evolve-idle`, `trimps` e `foliary` com `topidle_slug: "foliary-a-colonia-ganha-vida-ba190b"`).

> [!TIP]
> Quando um ciclo inclui tanto mudanças no servidor quanto nova release do app macOS, execute primeiro **deploy na VPS → verificação acima (`/healthz` + `/api/v1/catalog`) → publicação do `.dmg`** conforme [`docs/runbooks/release-dmg.md`](./release-dmg.md).

4. **Validação funcional de conta e vínculo do Mac por HTTPS:**
   - Abrir `https://idlehub.seudominio.com/cadastro` no navegador padrão, criar ou autenticar uma conta de teste e verificar que os cookies `idle_hub_session` e `idle_hub_csrf` possuem os atributos `HttpOnly`, `SameSite=Lax` e `Secure`.
   - No app macOS `idle-hub`, apontar a URL do servidor para `https://idlehub.seudominio.com`, concluir o vínculo pelo navegador padrão, confirmar o dispositivo listado em `/conta` e validar revogação ou continuidade offline conforme o roteiro de [#265](../validation/2026-12-13-vinculo-mac-navegador.md).

---

## 4. Verificações de prontidão, segurança e persistência

Execute na VPS dentro de `~/projects/idle-hub`:

```sh
cd ~/projects/idle-hub

# Estado e healthcheck dos containers
docker compose --env-file .env -f docker-compose.yml ps
docker inspect --format '{{.Name}} -> {{.State.Health.Status}} (imagem: {{.Config.Image}})' \
  idle-hub-postgres idle-hub-server

# Sonda interna de saúde com verificação do SHA atual
docker exec idle-hub-server /usr/local/bin/idle-hub-server --healthcheck --expect-sha "$(cat .current-sha)"

# Confirmar que o PostgreSQL NÃO expõe porta no host e está somente na rede interna
docker port idle-hub-postgres   # deve retornar vazio
docker inspect --format '{{json .NetworkSettings.Networks}}' idle-hub-postgres

# Confirmar que o servidor escuta apenas em 127.0.0.1
docker port idle-hub-server

# Histórico de SHAs publicados
cat .current-sha
cat .previous-sha 2>/dev/null || true
tail -n 20 deploy-history.log

# Logs recentes (sem credenciais)
docker compose --env-file .env -f docker-compose.yml logs --tail=100 idle-hub-server
```

### Garantias de persistência do PostgreSQL

- Os dados do PostgreSQL ficam no volume Docker nomeado **`idle_hub_postgres_data`**.
- Conferir o volume:
  ```sh
  docker volume inspect idle_hub_postgres_data
  ```
- Atualizações de versão executam `docker compose up -d --wait --force-recreate idle-hub-server`, preservando o container e o volume do banco intactos.
- Reinícios da VPS ou do Docker (`restart: unless-stopped`) sobem `idle-hub-postgres` e `idle-hub-server` automaticamente mantendo todos os usuários, códigos de recuperação, sessões e dispositivos vinculados.

> [!CAUTION]
> **NUNCA** execute `docker compose down -v` nem `docker volume rm idle_hub_postgres_data` em produção — esses comandos destroem permanentemente os dados do PostgreSQL.

---

## 5. Procedimento de backup (`pg_dump`) e restauração (`pg_restore`)

### 5.1 Backup consistente (`pg_dump`)

O backup utiliza formato customizado compactado (`-Fc`) executando `pg_dump` dentro do container `idle-hub-postgres` (usando o socket Unix interno e as variáveis de ambiente do próprio container, sem expor `POSTGRES_PASSWORD` na linha de comando do host):

```sh
umask 077
BACKUP_DIR="$HOME/backups/idle-hub"
mkdir -p "$BACKUP_DIR"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
CURRENT_SHA="$(cat ~/projects/idle-hub/.current-sha 2>/dev/null || echo unknown)"
BACKUP_FILE="${BACKUP_DIR}/idle-hub-${STAMP}-${CURRENT_SHA:0:7}.dump"

docker exec idle-hub-postgres \
  sh -c 'pg_dump -U "$POSTGRES_USER" -d "$POSTGRES_DB" --format=custom --no-owner --no-privileges' \
  > "$BACKUP_FILE"

chmod 600 "$BACKUP_FILE"
sha256sum "$BACKUP_FILE" > "${BACKUP_FILE}.sha256"

# Verificar integridade estrutural do arquivo de backup
docker exec -i idle-hub-postgres pg_restore --list < "$BACKUP_FILE" | head -n 30
```

**Boas práticas operacionais:**
- Executar um backup antes de qualquer deploy com nova migration SQL ou mudança estrutural.
- Agendar backup diário (ex.: via `cron` ou `systemd timer` na VPS) com retenção local controlada (ex.: últimos 14 dias) e cópia criptografada para armazenamento externo fora da VPS.
- Testar periodicamente a restauração em um banco temporário para garantir que o arquivo é recuperável.

### 5.2 Restauração segura (`pg_restore`)

> [!WARNING]
> A restauração substitui os dados atuais do banco do Idle Hub pelo estado do arquivo `.dump`. Sempre valide o checksum e faça um backup do estado atual antes de restaurar, caso o banco ainda esteja acessível.

```sh
cd ~/projects/idle-hub
BACKUP_FILE="$HOME/backups/idle-hub/<ARQUIVO>.dump"

# 1. Validar integridade do arquivo de backup
sha256sum -c "${BACKUP_FILE}.sha256"
docker exec -i idle-hub-postgres pg_restore --list < "$BACKUP_FILE" > /dev/null

# 2. Parar a aplicação para interromper escritas durante a restauração
docker compose --env-file .env -f docker-compose.yml stop idle-hub-server

# 3. Garantir que o PostgreSQL está saudável, recriar o banco limpo e restaurar em transação única
docker compose --env-file .env -f docker-compose.yml up -d --wait idle-hub-postgres
docker exec idle-hub-postgres sh -c '
  set -eu
  psql -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d postgres \
    -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '\''$POSTGRES_DB'\'' AND pid <> pg_backend_pid();"
  psql -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d postgres \
    -c "DROP DATABASE IF EXISTS \"$POSTGRES_DB\";"
  psql -v ON_ERROR_STOP=1 -U "$POSTGRES_USER" -d postgres \
    -c "CREATE DATABASE \"$POSTGRES_DB\" OWNER \"$POSTGRES_USER\";"
'
docker exec -i idle-hub-postgres sh -c '
  set -eu
  pg_restore --no-owner --no-privileges --exit-on-error --single-transaction \
    -U "$POSTGRES_USER" -d "$POSTGRES_DB"
' < "$BACKUP_FILE"

# 4. Conferir migrations e tabelas principais restauradas
docker exec idle-hub-postgres sh -c '
  psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "
    SELECT version, description, success FROM _sqlx_migrations ORDER BY version;
    SELECT
      (SELECT count(*) FROM users) AS users,
      (SELECT count(*) FROM recovery_codes) AS recovery_codes,
      (SELECT count(*) FROM linked_devices) AS linked_devices;
  "
'

# 5. Religar a aplicação e validar prontidão
docker compose --env-file .env -f docker-compose.yml up -d --wait idle-hub-server
docker exec idle-hub-server /usr/local/bin/idle-hub-server --healthcheck
```

---

## 6. Procedimento de rollback seguro para versão/SHA anterior

O `scripts/deploy.sh` preserva localmente na VPS a imagem do SHA anterior (`idle-hub-server:<SHA_ANTERIOR>` e tag `idle-hub-server:previous`), além dos arquivos `.current-sha`, `.previous-sha` e `deploy-history.log`.

### 6.1 Verificar compatibilidade de schema antes do rollback

Na VPS, verifique qual SHA estava ativo antes e se houve migrations aplicadas entre as duas versões:

```sh
cd ~/projects/idle-hub
cat .current-sha
cat .previous-sha
docker images idle-hub-server --format 'table {{.Tag}}\t{{.ID}}\t{{.CreatedAt}}'
docker exec idle-hub-postgres sh -c \
  'psql -U "$POSTGRES_USER" -d "$POSTGRES_DB" -c "SELECT version, description, installed_on, success FROM _sqlx_migrations ORDER BY version;"'
```

Compare as migrations do `<SHA_ANTERIOR>` (`/app/migrations` dentro da imagem anterior) com `_sqlx_migrations`:

```sh
PREV_SHA="$(cat .previous-sha)"
docker run --rm --entrypoint ls "idle-hub-server:${PREV_SHA}" -la /app/migrations
```

### 6.2 Caso A — Migrations retrocompatíveis (sem alteração incompatível de schema)

Se o `<SHA_ANTERIOR>` suporta o schema atual do banco:

```sh
cd ~/projects/idle-hub
PREV_SHA="$(cat .previous-sha)"

# 1. Validar que a imagem do SHA anterior existe e corresponde ao rótulo OCI esperado
docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "idle-hub-server:${PREV_SHA}"

# 2. Atualizar IDLE_HUB_IMAGE_TAG no .env preservando permissão 0600
umask 077
sed -E "s|^IDLE_HUB_IMAGE_TAG=.*|IDLE_HUB_IMAGE_TAG='${PREV_SHA}'|" .env > .env.rollback
chmod 600 .env.rollback
mv .env.rollback .env

# 3. Subir o container da versão anterior e aguardar prontidão
IDLE_HUB_IMAGE_TAG="$PREV_SHA" docker compose --env-file .env -f docker-compose.yml \
  up -d --wait --wait-timeout 180 --force-recreate idle-hub-server

# 4. Realinhar a tag :latest e o registro .current-sha (evita divergência no próximo deploy)
docker tag "idle-hub-server:${PREV_SHA}" idle-hub-server:latest
printf '%s\n' "$PREV_SHA" > .current-sha
printf '%s ROLLBACK->%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$PREV_SHA" >> deploy-history.log

# 5. Validar /healthz e git_sha em loopback e por HTTPS público
docker exec idle-hub-server /usr/local/bin/idle-hub-server --healthcheck --expect-sha "$PREV_SHA"
curl -fsS "https://idlehub.seudominio.com/healthz"
```

### 6.3 Caso B — Migration incompatível de schema

Se a versão com falha aplicou uma migration que impede a execução do `<SHA_ANTERIOR>`:

1. Parar `idle-hub-server` imediatamente (`docker compose --env-file .env -f docker-compose.yml stop idle-hub-server`).
2. Restaurar o backup `pg_dump` tirado antes do deploy seguindo a **seção 5.2**.
3. Aplicar os passos 1 a 5 da **seção 6.2** para subir `idle-hub-server:${PREV_SHA}`, realinhar `idle-hub-server:latest` e validar `/healthz` com `git_sha == <SHA_ANTERIOR>`.

### 6.4 Rollback automático opt-in durante falha de subida

Se desejar permitir rollback automático durante o workflow caso a nova imagem falhe no healthcheck de inicialização (somente quando não houver migration incompatível), configure temporariamente a variável de Environment `ROLLBACK_COMPATIBLE_PAIR` no formato:

```text
<SHA_CANDIDATO_40_HEX>:<SHA_ANTERIOR_40_HEX>
```

Caso a variável esteja vazia (padrão seguro), o `scripts/deploy.sh` para o container candidato com falha sem reverter silenciosamente um banco migrado, preservando o diagnóstico nos logs para decisão explícita do operador.

### 6.5 Pós-rollback (alinhar Git com produção)

Após estabilizar produção com o rollback na VPS, crie um commit de reversão (`git revert <SHA_PROBLEMATICO>`) ou correção via PR na `main` e realize um novo deploy manual a partir da `main` para manter histórico Git, imagem ativa e `/healthz` sincronizados.
