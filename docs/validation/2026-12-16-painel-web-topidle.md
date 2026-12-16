# Validação — Painel lateral web: votação e ranking do TopIdle dentro do app

**Data:** 16/12/2026  
**SHA base:** `303c9b7` (`main`, versão `0.2.0`)  
**Ambiente:** macOS 26.6, Apple Silicon, Rust 1.100.1, build `release`  
**Referências:** [validação do TopIdle (#268)](./2026-12-15-topidle-votacao.md), [validação das lives](./2026-12-15-lives-twitch-kick.md)

---

## 1. Resumo

**Votar no TopIdle** e **Ranking mensal do TopIdle** (catálogo, `⌘K`) agora abrem no painel lateral, ao lado do jogo. É o mesmo painel das lives (`⌘⌥L`), com o mesmo mostrar/ocultar, largura, Foco/Grade e liberação da WebView ao fechar. O navegador padrão continua como ação secundária.

| Ação | Resultado |
| --- | --- |
| Clique em **Votar no TopIdle** ou **Ranking mensal do TopIdle** | Abre o painel (se fechado) e carrega o link validado. As sessões de jogo não recarregam. |
| **⌘+clique** nos mesmos botões | Entrega o mesmo link validado ao navegador padrão, pelo caminho de antes (`open_url_in_default_browser`, inclusive `--capture-browser-url-for-testing`). |
| **Abrir no navegador** no painel | Com uma página do TopIdle, abre o link validado dela. Sem página do TopIdle, abre o canal do campo, como antes. |
| **Fechar** ou **Esc** com o foco nos controles do painel | Fecha a janela de login sobreposta, se houver. Senão, fecha o painel e libera a WebView. |

Rótulos e ajuda: a dica de **Votar no TopIdle** é “Abrir a votação de &lt;jogo&gt; no painel; ⌘+clique abre no navegador padrão”. O rótulo acessível é “Votar em &lt;jogo&gt; no TopIdle”, com ajuda equivalente. O ranking perdeu o “↗”, porque não sai mais do app, e ganhou dica e ajuda no mesmo formato. O título do painel mostra a página (“TopIdle · Votação de Foliary”, “TopIdle · Ranking mensal”).

## 2. Decisões

**Generalização do painel.** O painel guarda uma `PanelPage`: `Live(LiveChannel)` ou `TopIdle { url, title }`. Cada página tem a política de navegação do próprio site (`PanelSite`). Não há segunda estrutura de painel. A WebView continua fora do mapa `webviews` dos jogos, sem *user scripts* nem *script message handlers* do hub.

**Perfil persistente e isolado.** O painel usa `WKWebsiteDataStore(forIdentifier:)` com um UUID gerado uma vez e guardado no SQLite do hub (`app_state.web_panel_data_store_uuid`). Não é um UUID fixo no código, por dois motivos:

- O binário embute `CFBundleIdentifier = com.idlehub.macos`. Um UUID fixo faria a validação, ou qualquer `--state-dir` temporário, ler e gravar o perfil real do painel do usuário. Com o UUID no estado, o perfil de teste nasce e morre com o estado temporário.
- O UUID fica fora de `account_profiles`. Por isso nunca coincide com um perfil de jogo nem é removido junto com uma conta.

O objeto do perfil fica vivo até o fim do processo, para o WebKit gravar os cookies em disco ao sair.

**Lives no mesmo perfil.** O player da Twitch e da Kick passou a usar o perfil persistente do painel, que antes era não persistente a cada **Assistir**. Assim o login da Twitch e da Kick também fica salvo, como o dono pediu, e continua separado das contas de jogo. A página completa do canal e o **Abrir no navegador** das lives ficam para a próxima task.

**Política de navegação do quadro principal** (`topidle::is_allowed_topidle_panel_navigation`). Aceita somente `https://`, sem credenciais, na porta padrão, com o host exato em:

| Host | Por quê (levantado só com GET públicos, sem logar) |
| --- | --- |
| `topidle.com` | Votação, ranking e o resto do site. |
| `discord.com` | **Entrar com Discord**: `location.assign('/api/auth/discord/start?next=…')` → `302` para `https://discord.com/oauth2/authorize?response_type=code&scope=identify+email&redirect_uri=https://topidle.com/api/auth/discord/callback&prompt=consent`. |
| `accounts.google.com` | **Continuar com o Google**: o site carrega `https://accounts.google.com/gsi/client` (Google Identity Services, `client_id` público em `/api/config`). O clique abre a escolha de conta em uma janela de `accounts.google.com`. |

Subquadros (botão do Google, Turnstile, hCaptcha, YouTube) seguem a política de origem do WebKit, como no painel de lives. A checagem comum de HTTPS, credenciais e porta foi consolidada em `url_policy::secure_web_host`, usada pelo TopIdle e pelas lives.

**Fora da lista.** Um link do usuário (clique ou `target=_blank`) para outro host vai para o navegador padrão, somente se for `https://`. Redirecionamentos e scripts para fora da lista são bloqueados, e o estado do painel oferece **Abrir no navegador**.

**Janelas.** Um `window.open` ou `target=_blank` para um host permitido do TopIdle, como a janela de login do Google, abre sobre a página, dentro do painel. A janela usa a configuração recebida do WebKit, o que mantém `window.opener`, e some no `window.close()`. Nas lives, janelas novas vão para o navegador padrão, para não cobrir o player.

**Esc.** O painel é um `NSView` próprio que trata Esc em `performKeyEquivalent:` só quando o foco está nos controles nativos dele (campo ou botões). Com o foco na página, o Esc é da página: os diálogos do TopIdle o usam, inclusive o de verificação do voto. Com o foco em um jogo, nada muda.

## 3. Testes unitários (`cargo test --locked`)

- `topidle::panel_navigation_allows_topidle_and_its_login_providers`: TopIdle (votação, ranking, `/api/auth/discord/*`), `discord.com/oauth2/authorize`, `discord.com/login` e `accounts.google.com` (`/gsi/select`, `/o/oauth2/v2/auth`, porta `:443` explícita).
- `topidle::panel_navigation_sends_everything_else_to_the_browser`: `http://`, porta, credenciais e `topidle.com@evil.example`. Também esquemas `javascript:`, `about:`, `data:` e `file:`, parecidos e subdomínios fora da lista (`www.topidle.com`, `topidle.com.evil.example`, `www.discord.com`, `discord.gg`, `mail.google.com`) e links externos das páginas (YouTube, Steam, WhatsApp, X).
- `url_policy::secure_web_host_accepts_only_plain_https`.
- `storage::web_panel_profile_is_stable_across_reopen_and_not_a_game_profile`: mesmo UUID ao reabrir o SQLite, diferente do perfil da conta e preservado ao excluir a conta.
- `control`: `vote_on_topidle`/`open_topidle_ranking` com e sem `in_browser`, `open_web_panel_in_browser` e `web_panel_cookie_for_testing`.
- Os testes das lives (`live_channel::*`) continuam verdes com a política reescrita sobre `secure_web_host`.

## 4. Validação ponta a ponta (`app/scripts/validate_catalog.py`, build release)

```sh
cd app
cargo build --release --locked
python3 scripts/validate_catalog.py --bin target/release/idle-hub --out /tmp/validation_painel_topidle.json
# Validação do catálogo concluída: 46 verificações.   (exit 0)
```

O app roda com `--state-dir` temporário, um serviço de Chaves próprio, `--skip-activation-for-testing`, `--window-state hidden` (exceto no passo do Esc) e `--capture-browser-url-for-testing`. A página do TopIdle carrega de verdade no painel: um GET público, sem login e sem voto. Verificações novas ou alteradas:

| Passo | Verificação | Evidência |
| --- | --- | --- |
| 2 | Votar no TopIdle abre no painel o link do jogo correto, sem dados de conta | `opened_in = panel`, `https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b?votar=1`, query só `votar=1`, sem `playerIdentifier` |
| 2 | Página carregada no painel | `current_url = https://topidle.com/jogo/foliary-a-colonia-ganha-vida-ba190b` (o site remove `votar=1` ao abrir o voto), título “TopIdle · Votação de Foliary” |
| 2 | O painel não recarrega o jogo | Conta Foliary com o mesmo `webview_instance_id` e o mesmo `web_content_pid` antes e depois |
| 2 | Perfil e processo próprios | `data_store_uuid` do painel fora dos UUIDs das contas; `web_pid` do painel diferente do WebContent do jogo |
| 2 | ⌘+clique (`in_browser`) na votação e no ranking | `opened_in = browser`; o último link capturado é o mesmo link validado; a página do painel não muda |
| 2 | **Abrir no navegador** do painel | Link capturado = link validado da votação |
| 2 | Ranking no painel | `https://topidle.com/jogos-idle-lancados` carregado, mesmo perfil da votação |
| 2 | Cookie de teste | Gravado no perfil do painel (`session_only = false`) e ausente no perfil do jogo aberto |
| 2b | Esc | Foco no campo do painel (`first_responder = panel_url_field`); Esc real pela fila de eventos fecha o painel; `webview_loaded = false`, `web_pid = null` |
| 4 | Perfil em disco | `~/Library/WebKit/com.idlehub.macos/WebsiteDataStore/<UUID do painel>` existe após sair |
| 5 | Reinício (serviço do catálogo fora do ar) | Mesmo UUID; depois de abrir a votação no painel, o cookie de teste continua lá (`value = persistente`); os 7 perfis de jogo restaurados não o têm |

No fim, mesmo se algo falhar, o script apaga os perfis WebKit criados pela validação: o do painel e os dos jogos, identificados pelos UUIDs do estado temporário. Nesta execução foram 8.

**Achado durante a validação.** Logo depois de reabrir o app, `WKHTTPCookieStore.getAllCookies` de um perfil persistente sem nenhuma página carregada devolve a lista vazia. O arquivo `Cookies.binarycookies` já tem o cookie. O WebKit só carrega os cookies gravados quando a sessão de rede do perfil sobe, na primeira página. Com a página do painel aberta, o cookie aparece. É o cenário real do login, porque a página do TopIdle sempre carrega antes de ler a sessão. Por isso a leitura do passo 5 vem depois de abrir a votação. O cookie de teste usa `Expires`: com `Max-Age`, que só vale para cookies da versão 1, ele seria de sessão e nunca iria para o disco.

Regressão: `app/scripts/validate_sidebar_redesign.py` (botão e estado do painel na barra superior) passou, com exit 0.

## 5. Aceite

| Comando (em `app/`) | Resultado |
| --- | --- |
| `cargo fmt --check` | ok |
| `cargo clippy --all-targets --locked -- -D warnings` | ok |
| `cargo test --locked` | 110 testes ok |
| `cargo build --release --locked` | ok (1) |
| `python3 scripts/validate_catalog.py --bin target/release/idle-hub` | 46 verificações, exit 0 |

(1) Nesta máquina, o `rust-objcopy` do toolchain local não acha a `libLLVM.dylib` ao retirar a informação de depuração. O Cargo emite um aviso e o build termina com exit 0. É um problema do ambiente, sem relação com esta mudança.

## 6. Limites e roteiro manual

- **Login com Google no painel:** não foi exercitado, porque a task proíbe logar com conta real. O Google pode recusar a escolha de conta em WebViews incorporadas, conforme a política dele para *embedded user agents*. Se recusar, o login com Discord funciona inteiramente no quadro principal, e **⌘+clique** ou **Abrir no navegador** levam ao navegador padrão. Se o fluxo do Google exigir outro host no quadro principal, esse passo vai para o navegador padrão em vez de abrir no painel.
- **Roteiro manual:**
  1. `⌘K` → **Votar no TopIdle** no Foliary: a votação aparece ao lado do jogo.
  2. **Entrar com Discord** no painel → autorizar → volta ao TopIdle logado.
  3. `⌘Q` e reabrir → **Ranking mensal**: ainda logado.
  4. ⌘+clique em **Votar no TopIdle**: abre no Safari ou no navegador padrão.
  5. Clique em um link externo da página (site do jogo, YouTube): abre no navegador padrão.
  6. Esc no campo do painel: fecha o painel.
