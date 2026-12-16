# Validação — Lives: página completa do canal no painel lateral

**Data:** 16/12/2026  
**SHA base:** `8380b82` (`main`, versão `0.2.0`)  
**Ambiente:** macOS 26.6, Apple Silicon, Rust 1.100.1, build `release`  
**Referências:** [painel web do TopIdle](./2026-12-16-painel-web-topidle.md), [lives Twitch e Kick](./2026-12-15-lives-twitch-kick.md), [lives no instalador](./2026-12-16-lives-instalador.md)

---

## 1. Resumo

"Ir para a live" agora abre, **dentro do app e no painel lateral** (`⌘⌥L`), a página oficial completa do canal da Twitch ou da Kick, com chat. Ela usa o perfil WebKit persistente do painel, então o login da Twitch e da Kick fica guardado, separado das contas de jogo. O navegador padrão passou a ser a ação secundária.

| Ação | Resultado |
| --- | --- |
| **Abrir canal** (botão principal, ou Return no campo) | Abre o painel, se estiver fechado, e carrega `https://www.twitch.tv/<canal>` ou `https://kick.com/<canal>`. As sessões de jogo não recarregam. |
| **Assistir** | Como antes, carrega só o player oficial (`player.twitch.tv/?channel=…&parent=twitch.tv&player=popout` ou `player.kick.com/<canal>?autoplay=true`). |
| **⌘+clique** em **Abrir canal** ou **Assistir** | Entrega a página oficial do canal ao navegador padrão e não muda o painel. |
| **Abrir no navegador** | Leva ao navegador padrão a página do TopIdle exibida ou o canal do campo. Fica destacado quando a página ou o player não carregam. Também é o caminho para canais com restrição de idade quando o usuário não quer entrar no painel. |
| **Fechar** / **Esc** com o foco nos controles do painel | Fecha o painel e libera a WebView e o processo WebContent dela. |

Rótulos e ajuda:

- **Abrir canal**: dica "Abrir a página do canal, com chat, no painel (login guardado no perfil do painel); ⌘+clique abre no navegador padrão". Rótulo acessível "Abrir canal no painel", com ajuda equivalente.
- **Assistir**: dica "Carregar só o player da live no painel, sem chat; ⌘+clique abre o canal no navegador padrão". Rótulo acessível "Assistir só o player".
- O campo tem rótulo acessível ("Link do canal da Twitch ou da Kick"), e **Abrir no navegador** e **Fechar** ganharam ajuda acessível.
- A ordem do Tab é campo → **Abrir canal** → **Assistir** → **Abrir no navegador** → **Fechar**.
- A mensagem inicial agora diz: "Cole o link de um canal e clique em Abrir canal (com chat) ou Assistir (só o player). Nada toca antes disso."

## 2. Decisões

**URLs só do canal validado** (`app/src/live_channel.rs`). `LiveChannel::page_url()` (antes `browser_url`) e `LiveChannel::player_url()` (antes `panel_url`) montam a URL a partir de `LiveService` e do nome do canal normalizado por `parse_live_channel_link`. Caixa, query, fragmento e o host do link colado (`m.`, `www.`, `player.`) não passam para a página. A mesma `page_url()` serve ao painel e ao navegador padrão.

**Página × player no painel.** `PanelPage::Live` virou `LivePage(LiveChannel)` e `LivePlayer(LiveChannel)`. As duas variantes usam o mesmo `PanelSite::Live(service)`, o mesmo perfil e o mesmo ciclo de vida. Não há segunda estrutura de painel. O status (`live_panel.page_kind`) informa `live_page` ou `live_player`.

**Política do quadro principal** (`live_channel::is_allowed_panel_navigation`). Aceita somente `https://`, sem credenciais e na porta padrão, em dois casos: o domínio oficial do serviço carregado (com subdomínios) ou um host do login dele, com comparação exata. Os hosts de login foram levantados nos pacotes JavaScript públicos dos sites, sem logar:

| Serviço | Hosts de login fora do domínio oficial | Evidência |
| --- | --- | --- |
| Twitch | nenhum | O login (senha, código, 2FA) é um diálogo da `www.twitch.tv` que fala com `passport.twitch.tv` e `id.twitch.tv`, ambos dentro de `twitch.tv`. Os 109 pacotes da página inicial não citam provedores externos (`accounts.google.com`, `appleid.apple.com`, Facebook, Microsoft). |
| Kick | `accounts.google.com`, `appleid.apple.com` | O diálogo de login oferece `provider:"google"` e `provider:"apple"`. O botão faz `POST /socialite/<provider>` e executa `window.location.href = redirectUrl` (Laravel Socialite), que vai ao provedor e volta para `kick.com`. |

