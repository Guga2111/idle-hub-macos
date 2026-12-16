# Validação #283 — Painel de lives no instalador `.dmg` (`0.2.0`)

**Data:** 16/12/2026  
**Tarefa Oriens:** [#283](https://oriens.luisgosampaio.com/tasks?task=283) (Projeto 5 — Idle Hub para macOS)  
**SHA base (build candidato):** `4582f480a8ecbaf7a1652a3aa7e4e32b057b5373` (`main`, versão `0.2.0` após [#280](./2026-12-16-preparacao-distribuicao-v020.md) e [#281](./2026-12-16-cofre-autenticacao-instalacao.md))  
**Artefato `.dmg` de teste:** `Idle-Hub-0.2.0-macos-arm64.dmg` (`1.415.437 bytes`, modo `--unsigned-local` ad-hoc + Hardened Runtime)  
**Checksum SHA-256 do artefato de teste:** `62cc49823a54184d00fe4bcf54141001f638f82a9b5986300fef18d89d617ae7`  
**Ambiente:** Apple Silicon (`arm64`), macOS 26.6 (`25G72`), `rustc 1.100.1`, `cargo 1.100.1`  
**Documentos de referência:**  
- [Validação #270 — Lives da Twitch e da Kick em painel lateral (PR #5 e PR #9)](./2026-12-15-lives-twitch-kick.md)  
- [Validação #280 — Preparação da distribuição pós-MVP `0.2.0`](./2026-12-16-preparacao-distribuicao-v020.md)  
- [Runbook de release `.dmg`](../runbooks/release-dmg.md) · [Notas da release `0.2.0`](../release/mvp-dmg.md)

---

## 1. Resumo e matriz de cobertura

A validação executou o roteiro do painel de lives **diretamente a partir do `Idle Hub.app` montado de um `.dmg` local `0.2.0`** (assinatura ad-hoc + Hardened Runtime `15.2.0` com `app/entitlements.plist`), usando exclusivamente contas de jogo, diretórios de estado (`--state-dir`), sockets (`--control-socket`) e serviços de Keychain (`--keychain-service`, `--login-vault-service`) descartáveis e isolados. Nenhuma conta real foi usada, a instância de produção em execução no Mac (`/Applications/Idle Hub.app`, PID `64397`) permaneceu intocada e o Wi-Fi/rede global do usuário não foi alterado. **Nenhum defeito ou regressão foi encontrado** (nenhum código de produção precisou ser alterado).

| Dimensão exigida em #283 | Coberto no build candidato `0.2.0`? | Evidência / Observação |
| --- | --- | --- |
| Build release `0.2.0`, empacotamento `.dmg`, checksum e montagem somente leitura | **Sim** | `cargo build --release --locked`, `scripts/package-dmg.sh --unsigned-local`, `shasum -a 256 -c: OK`, `hdiutil verify: VALID`, `codesign --verify --deep --strict`, `lipo -archs: arm64` (§ 2) |
| Execução real sob Hardened Runtime (`allow-jit`, `network.client`, `network.server`) direto do `.dmg` montado | **Sim** | `bundle_is_app = true`, `CFBundleIdentifier = com.idlehub.macos`, `IDLE_HUB_DEFAULT_URL = https://idlehub.luisgosampaio.com`, mídia da Twitch e Kick funcionando sem bloqueio do Hardened Runtime (§ 2 e § 3) |
| Twitch e Kick com canais públicos ativos ao lado de sessões reais de jogo | **Sim** | **Twitch (`alanzoka`)** e **Kick (`gmhikaru`)** com vídeo real confirmado visualmente e por asserção `HTMLMediaElement playback` ao lado de 2 contas descartáveis de **Evolve Idle** sem recarregar (§ 3.2 e § 3.4) |
| Abertura sem autoplay, textos na tela, `⌘⌥L` e links inválidos | **Sim** | Textos conferidos na árvore AX e em captura visual (`Nada é reproduzido antes disso`); `⌘⌥L` abre/fecha sem carregar WebView; 4 links inválidos recusados com mensagens exatas (§ 3.1) |
| Clique no player (Twitch e Kick) | **Sim** | Clique em segundo plano (`orca computer click`) abriu o HUD de controles na Twitch (pausa `||`, ícone de som desmutado, dados do canal) e pausou a reprodução na Kick exibindo o botão central `▶` (§ 3.2 e § 3.4) |
| Redimensionamento da janela e alternância Foco/Grade | **Sim** | Janela redimensionada em `880×640`, `1440×880` (`1380×840`) e `1200×780`, e alternância `Foco → Grade → Foco` com 2 jogos visíveis ao lado do painel: zero recarregamento e mesmos PIDs (§ 3.2 e § 3.4) |
| Comportamento ao perder conectividade e recuperação (falha isolada, sem mexer no Wi-Fi) | **Sim** | Exercitadas duas falhas isoladas no subprocesso de teste: (a) queda do `WebContent` do painel (`kill -9`) e (b) interrupção do `com.apple.WebKit.Networking` do próprio subprocesso (`WebKitErrorDomain 300`), ambas exibindo aviso vermelho + **Abrir no navegador** destacado + recuperação completa ao clicar em **Assistir** novamente, mantendo o jogo intacto (§ 3.5) |
| Encerramento do WebContent ao fechar o painel e retorno de CPU/RAM | **Sim** | WebContent encerrou em **`0,106 s`** após **Fechar** (`0,134 s` e `0,041 s` nas trocas de canal); após 30 s, CPU total voltou para `2,81%` (base só jogo: `3,94%`) e `live_panel_bytes = 0` (§ 3.6) |
| Limitações de canais com restrição de idade (sem contorno nem login) | **Sim** | **Twitch (`gaules`)** exibiu o bloqueio oficial *"Só um segundo... Você deve entrar ou criar uma conta para continuar"* sem asserção de mídia; sem contorno ou conta de terceiros; **Abrir no navegador** apontou `https://www.twitch.tv/gaules` (§ 3.3) |
| Abertura no navegador padrão | **Parcial (resolução real + captura no app; abertura real de abas diferida)** | `NSWorkspace.URLForApplicationToOpenURL` resolveu `twitch.tv/alanzoka` e `kick.com/gmhikaru` para `/Applications/Brave Browser.app`; **Abrir no navegador** validado em modo `--capture-browser-url-for-testing` (normal e após falhas). Sem operador presente (`msg_7523b4be3627`), a abertura efetiva de abas no Brave ativo do usuário foi preservada para o checklist do `.dmg` público (§ 3.7 e § 6) |
| Áudio presencial (ouvido por operador) | **Não (sem operador disponível)** | Instância montada do `.dmg` (`0.2.0`, PID `60642`) mantida reproduzindo `twitch.tv/alanzoka` com som desmutado e `HTMLMediaElement playback` ativa; pedido enviado via `orca orchestration ask` (`msg_156ffe90cffd`) encerrou sem operador disponível (`msg_7523b4be3627`). Permanece listado em § 6 |

---

## 2. Verificações automatizadas, empacotamento e inspeção do `.dmg` montado

### 2.1 Checagens em `app/` (SHA `4582f480a8ecbaf7a1652a3aa7e4e32b057b5373`)

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

plutil -lint app/Info.plist app/entitlements.plist
cd app
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test --locked
IDLE_HUB_DEFAULT_URL="https://idlehub.luisgosampaio.com" \
  IDLE_HUB_GIT_SHA="4582f480a8ecbaf7a1652a3aa7e4e32b057b5373" \
  cargo build --release --locked
```

| Verificação | Resultado |
| --- | --- |
| `plutil -lint app/Info.plist app/entitlements.plist` | Passou (`OK` em ambos) |
| `cargo fmt --check` | Passou (exit 0) |
| `cargo clippy --all-targets --locked -- -D warnings` | Passou (0 warnings) |
| `CI_REQUIRE_MACOS_KEYCHAIN=1 cargo test --locked` | Passou: **106 passed; 0 failed** (inclui 7 testes unitários em `live_channel::tests` e os 2 round-trips reais no `Security.framework`) |
| `cargo build --release --locked` | Passou (`59.36s`, binário `arm64`) |

### 2.2 Empacotamento e inspeção do `.dmg` montado (`0.2.0`)

```sh
./scripts/package-dmg.sh \
  --unsigned-local \
  --skip-build \
  --binary app/target/release/idle-hub \
  --build-number 2 \
  --default-hub-url "https://idlehub.luisgosampaio.com" \
  --git-sha "4582f480a8ecbaf7a1652a3aa7e4e32b057b5373" \
  --output-dir /tmp/idle-hub-283-dist

hdiutil attach -nobrowse -readonly -mountpoint /tmp/idle-hub-283-mount \
  /tmp/idle-hub-283-dist/Idle-Hub-0.2.0-macos-arm64.dmg
```

| Item verificado no `.dmg` montado | Valor observado |
| --- | --- |
| Artefato `.dmg` | `Idle-Hub-0.2.0-macos-arm64.dmg` (**1.415.437 bytes**, ~1,35 MiB UDZO) |
| Checksum SHA-256 (`shasum -a 256 -c`) | `62cc49823a54184d00fe4bcf54141001f638f82a9b5986300fef18d89d617ae7  Idle-Hub-0.2.0-macos-arm64.dmg: OK` |
| Integridade da imagem (`hdiutil verify`) | `VALID` (MBR, GPT e APFS verificados) |
| Conteúdo da raiz montada (`/tmp/idle-hub-283-mount`) | `Idle Hub.app` + symlink `Applications -> /Applications` |
| `Info.plist` (`plutil -lint` + `PlistBuddy`) | `OK` · `CFBundleIdentifier = com.idlehub.macos`, `CFBundleShortVersionString = 0.2.0`, `CFBundleVersion = 2`, `LSMinimumSystemVersion = 14.0` |
| Binário `Contents/MacOS/idle-hub --version` | `idle-hub 0.2.0 (4582f480a8ecbaf7a1652a3aa7e4e32b057b5373)` |
| Arquitetura e tamanho do binário | `lipo -archs` = `arm64` · **2.936.576 bytes** |
| Assinatura (`codesign --verify --deep --strict --verbose=2`) | `valid on disk`, `satisfies its Designated Requirement`, `Identifier=com.idlehub.macos`, `Signature=adhoc`, `Runtime Version=15.2.0` |
| Entitlements embutidos (`codesign -d --entitlements - --xml`) | `com.apple.security.cs.allow-jit = true`, `com.apple.security.network.client = true`, `com.apple.security.network.server = true` |
| Boot isolado do `.app` montado **sem** `--hub-url` | `app_version = "0.2.0"`, `git_sha = "4582f480a8ecbaf7a1652a3aa7e4e32b057b5373"`, `hub_url = "https://idlehub.luisgosampaio.com"`, `bundle_is_app = true`, `bundle_identifier = "com.idlehub.macos"`, `exit = 0` |

---

## 3. Evidências funcionais no `Idle Hub.app` montado do `.dmg`

Todas as execuções abaixo lançaram `/tmp/idle-hub-283-mount/Idle Hub.app/Contents/MacOS/idle-hub` diretamente do volume montado em modo somente leitura, com `--state-dir`, `--control-socket`, `--keychain-service` (`com.idlehub.validate283.link.*`), `--login-vault-service` (`com.idlehub.validate283.login.*`), `--hub-url http://127.0.0.1:9`, `--skip-activation-for-testing` e `--window-state visible`.

Contas descartáveis de jogo abertas na sessão principal (`PID 55587`):
- `Live Evolve 1` — `https://pmotschmann.github.io/Evolve/` (`web_content_pid = 55592`, `webview_instance_id = 1`, marcador JS `window.__ih283Marker = "evolve-alive-283"`).
- `Live Evolve 2` — `https://pmotschmann.github.io/Evolve/` (`web_content_pid = 55607`, `webview_instance_id = 2`, marcador JS `window.__ih283Marker2 = "evolve2-alive-283"`).

### 3.1 Abertura sem autoplay, textos na interface, `⌘⌥L` e links inválidos

- **Antes de abrir o painel:** `live_panel.open = false`, `webview_loaded = false`, `web_pid = null`.
- **Atalho `⌘⌥L`:** abriu o painel mantendo `webview_loaded = false`. Fechar (`⌘⌥L`) e reabrir (`⌘⌥L`) manteve `webview_loaded = false` (nada carrega nem toca automaticamente).
- **Textos verificados na árvore AX real e em captura da janela:**
  - Cabeçalho: `"Lives · Twitch e Kick"`, botões `"Fechar"`, `"Assistir"`, `"Abrir no navegador"`.
  - Estado inicial: `"Cole o link de um canal e clique em Assistir. Nada é reproduzido antes disso."`.
  - Corpo vazio: `"Aceita links de twitch.tv e kick.com. A live roda em uma sessão separada das contas de jogo e é encerrada ao fechar o painel."`.
- **Links inválidos recusados sem criar WebView (`webview_loaded = false` em todos):**
  - `http://twitch.tv/x` → `"Links HTTP não são permitidos. Use o endereço https:// do canal."`
  - `https://twitch.tv.evil.com/x` → `"\"twitch.tv.evil.com\" não é um endereço oficial. Use links de twitch.tv ou kick.com."`
  - `https://youtube.com/x` → `"\"youtube.com\" não é um endereço oficial. Use links de twitch.tv ou kick.com."`
  - `https://twitch.tv/videos/1` → `"O link não aponta para um canal. Use o formato https://www.twitch.tv/canal ou https://kick.com/canal."`

### 3.2 Twitch ao vivo (`https://www.twitch.tv/alanzoka`), clique no player, redimensionamento e Foco/Grade

- **Canal escolhido na hora:** `twitch.tv/alanzoka` (Super Metroid, ~6.200–6.658 espectadores, `contentClassificationLabels = []`, sem restrição de idade).
- **Carregamento e reprodução sob Hardened Runtime:**
  - `panel_url = https://player.twitch.tv/?channel=alanzoka&parent=twitch.tv&player=popout`, `web_pid = 55837`, `playback_failed = false`.
  - Estado na interface: `"Twitch · alanzoka no painel. Use os controles do player para pausar ou ajustar o volume."`.
  - Capturas visuais aos 40 s+ (após pre-roll) mostraram a câmera do streamer + gameplay de Super Metroid em andamento ao lado do Evolve Idle.
  - Asserção de mídia do macOS (`pmset -g assertions`): `PreventUserIdleDisplaySleep named: "com.apple.WebCore: HTMLMediaElement playback"` ativa aos 15 s, 45 s e durante toda a reprodução.
- **Clique no player da Twitch:** clique em segundo plano (`orca computer click`) na área do vídeo abriu o HUD completo do player da Twitch (título da live, `alanzoka`, controles inferiores com botão de pausa `||`, ícone de alto-falante **desmutado**, engrenagem e tela cheia) sem afetar o jogo ao lado.
- **Redimensionamento e alternância Foco/Grade com a Twitch tocando:**
  - Redimensionado para `880×640`, `1440×880` (`1380×840`) e `1200×780`: a barra superior adaptou os botões no modo estreito, o painel manteve largura limitada preservando a área do jogo e `game1_pid` (`55592`), `webview_instance_id` (`1`) e `live_panel.web_pid` (`55837`) permaneceram idênticos.
  - Alternado `Foco → Grade → Foco`: em **Grade**, ambas as contas (`Live Evolve 1` e `Live Evolve 2`) ficaram visíveis simultaneamente ao lado do painel da Twitch, com mesmos PIDs (`55592`, `55607`, `55837`) e zero recarregamento (`window.__ih283Marker = "evolve-alive-283"`, `elapsed_ms = 100.301 ms`).

### 3.3 Canal com restrição de idade (`https://www.twitch.tv/gaules`) — sem contorno nem login

- Ao trocar de `alanzoka` para `https://www.twitch.tv/gaules` (`contentClassificationLabels = ['MatureGame']`), o WebContent anterior (`55837`) encerrou em **`0,134 s`** e um novo WebContent (`56275`) carregou o player da Twitch.
- Após o anúncio inicial, a captura visual aos 40 s confirmou a tela oficial de restrição da Twitch:
  > *"Só um segundo... O conteúdo de Gaules é destinado a públicos específicos. Pode conter: Jogo apenas para adultos. Você deve entrar ou criar uma conta para continuar."*
- `pmset -g assertions` aos 40 s ficou vazio (`[]`), comprovando ausência de reprodução por trás da tela de bloqueio.
- **Limitação documentada e respeitada:** como a sessão do painel é intencionalmente não persistente (`WKWebsiteDataStore::nonPersistentDataStore()`) e não faz login nem abre pop-ups de autenticação, canais com restrição de idade ou exigência de conta não reproduzem no painel. Nenhum bloqueio foi contornado e nenhuma conta de terceiros foi usada; **Abrir no navegador** resolveu `https://www.twitch.tv/gaules` (`"Twitch · gaules aberto no navegador padrão."`).

### 3.4 Kick ao vivo (`https://kick.com/gmhikaru`), clique no player e janela fechada (`⌘W`)

- **Canal escolhido na hora:** `kick.com/gmhikaru` (Speed Chess Championship, ~11.500–12.000 espectadores, `is_mature = false`).
- Ao trocar da Twitch (`gaules`) para a Kick, o WebContent anterior (`56275`) encerrou em **`0,041 s`**.
- **Reprodução sob Hardened Runtime:**
  - `panel_url = https://player.kick.com/gmhikaru?autoplay=true`, `web_pid = 56496`, `playback_failed = false`.
  - Estado na interface: `"Kick · gmhikaru no painel. Use os controles do player para pausar ou ajustar o volume."`.
  - Captura visual aos 20 s mostrou a transmissão de xadrez + câmeras ao vivo ao lado do Evolve Idle; `pmset -g assertions` confirmou `PreventUserIdleDisplaySleep named: "com.apple.WebCore: HTMLMediaElement playback"`.
- **Clique no player da Kick:** clique em segundo plano (`orca computer click`) no player pausou diretamente a transmissão e exibiu o botão central `▶`, `KICK`, `12K · 07:07:50`, `Visit KICK for HD` e o botão de tela cheia, comprovando resposta interativa real dentro do bundle `.app` endurecido.
- **Redimensionamento (`880×640` e `1380×840`) e fechamento da janela (`⌘W`):**
  - Capturas em janela estreita e larga confirmaram layout íntegro sem recarregar o jogo.
  - Ao fechar a janela (`trigger_window_close_button`, `window_visible = false`) com a Kick tocando, a reprodução continuou em segundo plano (`PreventUserIdleSystemSleep named: "com.apple.WebCore: HTMLMediaElement playback"`, mesmo `web_pid = 56496`); ao reabrir (`trigger_dock_reopen`), painel e jogo voltaram intactos.

### 3.5 Perda de conectividade isolada, queda do painel e recuperação (sem derrubar o Wi-Fi)

Para exercitar indisponibilidade e recuperação **sem alterar o Wi-Fi ou a rede global do usuário** (e sem afetar o `/Applications/Idle Hub.app` PID `64397`), avaliamos primeiro `sandbox-exec` com `(deny network-outbound)`: confirmou-se que no macOS o `com.apple.WebKit.Networking` é um serviço XPC lançado pelo `launchd` fora do perfil Seatbelt do processo chamador. Em seguida, foram exercitados **dois cenários reais e estritamente isolados ao subprocesso de teste**:

1. **Falha isolada do processo `WebContent` do painel (`kill -9 56496`, somente o PID da Kick):**
   - **Detecção imediata:** `playback_failed = true`, `web_pid = 0`.
   - **Feedback visual (confirmado em captura e AX):** texto em vermelho `"Reprodução interna indisponível (o processo do WebKit do painel foi encerrado). Use Abrir no navegador."` com o botão **Abrir no navegador** destacado em azul (`controlAccentColor`).
   - **Continuidade do jogo:** `Live Evolve 1` manteve PID `55592` e marcador `evolve-alive-283` intactos.
   - **Alternativa externa:** `open_live_in_browser` retornou `"Kick · gmhikaru aberto no navegador padrão."`.
   - **Recuperação interna:** novo acionamento de **Assistir** (`play_live_channel` com `kick.com/gmhikaru`) recriou a WebView do painel em novo WebContent (`web_pid = 56801`, `playback_failed = false`) e retomou a reprodução (`HTMLMediaElement playback` ativa).
2. **Interrupção isolada de conectividade do subprocesso de teste (`kill -9 55591`, apenas o processo `com.apple.WebKit.Networking` pertencente ao subprocesso de teste durante navegação provisional de `twitch.tv/alanzoka`):**
   - **Detecção imediata (`didFailProvisionalNavigation`):** `playback_failed = true` mantendo o `WebContent` do painel vivo (`web_pid = 56870`), exibindo em vermelho `"Reprodução interna indisponível (O WebKit encontrou um erro interno (WebKitErrorDomain 300)). Use Abrir no navegador."` com **Abrir no navegador** destacado.
   - **Continuidade do jogo:** `Live Evolve 1` (já carregado em memória) manteve PID `55592` e marcador `evolve-alive-283` intactos.
   - **Alternativa externa:** `open_live_in_browser` retornou `"Twitch · alanzoka aberto no navegador padrão."`.
   - **Recuperação após retorno da conectividade:** novo acionamento de **Assistir** (`play_live_channel` com `kick.com/gmhikaru`) fez o WebKit reiniciar automaticamente um novo `com.apple.WebKit.Networking` (`56871`), limpou `playback_failed = false` e retomou a reprodução real em novo `WebContent` (`56877`, `HTMLMediaElement playback` ativa).

### 3.6 Encerramento do WebContent ao fechar o painel, CPU/RAM (`top`) e telemetria `#279`

- **Ao clicar em Fechar (`close_live_panel`):**
  - O WebContent do painel (`56877`) deixou de existir (`ps -p 56877` vazio) em **`0,106 s`**.
  - `live_panel` voltou a `open = false`, `webview_loaded = false`, `web_pid = null`.
  - Reabrir o painel com `⌘⌥L` confirmou `webview_loaded = false` (sem retomada automática).
- **Continuidade integral do jogo do início ao fim (~4 min 35 s):**
  - `Live Evolve 1`: `web_content_pid = 55592` e `webview_instance_id = 1` inalterados; `window.__ih283Marker = "evolve-alive-283"` com `elapsed_ms = 264.827 ms`.
  - `Live Evolve 2`: `web_content_pid = 55607` e `webview_instance_id = 2` inalterados; `window.__ih283Marker2 = "evolve2-alive-283"`.
  - Encerramento limpo via `quit` (`exit_code = 0`).

Amostras `top -l 13 -s 1 -stats pid,cpu,mem,power` (descartando a 1ª amostra; média de 12 amostras) com **2 contas de Evolve Idle** ativas no bundle `.app` montado (`0.2.0`) e leitura nativa de memória `#279` (`status.memory`):

| Fase | `idle-hub` (`CPU · MEM · PWR`) | Jogos (2× Evolve) | WebContent painel | WebKit GPU | WebKit Net | Total `top` (`CPU · MEM · PWR`) | Telemetria `#279` (`status.memory.app`) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Só os jogos (painel fechado, antes) | 0,24 · 44 · 0,49 | 3,35 · 229 · 3,51 | — | 0,35 · 71 · 0,36 | 0,00 · 12 · 0,01 | **3,94% · 355 MB · 4,37** | Total `367 MiB` (abas `239`, compartilhados `83`, app `44`, `lives = 0`) |
| Twitch (`alanzoka`) tocando (45 s+) | 0,28 · 47 · 0,48 | 2,50 · 252 · 2,65 | 1,78 · 348 · 1,84 | 5,46 · 90 · 5,95 | 0,67 · 31 · 0,72 | **10,69% · 767 MB · 11,64** | Total `770 MiB` (abas `252`, compartilhados `121`, app `47`, **`lives 350 MiB`**) |
| Kick (`gmhikaru`) tocando (20 s+) | 0,37 · 47 · 0,59 | 2,48 · 323 · 2,57 | 2,96 · 170 · 3,05 | 6,38 · 101 · 6,70 | 0,64 · 21 · 0,68 | **12,83% · 662 MB · 13,59** | Total `671 MiB` (abas `328`, compartilhados `121`, app `47`, **`lives 175 MiB`**) |
| 30 s após **Fechar** | 0,23 · 47 · 0,41 | 2,39 · 281 · 2,54 | encerrado (`0,106 s`) | 0,19 · 87 · 0,27 | 0,00 · 10 · 0,03 | **2,81% · 425 MB · 3,25** | Total `427 MiB` (abas `282`, compartilhados `97`, app `48`, **`lives = 0`**) |

### 3.7 Abertura no navegador padrão e áudio presencial (`orca orchestration ask`)

- **Navegador padrão resolvido pelo macOS:** `NSWorkspace.sharedWorkspace.URLForApplicationToOpenURL` retornou `/Applications/Brave Browser.app` tanto para `https://www.twitch.tv/alanzoka` quanto para `https://kick.com/gmhikaru`.
- **Fluxo do botão Abrir no navegador:** testado no `.app` montado com `--capture-browser-url-for-testing` para Twitch (`alanzoka`, `gaules`) e Kick (`gmhikaru`), inclusive imediatamente após a queda do WebContent e após a falha isolada do `WebKit.Networking`, exibindo `"Twitch · alanzoka aberto no navegador padrão."`, `"Twitch · gaules aberto no navegador padrão."` e `"Kick · gmhikaru aberto no navegador padrão."`.
- **Áudio presencial via `orca orchestration ask`:** uma instância montada do `.dmg` (`0.2.0`, PID `60642`, estado isolado) foi mantida aberta reproduzindo `https://www.twitch.tv/alanzoka` ao lado do Evolve Idle com `HTMLMediaElement playback` ativa e alto-falante desmutado no player; enviamos a pergunta `msg_156ffe90cffd` consultando presença de operador para confirmar áudio audível e autorizar abertura real de abas no Brave Browser do usuário. O coordenador encerrou sem resposta de operador (`msg_7523b4be3627`). Por isso, **não** afirmamos audição humana presencial e **não** abrimos abas com áudio no Brave Browser ativo do usuário (`PID 656`).
- **Limpeza ao final:** volume `/tmp/idle-hub-283-mount` desmontado (`"disk4" ejected`), `/tmp/idle-hub-283-dist` e diretórios temporários removidos, `0` processos de teste remanescentes e `security dump-keychain | grep -c validate283` = **`0`**.

---

## 4. Comparação com as evidências do PR #9 (`d50b767`)

O [PR #9](https://github.com/Guga2111/idle-hub-macos/pull/9) (`d50b767`, [seção 6 de `2026-12-15-lives-twitch-kick.md`](./2026-12-15-lives-twitch-kick.md#6-validação-de-reprodução-e-consumo-15122026)) validou o binário solto `0.1.0` em `c4172b7` (antes do redesign `#274`–`#278`, da telemetria `#279` e da preparação `0.2.0` em `#280`). Comparativo direto:

| Aspecto | PR #9 (`c4172b7`, `0.1.0` binário solto) | Esta validação #283 (`4582f48`, `.dmg` `0.2.0` montado) |
| --- | --- | --- |
| Artefato executado | Binário solto `app/target/release/idle-hub` (sem `.app`/`.dmg` nem Hardened Runtime) | `Idle Hub.app` (`0.2.0`) **montado diretamente do `.dmg` local** sob **Hardened Runtime `15.2.0`** + `app/entitlements.plist` |
| Custo adicional de CPU da live | Twitch `+6,6 pp` · Kick `+10,9 pp` (com 1 jogo) | Twitch `+6,75 pp` · Kick `+8,89 pp` (com 2 jogos) — **mesmo patamar, sem regressão pós-redesign** |
| Memória do painel | `~357 MB` (Twitch) / `~264 MB` (Kick) só via `top` | `348 MB` (`lives 350 MiB` na telemetria `#279`) na Twitch · `170 MB` (`lives 175 MiB` na `#279`) na Kick · `0` ao fechar |
| Encerramento do WebContent ao fechar | `0,12–0,13 s` | **`0,106 s`** ao fechar (`0,134 s` e `0,041 s` nas trocas de canal) |
| Retorno de CPU/energia 30 s após Fechar | Voltou ao patamar de "só o jogo" (`1,80`/`1,95` × `2,19`/`1,68`) | Voltou abaixo da base (`2,81%` × `3,94%`) e `live_panel_bytes = 0` |
| Textos na tela e árvore AX (4.2.1) | Pendente em PR #9 § 6.6 | **Fechado nesta validação** (AX real + captura visual) |
| Clique no player (4.2.4) | Pendente em PR #9 § 6.6 | **Fechado nesta validação** (HUD na Twitch e pausa `▶` na Kick confirmados em capturas) |
| Redimensionamento da janela (4.2.5) | Pendente em PR #9 § 6.6 | **Fechado nesta validação** (`880×640`, `1440×880`, `1380×840`, `1200×780` + Foco/Grade sem recarregar) |
| Perda de conectividade isolada + recuperação | Apenas `kill -9` no WebContent (sem teste de recuperação ou queda do `Networking`) | **Ampliado nesta validação:** `kill -9` do WebContent + interrupção isolada do `WebKit.Networking` (`WebKitErrorDomain 300`), ambos com fallback **Abrir no navegador** e **recuperação interna** via **Assistir** |
| Canal com restrição de idade (4.3.3) | Não retestado no PR #9 (citava seção 3) | **Retestado e capturado** no `.dmg` `0.2.0` (`twitch.tv/gaules`, bloqueio oficial sem bypass e sem mídia) |
| Áudio ouvido por pessoa + abertura real de aba no navegador | Pendente em PR #9 § 6.6 | Continua dependente de presença de operador no Mac (§ 6) |

---

## 5. Build candidato local (`0.2.0`) × Publicação final do `.dmg` público

### Já verificado neste build candidato local (`4582f480a8ecbaf7a1652a3aa7e4e32b057b5373`)

- Compilação `release` (`0.2.0`), `fmt`, `clippy` (`-D warnings`) e `106` testes unitários + Keychain em `app/`.
- Empacotamento `Idle-Hub-0.2.0-macos-arm64.dmg` (`1.415.437 bytes`, SHA-256 `62cc49823a54184d00fe4bcf54141001f638f82a9b5986300fef18d89d617ae7`), `hdiutil verify: VALID`, montagem somente leitura, `Info.plist`, `arm64`, assinatura ad-hoc + Hardened Runtime `15.2.0` e entitlements (`allow-jit`, `network.client`, `network.server`).
- Compatibilidade integral do painel de lives com Hardened Runtime, redesign (`#274`–`#278`) e leitura de RAM por aba (`#279`): Twitch e Kick ao vivo ao lado de Evolve Idle, clique nos players, redimensionamento, Foco/Grade, canal com restrição de idade sem contorno, falhas isoladas de WebContent e `WebKit.Networking` com fallback e recuperação, encerramento do WebContent em `~0,11 s` e retorno do consumo aos 30 s.

### O que permanece a cargo do responsável na publicação final (fora de escopo desta tarefa)

A publicação pública do `.dmg` `v0.2.0` (criação de tag, disparo de `.github/workflows/release-dmg.yml`, deploy da VPS e assinatura/notarização se configuradas) permanece com o responsável pelo projeto:

1. **Publicação oficial e conferência do artefato final:** após o merge na `main` e disparo de `release-dmg.yml`, rechecar o novo **SHA de merge** (`idle-hub --version`), o novo **checksum SHA-256** publicado no GitHub Releases (`shasum -a 256 -c`) e `CFBundleVersion` (`GITHUB_RUN_NUMBER > 3`), seguindo [`docs/runbooks/release-dmg.md` § 4.3 e § 5.1](../runbooks/release-dmg.md#51-o-que-rechecar-nos-artefatos-pós-merge-e-após-publicar-a-release).
2. **Download com quarentena e Gatekeeper em Mac limpo:** baixar o `Idle-Hub-0.2.0-macos-arm64.dmg` público pelo navegador (preservando `com.apple.quarantine`), instalar em `/Applications` e validar abertura (via `spctl` se notarizado com Developer ID, ou via *Privacidade e Segurança → Abrir Mesmo Assim* / `xattr -cr` se publicado em modo open-source ad-hoc).

---

## 6. Etapas manuais restantes no `.dmg` público (com operador no Mac)

No `Idle Hub.app` instalado a partir do `.dmg` público `v0.2.0` (pode usar `--state-dir` temporário com `--skip-activation-for-testing` ou conta descartável):

1. **Áudio presencial e controles no player:** abrir um canal público ao vivo na Twitch e outro na Kick ao lado de um jogo, **ouvir o áudio real** nos alto-falantes/fones, testar volume/mudo, pausa/retomada e (opcionalmente) confirmar o comportamento do áudio ao fechar a janela com `⌘W` e reabrir pela barra de menus.
2. **Abertura real no navegador padrão:** sem `--capture-browser-url-for-testing`, clicar em **Abrir no navegador** para um canal da Twitch e um da Kick (incluindo um canal com restrição de idade) e confirmar que a página oficial (`https://www.twitch.tv/<canal>` e `https://kick.com/<canal>`) abre normalmente no navegador padrão do usuário.
3. **Queda física de rede (opcional em Mac de teste):** se executado em um Mac dedicado sem atrapalhar outras tarefas, desligar o Wi-Fi, clicar em **Assistir** para confirmar o aviso vermelho + destaque de **Abrir no navegador**, religar o Wi-Fi e clicar em **Assistir** para confirmar a recuperação sem recarregar o jogo.
