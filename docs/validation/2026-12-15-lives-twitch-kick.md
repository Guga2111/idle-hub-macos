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