Captchas (Arkose na Twitch, Turnstile na Kick), players e anúncios são subquadros e seguem a política de origem do WebKit, como antes. Um link do usuário (clique ou `target=_blank`) para outro host vai ao navegador padrão, somente se for `https://`. Redirecionamentos e scripts para fora da lista são bloqueados, e o painel oferece **Abrir no navegador**. Nas lives, `window.open` continua indo ao navegador padrão: nenhum dos dois logins precisa de janela, e uma janela cobriria a página.

**⌘+clique.** O antigo `TopIdleTarget` virou `PanelTarget`, compartilhado pelos botões do TopIdle e das lives. A regra é a mesma: com ⌘, vai ao navegador padrão, pelo mesmo `open_url_in_default_browser`, inclusive em `--capture-browser-url-for-testing`.

**Ganchos de teste** (`app/src/control.rs`):

- Novo comando `open_live_channel_page { url, in_browser }`.
- `play_live_channel` ganhou `in_browser`.
- `status.live_panel.key_view_chain` mostra a ordem do Tab.
- `click_control`/`focus_control` aceitam `panel.channel` e `panel.play`.

## 3. Testes unitários (`cargo test --locked`, 112 ok)

- `live_channel::channel_page_is_built_from_the_validated_channel_only`: links com caixa alta, query, fragmento, `m.`/`player.` e `redirect=` de terceiros sempre geram a página oficial normalizada, que passa na política.
- `live_channel::kick_page_allows_only_its_login_providers`: a Kick aceita `accounts.google.com` (`/o/oauth2/auth`, `/v3/signin/…`, FQDN com ponto final e caixa alta) e `appleid.apple.com` (inclusive `:443` explícita), e a Twitch recusa os mesmos hosts. Os dois recusam:
  - `http://`, porta `:8443` e credenciais;
  - parecidos: `accounts.google.com.evil.example`, `evil-appleid.apple.com.example`, `kick.com@…`;
  - outros hosts das mesmas empresas: `mail.google.com`, `www.google.com`, `google.com`, `www.apple.com`, `idmsa.apple.com`;
  - Facebook, Discord, YouTube, X e `discord.gg`.

  O login da Twitch (`www.twitch.tv/login`, `passport.twitch.tv`, `id.twitch.tv`) passa só na Twitch.
- `live_channel::builds_official_player_and_page_urls` e `panel_navigation_stays_on_the_loaded_service`, atualizados.
- `control`: `open_live_channel_page` com e sem `in_browser`, `play_live_channel` sem `in_browser` e `open_live_in_browser`.

## 4. Validação ponta a ponta (build release, estado isolado)

```sh
cd app
cargo build --release --locked
python3 scripts/validate_live_channel_page.py --bin target/release/idle-hub --out /tmp/live_page.json
# Validação da página do canal concluída: 35 verificações.   (exit 0)
```

O app roda com `--state-dir` temporário, um serviço de Chaves próprio, `--skip-activation-for-testing`, `--capture-browser-url-for-testing` e `--window-state hidden`; a janela só aparece no passo do teclado. Não há login. As páginas são GET públicos. No fim, o script apaga só os perfis WebKit criados por ele (o do painel e o do jogo; 2 nesta execução). Há um jogo aberto antes do painel: Evolve Idle, `webview_instance_id = 1`, WebContent PID `10306`.

| Passo | Verificação | Evidência |
| --- | --- | --- |
| Twitch | **Abrir canal** com `https://WWW.Twitch.tv/Alanzoka?referrer=raid#chat` | `page_kind = live_page`, `panel_url = current_url = https://www.twitch.tv/alanzoka`, sem falha |
| Twitch | WebContent e perfil próprios | painel com PID `10307`; `data_store_uuid` do painel diferente do perfil do jogo |
| Kick | **Abrir canal** com `kick.com/GMHikaru/?utm_source=x` | `panel_url = current_url = https://kick.com/gmhikaru`, PID `10311`, mesmo perfil do painel |
| Ambos | O jogo não recarrega | Após página, player, falha e fechamento: o mesmo `webview_instance_id = 1` e o mesmo PID `10306`, vivo |
| Ambos | ⌘+clique em **Abrir canal** e em **Assistir** e **Abrir no navegador** | Cada um captura exatamente a página oficial (`https://www.twitch.tv/alanzoka`, `https://kick.com/gmhikaru`); o painel continua na página |
| Ambos | **Assistir** continua só com o player | `page_kind = live_player`, `panel_url` = URL do player oficial |
| Falha | `kill -9` no WebContent do painel (só o desta instância de teste) | `playback_failed = true`, “Não foi possível abrir a página do canal no painel (o processo do WebKit do painel foi encerrado). Use Abrir no navegador.”; **Abrir no navegador** captura `https://kick.com/gmhikaru` |
| Teclado | Foco, Tab, Return | Foco no campo (`panel_url_field`); `key_view_chain = [url_field, channel_button, play_button, browser_button, close_button]`; Return real no campo troca o player pela página (`live_page`) |
| Fechar | Esc real com o foco em **Abrir canal** | `open = false`, `webview_loaded = false`, `web_pid = null`; o WebContent do painel (PID `10327`) deixou de existir. Os PIDs anteriores do painel (`10307`, `10311`) também foram liberados. |

