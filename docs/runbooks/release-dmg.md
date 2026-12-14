# Runbook Operacional — Build, Assinatura, Notarização e Publicação do `.dmg`

**Referência:** [Oriens #266](https://oriens.luisgosampaio.com/tasks?task=266) · [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md) · [Runbook de deploy do servidor na VPS](./deploy-vps.md)  
**Componentes cobertos:** `app/` (`idle-hub`, `app/Info.plist`, `app/entitlements.plist`), `scripts/package-dmg.sh`, `.github/workflows/ci.yml`, `.github/workflows/release-dmg.yml` e [`docs/release/mvp-dmg.md`](../release/mvp-dmg.md).

---

## 1. Visão geral dos workflows

| Workflow | Gatilhos | O que faz |
| --- | --- | --- |
| **CI** (`.github/workflows/ci.yml`) | `push` na `main`, `pull_request`, `workflow_dispatch` | Verifica `server/` em `ubuntu-latest` com PostgreSQL 17 (`fmt`, `clippy`, `CI_REQUIRE_POSTGRES=1 cargo test`, `build`) e `app/` em `macos-15` Apple Silicon (`fmt`, `clippy`, `test`, `build --release`), empacota `Idle-Hub-<versão>-macos-arm64.dmg` em modo `--unsigned-local` (ad-hoc), monta/verifica o `.dmg` e publica o artefato + `.sha256` por 14 dias. |
| **Release macOS DMG** (`.github/workflows/release-dmg.yml`) | Tag `v*` ou `workflow_dispatch` | Verifica `server/` (PostgreSQL 17) e `app/` (`macos-15` arm64), compila embutindo `IDLE_HUB_DEFAULT_URL` e `IDLE_HUB_GIT_SHA`, assina `Idle Hub.app` e o `.dmg` com **Developer ID Application** + **Hardened Runtime**, notariza e grampeia ambos na Apple (`xcrun notarytool` + `xcrun stapler`), valida com `spctl`, e publica no **GitHub Releases** com notas de release e checksum `.sha256`. |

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

---

## 5. Como publicar uma nova versão no GitHub Releases

1. Atualize a versão em `app/Cargo.toml` (`version = "X.Y.Z"`), `app/Cargo.lock` (se alterado) e `app/Info.plist` (`CFBundleShortVersionString`), além das observações de compatibilidade em [`docs/release/mvp-dmg.md`](../release/mvp-dmg.md).
2. Integre as alterações na branch `main` e aguarde o workflow **CI** (`.github/workflows/ci.yml`) passar 100% em `server` e `app`.
3. **Opção recomendada (via tag):** crie e envie a tag correspondente à versão de `app/Cargo.toml`:
   ```sh
   git checkout main
   git pull --ff-only
   git tag -a v0.1.0 -m "Idle Hub v0.1.0 (MVP macOS Apple Silicon)"
   git push origin v0.1.0
   ```
   O workflow **Release macOS DMG** valida automaticamente que `v0.1.0` corresponde a `app/Cargo.toml`, verifica `server/` e `app/`, assina, notariza, valida `spctl` e cria a release no GitHub com o `.dmg`, o `.sha256` e as notas geradas a partir de `docs/release/mvp-dmg.md`.
4. **Opção alternativa (dry-run ou acionamento manual):** em **Actions → Release macOS DMG → Run workflow** na branch `main`. Use `publish_release: false` se quiser apenas gerar e baixar o `.dmg` assinado/notarizado como artefato antes de publicar publicamente.

---

## 6. Checklist de validação em um Mac limpo (antes de divulgar o link)

Em um Mac Apple Silicon limpo (ou conta de usuário macOS nova sem credenciais/build local):

1. Baixar `Idle-Hub-<versão>-macos-arm64.dmg` e `.sha256` diretamente do GitHub Releases pelo navegador (preservando o atributo de quarentena `com.apple.quarantine` para exercitar o Gatekeeper real).
2. Confirmar `shasum -a 256 -c Idle-Hub-<versão>-macos-arm64.dmg.sha256` → `OK`.
3. Confirmar via Terminal:
   ```sh
   spctl --assess --type open --context context:primary-signature --verbose=4 Idle-Hub-<versão>-macos-arm64.dmg
   ```
4. Abrir o `.dmg`, arrastar `Idle Hub.app` para `/Applications` e abrir pelo Finder — confirmar que o Gatekeeper aceita a assinatura notarizada sem aviso de "desenvolvedor não identificado".
5. Na tela inicial de ativação, confirmar que o endereço padrão do servidor já aponta para a URL HTTPS da VPS (`IDLE_HUB_DEFAULT_URL`), concluir cadastro/login e vínculo pelo navegador padrão e confirmar a credencial gravada nas Chaves do macOS.
6. Autorizar notificações quando solicitado pelo macOS (`UNUserNotificationCenter`).
7. Abrir 2 contas de um jogo HTTPS (ex.: Evolve Idle), alternar entre Foco e Grade (`⌘G`), fechar a janela (`⌘W`) verificando o ícone na barra de menus, reabrir e encerrar com `⌘Q`.
8. Reabrir o app sem acesso ao servidor do hub (ou simulando indisponibilidade) e confirmar continuidade local dos perfis salvos.

---

## 7. Troubleshooting

- **`Tag 'vX.Y.Z' diverge de app/Cargo.toml`:** alinhe a versão em `app/Cargo.toml` antes de criar a tag.
- **`resource fork, Finder information, or similar detritus not allowed` no `codesign`:** `scripts/package-dmg.sh` já executa `xattr -cr` antes de assinar; se ocorrer localmente, confira se não há arquivos sincronizados pelo iCloud Drive dentro do worktree.
- **Notarização rejeitada (`Invalid`):** o script imprime automaticamente `xcrun notarytool log <submission_id>`. As causas mais comuns são: ausência de `--timestamp`, ausência de `--options runtime`, ou uso de certificado *Apple Development* em vez de **Developer ID Application**.
- **`spctl` falha no runner após notarizar:** confira se `xcrun stapler validate` passou tanto para `Idle Hub.app` quanto para o `.dmg` e se o certificado intermediário *Developer ID Certification Authority* está incluído no `.p12` ou instalado no sistema.
- **Erro `errSecMissingEntitlement (-34018)` no Keychain:** nunca adicione `keychain-access-groups` a `app/entitlements.plist` sem um provisioning profile embutido; mantenha `app/entitlements.plist` conforme versionado.
