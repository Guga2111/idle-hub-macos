# Runbook Operacional — Build, Assinatura, Notarização e Publicação do `.dmg`

**Referência:** [Oriens #266](https://oriens.luisgosampaio.com/tasks?task=266) · [Oriens #280](https://oriens.luisgosampaio.com/tasks?task=280) · [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md) · [Runbook de deploy do servidor na VPS](./deploy-vps.md)  
**Componentes cobertos:** `app/` (`idle-hub`, `app/Info.plist`, `app/entitlements.plist`), `scripts/package-dmg.sh`, `.github/workflows/ci.yml`, `.github/workflows/release-dmg.yml` e [`docs/release/mvp-dmg.md`](../release/mvp-dmg.md).

---

## 1. Visão geral dos workflows

| Workflow | Gatilhos | O que faz |
| --- | --- | --- |
| **CI** (`.github/workflows/ci.yml`) | `push` na `main`, `pull_request`, `workflow_dispatch` | Verifica `server/` em `ubuntu-latest` com PostgreSQL 17 (`fmt`, `clippy`, `CI_REQUIRE_POSTGRES=1 cargo test`, `build`) e `app/` em `macos-15` Apple Silicon (`fmt`, `clippy`, `test`, `build --release`), empacota `Idle-Hub-<versão>-macos-arm64.dmg` em modo `--unsigned-local` (ad-hoc), monta/verifica o `.dmg` e publica o artefato + `.sha256` por 14 dias. |
| **Release macOS DMG** (`.github/workflows/release-dmg.yml`) | Tag `v*` ou `workflow_dispatch` | Verifica `server/` (PostgreSQL 17) e `app/` (`macos-15` arm64), compila embutindo `IDLE_HUB_DEFAULT_URL` e `IDLE_HUB_GIT_SHA`, assina `Idle Hub.app` e o `.dmg` com **Developer ID Application** + **Hardened Runtime** + notarização Apple (`xcrun notarytool` + `xcrun stapler` + `spctl`) quando os secrets Apple estão configurados — ou em modo open-source *ad-hoc* + Hardened Runtime quando ausentes —, valida integridade/versão no `.dmg` montado e publica no **GitHub Releases** com notas de release (`docs/release/mvp-dmg.md`) e checksum `.sha256`. |
| **Repetir por falta de runner macOS** (`.github/workflows/retry-macos-capacity.yml`) | `workflow_run` (`completed`) de **CI** e **Release macOS DMG** com `failure` ou `cancelled` | Quando o job `macos-15` foi cancelado só porque o GitHub não conseguiu runner hospedado, repete os jobs cancelados (`gh run rerun <id> --failed`) até 5 tentativas do run. Ver [seção 8](#8-nova-tentativa-automática-por-falta-de-runner-macos). |

---

## 2. Pré-requisitos externos (configuração única)

Antes de publicar o primeiro `.dmg` oficial para usuários finais, conclua os itens abaixo:

### 2.1 Servidor do hub publicado em HTTPS na VPS

1. Conclua o deploy do servidor em produção seguindo [`docs/runbooks/deploy-vps.md`](./deploy-vps.md) (`#271`).
2. Confirme que `https://<dominio-do-hub>/healthz` responde `200 OK` com `database: "ok"` e o SHA esperado da `main`.
3. Essa URL HTTPS será usada como `IDLE_HUB_DEFAULT_URL` na compilação do `.dmg` de release.

### 2.2 Certificado **Developer ID Application** (Apple Developer Program)

1. Na conta Apple Developer Program (paga), gere ou baixe um certificado do tipo **Developer ID Application** (para distribuição fora da Mac App Store).
2. Instale o certificado e a chave privada no **Acesso às Chaves** (*Keychain Access*) do seu Mac (garantindo que o certificado intermediário *Developer ID Certification Authority* da Apple também esteja presente).
3. Consulte o nome exato da identidade:
   ```sh
   security find-identity -v -p codesigning
   ```
   Copie exatamente a string entre aspas, por exemplo:
   `Developer ID Application: Nome da Empresa ou Pessoa (TEAMID1234)`
4. Exporte o certificado + chave privada como arquivo `.p12` protegido por senha forte e converta para base64 sem quebras de linha:
   ```sh
   base64 -i developer-id.p12 | tr -d '\n' | pbcopy
   ```
   *(Apague `developer-id.p12` do disco após cadastrar o secret com segurança.)*

### 2.3 Credenciais de Notarização da Apple (`notarytool`)

O `scripts/package-dmg.sh` e o workflow `.github/workflows/release-dmg.yml` suportam dois métodos de autenticação no CI (escolha um; **App Store Connect API Key é o recomendado**):

#### Opção A (recomendada em CI) — App Store Connect API Key (`.p8`)

1. No App Store Connect (**Users and Access → Integrations → App Store Connect API**), crie uma chave com permissão suficiente para notarização (ex.: *Developer* ou *App Manager*).
2. Baixe o arquivo `AuthKey_<KEY_ID>.p8` (disponível apenas uma vez) e anote o **Key ID** e o **Issuer ID**.
3. Converta o arquivo `.p8` para base64 sem quebras de linha:
   ```sh
   base64 -i AuthKey_<KEY_ID>.p8 | tr -d '\n' | pbcopy
   ```

#### Opção B (alternativa) — Apple ID + App-Specific Password

1. Em `appleid.apple.com`, gere uma **App-Specific Password** dedicada ao CI do Idle Hub.
2. Anote o **Apple ID**, o **Team ID** (10 caracteres alfanuméricos do Apple Developer Program) e a **App-Specific Password**.

### 2.4 Secrets e Variables no GitHub (Environment `release`)

Crie o GitHub Environment **`release`** em **Settings → Environments → `release`** (opcionalmente com *Required reviewers* para aprovação humana antes de acessar o certificado Developer ID). Nunca versione `.p12`, `.p8` ou senhas no repositório.

#### Secrets obrigatórios (assinatura Developer ID)

| Secret | Obrigatório | Descrição |
| --- | --- | --- |
| `APPLE_DEVELOPER_ID_CERT_P12_BASE64` | Sim | Arquivo `.p12` (Developer ID Application + chave privada) em base64 |
| `APPLE_DEVELOPER_ID_CERT_PASSWORD` | Sim | Senha usada na exportação do `.p12` |
| `APPLE_SIGNING_IDENTITY` | Sim | Nome exato da identidade em `security find-identity -v -p codesigning` |

#### Secrets de notarização (configure a Opção A **ou** a Opção B)

| Secret | Opção | Descrição |
| --- | --- | --- |
| `APPLE_API_KEY_ID` | A (recomendada) | Key ID da App Store Connect API |
| `APPLE_API_ISSUER_ID` | A (recomendada) | Issuer ID (UUID) da App Store Connect API |
| `APPLE_API_KEY_P8_BASE64` | A (recomendada) | Conteúdo do arquivo `AuthKey_<ID>.p8` em base64 |
| `APPLE_ID` | B (alternativa) | E-mail do Apple ID da conta Developer |
| `APPLE_TEAM_ID` | B (alternativa) | Team ID (10 caracteres) da conta Developer |
| `APPLE_APP_SPECIFIC_PASSWORD` | B (alternativa) | App-Specific Password gerada para o `notarytool` |

#### Variables (Environment `release`)

| Variable | Obrigatória | Descrição |
| --- | --- | --- |
| `IDLE_HUB_DEFAULT_URL` | Sim | URL HTTPS pública do servidor publicado na VPS, sem barra final (ex.: `https://idlehub.seudominio.com`) |

---

## 3. Detalhes de assinatura, Hardened Runtime e Keychain

- `app/Info.plist`: define `CFBundleIdentifier = com.idlehub.macos`, `CFBundleDisplayName = Idle Hub`, `LSMinimumSystemVersion = 14.0`, `LSApplicationCategoryType = public.app-category.games`, `LSArchitecturePriority = [arm64]`, `NSHighResolutionCapable = true` e `NSAllowsLocalNetworking = true` (apenas para loopback do vínculo de dispositivo; jogos e servidores remotos exigem `https://`).
- `app/entitlements.plist`: habilita Hardened Runtime (`--options runtime`) com:
  - `com.apple.security.cs.allow-jit`: compatível com WebKit / JavaScriptCore em Apple Silicon;
  - `com.apple.security.network.client`: conexões HTTPS de saída (jogos em `WKWebView` e API do hub);
  - `com.apple.security.network.server`: listener loopback efêmero (`127.0.0.1:<porta>/callback`) durante o vínculo no navegador padrão.
- **Keychain sem `keychain-access-groups`:** o app usa o login Keychain nativo (`kSecClassGenericPassword` sem `kSecUseDataProtectionKeychain`) em distribuição Developer ID fora da Mac App Store. Omitir `keychain-access-groups` evita exigência de provisioning profile embutido (que causaria rejeição AMFI sem perfil), e a assinatura Developer ID garante que futuras atualizações mantenham o mesmo *Designated Requirement* para acessar o item do Keychain sem prompts extras.
- **Notarização em duas etapas:** o `scripts/package-dmg.sh` notariza e grampeia (`stapler`) tanto `Idle Hub.app` (via zip temporário) quanto a imagem `.dmg` final assinada. Assim, mesmo que o usuário arraste `Idle Hub.app` para `/Applications` e o abra pela primeira vez offline, o ticket de notarização já está grampeado no próprio bundle `.app`.

---

## 4. Como gerar e validar o `.dmg` localmente

### 4.1 Modo local sem certificado (desenvolvimento / QA)

```sh
./scripts/package-dmg.sh --unsigned-local
```

Saída gerada em `dist/` (ignorado pelo `.gitignore`):
- `dist/Idle Hub.app` (assinatura ad-hoc + Hardened Runtime + `app/entitlements.plist`)
- `dist/Idle-Hub-<versão>-macos-arm64.dmg`
- `dist/Idle-Hub-<versão>-macos-arm64.dmg.sha256`

Para embutir uma URL HTTPS específica na build local:

```sh
./scripts/package-dmg.sh \
  --unsigned-local \
  --default-hub-url "https://idlehub.seudominio.com"
```

### 4.2 Modo assinado e notarizado localmente (com certificado instalado no Mac)

Configure uma vez o perfil do `notarytool` nas Chaves do Mac:

```sh
xcrun notarytool store-credentials "idle-hub-notary" \
  --key /caminho/seguro/AuthKey_XXXXXXXXXX.p8 \
  --key-id XXXXXXXXXX \
  --issuer 00000000-0000-0000-0000-000000000000
```

Execute o empacotamento completo:

```sh
APPLE_SIGNING_IDENTITY="Developer ID Application: Seu Nome (TEAMID1234)" \
NOTARYTOOL_KEYCHAIN_PROFILE="idle-hub-notary" \
./scripts/package-dmg.sh \
  --require-signed \
  --require-notarized \
  --default-hub-url "https://idlehub.seudominio.com"
```

### 4.3 Como checar versão, bundle, assinatura e checksum do `.dmg`

Execute após gerar um `.dmg` localmente ou após baixar um artefato do CI / GitHub Releases:

```sh
DMG="dist/Idle-Hub-0.3.0-macos-arm64.dmg"
EXPECTED_VERSION="0.3.0"
EXPECTED_SHA="$(git rev-parse HEAD)"   # ou o SHA exato publicado na release

# 1. Conferir integridade do checksum SHA-256 e da imagem UDZO
(cd "$(dirname "$DMG")" && shasum -a 256 -c "$(basename "$DMG").sha256")
hdiutil verify "$DMG"

# 2. Montar em modo somente leitura e inspecionar o bundle
MOUNT_DIR="$(mktemp -d /tmp/idle-hub-check-XXXXXX)"
trap 'hdiutil detach "$MOUNT_DIR" -force >/dev/null 2>&1 || true; rmdir "$MOUNT_DIR" 2>/dev/null || true' EXIT
hdiutil attach -nobrowse -noautoopen -readonly -mountpoint "$MOUNT_DIR" "$DMG"

APP_BUNDLE="$MOUNT_DIR/Idle Hub.app"
test -d "$APP_BUNDLE" && test -L "$MOUNT_DIR/Applications"
plutil -lint "$APP_BUNDLE/Contents/Info.plist"

# 3. Comparar metadados do bundle com a versão do binário
BUNDLE_ID="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP_BUNDLE/Contents/Info.plist")"
BUNDLE_VER="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP_BUNDLE/Contents/Info.plist")"
BUILD_NUM="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$APP_BUNDLE/Contents/Info.plist")"
BIN_VER="$("$APP_BUNDLE/Contents/MacOS/idle-hub" --version)"
ARCHS="$(lipo -archs "$APP_BUNDLE/Contents/MacOS/idle-hub")"

echo "CFBundleIdentifier=$BUNDLE_ID"
echo "CFBundleShortVersionString=$BUNDLE_VER (CFBundleVersion=$BUILD_NUM)"
echo "Binary --version=$BIN_VER"
echo "Archs=$ARCHS"

test "$BUNDLE_ID" = "com.idlehub.macos"
test "$BUNDLE_VER" = "$EXPECTED_VERSION"
test "$BIN_VER" = "idle-hub ${EXPECTED_VERSION} (${EXPECTED_SHA})"
test "$ARCHS" = "arm64"

# 4. Conferir assinatura e Hardened Runtime
codesign --verify --deep --strict --verbose=2 "$APP_BUNDLE"
codesign -dv --verbose=2 "$APP_BUNDLE" 2>&1 | grep -E 'Identifier|Flags|Signature|Authority'
```

> [!IMPORTANT]
> Para que a substituição de uma versão anterior em `/Applications` preserve perfis WebKit, banco SQLite (`~/Library/Application Support/IdleHub/idle-hub.sqlite3`) e itens nas Chaves do macOS (`com.idlehub.macos.device-link` e `com.idlehub.macos.game-login`), **`CFBundleIdentifier` precisa permanecer exatamente `com.idlehub.macos`**.

---

## 5. Como publicar uma nova versão no GitHub Releases

### Sequência recomendada (quando há mudanças também no servidor)

Para entregas que dependem de endpoints novos no servidor (como foi a `0.2.0` com `GET /api/v1/catalog`), siga rigorosamente a ordem abaixo. Uma release só do app, sem mudança em `server/` desde a tag anterior (como a `0.3.0`), pula os passos 2 e 3: o `/healthz` de produção continua informando a versão e o SHA do servidor, não os do app.

1. **Integrar o PR na `main`** e confirmar o workflow **CI** (`.github/workflows/ci.yml`) 100% verde em `server/` e `app/`.
2. **Deploy do servidor na VPS** via **Actions → Deploy Server (VPS)** (`.github/workflows/deploy.yml`, na branch `main`) seguindo [`docs/runbooks/deploy-vps.md`](./deploy-vps.md).
3. **Verificação em produção (somente leitura):** confirmar `GET /healthz` com o SHA exato da `main` e `GET/HEAD /api/v1/catalog` respondendo `200`, `ETag`, `If-None-Match` → `304` (inclusive `W/"..."`) e `version: "2026-12-15.2"` com `foliary`.
4. **Publicação da release do app (`vX.Y.Z`)** via `.github/workflows/release-dmg.yml` (acionado pelo responsável autorizado do projeto).
5. **Conferência pós-release:** validar os artefatos publicados no GitHub Releases (seção 5.1) e executar o checklist no Mac (seção 6).

### Passos de versionamento e disparo do workflow

1. Atualize a versão em `app/Cargo.toml` (`version = "X.Y.Z"`), `app/Cargo.lock` (pacote `idle-hub`) e `app/Info.plist` (`CFBundleShortVersionString` e `CFBundleVersion`), mantendo `CFBundleIdentifier = com.idlehub.macos`, e atualize as notas de release e compatibilidade em [`docs/release/mvp-dmg.md`](../release/mvp-dmg.md). *(O cabeçalho `User-Agent` em `app/src/hub_client.rs` deriva automaticamente de `CARGO_PKG_VERSION`.)*
2. Integre as alterações na branch `main` e aguarde o workflow **CI** (`.github/workflows/ci.yml`) passar 100% em `server` e `app`.
3. **Opção recomendada (via tag):** crie e envie a tag correspondente à versão de `app/Cargo.toml`:
   ```sh
   git checkout main
   git pull --ff-only
   git tag -a v0.3.0 -m "Idle Hub v0.3.0 (macOS Apple Silicon)"
   git push origin v0.3.0
   ```
   O workflow **Release macOS DMG** valida automaticamente que `v0.3.0` corresponde a `app/Cargo.toml`, verifica `server/` e `app/`, empacota (assinado/notarizado se houver secrets Developer ID ou ad-hoc open-source caso contrário), valida o `.dmg` montado e cria a release no GitHub com o `.dmg`, o `.sha256` e as notas geradas a partir de `docs/release/mvp-dmg.md`.
4. **Opção alternativa (dry-run ou acionamento manual):** em **Actions → Release macOS DMG → Run workflow** na branch `main`. Use `publish_release: false` se quiser apenas gerar e baixar o `.dmg` como artefato antes de publicar publicamente.

### 5.1 O que rechecar nos artefatos pós-merge e após publicar a release

Como o SHA do commit de merge na `main` (squash merge) e o `GITHUB_RUN_NUMBER` diferem do build local pré-merge, recheque estes itens nos artefatos produzidos na `main` (CI e GitHub Release):

- [ ] **Commit (SHA) exato:** o `SHA` listado na tabela das notas da release e em `idle-hub --version` corresponde ao commit final da `main` (e, quando a release incluiu deploy do servidor, ao `git_sha` de `/healthz` em produção).
- [ ] **Checksum SHA-256:** `shasum -a 256 -c Idle-Hub-0.3.0-macos-arm64.dmg.sha256` retorna `: OK` e coincide com o hash publicado nas notas e no digest do asset no GitHub Releases.
- [ ] **Metadados do `.dmg` montado:** `CFBundleIdentifier == com.idlehub.macos`, `CFBundleShortVersionString == 0.3.0`, `CFBundleVersion == <GITHUB_RUN_NUMBER>` (maior que `4`, o build publicado da `v0.2.0`), `lipo -archs == arm64` e `codesign --verify --deep --strict`.
- [ ] **URL padrão embutida (`IDLE_HUB_DEFAULT_URL`):** ao iniciar o `.app` do `.dmg` publicado em `--state-dir` limpo (sem `--hub-url`), confirmar que aponta para `https://idlehub.luisgosampaio.com`.
- [ ] **Notas da release geradas (`release-notes.md`):** conferem versão `0.3.0`, novidades desde a `v0.2.0`, o painel lateral em detalhe, atualização a partir da `v0.2.0` e tabela de compatibilidade com Evolve Idle, Trimps e Foliary.
- [ ] **Substituição em `/Applications`:** atualizar de `v0.2.0` para `v0.3.0` mantém grupos, contas, perfis WebKit, modo de visualização e vínculo, e cria o perfil do painel lateral na primeira abertura (em builds ad-hoc, confirmar o comportamento esperado de Gatekeeper/Keychain).

---

## 6. Checklist de validação em um Mac limpo (antes de divulgar o link)

Em um Mac Apple Silicon limpo (ou conta de usuário macOS nova sem credenciais/build local):

1. Baixar `Idle-Hub-<versão>-macos-arm64.dmg` e `.sha256` diretamente do GitHub Releases pelo navegador (preservando o atributo de quarentena `com.apple.quarantine` para exercitar o Gatekeeper real).
2. Confirmar `shasum -a 256 -c Idle-Hub-<versão>-macos-arm64.dmg.sha256` → `OK`.
3. Se publicado com certificado **Developer ID + notarização**, confirmar via Terminal:
   ```sh
   spctl --assess --type open --context context:primary-signature --verbose=4 Idle-Hub-<versão>-macos-arm64.dmg
   ```
   *(Se publicado em modo open-source ad-hoc, validar a instrução documentada em `docs/release/mvp-dmg.md`: Privacidade e Segurança → Abrir Mesmo Assim ou `xattr -cr "/Applications/Idle Hub.app"`.)*
4. Abrir o `.dmg`, arrastar `Idle Hub.app` para `/Applications` e abrir pelo Finder. Se houver versão anterior instalada (`v0.2.0`), testar também a substituição confirmando preservação dos perfis e contas salvas.
5. Na tela inicial de ativação, confirmar que o endereço padrão do servidor já aponta para a URL HTTPS da VPS (`IDLE_HUB_DEFAULT_URL`), concluir cadastro/login e vínculo pelo navegador padrão e confirmar a credencial gravada nas Chaves do macOS.
6. Autorizar notificações quando solicitado pelo macOS (`UNUserNotificationCenter`).
7. Abrir o **Catálogo de jogos** (`⌘K`): conferir versão `2026-12-15.2` vinda da VPS, adicionar contas de **Evolve Idle** (validando limite 4/4) e **Trimps**, conferir **Foliary** com **Votar no TopIdle** (abrindo `https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b?votar=1` no painel lateral sem dados da conta; com `⌘`+clique, no navegador padrão) e **Ranking mensal do TopIdle**.
8. Alternar entre Foco e Grade (`⌘G`) e os três estados da barra lateral (`⌥⌘S`, `⌃⌘S`), conferir tempo de sessão e RAM por conta e o rodapé **Memória do Idle Hub**, fechar a janela (`⌘W`) verificando o ícone na barra de menus, reabrir e encerrar com `⌘Q`.
9. Painel lateral (`⌘⌥L`): abrir a página de um canal da Twitch com **Abrir canal**, arrastar a divisória e conferir que o jogo não recarrega, entrar no TopIdle ou na Twitch pelo painel, encerrar com `⌘Q`, reabrir e confirmar que o login continua no painel e não aparece nos perfis de jogo.
10. Reabrir o app sem acesso ao servidor do hub (ou simulando indisponibilidade) e confirmar continuidade local dos perfis salvos e da última cópia em cache do catálogo.

---

## 7. Troubleshooting

- **`Tag 'vX.Y.Z' diverge de app/Cargo.toml`:** alinhe a versão em `app/Cargo.toml` antes de criar a tag.
- **`resource fork, Finder information, or similar detritus not allowed` no `codesign`:** `scripts/package-dmg.sh` já executa `xattr -cr` antes de assinar; se ocorrer localmente, confira se não há arquivos sincronizados pelo iCloud Drive dentro do worktree.
- **Notarização rejeitada (`Invalid`):** o script imprime automaticamente `xcrun notarytool log <submission_id>`. As causas mais comuns são: ausência de `--timestamp`, ausência de `--options runtime`, ou uso de certificado *Apple Development* em vez de **Developer ID Application**.
- **`spctl` falha no runner após notarizar:** confira se `xcrun stapler validate` passou tanto para `Idle Hub.app` quanto para o `.dmg` e se o certificado intermediário *Developer ID Certification Authority* está incluído no `.p12` ou instalado no sistema.
- **Job macOS cancelado sem começar ("not acquired by Runner"):** falta de capacidade do GitHub, não erro de código; o workflow de nova tentativa cuida disso. Ver [seção 8](#8-nova-tentativa-automática-por-falta-de-runner-macos).
- **Erro `errSecMissingEntitlement (-34018)` no Keychain:** nunca adicione `keychain-access-groups` a `app/entitlements.plist` sem um provisioning profile embutido; mantenha `app/entitlements.plist` conforme versionado.

---

## 8. Nova tentativa automática por falta de runner macOS

### 8.1 Por que existe

Os jobs em `macos-15` (GitHub-hosted, Apple Silicon) às vezes são cancelados **sem nunca começar**: o GitHub espera cerca de 15 minutos na fila e desiste. Não é falha de código, e rodar de novo só o job cancelado resolve quando a fila esvazia. Aconteceu duas vezes seguidas na release `v0.3.0` (run `50124460817`), na `v0.2.0` (run `49915354900`) e em vários runs do CI na `main` (por exemplo `50119845061`). Para não depender de alguém repetir à mão e sem runner próprio, o workflow `.github/workflows/retry-macos-capacity.yml` repete esses runs sozinho.

### 8.2 Como identificar

Na página do run, o job macOS aparece como **cancelado**, sem passos executados, com duas anotações:

- `The job was not acquired by Runner of type hosted even after multiple attempts`
- `Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.`

Só a primeira prova a falta de runner: o aviso `Due to capacity constraints` aparece em qualquer job macOS que ficou na fila, inclusive nos cancelados por `concurrency` (que trazem `Canceling since a higher priority waiting request ...`). O run como um todo costuma terminar com `failure`. Pela API, o job tem `conclusion: "cancelled"` e `runner_name: ""`. Para diagnosticar um run sem repetir nada:

```sh
scripts/macos-capacity-retry.sh decide <run_id> <run_attempt>
```

A última linha diz `decision=retry` (só falta de runner) ou `decision=skip` (qualquer outro motivo).

### 8.3 Como funciona

1. O workflow dispara em `workflow_run` (`completed`) de **CI** e **Release macOS DMG** e só roda quando a conclusão é `failure` ou `cancelled`.
2. `scripts/macos-capacity-retry.sh run` lê os jobs da tentativa pela API e repete **somente** se:
   - algum job está `cancelled`, com `runner_name` vazio e a anotação de falha `not acquired by Runner`; e
   - todos os outros jobs terminaram em `success`, `skipped` ou `neutral`.

   Falha de teste, build ou publicação, cancelamento manual, cancelamento por `concurrency` (job que já tinha começado ou que saiu da fila sem a anotação) e `timed_out` **não** são repetidos.
3. Se for falta de runner e o run ainda estiver na mesma tentativa, espera 5 minutos, chama `gh run rerun <run_id> --failed` (repete o job cancelado e os que dependem dele, como a publicação da release), acompanha a nova tentativa até terminar e decide de novo.
4. **Limite:** 5 tentativas do run (a original e até 4 repetições). Ao atingir o limite, o job do workflow termina com erro, deixa uma anotação `Sem runner macOS após 5 tentativas` (para a release: "a release vX.Y.Z NÃO foi publicada") e escreve no resumo do job o comando para rodar à mão. O GitHub avisa o dono por e-mail como em qualquer workflow com falha.
5. Se alguém repetir o run à mão durante a espera, o workflow percebe que a tentativa mudou e não repete de novo. Execuções para o mesmo run ficam no grupo de `concurrency` `retry-macos-capacity-<run_id>` e não se sobrepõem.

O laço fica dentro de um único job porque um rerun feito com o `GITHUB_TOKEN` pode não disparar um novo `workflow_run`. Se disparar, a nova execução espera a anterior (mesmo grupo de `concurrency`) e sai sem repetir quando vê que a tentativa já mudou. O job tem `timeout-minutes: 355`, o bastante para 4 ciclos de espera, fila e build da release.

### 8.4 Segurança e permissões

- Permissões do `GITHUB_TOKEN`: só `actions: write` (para o rerun) e `contents: read`. Nenhum segredo é usado.
- `workflow_run` roda no contexto da `main`: o checkout é o da `main` (com `persist-credentials: false`), nunca o head do run original, então nenhum código do run repetido é executado neste workflow.
- **PRs de fork:** o CI de um PR de fork também é repetido. É seguro porque o rerun só reexecuta o mesmo run, com o mesmo commit e as mesmas permissões que o GitHub já deu a ele (incluindo a aprovação exigida para contribuidores novos); o workflow de nova tentativa não lê nem executa nada do fork.

### 8.5 Limitações

- `workflow_run` só usa a versão do workflow que está na branch padrão: ele só passa a agir **depois do merge na `main`**. Runs anteriores ao merge não são repetidos automaticamente.
- Se a fila do GitHub continuar sem capacidade por mais de 5 tentativas, a release ou o CI ficam sem `.dmg` até alguém repetir à mão.

### 8.6 Como rodar à mão

Quando a fila esvaziar (ou depois do limite automático):

```sh
gh run list --workflow "Release macOS DMG" --limit 5   # ou --workflow CI
gh run rerun <run_id> --failed
gh run watch <run_id>
```

Pela interface: **Actions → run → Re-run jobs → Re-run failed jobs**.
