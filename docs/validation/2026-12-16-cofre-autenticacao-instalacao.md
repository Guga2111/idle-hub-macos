# Validação #281 — Autenticação, acessibilidade e instalação do cofre local (`0.2.0`)

**Data:** 16/12/2026  
**Tarefa Oriens:** [#281](https://oriens.luisgosampaio.com/tasks?task=281) (Projeto 5 — Idle Hub para macOS)  
**SHA base:** `517d13e9ebfcc29b3a053b0231263993193d505e` (`main`, versão `0.2.0` preparada em [#280](./2026-12-16-preparacao-distribuicao-v020.md))  
**Ambiente:** macOS 26.6 (`25G72`), Apple Silicon (`arm64`), `rustc 1.100.1`, `cargo 1.100.1`, sessão gráfica com Keychain de login desbloqueado  
**Documentos de referência:**  
- [Validação #269 — Cofre local de logins nas Chaves do macOS](./2026-12-15-cofre-logins.md)  
- [Runbook de release `.dmg`](../runbooks/release-dmg.md) · [Notas da release `0.2.0`](../release/mvp-dmg.md)  
- [Validação #280 — Preparação da distribuição `0.2.0`](./2026-12-16-preparacao-distribuicao-v020.md)

---

## 1. Resumo e matriz de cobertura

A validação foi executada em um bundle de teste `Idle Hub.app` (`0.2.0`, assinatura ad-hoc + Hardened Runtime via `scripts/package-dmg.sh --unsigned-local`), usando exclusivamente perfis, credenciais, diretórios de estado (`--state-dir`) e serviços de Keychain (`--keychain-service`, `--login-vault-service`) descartáveis e isolados. Nenhum item real das Chaves do usuário foi lido ou alterado, e nenhum item de teste restou após o encerramento (`security dump-keychain | grep -c` = `0`).

| Dimensão exigida no aceite | Coberto nesta execução? | Evidência / Motivo |
| --- | --- | --- |
| Build release `0.2.0`, bundle `.app` e `.dmg` local | **Sim** | `cargo build --release --locked`, `scripts/package-dmg.sh --unsigned-local`, `hdiutil verify`, `shasum -a 256 -c`, `codesign --verify --deep --strict` (§ 3 e § 7) |
| Testes unitários + Keychain real com serviços próprios | **Sim** | `CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test --locked`: **106 passed; 0 failed** (inclui `macos_keychain_store_roundtrips_real_security_framework_item` e `macos_game_login_store_roundtrips_real_security_framework_item`) |
| `validate_login_vault.py` no bundle de teste `0.2.0` | **Sim** | **20/20 verificações passaram**, sem avisos (§ 3) |
| Salvar, consultar, editar (mantendo senha), excluir login e excluir conta (inclusive `NSAlert` reais) | **Sim** | Testado ponta a ponta no bundle `0.2.0`, com diálogos `NSAlert` reais validados tanto em **Cancelar** quanto em **Excluir/Remover** (§ 4.2) |
| Ausência de segredos no SQLite, logs, tráfego do hub, Histórico e Keychain residual | **Sim** | `0` ocorrências em `.sqlite3`/`-wal`/`-shm`/socket, `stdout`/`stderr`, requisições capturadas no hub local, `log show`, Histórico (`0` eventos) e `0` itens residuais no Keychain (§ 4.3) |
| Foco e teclado do cofre (`⌘⇧L`, `Tab`, `Return`, `Esc`) | **Sim** | Validado no bundle visível `0.2.0` após correção de `describe_first_responder()` (§ 4.1) |
| **Árvore de acessibilidade (AX)** do cofre | **Sim** | Inspeção real via `System Events` (antes e após a correção): todos os campos, botões, subrole `AXSecureTextField` e dicas conferidos (§ 2 e § 4.1) |
| **Autorização real (`LocalAuthentication`)** | **Parcial (pedido real sem aprovação física)** | O pedido real ao `LAContext` (`DeviceOwnerAuthentication`) foi disparado para `reveal` e `copy`, com janela visível aguardando Touch ID/senha; o pedido via `orca orchestration ask` (`msg_bd3c657ef54c`) ficou sem operador disponível (`msg_7c29fba8ef47`). A autenticação **não foi contornada**. Bloqueio de concorrência, cancelamento ao ocultar/fechar/trocar conta e isolamento da área de transferência foram provados; revelação visual após aprovação, colagem e limpeza em 60 s seguem listadas em § 6 |
| **Leitor de tela (VoiceOver auditivo)** | **Não** | Ligar o VoiceOver (`⌘F5`) toma teclado e áudio da sessão do operador; a árvore AX que o VoiceOver consome foi validada (§ 4.1) e a conferência auditiva consta em § 6 |

---

## 2. Defeitos comprovados do cofre corrigidos neste PR

Durante a validação no bundle `0.2.0`, foram comprovados e corrigidos dois defeitos restritos ao cofre em `app/src/macos_app.rs`:

1. **Autenticação local pendente não era cancelada ao ocultar ou minimizar a janela (`⌘W` / `⌘M`):**
   - **Observado antes:** com um pedido real de `LocalAuthentication` ativo (`pending_auth_action = "reveal"`), acionar o fechamento da janela para a barra de menus (`trigger_window_close_button` / `⌘W`) colocava `window_state = "hidden"`, mas mantinha `pending_auth_action = "reveal"` (sem chamar `LAContext.invalidate()`), contrariando a regra documentada de que fora de vista o cofre cancela a autenticação pendente.
   - **Correção (`relayout_views`):** quando `window_state != WindowState::Visible`, cancela explicitamente qualquer `pending_login_auth` ativo (`cancel_pending_login_auth()` + limpeza do feedback), além de ocultar a senha revelada caso esteja visível.
   - **Revalidado:** após `trigger_window_close_button`, `window_state = "hidden"` e `pending_auth_action = None` imediatamente.
2. **Campos do formulário do cofre sem rótulo acessível na árvore AX real:**
   - **Observado antes (`System Events`):** `username_field`, `password_field` (`AXSecureTextField`), `note_field` e `revealed_label` expunham `AXDescription = ""`, `AXTitle = ""` e `AXTitleUIElement = ""`. Quando o usuário reabre um login salvo (e o placeholder some porque há texto preenchido), o VoiceOver não anunciava qual campo correspondia a usuário, senha ou nota. Além disso, `describe_first_responder()` não mapeava os controles do cofre (retornava `other:NSTextView` / `other:NSSecureTextView`).
   - **Correção (`build_login_panel` e `describe_first_responder`):** adicionados `setAccessibilityLabel` em `username_field` (`"Usuário ou login"`), `password_field` (`"Senha"`), `note_field` (`"Nota (opcional)"`) e `revealed_label` (`"Senha revelada"`), `setAccessibilityHelp` em `Fechar` (`"Esc"`) e `Salvar` (`"Return"`), e identificação dos 8 controles do cofre em `describe_first_responder()`.
   - **Revalidado:** nova leitura da árvore AX confirmou todos os rótulos, subrole `AXSecureTextField` e retorno exato de `first_responder` (§ 4.1).

---

## 3. Verificações automatizadas e empacotamento local (`0.2.0`)

Comandos executados após as correções em `app/src/macos_app.rs`:

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

cd app
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test --locked
cd ..

./scripts/package-dmg.sh \
  --unsigned-local \
  --build-number 2 \
  --default-hub-url "https://idlehub.luisgosampaio.com" \
  --output-dir /tmp/idle-hub-281-dist

python3 app/scripts/validate_login_vault.py \
  --bin "/tmp/idle-hub-281-dist/Idle Hub.app/Contents/MacOS/idle-hub" \
  --out /tmp/validate_login_vault_281_final.json
```

| Comando | Resultado |
| --- | --- |
| `app/` `cargo fmt --check` | Passou (exit 0) |
| `app/` `cargo clippy --all-targets --locked -- -D warnings` | Passou (0 warnings) |
| `app/` `CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test --locked` | Passou: **106 passed; 0 failed** (incluindo os 2 testes reais de Keychain com serviços efêmeros) |
| `scripts/package-dmg.sh --unsigned-local --build-number 2 ...` | Passou: bundle `Idle Hub.app` (`0.2.0`, `arm64`, Hardened Runtime, entitlements `allow-jit`, `network.client`, `network.server`) e `Idle-Hub-0.2.0-macos-arm64.dmg` (`hdiutil verify`: VALID; `shasum -a 256 -c`: OK) |
| `validate_login_vault.py` no bundle `Idle Hub.app` | Passou: **20/20 verificações**, sem avisos |

---

## 4. Evidências das validações no bundle de teste (`Idle Hub.app` `0.2.0`)

### 4.1 Foco, teclado e árvore de acessibilidade real (`System Events`)

Executado sobre `/tmp/idle-hub-281-dist/Idle Hub.app/Contents/MacOS/idle-hub` em janela visível, com conta de teste `"Conta 1"` em `"Jogo Cofre"`:

- **Atalhos e foco:**
  - `⌘⇧L` abre o cofre (`main_view_mode = "login_vault"`) com foco inicial em `login_username_field`.
  - `Tab` percorre `login_username_field` → `login_password_field` → `login_note_field` → `login_username_field` (modo padrão do macOS; a cadeia `nextKeyView` encadeia os 8 controles `username → password → reveal → copy → note → delete → close → save → username` para Navegação por Teclado completa).
  - `Return` aciona **Salvar** e exibe `"Login salvo nas Chaves deste Mac."`.
  - `⌘⇧L` (segunda vez) e `Esc` fecham o cofre e devolvem o foco diretamente à `WKWebView` da conta selecionada (`webview:<id>`).
- **Árvore AX real (o que o VoiceOver recebe):**

| Controle | `AXRole` / `AXSubrole` | `AXDescription` / `AXTitle` | `AXHelp` | Estado (sem login → com login) |
| --- | --- | --- | --- | --- |
| Botão da sidebar | `AXButton` | `AXDescription: "Abrir cofre de Conta 1"` | `"Comando Maiúsculas L"` | `enabled = true` |
| Usuário | `AXTextField` | `AXDescription: "Usuário ou login"` | — | `enabled = true`, `focused = true` ao abrir |
| Senha | `AXTextField` / `AXSecureTextField` | `AXDescription: "Senha"` | — | Placeholder `"Senha da conta no jogo"` → `"Deixe em branco para manter a senha salva"` |
| Revelar | `AXButton` | `AXTitle: "Revelar senha"` | — | `enabled = false` → `true` |
| Copiar | `AXButton` | `AXTitle: "Copiar senha"` | — | `enabled = false` → `true` |
| Nota | `AXTextField` | `AXDescription: "Nota (opcional)"` | — | `enabled = true` |
| Excluir login | `AXButton` | `AXTitle: "Excluir login"` | — | `enabled = false` → `true` |
| Fechar | `AXButton` | `AXTitle: "Fechar"` | `"Esc"` | `enabled = true` |
| Salvar | `AXButton` | `AXTitle: "Salvar"` | `"Return"` | `enabled = true` |

*(Quando a senha é revelada após aprovação, `revealed_label` fica visível com `AXDescription = "Senha revelada"`.)*

### 4.2 LocalAuthentication, diálogos `NSAlert`, Keychain e `ConcealedType`

- **Pedido real de `LocalAuthentication` (`DeviceOwnerAuthentication`) sem contorno:**
  - Aberta sessão viva do bundle `Idle Hub.app` (`0.2.0`, serviço descartável `com.idlehub.validate-281-live.login.15e57c5f`), salvo login na `"Conta Cofre 1"`, editada a nota com senha em branco e disparado `request_game_login_secret(reveal)`: `pending_auth_action = "reveal"`, feedback `"Confirme sua identidade para revelar a senha."`, `password_revealed = false`.
  - Pedido enviado ao operador via `orca orchestration ask` (`msg_bd3c657ef54c`). O coordenador encerrou sem operador disponível (`msg_7c29fba8ef47`), mantendo `password_revealed = false`.
  - Pedido concorrente (`copy` enquanto `reveal` aguardava): recusado com `"Já há uma autenticação local em andamento."`.
  - Ocultar a janela (`trigger_window_close_button` / `⌘W`): cancelou imediatamente o pedido (`pending_auth_action = None`, `password_revealed = false`).
  - Reabrir a janela e solicitar `copy`: `pending_auth_action = "copy"`, feedback `"Confirme sua identidade para copiar a senha."`; trocar o painel para `"Conta Cofre 2"` cancelou o pedido (`pending_auth_action = None`), sem alterar `NSPasteboard.generalPasteboard.changeCount` nem gravar a senha na área de transferência.
  - Ação inválida (`"export"`) recusada (`"use reveal ou copy"`); pedido em conta sem login recusado (`"Nenhum login salvo para esta conta."`).
- **Metadados reais no Keychain (`security find-generic-password` sem `-w`):**
  - Item gravado em `~/Library/Keychains/login.keychain-db` (Keychain local, fora do iCloud), `class: "genp"`, `label: "Idle Hub — Login de conta de jogo"`, `desc: "Login de jogo guardado localmente pelo Idle Hub"`, `acct = <account_uuid>`, `gena = {"username":"...","note":"nota-editada-..."}`. Nenhuma senha presente nos atributos.
- **Confirmações nativas `NSAlert` na interface real (`System Events` isolado por PID):**
  1. **Excluir login → Cancelar:** diálogo exibiu `"Excluir o login salvo desta conta?"` / `"O usuário, a senha e a nota serão removidos das Chaves deste Mac. O perfil do jogo continua."` (botões `Cancelar`, `Excluir`). **Cancelar** manteve o login no app e o item nas Chaves.
  2. **Excluir login → Excluir:** removeu o login do app e o item das Chaves, manteve a conta na barra lateral e exibiu `"Login excluído das Chaves deste Mac."`.
  3. **Remover perfil com login salvo → Cancelar:** diálogo exibiu `"Remover o perfil e o login salvo?"` / `"Esta conta tem um login guardado no cofre. Remover o perfil também exclui esse login das Chaves deste Mac."` (botões `Cancelar`, `Remover`). **Cancelar** manteve a conta e o item nas Chaves.
  4. **Remover perfil com login salvo → Remover:** apagou a conta e o item das Chaves.
- **Mecanismo `org.nspasteboard.ConcealedType`:**
  - Conferida a sequência exata usada por `copy_secret_to_pasteboard` (`clearContents` → `setString:forType:NSPasteboardTypeString` → `setData:forType:"org.nspasteboard.ConcealedType"`) em um pasteboard privado descartável (`NSPasteboard.pasteboardWithUniqueName`, sem tocar na área de transferência do usuário): `pb.types` retornou `["public.utf8-plain-text", "NSStringPboardType", "org.nspasteboard.ConcealedType"]`.

### 4.3 Ausência de segredos e limpeza

Varredura ao final da sessão viva do bundle `0.2.0` (além dos 20 checks de `validate_login_vault.py`):

- Diretório de estado (`.sqlite3`, `-wal`, `-shm`, `app-stdout.log`, socket): **`0` arquivos com qualquer segredo**.
- Tráfego HTTP recebido pelo serviço do hub local (`HubCapture`): **`0` ocorrências**.
- Log unificado do macOS (`log show --predicate 'process == "idle-hub"'`): **`0` ocorrências**.
- Histórico de sessões (`get_history`): **`0` eventos** gerados pelo cofre; nenhuma notificação emitida.
- Chaves do macOS após encerramento: `security dump-keychain | grep -cE 'validate-281|validate-vault'` = **`0`** (nenhum item de teste residual; Keychain real do usuário intocado).

---

## 5. Validação do `.dmg` local montado (`0.2.0`)

Verificação executada sobre `/tmp/idle-hub-281-dist/Idle-Hub-0.2.0-macos-arm64.dmg` seguindo [`docs/runbooks/release-dmg.md` § 4.3](../runbooks/release-dmg.md#43-como-checar-versão-bundle-assinatura-e-checksum-do-dmg):

| Item | Valor observado |
| --- | --- |
| `shasum -a 256 -c Idle-Hub-0.2.0-macos-arm64.dmg.sha256` | `c69f5c5870524af893c8944e55dddb1e7f0db494a5b9af65fecb24279a3b0bcd  Idle-Hub-0.2.0-macos-arm64.dmg: OK` |
| `hdiutil verify` | `VALID` |
| Estrutura do volume montado | `Idle Hub.app` + symlink `Applications -> /Applications` |
| `CFBundleIdentifier` | `com.idlehub.macos` |
| `CFBundleShortVersionString` / `CFBundleVersion` | `0.2.0` / `2` |
| `Idle Hub.app/Contents/MacOS/idle-hub --version` | `idle-hub 0.2.0 (517d13e9ebfcc29b3a053b0231263993193d505e)` |
| `lipo -archs` | `arm64` |
| `codesign --verify --deep --strict --verbose=2` | `valid on disk`, `satisfies its Designated Requirement`, `Identifier=com.idlehub.macos`, `Signature=adhoc` |

Todos os artefatos temporários em `/tmp/idle-hub-281-*` foram removidos ao final.

---

## 6. Passos manuais pendentes (dependem de operador no Mac)

Como nenhum operador estava disponível para aprovar o Touch ID/senha do macOS durante esta sessão, permanecem pendentes exclusivamente os passos que dependem de presença física humana (use **somente credenciais descartáveis** e serviços de teste):

1. **Preparação isolada (sem tocar nos dados ou Keychain reais):**
   ```sh
   TEST_DIR="$(mktemp -d /tmp/idle-hub-manual-vault-XXXXXX)"
   RUN_ID="manual-$(date +%s)"
   "/Applications/Idle Hub.app/Contents/MacOS/idle-hub" \
     --state-dir "$TEST_DIR" \
     --hub-url "http://127.0.0.1:9" \
     --keychain-service "com.idlehub.manual.link.$RUN_ID" \
     --login-vault-service "com.idlehub.manual.login.$RUN_ID" \
     --skip-activation-for-testing
   ```
   Abra uma conta descartável (`⌘T`, ex.: `https://example.com/cofre`), abra o cofre (`⌘⇧L`) e salve usuário `teste.manual`, senha `Cofre-Manual-281!` e nota `teste`.
2. **Aprovação real de `LocalAuthentication` — Revelar senha:**
   - Clique em **Revelar senha** e clique em **Cancelar** no diálogo do macOS: confirme `"Autenticação cancelada. A senha continua protegida."` e nenhum segredo exibido.
   - Clique em **Revelar senha** novamente e aprove com **Touch ID ou senha do Mac**: confirme que `Cofre-Manual-281!` aparece ao lado dos botões e o botão muda para **Ocultar senha**.
   - Confirme que clicar em **Ocultar senha**, fechar o cofre (`Esc`) ou esconder a janela (`⌘W`) apaga imediatamente a senha da tela.
3. **Aprovação real de `LocalAuthentication` — Copiar senha, `ConcealedType` e limpeza após 60 s:**
   - Clique em **Copiar senha** e aprove novamente com **Touch ID ou senha do Mac**.
   - Imediatamente após aprovar, verifique o marcador sensível sem imprimir a senha no terminal:
     ```sh
     osascript -l JavaScript -e 'ObjC.import("AppKit"); var pb=$.NSPasteboard.generalPasteboard; var t=ObjC.deepUnwrap(pb.types)||[]; JSON.stringify({changeCount: pb.changeCount, concealed: t.indexOf("org.nspasteboard.ConcealedType")!==-1, hasText: (ObjC.unwrap(pb.stringForType($.NSPasteboardTypeString))||"").length>0});'
     ```
     Esperado: `concealed: true`, `hasText: true`. Se usar gerenciador de área de transferência compatível (ex.: Maccy), confirme que a senha não entrou no histórico dele.
   - Cole em um documento temporário do TextEdit para confirmar `Cofre-Manual-281!` (e feche sem salvar).
   - Aguarde **65 segundos** sem copiar nada e rode novamente o comando acima: esperado `hasText: false` (área de transferência limpa automaticamente) e `changeCount` incrementado.
4. **Conferência visual no Acesso às Chaves e leitor de tela (VoiceOver):**
   - Abra o **Acesso às Chaves**, pesquise `Idle Hub — Login de conta de jogo` e confirme que o item de teste está no chaveiro **login** (local) e não em **iCloud**.
   - *(Opcional)* Com VoiceOver (`⌘F5`) e "Navegação por teclado" ligados nos Ajustes do Sistema, confirme a leitura falada dos campos (`Usuário ou login`, `Senha` anunciado como campo seguro, `Nota (opcional)`) e a navegação `Tab` pelos 8 controles do cartão.
5. **Limpeza dos dados de teste:**
   - Exclua o login pelo botão **Excluir login** (confirmando no `NSAlert`), encerre o app (`⌘Q`), remova `"$TEST_DIR"` e confirme `security dump-keychain | grep -c "$RUN_ID"` = `0`.

---

## 7. Como confirmar identificador, checksum e instalação do `.dmg` após a publicação

Após o merge na `main` e a publicação da release `v0.2.0` pelo responsável autorizado (fora do escopo desta tarefa; ver [`docs/runbooks/release-dmg.md` § 5 e § 6](../runbooks/release-dmg.md#5-como-publicar-uma-nova-versão-no-github-releases)):

1. **Baixar pelo navegador** `Idle-Hub-0.2.0-macos-arm64.dmg` e `Idle-Hub-0.2.0-macos-arm64.dmg.sha256` da página de **GitHub Releases** (para preservar o atributo `com.apple.quarantine` e exercitar o Gatekeeper real).
2. **Confirmar o checksum SHA-256** e comparar com o digest publicado nas notas da release:
   ```sh
   cd ~/Downloads
   shasum -a 256 -c Idle-Hub-0.2.0-macos-arm64.dmg.sha256
   # Esperado: Idle-Hub-0.2.0-macos-arm64.dmg: OK
   hdiutil verify Idle-Hub-0.2.0-macos-arm64.dmg
   ```
3. **Confirmar identificador do bundle, versão, SHA exato da `main`, arquitetura e assinatura no `.dmg` montado:**
   ```sh
   EXPECTED_SHA="<SHA_FINAL_DA_MAIN_PUBLICADA>"
   MOUNT_DIR="$(mktemp -d /tmp/idle-hub-release-check-XXXXXX)"
   trap 'hdiutil detach "$MOUNT_DIR" -force >/dev/null 2>&1 || true; rmdir "$MOUNT_DIR" 2>/dev/null || true' EXIT
   hdiutil attach -nobrowse -readonly -mountpoint "$MOUNT_DIR" ~/Downloads/Idle-Hub-0.2.0-macos-arm64.dmg

   APP="$MOUNT_DIR/Idle Hub.app"
   /usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$APP/Contents/Info.plist"
   # Esperado: com.idlehub.macos
   /usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist"
   # Esperado: 0.2.0
   /usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$APP/Contents/Info.plist"
   # Esperado: GITHUB_RUN_NUMBER da execução de release (> 3)
   "$APP/Contents/MacOS/idle-hub" --version
   # Esperado: idle-hub 0.2.0 (<EXPECTED_SHA>)
   lipo -archs "$APP/Contents/MacOS/idle-hub"
   # Esperado: arm64
   codesign --verify --deep --strict --verbose=2 "$APP"
   codesign -dv --verbose=2 "$APP" 2>&1 | grep -E 'Identifier|Flags|Signature|Authority'
   ```
4. **Instalar ou substituir em `/Applications`:**
   - Abrir o `.dmg` no Finder, arrastar `Idle Hub.app` para `Applications` (substituindo `v0.1.0` se já instalada) e ejetar o volume.
   - Se publicado com **Developer ID + notarização**, validar `spctl --assess --type open --context context:primary-signature --verbose=4 ~/Downloads/Idle-Hub-0.2.0-macos-arm64.dmg` e abertura direta sem aviso.
   - Se publicado em modo **open-source ad-hoc**, seguir o procedimento de `docs/release/mvp-dmg.md` (**Ajustes do Sistema → Privacidade e Segurança → Abrir Mesmo Assim** ou `xattr -cr "/Applications/Idle Hub.app"`).
5. **Confirmar continuidade e cofre após instalar:**
   - Na abertura de `/Applications/Idle Hub.app`, confirmar `CFBundleIdentifier = com.idlehub.macos`, grupos/contas/perfis WebKit preservados (em atualização da `v0.1.0`) e `IDLE_HUB_DEFAULT_URL = https://idlehub.luisgosampaio.com` (em instalação limpa).
   - Em builds ad-hoc atualizados, observar se o macOS exibe o diálogo esperado de acesso às Chaves (`"Idle Hub quer usar informações confidenciais..."`) ao revelar/copiar um login salvo anteriormente, conforme documentado em [`docs/validation/2026-12-15-cofre-logins.md` § 4](./2026-12-15-cofre-logins.md#4-limitações-conhecidas).