**Sobre o Tab.** Com o Acesso Total pelo Teclado do macOS desligado, que é o padrão, o Tab real a partir do campo não passa pelos botões; é o comportamento do sistema. Por isso a ordem é conferida pela cadeia `nextKeyView`, que vale quando o recurso está ligado.

**Conferência visual** (janela capturada com `screencapture -l`, estado isolado, sem login):

- **Twitch:** na largura do painel (~400 pt), a página completa mostra o chat da live ("Chat da live", campo "Envie uma mensagem"), a coluna de canais e **Entrar**/**Cadastrar-se**. O vídeo fica recolhido pela própria Twitch nessa largura.
- **Kick:** mostra o layout estreito do canal (cabeçalho, **Seguir**, abas **Início/Sobre/Vídeos/Clipes/Chat**, aviso de cookies) e o ícone de conta para entrar.
- O Evolve Idle continua visível e ativo ao lado.

Regressões com o mesmo build:

| Script | Resultado |
| --- | --- |
| `scripts/validate_catalog.py` (painel do TopIdle, ⌘+clique, Esc, perfil persistente) | 46 verificações, exit 0 |
| `scripts/validate_sidebar_redesign.py` | exit 0 |
| `scripts/validate_tab_memory.py` (memória das lives no total) | exit 0 |

## 5. Aceite

| Comando (em `app/`) | Resultado |
| --- | --- |
| `cargo fmt --check` | ok |
| `cargo clippy --all-targets --locked -- -D warnings` | ok |
| `cargo test --locked` | 112 testes ok |
| `cargo build --release --locked` | ok (1) |
| `python3 scripts/validate_live_channel_page.py --bin target/release/idle-hub` | 35 verificações, exit 0 |
| `python3 scripts/validate_catalog.py --bin target/release/idle-hub` | 46 verificações, exit 0 |

(1) Como no relatório anterior, o `rust-objcopy` do toolchain local não acha a `libLLVM.dylib` ao retirar a informação de depuração. O Cargo emite um aviso e termina com exit 0. É um problema do ambiente.

## 6. Limites e roteiro manual

- **Largura do painel:** na largura atual, a Twitch prioriza o chat e recolhe o vídeo. Para ver só o vídeo no painel, use **Assistir**. Para vídeo e chat juntos, use o navegador (⌘+clique). Alargar o painel fica fora desta task.
- **Login real:** não foi exercitado, porque a task proíbe logar com conta real. A persistência do perfil do painel entre reinícios já foi provada na task do TopIdle (cookie de teste em `validate_catalog.py`). O Google e a Apple podem recusar o login em WebViews incorporadas. Nesse caso, ou se o fluxo exigir outro host no quadro principal, o painel bloqueia e destaca **Abrir no navegador**.
- **Canais com restrição de idade:** a página do canal pede login no próprio painel. O usuário pode entrar ali, com o login guardado, ou usar ⌘+clique ou **Abrir no navegador**.
- **Roteiro manual:**
  1. `⌘⌥L`, colar `https://www.twitch.tv/<canal>` e pressionar Return: a página com chat aparece ao lado do jogo.
  2. **Entrar** na Twitch pelo painel, `⌘Q`, reabrir e **Abrir canal**: ainda logado.
  3. Na Kick, **Entrar → Google** (ou Apple): o login abre no painel e volta para `kick.com` logado.
  4. ⌘+clique em **Abrir canal**: a página do canal abre no navegador padrão.
  5. **Assistir**: só o player. **Fechar** ou Esc: o painel fecha e a reprodução para.
