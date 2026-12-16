# Validação #270 — Lives da Twitch e da Kick em painel lateral

**Data:** 15/12/2026  
**Tarefa Oriens:** #270 (Projeto 5 — Idle Hub para macOS, versões pós-MVP)  
**SHA base:** `dab386b` (`main`)  
**Documentos de referência:**  
- [Desenho da primeira versão — "Lives da Twitch e da Kick"](../plans/2026-12-13-idle-hub-macos-design.md)  
- [Twitch — Embedding video and clips](https://dev.twitch.tv/docs/embed/video-and-clips/)  
- [Kick — Como fazer embed da sua livestream](https://help.kick.com/pt-BR/articles/8010826-como-fazer-embed-da-sua-livestream-da-kick)  
- [Validação #260 — metodologia de medição do WebKit](./2026-12-13-webkit-isolamento-segundo-plano.md)

---

## 1. Resumo

O hub ganhou um **painel de lives** à direita da área dos jogos (botão **Lives** na sidebar, ao lado de **Catálogo**, menu **Visualizar → Painel de lives**, `⌘⌥L`). O usuário cola o link de um canal da Twitch ou da Kick e clica em **Assistir**. O painel carrega o player oficial do serviço ao lado do jogo, sem recarregar nem encerrar as sessões de jogo.

| Requisito | Como foi atendido |
| --- | --- |
| Link validado e normalizado em código testável | `app/src/live_channel.rs` → `parse_live_channel_link`: só `https://` (ou endereço sem protocolo, completado com `https://`), sem credenciais nem porta, hosts `twitch.tv`, `www.twitch.tv`, `m.twitch.tv`, `player.twitch.tv/?channel=`, `kick.com`, `www.kick.com`, `player.kick.com`; caminho = exatamente o canal; canal em minúsculas, com caracteres e tamanho validados e páginas reservadas (`/directory`, `/browse`, ...) rejeitadas. |
| Player/página oficial | `LiveChannel::panel_url`: Twitch → `https://player.twitch.tv/?channel=<canal>&parent=twitch.tv&player=popout` (o player pop-out que a própria twitch.tv abre); Kick → `https://player.kick.com/<canal>?autoplay=true` (player documentado pela Kick). As URLs são montadas a partir do canal validado, nunca do texto digitado. |
| Ao lado do jogo, sem encerrar/recarregar sessões | O painel é uma view irmã da área principal; abrir/fechar só altera o *frame* da área dos jogos (`layout::live_panel_width`: ~40% da largura, 340–560 pt, mínimo de 240 pt para o jogo). As `WKWebView`s dos jogos não mudam de hierarquia. |
| Sessão WebKit separada, sem comandos internos | `WKWebsiteDataStore::nonPersistentDataStore()` novo a cada **Assistir**; nenhum *user script* nem *script message handler*; a WebView fica fora do mapa `webviews` (não entra em comandos de controle, recuperação nem visibilidade dos jogos). Um delegate próprio (`LivePanelNavigationDelegate`) limita o quadro principal ao domínio oficial do serviço carregado (`is_allowed_panel_navigation`). |
| Reprodução só por ação do usuário | Abrir o app ou o painel não cria WebView. A WebView só é criada (e a URL só é carregada) no clique em **Assistir**. Nada do painel é persistido entre execuções. |
| **Abrir no navegador** | Botão sempre visível; abre `LiveChannel::browser_url` (`https://www.twitch.tv/<canal>` ou `https://kick.com/<canal>`) no navegador padrão. Em falha de carregamento, HTTP ≥ 400, encerramento do WebContent ou navegação bloqueada, o estado do painel diz "Reprodução interna indisponível … Use Abrir no navegador" e o botão fica destacado. |
| Fechar libera a WebView | **Fechar**/`⌘⌥L` pausa a mídia, encerra apresentações (tela cheia/PiP), remove a WebView da hierarquia e solta a última referência. Trocar de canal faz o mesmo com a WebView anterior. Sair do app (`⌘Q`) também a libera. |

Por que não usar `www.twitch.tv/<canal>`: na largura do painel, a página do canal entra no layout estreito e mostra só o chat (verificado em 15/12/2026). O player incorporável exige `parent` com o domínio do site que o incorpora, que o app não tem; o modo pop-out é o mesmo endereço que a Twitch usa no próprio site.

---

## 2. Verificações automatizadas (executadas)

Em `app/` com Rust 1.100.1:

```sh
cargo fmt --check                                   # ok
cargo clippy --all-targets --locked -- -D warnings  # ok
cargo test --locked                                 # 86 passed; 0 failed
```

Testes novos:

- `live_channel::tests::parses_and_normalizes_twitch_channel_links` — `www`/`m`/apex, `player.twitch.tv/?channel=`, maiúsculas, barra final, query/fragmento, ponto final no host e link sem protocolo.
- `live_channel::tests::parses_and_normalizes_kick_channel_links` — apex/`www`/`player.kick.com`, hífen e sublinhado.
- `live_channel::tests::builds_official_player_and_page_urls` — URLs exatas do painel e do navegador, e todas passam na política de navegação do próprio serviço.
- `live_channel::tests::rejects_unofficial_and_lookalike_hosts` — `twitch.tv.evil.example`, `evil-twitch.tv`, `nottwitch.tv`, `kick.com.evil.example`, `clips.twitch.tv`, `dashboard.twitch.tv`, IP, homógrafo IDN (`twіtch.tv` com "і" cirílico).
- `live_channel::tests::rejects_insecure_schemes_credentials_and_ports` — `http://`, `javascript:`, `file:`, credenciais embutidas, porta não padrão (`:443` é aceita).
- `live_channel::tests::rejects_links_that_are_not_a_single_channel` — vazio, longo demais, espaços, raiz, VOD, subpáginas, `?video=`, páginas reservadas, caracteres inválidos e tamanho máximo.
- `live_channel::tests::panel_navigation_stays_on_the_loaded_service` — o quadro principal não troca de serviço nem sai de HTTPS/porta padrão/domínio oficial.
- `layout::tests::live_panel_width_is_bounded_and_preserves_game_area` e o atalho `⌘⌥L` sem conflitos em `keyboard_shortcuts_have_zero_conflicts_and_cover_core_macos_bindings`.

---

## 3. Verificação local executada (smoke test)

**Ambiente:** Apple M4, 16 GB, macOS 26.6 (`25G72`), binário `release`, `--skip-activation-for-testing`, `--capture-browser-url-for-testing`, estado em diretório temporário. Comandos novos no socket de controle (`open_live_panel`, `play_live_channel {url}`, `open_live_in_browser {url}`, `close_live_panel`) simulam colar o link e clicar nos botões. `status` agora inclui `live_panel` (`open`, `webview_loaded`, `channel`, `panel_url`, `playback_failed`, `web_pid`).

| Passo | Resultado observado |
| --- | --- |
| Sessão de jogo ativa (Evolve Idle, `Conta 1`) e `status` antes de abrir o painel | `live_panel.open=false`, `webview_loaded=false`: nada carregado no início. |
| `play_live_channel https://evil.example/gaules` | Rejeitado: "\"evil.example\" não é um endereço oficial. Use links de twitch.tv ou kick.com."; nenhuma WebView criada. |
| `play_live_channel twitch.tv/Gaules` | Normalizado para `https://www.twitch.tv/gaules`; player pop-out carregado e anúncio *pre-roll* tocando no painel; o jogo continuou visível ao lado (`visible_webview_account_ids` inalterado). |
| Mesma live após o anúncio | O canal tem **restrição de idade** e o player pede login ("Você deve entrar…"). Com sessão não persistente, o caminho é **Abrir no navegador** (ver limitações). |
| `play_live_channel https://kick.com/xqc` | Player oficial da Kick carregado (canal offline no momento: "xQc is offline"). O WebContent anterior (Twitch, PID 14065) **encerrou** ao trocar de canal. |
| `open_live_in_browser https://kick.com/xqc` | "Kick · xqc aberto no navegador padrão." (URL capturada em modo de teste). |
| `close_live_panel` | `live_panel.open=false`, `webview_loaded=false`; WebContent do painel (PID 14263) **encerrado** em < 3 s. |
| Jogo durante tudo isso | `webview_instance_id=1` e `web_content_pid=14060` iguais do início ao fim (sem recriar nem recarregar); só o *frame* mudou (577 pt com painel → 963 pt sem painel). |
| `⌘⌥L` duas vezes (`trigger_shortcut`) | Abre e fecha o painel sem criar WebView. |
| Após rebase sobre `dab386b` (catálogo e cofre de logins) | Repetido com Kick: painel abre ao lado do jogo, o botão **Lives** divide a linha com **Catálogo**, o jogo segue visível e o WebContent do painel encerra ao fechar. |

Amostra preliminar (`top -l 7 -s 2`, média de 6 amostras). **Não representa uma live tocando**: o player estava parado na tela de restrição de idade.

| Processo | Painel aberto (Twitch, tela de restrição) | Após fechar |
| --- | --- | --- |
| `idle-hub` | 0,2% CPU · 37 MB | 0,2% CPU · 36 MB |
| WebContent do jogo | 1,7% CPU · 217 MB | 2,3% CPU · 161 MB |
| WebContent do painel | 0,2% CPU · 268 MB | encerrado |
| WebKit GPU (do app) | 0,4% CPU · 91 MB | 0,3% CPU · 91 MB |
| WebKit Networking (do app) | 0,1% CPU · 27 MB | 0,0% CPU · 13 MB |

---

## 4. Roteiro manual (pendente)

Itens que exigem uma pessoa no Mac (áudio/vídeo reais, conta de jogo ativa e canais ao vivo naquele momento). Preencha a tabela 4.4 ao executar.

> A seção 6 executou sem operador, com estado isolado (PR #9, `c4172b7`, binário solto `0.1.0`), a reprodução real lado a lado (4.2: itens 1 a 4 e 6 pelo socket, e a alternância Foco/Grade do item 5), as falhas forçadas e os links inválidos de 4.3 e as medidas de 4.4. Posteriormente, a [Validação #283](./2026-12-16-lives-instalador.md) executou o roteiro diretamente no `Idle Hub.app` montado do `.dmg` local `0.2.0` (`4582f48`, Hardened Runtime), fechando também textos na tela/AX, clique no player (Twitch e Kick), redimensionamento, canal com restrição de idade e perda isolada de conectividade com recuperação. Continuam pendentes de operador no `.dmg` público: ouvir o áudio presencialmente, confirmar abertura real de abas no navegador padrão sem modo de captura e (opcionalmente, em Mac dedicado) testar o desligamento físico do Wi-Fi.

### 4.1 Preparação

1. Gere o binário: `cd app && cargo build --release --locked`.
2. Abra o app normalmente, já vinculado (ou com `--skip-activation-for-testing --state-dir <dir temporário>` para uma rodada isolada) e com `--control-socket /tmp/idle-hub-lives.sock` se quiser ler `status`.
3. Abra uma conta de jogo (ex.: Evolve Idle, `https://pmotschmann.github.io/Evolve/`) e espere carregar. Anote o PID do WebContent do jogo (`status` → `sidebar_groups[].accounts[].web_content_pid`).
4. Escolha **um canal público ao vivo e sem restrição de idade** em cada serviço (confira em twitch.tv e kick.com na hora do teste).

### 4.2 Reprodução lado a lado (aceite do desenho)

1. Abra o painel pelo botão **Lives** da sidebar. Confirme que nada toca e que o texto diz "Nada é reproduzido antes disso".
2. Cole o link do canal da Twitch e clique em **Assistir**. Confirme vídeo e áudio no painel e o jogo continuando a progredir ao lado (contadores avançando).
3. Clique **Fechar** e reabra com `⌘⌥L`. Confirme que a live não volta sozinha.
4. Repita o passo 2 com o canal da Kick. Se o player abrir mudo ou parado, um clique no player deve iniciar a reprodução.
5. Alterne **Foco/Grade** e redimensione a janela com o painel aberto. O jogo não pode recarregar (o estado do jogo e o `web_content_pid` continuam iguais).
6. Feche a janela (`⌘W`) com a live tocando e reabra pelo ícone da barra de menus. Anote se o áudio continua (comportamento esperado do WebKit; não é um requisito).

### 4.3 Alternativa externa

1. Com o painel aberto, clique **Abrir no navegador** para cada canal: a página oficial (`https://www.twitch.tv/<canal>` / `https://kick.com/<canal>`) deve abrir no navegador padrão.
2. Force a indisponibilidade: desligue o Wi-Fi e clique **Assistir**. O estado deve mostrar "Reprodução interna indisponível (…)" em vermelho, com **Abrir no navegador** destacado.
3. Abra um canal com restrição de idade: o player pede login e **Abrir no navegador** resolve.
4. Cole links inválidos (`http://twitch.tv/x`, `https://twitch.tv.evil.com/x`, `https://youtube.com/x`, `https://twitch.tv/videos/1`) e confirme as mensagens de erro, sem WebView criada.

### 4.4 CPU, memória e energia (painel aberto × após fechar)

Mesma métrica da validação #260: CPU (100% = 1 núcleo), `MEM` e `POWER` (Energy Impact) pelo `top`, sem `sudo`. Identifique os PIDs do app (`status.pid`), do WebContent do jogo, do WebContent do painel (`status.live_panel.web_pid`) e dos processos `com.apple.WebKit.GPU`/`Networking` iniciados junto com o app (`ps -o lstart= -p <pid>`). No Monitor de Atividade, os processos WebKit do app aparecem como "<URL> — Idle Hub".

```sh
top -l 13 -s 1 -stats pid,command,cpu,mem,power \
  -pid <app> -pid <jogo> -pid <painel> -pid <gpu> -pid <networking>
# descarte a primeira amostra; use a média das 12 restantes
```

Meça, com a live tocando há pelo menos 60 s e o jogo ativo:

| Cenário | App CPU / MEM / POWER | WebContent jogo | WebContent painel | WebKit GPU | WebKit Networking | Total |
| --- | --- | --- | --- | --- | --- | --- |
| Só o jogo (painel fechado, antes) | | | — | | | |
| Twitch tocando no painel | | | | | | |
| Kick tocando no painel | | | | | | |
| 30 s após **Fechar** | | | (encerrado?) | | | |

Critério: 30 s após fechar, o WebContent do painel deixou de existir (`ps -p <painel>` vazio) e CPU/energia do conjunto voltaram ao patamar de "Só o jogo". A memória do GPU/Networking pode cair aos poucos.

---

## 5. Limitações conhecidas

- **Sem login no painel.** A sessão é não persistente e o painel não abre janelas novas, então canais com restrição de idade, *subscriber-only* ou que exigem conta não tocam no painel. Use **Abrir no navegador**.
- **Navegação restrita.** O quadro principal só navega em HTTPS no domínio oficial do serviço carregado (`*.twitch.tv` ou `*.kick.com`). Links externos clicados no player são bloqueados com aviso. Subquadros (anúncios, recursos do player) seguem a política de origem do WebKit.
- **Twitch pop-out.** O endereço `player.twitch.tv/?…&player=popout` é o que a Twitch usa no próprio site. Se a Twitch mudar esse comportamento, o painel indica a falha e **Abrir no navegador** continua funcionando.
- **Build de depuração.** O binário `debug` aborta ao criar WebViews de jogo por uma verificação de codificação do `objc2` em `NSUUID::from_bytes`. O problema já existia antes desta tarefa e não afeta o `release` usado nas validações e no `.dmg`.

---

## 6. Validação de reprodução e consumo (15/12/2026)

**SHA validado:** `c4172b7` (`main`, com #267, #268 e #269 integradas depois do painel)  
**Resultado:** nenhuma regressão do painel encontrada. Nenhum código mudou, só este documento.

**Ambiente:**

- Apple M4, 16 GB, macOS 26.6 (`25G72`), na tomada (bateria 96%), binário `release` deste SHA (Rust `1.100.1`).
- Mac em uso durante a coleta:
  - outros agentes do Orca, Chrome e **outra instância do `idle-hub`** de outra worktree;
  - load average ~3,5 e pressão de memória alta (15 GB usados, 4,6–5,2 GB comprimidos, 0,1–0,7 GB livres);
  - a janela do app ficou visível no Mac usado ao mesmo tempo. Em algumas rodadas alguém clicou nela, e essas medidas foram descartadas ou marcadas abaixo.

### 6.1 Método

Sonda ad hoc (fora do repositório) com o binário `release`. Cada rodada usou:

- `--state-dir` temporário, `--control-socket` e serviços de Chaves próprios;
- `--skip-activation-for-testing`, `--capture-browser-url-for-testing` e `--window-state visible`;
- um hub local que responde 404.

Roteiro de cada rodada:

1. Abre **Evolve Idle** (`https://pmotschmann.github.io/Evolve/`, `submit_new_tab`), espera 90 s e mede "só o jogo".
2. `open_live_panel` + `play_live_channel` com o canal. Capturas **só da janela do app** (`screencapture -l <janela>`) e `pmset -g assertions` aos 20, 45 e 90 s.
3. Mede 90 s após **Assistir**.
4. Fecha a janela com a live tocando (`trigger_window_close_button`), mede de novo e reabre (`trigger_dock_reopen`).
5. `close_live_panel`, mede aos 30 s e aos 90 s após **Fechar**.

Detalhes da coleta:

- **Mesma estabilização em todas as fases:** 90 s após a transição (mais uma leitura aos 30 s após fechar).
- **Leitura:** `top -l 21 -s 1 -stats pid,cpu,mem,power -pid …`, descartando a 1ª amostra (média de 20). Os PIDs vêm do `status` (`pid`, `web_content_pid`, `live_panel.web_pid`). GPU e Networking são os `com.apple.WebKit.*` iniciados depois do app (`ps -o lstart`).
- **Antes de cada fase medida**, a janela foi trazida à frente (fechar + reabrir). Uma thread conferia o `status` a cada 1 s e acusava mudança do painel ou do WebContent do jogo sem comando da sonda.
- **Oclusão da janela** conferida depois no `log show` do WebKit (`PageClientImpl isViewVisible … window occluded`).

Canais (públicos, ao vivo e sem aviso de conteúdo adulto na página, conferidos na hora no navegador):

- Twitch: `https://www.twitch.tv/forever` (Minecraft, ~1,4 mil espectadores);
- Kick: `https://kick.com/conterstine` (Minecraft).

### 6.2 Mídia real × anúncio × página carregada

| Situação | Como foi identificada |
| --- | --- |
| **Anúncio** (Twitch) | Pre-roll nos primeiros ~35 s: a captura de 20 s mostra "Anúncio (0:13)" e "Saiba mais". A medida começou aos 90 s, fora do anúncio. |
| **Mídia real** (Twitch) | Capturas de 45 s, 90 s e logo após a medida: câmera do streamer + Minecraft. Asserção `com.apple.WebCore: HTMLMediaElement playback` do `idle-hub` ativa a partir de 20 s. Janela sem oclusão em todo o trecho (0 de 68 registros). |
| **Mídia real** (Kick) | Sem anúncio. Capturas de 20, 45 e 90 s mostram a partida de Minecraft com o overlay do canal. A asserção de reprodução ficou ativa em todas as leituras. |
| **Página carregada sem mídia** | Rodada em que a janela ficou coberta por outros apps desde **Assistir**: `didFinishNavigation` ("Twitch · forever no painel"), mas o WebKit suspendeu o WebContent do painel 10 s depois (`ProcessThrottler … Suspended`, `window occluded 1`). Player em branco, sem asserção de mídia: **0,0% CPU · 180 MB** no WebContent do painel. |

### 6.3 CPU, memória e energia

Valores por processo: `CPU % · MEM MB · POWER`, média de 20 amostras de 1 s. CPU: 100% = 1 núcleo. POWER é o Energy Impact do `top`, que nesta máquina acompanhou a CPU quase 1:1. Sem `sudo` não há leitura de energia por hardware (`powermetrics`).

**Rodada Twitch:**

| Fase | `idle-hub` | WebContent jogo | WebContent painel | WebKit GPU | WebKit Networking | Total |
| --- | --- | --- | --- | --- | --- | --- |
| Só o jogo, 90 s após abrir (janela coberta) | 0,51 · 37 · 0,51 | 1,47 · 120 · 1,47 | — | 0,21 · 65 · 0,21 | 0,00 · 10 · 0,00 | **2,19 · 231 · 2,19** |
| Twitch tocando, 90–110 s (mídia real, janela visível) | 0,38 · 40 · 0,38 | 1,51 · 107 · 1,51 | 2,46 · 357 · 2,46 | 3,93 · 78 · 3,93 | 0,56 · 30 · 0,56 | **8,84 · 612 · 8,84** |
| Janela fechada com a Twitch tocando (10 amostras) | 0,41 · 39 · 0,42 | 1,44 · 108 · 1,44 | 2,02 · 393 · 2,02 | 3,71 · 84 · 3,71 | 0,63 · 30 · 0,63 | **8,21 · 653 · 8,22** |
| 30–50 s após **Fechar** | 0,19 · 40 · 0,19 | 1,36 · 143 · 1,36 | encerrado | 0,18 · 76 · 0,18 | 0,07 · 12 · 0,07 | **1,80 · 271 · 1,80** |
| 90–110 s após **Fechar** | descartada (ver nota) | | encerrado | | | |

Nota: na medida de 90 s após fechar, alguém começou a jogar o Evolve na janela a partir da 5ª amostra (`idle-hub` 6–11%, jogo 5–13%). As capturas seguintes mostram o jogo avançado (Membrane, Organelles, Nucleus) e o cursor sobre um botão. O monitor não acusou mudança de painel nem do WebContent do jogo.

**Rodada Kick (repetida sem interação com o jogo):**

| Fase | `idle-hub` | WebContent jogo | WebContent painel | WebKit GPU | WebKit Networking | Total |
| --- | --- | --- | --- | --- | --- | --- |
| Só o jogo, 90 s após abrir (janela visível) | 0,22 · 37 · 0,22 | 1,36 · 117 · 1,36 | — | 0,10 · 59 · 0,10 | 0,00 · 10 · 0,00 | **1,68 · 223 · 1,68** |
| Kick tocando, 90–110 s (mídia real; janela coberta a partir de ~92 s, áudio seguiu) | 1,14 · 39 · 1,14 | 1,42 · 181 · 1,42 | 2,89 · 264 · 2,89 | 6,41 · 97 · 6,41 | 0,76 · 18 · 0,76 | **12,62 · 598 · 12,62** |
| Janela fechada com a Kick tocando (10 amostras) | 0,52 · 39 · 0,52 | 2,24 · 201 · 2,24 | 3,09 · 296 · 3,09 | 6,50 · 98 · 6,50 | 0,85 · 18 · 0,85 | **13,20 · 651 · 13,20** |
| 30–50 s após **Fechar** | 0,23 · 39 · 0,23 | 1,43 · 117 · 1,43 | encerrado | 0,22 · 86 · 0,22 | 0,07 · 11 · 0,07 | **1,95 · 253 · 1,95** |
| 90–110 s após **Fechar** | 0,21 · 39 · 0,21 | 1,23 · 120 · 1,23 | encerrado | 0,21 · 86 · 0,21 | 0,00 · 11 · 0,00 | **1,65 · 256 · 1,65** |

Outras leituras da Kick, fora da tabela:

- **Janela visível (rodada Twitch + Kick, com alguém jogando ao lado):** painel 2,76% · 299 MB, GPU 8,64% · 103 MB, Networking 0,70% · 17 MB. O `idle-hub` (6,25%) e o jogo (7,29%) estavam inflados pela interação.
- **Rodada descartada:** o player apareceu pausado (▶, "Visit KICK for HD") desde ~50 s, logo depois de a janela ficar coberta. Leitura: painel 0,68%, GPU 0,82%.
  - Uma reprodução controlada não pausou: janela coberta e depois fechada por 15 s, com a live seguindo até a reabertura (asserção de mídia o tempo todo).
  - A causa não foi determinada. Um clique no player por quem usava o Mac é compatível com a captura.

**Leitura dos números:**

- **Custo da live:** com mídia real, o painel somou **~6,6 pp de CPU (Twitch) e ~10,9 pp (Kick)** ao conjunto do app, quase tudo no WebKit GPU (decodificação/composição) e no WebContent do painel. A memória somou **~380 MB**.
- **Jogo:** ficou estável ao lado, com 1,4–1,5% de CPU em todas as fases limpas.
- **Janela fechada:** com a live tocando, o consumo não cai. O áudio e a decodificação continuam, e a asserção passa de `PreventUserIdleDisplaySleep` para `PreventUserIdleSystemSleep`. É o comportamento do WebKit já previsto em 4.2.6, não um requisito.
- **Depois de Fechar:** CPU e energia voltam ao patamar de "só o jogo" já aos 30 s (Twitch 1,80 × 2,19; Kick 1,95 e 1,65 × 1,68). A memória do GPU fica 11–27 MB acima da base, como previsto.

### 6.4 Liberação do WebContent e convivência com o jogo

- **Fechar:** o WebContent do painel deixou de existir (`ps -p` vazio) **0,12–0,13 s** após `close_live_panel`, nas 4 vezes medidas (Twitch e Kick em duas rodadas). O `status` voltou a `open=false`, `webview_loaded=false`, `web_pid=null`.
- **Jogo intacto:** o jogo manteve `web_content_pid` e `webview_instance_id=1` do início ao fim de cada rodada sem interferência:
  - durante Twitch e Kick;
  - alternando **Grade → Foco** com a Twitch tocando (o `web_pid` do painel também não mudou);
  - ao fechar e reabrir a janela.
- **Fechar a janela durante a live (4.2.6):** a live continua tocando com áudio e o painel volta igual ao reabrir. **Fechar** o painel é o que encerra a reprodução.
- **Janela coberta ou oculta ao clicar em Assistir:** o WebKit suspende o WebContent do painel até a janela voltar a ficar visível. Assim, o player fica em branco, sem mídia e sem CPU.
  - Ao reabrir a janela, a reprodução começou sozinha (asserção de mídia presente 30 s depois).
  - É a política padrão do WebKit para conteúdo não visível; a WebView do painel não usa `inactiveSchedulingPolicy = none`, diferente dos jogos (#260). Como o clique em **Assistir** acontece com a janela à frente, não é regressão.
- **Rodada descartada:** em uma rodada, com a janela visível no Mac em uso, alguém fechou e reabriu a sessão do jogo (WebContent e Networking novos, sem evento de recuperação) e clicou em **Lives** e **Catálogo**. Essa rodada foi descartada e motivou o monitor de interferência.

### 6.5 Alternativa externa e falhas (4.3)

| Verificação | Resultado |
| --- | --- |
| **Abrir no navegador**, Twitch e Kick (`open_live_in_browser`, URL capturada) | "Twitch · forever aberto no navegador padrão." e "Kick · conterstine aberto no navegador padrão." |
| WebContent do painel encerrado à força (`kill -9` só no PID do painel, 10 s após **Assistir** na Kick) | `playback_failed=true`, `web_pid=0`. A captura mostra em vermelho "Reprodução interna indisponível (o processo do WebKit do painel foi encerrado). Use Abrir no navegador." com **Abrir no navegador** destacado. **Abrir no navegador** em seguida funcionou e o jogo não foi afetado. |
| Links inválidos (4.3.4) | `http://twitch.tv/x` → "Links HTTP não são permitidos…"; `https://twitch.tv.evil.com/x` e `https://youtube.com/x` → "… não é um endereço oficial…"; `https://twitch.tv/videos/1` → "O link não aponta para um canal…". Nenhuma WebView criada (`webview_loaded=false`). |

### 6.6 Comandos e verificações

| Comando (`app/`, Rust `1.100.1`) | Resultado |
| --- | --- |
| `cargo build --release --locked` | Passou. Aviso do ambiente: `rust-objcopy` desta toolchain não acha `libLLVM.dylib` e não remove a depuração. Não afeta o binário nem o CI. |
| `cargo fmt --check` | Passou |
| `cargo clippy --all-targets --locked -- -D warnings` | Passou, sem avisos |
| `cargo test --locked` | Passou: 85 testes |

**Não capturado ou fora do alcance sem operador:**

- **Áudio ouvido:** a reprodução sonora foi inferida pelas asserções `HTMLMediaElement playback` e pela continuidade com a janela fechada, não por alguém ouvindo.
- **Textos na tela e redimensionamento (4.2.1 e 4.2.5):** não conferidos à mão. O estado foi conferido pelo `status`.
- **Clique no player:** não foi feito. A Kick tocou sozinha em todas as rodadas válidas.
- **Interação com o player:** pausar, volume e tela cheia não foram testados.
- **Abrir no navegador de verdade (4.3.1):** testado em modo de captura. Abrir o navegador padrão tocaria a live no Mac em uso.
- **Wi-Fi desligado (4.3.2):** não executado, porque derrubaria a rede de quem usava o Mac. A indisponibilidade foi coberta pelo encerramento forçado do WebContent.
- **Restrição de idade (4.3.3):** não retestada. O comportamento está registrado na seção 3.
- **Energia por hardware:** não há leitura sem `sudo` (`powermetrics`). POWER é a estimativa do `top`.
- **"Só o jogo" da rodada Twitch:** medido com a janela coberta, enquanto a fase Twitch foi medida com a janela visível. A base da rodada Kick, com a janela visível, deu valores próximos (1,68 × 2,19).

### 6.7 Passos de release pendentes

O painel está em `main` desde `e70be5b`. O único release publicado, `v0.1.0` (`fcaa90d`, pre-release), é anterior a ele: **nenhum `.dmg` publicado contém o painel de lives**. Para entregá-lo (fica com o orquestrador, fora desta tarefa):

1. **Versão:** definir a versão do próximo release (`app/Cargo.toml` ainda está em `0.1.0`) e gerar o `.dmg` pelo workflow `release-dmg.yml` (tag `v*` ou `workflow_dispatch`).
2. **Pré-requisitos:** os da [Validação #266, seção 4](./2026-12-14-empacotamento-dmg.md) (Developer ID, notarização e URL HTTPS do hub) continuam valendo.
3. **Mac limpo:** no `.dmg` notarizado, repetir 4.2 a 4.4 com uma pessoa:
   - ouvir o áudio e clicar no player;
   - abrir no navegador padrão real;
   - desligar o Wi-Fi;
   - testar um canal com restrição de idade.

   Confirmar ainda que o runtime endurecido (`allow-jit`, `network.client`) não bloqueia a mídia do painel. Esta validação usou o binário solto, não o `.app` assinado.

> **Atualização (16/12/2026 — #280 e #283):** a versão `0.2.0` foi preparada em [Validação #280](./2026-12-16-preparacao-distribuicao-v020.md) e o painel de lives foi validado diretamente no `Idle Hub.app` montado do `.dmg` local `0.2.0` sob Hardened Runtime em [Validação #283](./2026-12-16-lives-instalador.md), confirmando que `allow-jit` e `network.client` não bloqueiam Twitch nem Kick. Restam a publicação do `.dmg` público `v0.2.0` pelo responsável e os itens presenciais listados na seção 6 daquele relatório.
