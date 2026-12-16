# Validação #262 — Foco, grade, execução na barra de menus e navegação por teclado

**Data:** 13/12/2026  
**Tarefa Oriens:** #262 (Projeto 5 — Idle Hub para macOS, Objetivo 32)  
**SHA base:** `55e93f8` (`main`)  
**Documentos de referência:**  
- [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md)  
- [Validação #260 — Isolamento, execução em segundo plano e orçamento do WebKit](./2026-12-13-webkit-isolamento-segundo-plano.md)  
- [Validação #261 — Abas, agrupamento por jogo e perfis isolados persistentes](./2026-12-13-abas-perfis-isolados.md)

---

## 1. Resumo da entrega

O aplicativo nativo em `app/` (**Rust + AppKit + WebKit + SQLite**, binário `idle-hub`, `CFBundleIdentifier = com.idlehub.macos`) foi evoluído para entregar visão em foco e visão em grade sem recarregar sessões, execução persistente na barra de menus com ciclo de janela completo e navegação por teclado padrão de macOS:

- **`app/src/model.rs` e `app/src/storage.rs`:** introduzem `ViewMode` (`Focus` padrão / `Grid`), persistido na tabela existente `app_state` (`key = 'view_mode'`) do SQLite sem adicionar tabelas extras nem armazenar dados de jogos fora do WebKit.
- **`app/src/layout.rs`:** módulo puro de domínio (fonte da verdade compartilhada entre AppKit e testes unitários) contendo:
  - Seleção determinística das contas da grade (`select_grid_account_ids`, máximo de 4 quadros simultâneos respeitando o orçamento de recursos da #260: exibe todas as contas ativas quando há ≤ 4 sessões totais, e escopa para o grupo de jogo da conta selecionada quando há > 4 sessões ativas).
  - Geometria responsiva dos quadros (`compute_grid_tile_rects`) para 1, 2 (lado a lado ou empilhado em janelas estreitas), 3 (2 superiores + 1 inferior largura total) e 4 (2×2), garantindo ausência de sobreposição e separação exata entre barra de título do quadro (`28 px`) e área da `WKWebView`.
  - Política única de visibilidade (`compute_webview_visibility`): aplica `setHidden(true)` em **todas** as `WKWebView`s nos estados `Hidden` (sem janela), `Minimized` (minimizado) e com painel `Nova aba` aberto; no estado `Visible`, exibe exatamente 1 `WKWebView` em `Focus` e até 4 `WKWebView`s em `Grid`.
  - Política de ciclo de vida de janela (`evaluate_window_lifecycle`) e catálogo canônico de atalhos macOS (`APP_SHORTCUTS`) com verificação de zero conflitos e regra AppKit de maiúsculas para atalhos com `Shift`.
- **`app/src/hub.rs`:** gerencia `view_mode` persistido, alternância `toggle_view_mode`, resolução da grade (`grid_account_ids`), seleção rápida por slot (`select_account_by_slot` para `⌘1`–`⌘4`) e navegação cíclica (`select_adjacent_account` para `⌘[` e `⌘]`).
- **`app/src/macos_app.rs`:**
  - **Foco ↔ Grade sem recarregamento:** todas as `WKWebView`s permanecem permanentemente montadas no mesmo `game_container` com seus respectivos `WKWebsiteDataStore`s; alternar entre Foco e Grade apenas reposiciona quadros (`setFrame`) e visibilidade (`setHidden`), preservando exatamente as mesmas instâncias `WKWebView`, processos `WebContent` e estado em RAM JS. Na grade, cada quadro exibe barra superior compacta com nome do jogo/conta, dica `⌘1`–`⌘4`, seleção rápida e botão **Focar**; na sidebar, há seletor direto **Foco / Grade**.
  - **Barra de menus (`NSStatusItem`) e ciclo de janela:** menu nativo dinâmico exibindo contagem de sessões ativas, modo atual e estado da janela, ações para reabrir/ocultar janela, alternar **Visão em foco** / **Visão em grade** (com checkmark nativo), abrir **Nova aba de jogo**, lista rápida de sessões ativas e **Sair do Idle Hub** (`⌘Q`).
  - **Estados Visível / Minimizado / Sem janela / Sair:** fechar janela (`⌘W` ou botão vermelho via `windowShouldClose:`) oculta com `orderOut` + `setHidden(true)` em todas as `WKWebView`s mantendo o app na barra de menus e a asserção `NSProcessInfo` ativa; minimizar (`⌘M` ou botão amarelo via `windowWillMiniaturize:` / `windowDidMiniaturize:`) também aplica `setHidden(true)` mantendo as sessões ativas; reabrir pela barra de menus ou Dock (`applicationShouldHandleReopen:`) restaura o modo atual sem reiniciar sessões; **Sair** ou `⌘Q` encerra explicitamente todas as `WKWebView`s (`stopLoading`, `setHidden(true)`, `removeFromSuperview`), mantém os `WKWebsiteDataStore`s vivos até `NSApplicationWillTerminateNotification` para flush limpo de cookies em disco, libera a asserção `NSProcessInfo`, remove o `NSStatusItem` e finaliza com código `0`.
  - **Navegação por teclado:** atalhos no `NSMenu` principal (`⌘T`, `⌘G`, `⌘⌥1`, `⌘⌥2`, `⌘1`–`⌘4`, `⌘[`, `⌘]`, `⌘W`, `⌘⇧W`, `⌘M`, `⌘Q`, além de `⌘Z`/`⌘⇧Z`/`⌘X`/`⌘C`/`⌘V`/`⌘A` e `Esc`/`Return` no painel `+`), anel `keyView` completo no formulário **Nova aba** e na sidebar, e restauração automática do `firstResponder` para a `WKWebView` selecionada ou campo URL.
- **`app/scripts/validate_focus_grid_menubar.py`:** suíte ponta a ponta reproduzível executando o binário real `idle-hub` e comprovando todos os 3 critérios de aceite da #262.

---

## 2. Verificações de formatação, lint, testes unitários e build

Executadas a partir de `app/` no worktree da tarefa (`Guga2111/feat-262-menubar-foco`):

```sh
export DEVELOPER_DIR=/Library/Developer/CommandLineTools
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cd app
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build
cargo build --release
```

| Verificação | Resultado | Detalhes |
| --- | --- | --- |
| `cargo fmt --check` | Passou (exit 0) | Formatação limpa em todos os arquivos Rust |
| `cargo clippy --all-targets -- -D warnings` | Passou (exit 0) | 0 warnings, 0 erros |
| `cargo test` | Passou (exit 0) | `27 passed; 0 failed` (`config`, `control`, `hub`, `layout`, `storage`, `url_policy`) |
| `cargo build` | Passou (exit 0) | Compilação `dev` limpa com `Info.plist` (`com.idlehub.macos`) embutido |
| `cargo build --release` | Passou (exit 0) | Binário `app/target/release/idle-hub` validado nas suítes E2E #262 e regressão #261 |

### Cobertura dos novos testes automatizados (`cargo test`)

- **Alternância Foco/Grade e persistência (`storage::tests`, `hub::tests`):** `ViewMode` padrão `Focus`, persistência de `Grid`/`Focus` em `app_state` ao reabrir o SQLite, preservação de todas as sessões e `data_store_uuid`s, e preservação da preferência de modo mesmo após encerrar todas as sessões.
- **Seleção e geometria da grade (`layout::tests`):** exibição de todas as contas quando total ≤ 4 sem reordenar ao trocar foco, escopo automático por grupo quando total > 4 (ex.: 4+4), ausência de sobreposição para 1–4 quadros em janelas largas e estreitas, e respeito ao cabeçalho de `28 px`.
- **Política de visibilidade `WKWebView` (`layout::tests`):** validação explícita de `setHidden` nos estados `Visible` (Foco e Grade), `Minimized` (Foco e Grade), `Hidden` (Foco e Grade) e painel `Nova aba` aberto.
- **Ciclo de vida da janela e desligamento limpo (`layout::tests`):** distinção formal entre fechar janela (`⌘W`), minimizar (`⌘M`), reabrir (barra de menus/Dock) e sair (`Sair`/`⌘Q` encerrando sessões e liberando `NSProcessInfo`).
- **Atalhos de teclado e navegação (`layout::tests`, `hub::tests`, `control::tests`):** zero conflitos de `(key, modifiers)` no menu principal, regra AppKit de maiúsculas em atalhos com `Shift` (`⌘⇧W` vs `⌘W`, `⌘⇧Z` vs `⌘Z`), seleção por slots `⌘1`–`⌘4` e navegação cíclica `⌘[`/`⌘]`.

---

## 3. Validação em execução real do app (suíte reproduzível #262)

**Comando executado:**

```sh
python3 app/scripts/validate_focus_grid_menubar.py \
  --bin app/target/release/idle-hub \
  --out /tmp/validation_262_final.json
```

**Ambiente:** Apple Silicon (`arm64`), macOS 26.6, binário `app/target/release/idle-hub` com `CFBundleIdentifier = com.idlehub.macos`, `--scheduling-policy none`, `--state-dir` temporário limpo e dois jogos HTTPS reais (**Evolve Idle** em `https://pmotschmann.github.io/Evolve/` e **Trimps** em `https://trimps.github.io/`).

### 3.1 Comprovação dos 3 critérios de aceite (Oriens #262)

#### Critério 1 — Alternância entre foco e grade preservando perfis e sessões sem recarregar

- Na abertura, o modo padrão confirmou `view_mode = "focus"`, `NSStatusItem` instalado e 4 contas de **Evolve Idle** abertas em perfis isolados (`4` processos `com.apple.WebKit.WebContent` distintos: PIDs `23629`, `23630`, `23631` e `23632`, `webview_instance_id` `1` a `4`), com apenas 1 `WKWebView` visível e 3 com `setHidden(true)`.
- Em cada conta foram gravados cookie próprio (`idle_hub_262`), `localStorage` próprio, marcador volátil somente em RAM JS (`window.__ih262_mem_nonce`, que seria apagado por qualquer reload) e sondas contínuas em **Web Worker** e `setInterval` (2 Hz).
- Ao acionar **`⌘G`** (via `NSEvent` real em `NSMenu.performKeyEquivalent:`):
  - O app alternou para `view_mode = "grid"` (`main_view_mode = "grid"`), com os 4 quadros em grade 2×2 sem sobreposição, `webview_frame` contido abaixo da barra de título de `28 px` e todas as 4 `WKWebView`s com `setHidden(false)` e `document.visibilityState === "visible"`.
  - **Zero recarregamento comprovado:** todas as 4 contas mantiveram exatamente o mesmo `webview_instance_id` (`1..4`), exatamente os mesmos `web_content_pid`s (`23629..23632`), o mesmo `window.__ih262_mem_nonce` em RAM e zero mistura entre cookies ou `localStorage`.
- A seleção rápida na grade (`select_grid_tile` mantendo grade e movendo foco/destaque para a `WKWebView` escolhida) e o botão **Focar** (`focus_grid_tile` retornando ao modo foco com 1 visível e 3 ocultas) funcionaram sem reiniciar nenhuma sessão.
- Com 6 sessões ativas em 2 jogos (4 de **Evolve Idle** + 2 de **Trimps**), a grade escopou automaticamente para o grupo da conta selecionada (2 quadros lado a lado para Trimps com as 4 do Evolve em `setHidden(true)`, e 4 quadros 2×2 para Evolve ao selecionar `Evolve 1`).
- Na Run 2 (após reinício completo do binário), `view_mode = "grid"` foi restaurado diretamente do SQLite (`app_state['view_mode'] = 'grid'`) junto com os 4 perfis isolados intactos.

#### Critério 2 — Fechar janela na barra de menus, reabrir mantendo sessões e encerrar via Sair / `⌘Q`

- Ao fechar a janela via **`⌘W`** (e também pelo botão fechar via `NSWindow.performClose:` → `windowShouldClose:`):
  - `window_state = "hidden"`, `window_visible = false`, `status_item_installed = true`, menu da barra de menus atualizado com `"Reabrir janela"`, `active_webviews_count = 4`, `activity_assertion_active = true` e `visible_webview_account_ids = []` (`setHidden(true)` em 4/4 `WKWebView`s).
  - Durante **4,0 s** sem janela (barra de menus), **100% das 4 contas continuaram progredindo em segundo plano** com `document.visibilityState === "hidden"` e `window.__ih262_mem_nonce` preservado:

| Conta (Evolve Idle) | `setHidden` (sem janela) | `document.visibilityState` | Avanço Web Worker (4,0 s) | Avanço `setInterval` (4,0 s) | `WKWebView` / PID preservados |
| --- | --- | --- | ---: | ---: | --- |
| `Evolve 1` | `true` | `hidden` | `+8` ticks | `+5` ticks | Sim (`#1` / PID `23629`) |
| `Evolve 2` | `true` | `hidden` | `+8` ticks | `+4` ticks | Sim (`#2` / PID `23630`) |
| `Evolve 3` | `true` | `hidden` | `+8` ticks | `+4` ticks | Sim (`#3` / PID `23631`) |
| `Evolve 4` | `true` | `hidden` | `+8` ticks | `+4` ticks | Sim (`#4` / PID `23632`) |

- Alternar o modo de visualização pelo menu da barra de menus com a janela oculta manteve `visible_webview_account_ids = []`; reabrir pela barra de menus (`Reabrir janela`) e pelo Dock (`applicationShouldHandleReopen:`) restaurou a janela exatamente no modo configurado (`Foco` ou `Grade`) mantendo `webview_instance_id`, `web_content_pid` e `window.__ih262_mem_nonce` intactos.
- **Sair pela barra de menus** (Run 1, via `NSMenu.performActionForItemAtIndex:` no `NSStatusItem`) e **`⌘Q`** (Run 2, via `NSEvent` real em `NSMenu.performKeyEquivalent:`) encerraram explicitamente todas as **6/6 sessões ativas**, liberaram a asserção `NSProcessInfo` (`activity_assertion_active = false`), removeram o `NSStatusItem`, finalizaram o processo `idle-hub` com **exit code `0`** e deixaram **0 processos `com.apple.WebKit.WebContent` órfãos** no sistema operacional.

#### Critério 3 — Navegação por teclado e estados visível, minimizado e sem janela

- **Atalhos AppKit reais verificados em execução:** `⌘T` (abre painel Nova aba com `first_responder = "url_field"` e todas as WebViews em `setHidden(true)`), `Esc` (cancela Nova aba e devolve foco à `WKWebView` selecionada), `⌘1`–`⌘4` (seleção direta com `first_responder = "webview:<id>"`), `⌘[` / `⌘]` (navegação cíclica com wrap-around), `⌘G` (alternância Foco ↔ Grade), `⌘M` (minimizar), `⌘W` (ocultar na barra de menus — sem colidir com `⌘⇧W` de encerrar sessão) e `⌘Q` (sair).
- **Anel `keyView` funcional:** verificado no painel **Nova aba** (`new_tab_key_view_chain = ["url_field", "game_name_field", "account_name_field", "cancel_button", "submit_button"]`) e percorrido em tempo real via `NSWindow.selectKeyViewFollowingView:` / `selectKeyViewPrecedingView:` (`url_field → game_name_field → account_name_field → url_field` e `Shift-Tab` reverso, respeitando a política nativa do macOS para botões quando Full Keyboard Access está desligado).
- **Estado Minimizado (`⌘M`):** `window_state = "minimized"`, `visible_webview_account_ids = []` (`setHidden(true)` em 4/4 `WKWebView`s), `activity_assertion_active = true`, com **4/4 contas progredindo durante 3,5 s minimizado** (`+7` ticks de Web Worker e `+4` a `+5` ticks de `setInterval`, todas com `visibilityState === "hidden"`), restaurando integralmente a visão em Grade ao desminimizar.

### 3.2 Regressão da suíte #261

Executada também a suíte anterior de abas, limites e isolamento de perfis sobre o mesmo binário `app/target/release/idle-hub`:

```sh
python3 app/scripts/validate_tabs_profiles.py \
  --bin app/target/release/idle-hub \
  --out /tmp/validation_261_regression.json
```

Resultado: **Passou (exit 0)** — 100% das validações da #261 (rejeição HTTPS, 4/4 por jogo com bloqueio da 5ª sessão, independência entre jogos, SQLite limpo, 4 diretórios `WKWebsiteDataStore` em disco e restauração de cookies/`localStorage`/IndexedDB/saves após reinício) permanecem verdes sem regressão.

### 3.3 Correções técnicas relevantes identificadas na validação real

1. **Atalhos AppKit com `Shift` (`⌘⇧W` vs `⌘W`):** no `NSMenuItem` do AppKit, declarar `keyEquivalent = "w"` minúsculo com `Command | Shift` fazia `NSMenu.performKeyEquivalent:` casar `⌘W` na ação *Encerrar sessão atual* antes de alcançar *Fechar janela*. Ajustado para `"W"` e `"Z"` maiúsculos (regra oficial do AppKit) e protegido por teste unitário em `layout.rs`.
2. **Flush de cookies do `WKWebsiteDataStore` ao encerrar (`Sair` / `⌘Q`):** destruir os `WKWebView`s sem manter referência aos `WKWebsiteDataStore`s antes de `NSApplicationWillTerminateNotification` podia encerrar o processo antes de o `WebKit.Networking` concluir o `fsync` de todos os arquivos `Cookies.binarycookies`. Reter os `WKWebsiteDataStore`s até `NSApplicationWillTerminateNotification` (enquanto as `WKWebView`s são imediatamente paradas e removidas) garantiu 100% de persistência de cookies nos testes #261 e #262 com 0 processos `WebContent` órfãos.

## 4. Tema e controles AppKit (#274)

Base `b991f251b254a8b66d54dfd826da54e68099d81f`, com a [especificação integrada da #273](../design/2026-12-15-foco-grade/especificacao.md). A [paleta e as medidas dos controles](../../app/src/macos_app/theme.rs) usam as aparências Aqua e Dark Aqua. A implementação aplica esses valores à estrutura atual da janela. As próximas tarefas implementam a nova geometria da barra lateral e da Grade.

Em macOS 26.6 (Apple Silicon), com Rust 1.100.1:

```sh
cd app
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
```

Formatação e Clippy passaram. Os 85 testes passaram com o socket Unix temporário permitido. O build release foi usado no ensaio gráfico. A validação do binding de `NSUUID` em modo debug rejeita a assinatura de `initWithUUIDBytes:` ao criar um perfil WebKit neste macOS.

O ensaio abriu o binário em subprocessos com `--state-dir` e `--control-socket` temporários, serviços distintos para o vínculo e o cofre, `--skip-activation-for-testing` e o hub em `http://127.0.0.1:9`. A sonda AppKit aplicou Aqua e Dark Aqua à própria janela, leu os atributos de acessibilidade e enviou eventos de teclado e mouse ao controle. As preferências de aparência do macOS ficaram intactas.

| Verificação | Resultado |
| --- | --- |
| Aparência e contorno de foco | Fundo `#f6f6f7` em Aqua e `#1c1c1f` em Dark Aqua na mesma janela. Contorno azul visível com o seletor como first responder nas duas aparências. |
| Rótulos e navegação | O AppKit expôs “Modo de exibição” como `AXRadioGroup`, com “Foco” e “Grade” como `AXRadioButton`. A janela de 860 pt mostrou apenas ícones e preservou os dois rótulos. As setas e o clique mudaram a seleção. A cadeia nativa passou por Nova aba → Modo de exibição → Histórico. A Navegação por Teclado do macOS estava desativada durante a captura, então o encadeamento foi conferido pelas propriedades `nextKeyView` e `previousKeyView`. |
| Atalhos e sessões | `⌘⌥2`, `⌘⌥1` e `⌘G` alternaram Grade → Foco → Grade com os mesmos `webview_instance_id` (1 e 2) em duas contas do Trimps. `⌘T`, `⌘Y`, `⌘K` e `⌘⌥L` abriram Nova aba, Histórico, Catálogo e Lives. |
| Valor compartilhado | Uma cópia temporária do código mudou apenas o valor claro de `CONTROL` de `#ffffff` para `#c7e9d3`. Na captura, Nova aba e o segmento ativo mudaram de `#ffffff` para `#cbead6` após a conversão do perfil da captura para sRGB. O segmento inativo manteve `#ededed` nas duas compilações. |

Capturas da janela real. [Aqua com foco](2026-12-15-tema-appkit/foco-claro.png), [Dark Aqua a 860 pt](2026-12-15-tema-appkit/foco-escuro.png) e [Grade com duas WebViews](2026-12-15-tema-appkit/grade-escura.png).

## 5. Barra lateral de jogos e contas (#275)

Base `e153a2c697805e6e4d0f3c9881c626a136de1d53`, com o [tema da #274](../../app/src/macos_app/theme.rs) e a [especificação da #273](../design/2026-12-15-foco-grade/especificacao.md) (§8). A barra lateral fica em [`sidebar.rs`](../../app/src/macos_app/sidebar.rs). O estado (expandida, compacta ou oculta, mais o último estado visível) é persistido em `app_state`. A seleção de grupo e os alvos de ⌘1–⌘4 ficam no [`HubManager`](../../app/src/hub.rs).

### 5.1 Comportamento

- **Estados:** expandida tem 244 pt, ou 220 com a janela abaixo de 1000. O trilho compacto tem 56 pt e a oculta, 0.
  - ⌃⌘S oculta e restaura o último estado visível. ⌥⌘S alterna entre compacta e expandida.
  - Pelo ponteiro, os mesmos estados vêm do botão da barra superior, do botão do rodapé e do botão do pé do trilho. O menu Visualizar tem os dois itens.
  - Trocar de estado só muda a geometria. As WebViews e os `webview_instance_id` são os mesmos, e o jogo ocupa a largura liberada.
- **Grupos:**
  - O cabeçalho do grupo é selecionável pelo clique, pelo teclado e pelo monograma do trilho.
  - O grupo atual segue a conta selecionada.
  - Um grupo com sessões ativas foca a última conta usada nele, se ainda estiver ativa. Sem seleção anterior, foca a primeira ativa.
  - Um grupo sem sessões fica selecionado sem tirar o jogo em foco.
- **⌘1–⌘4:** numeram as sessões ativas do grupo atual, na ordem da lista, em Foco e em Grade.
  - Antes, os atalhos usavam as posições da Grade. Com até 4 sessões, a Grade mostra todos os jogos, e ⌘N podia cair em outro jogo.
  - O preenchimento da Grade não mudou: `select_grid_account_ids`.
  - Posição vazia não faz nada. A lista, os quadros da Grade, o trilho e os itens “Conta N” do menu mostram o mesmo ⌘N para o mesmo alvo.
  - ⌘[ e ⌘] continuam percorrendo todas as sessões ativas.
- **Pontos de entrada:**
  - A barra superior de 44 pt, dentro da área de conteúdo, reúne o seletor Foco/Grade, Catálogo, Histórico, Lives e Nova aba, com rótulos de acessibilidade e os mesmos atalhos.
  - O Cofre fica no rodapé da conta selecionada, além de ⌘⇧L e do menu de contexto da conta.
  - A faixa do vínculo, com estado, verificar e desvincular, fica acima do rodapé, e os itens do menu do app continuam.
- **Barra oculta:** a barra superior mostra o seletor de conta (`NSPopUpButton`) para trocar de sessão.
- **Janela estreita:** nomes longos truncam com reticências e dica. O ⌘N, o × e o contador nunca saem da linha.
  - Com mouse conectado (barra de rolagem clássica), a lista que rola é refeita mais estreita para a barra não cobrir as ações.
  - Abaixo de 720 pt, o seletor Foco/Grade mostra só os ícones.
- **Teclado:** a cadeia de `nextKeyView` vai da barra superior (painel lateral → modo → Catálogo → Histórico → Lives → Nova aba) aos cabeçalhos e contas na ordem visual. Depois passa pelo rodapé (Cofre → compactar) e volta ao início. Os controles ocultos ficam de fora.

### 5.2 Desvios da especificação

| Especificação | Implementação | Motivo |
| --- | --- | --- |
| Barra de ferramentas unificada de 52 pt com botão em x = 86 | Barra própria de 44 pt dentro do conteúdo, com a barra de título padrão mantida | Evita `NSToolbar` e a barra de título transparente, que mudariam o hit-testing e o arraste da janela já validados nas #262 e #274 |
| `×` e `+` visíveis só no hover | Sempre visíveis | Mantém as ações alcançáveis sem ponteiro e na janela estreita |
| Transição de 0,2 s entre estados | Troca imediata | Não há animação a sincronizar com o redimensionamento das WebViews |
| Botão de cofre em cada linha | Cofre no rodapé, em ⌘⇧L e no menu de contexto | Libera largura para nome, ⌘N e × em 220 pt |
| Recolher grupo persistido | Recolhido só em memória | Não há requisito de restauração. Recolher não encerra sessões. |

### 5.3 Execução

Em macOS 26.6 (Apple Silicon), com Rust 1.100.1:

```sh
cd app
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
python3 scripts/validate_sidebar_redesign.py --bin target/release/idle-hub --out /tmp/validation_275.json
```

Formatação e Clippy passaram, e os 94 testes também. Os novos testes cobrem:

- os estados e a persistência;
- os atalhos só do grupo atual com 2 jogos e 4 sessões;
- a seleção de grupo com e sem sessões;
- as larguras;
- os monogramas.

O [`validate_sidebar_redesign.py`](../../app/scripts/validate_sidebar_redesign.py) executa o binário release em subprocessos. Usa `--state-dir` e socket temporários, serviços de Keychain exclusivos de teste, `--skip-activation-for-testing` e o hub em `127.0.0.1:9`. Resultado: **passou (exit 0)**.

| Cenário | Verificações |
| --- | --- |
| A: 4 contas no Evolve (título longo) + 2 no Trimps | O grupo atual segue a conta. O cabeçalho do Evolve focou a mais recente (Farm 4), e voltar a cada grupo restaurou a última conta usada nele. ⌘1–⌘4 em Foco e em Grade selecionaram os alvos do grupo atual; ⌘3 e ⌘4 vazios no Trimps não mudaram nada. Os rótulos da lista, do trilho, da Grade e do menu bateram com cada alvo. |
| A: estados | ⌥⌘S → compacta (56), ⌃⌘S → oculta (0, com o seletor de conta) → compacta → ⌥⌘S expandida (244). O mesmo pelos botões da barra superior, do rodapé e do trilho. 6/6 WebViews mantiveram o `webview_instance_id`, e o jogo ocupou toda a largura fora da barra. |
| A: entradas | Catálogo, Histórico, Lives, Cofre (rodapé) e Nova aba abriram e fecharam pela barra. |
| A: janela | Foco e Grade × expandida, compacta e oculta, em 860 × 540 e 1240 × 780: nenhuma peça fora da barra ou sobreposta. As ações globais ficaram visíveis e sem sobreposição. |
| A: teclado | Cadeia de 16 controles na ordem descrita em 5.1. |
| A: grupo vazio | Com as 2 sessões do Trimps encerradas, o grupo foi selecionado sem tirar o foco do Evolve, e ⌘1–⌘4 ficaram vazios. |
| B: 2 + 2 sessões | A Grade mostrou as 4 sessões, e só as do grupo atual receberam ⌘1 e ⌘2. ⌘3 e ⌘4 não pularam para o outro jogo. Após reiniciar, o estado oculto com a compacta como último visível foi restaurado, e ⌃⌘S voltou à compacta. |

### 5.4 Regressão das suítes #261 e #262

Os scripts [`validate_tabs_profiles.py`](../../app/scripts/validate_tabs_profiles.py) e [`validate_focus_grid_menubar.py`](../../app/scripts/validate_focus_grid_menubar.py) não passam mais como estão, nem no binário da base `e153a2c`. As causas são anteriores a esta tarefa:

1. **Sem isolamento.** Sem `--keychain-service` e `--login-vault-service`, o app lê o cofre real antes de abrir o socket e espera o acesso às Chaves. Os dois rodaram com um `--bin` que repassa os argumentos ao release com os serviços de teste, `--skip-activation-for-testing` e o hub em `127.0.0.1:9`.
2. **Tabela nova.** Os dois conferem a lista de tabelas SQLite sem `catalog_snapshot`, criada pelo catálogo. Foi usada uma cópia temporária só com essa lista atualizada.
3. **Janela coberta.** O `validate_focus_grid_menubar.py` exige `visibilityState=visible` nas 4 WebViews da Grade. Com a janela do teste encoberta, o WebKit reportou `hidden` nas mesmas 4 contas, na base e nesta branch. A cópia temporária registrou essas leituras como aviso.

Com esses ajustes, só no ambiente do teste, **os dois passaram (exit 0)** nesta branch, assim como o segundo na base.

- **Abas e perfis:** 10/10 verificações.
- **Foco, Grade e barra de menus:** todos os atalhos no `NSMenu`, ⌘1–⌘4, ⌘[ e ⌘], Tab e Shift-Tab, minimizado, sair e reinício em Grade.

### 5.5 Capturas

Capturas da janela real, em Dark Aqua:

- [expandida a 1240 pt](2026-12-16-barra-lateral/expandida-larga.png);
- [expandida a 860 pt](2026-12-16-barra-lateral/expandida-estreita.png);
- [compacta](2026-12-16-barra-lateral/compacta-larga.png);
- [oculta com o seletor de conta](2026-12-16-barra-lateral/oculta-larga.png);
- [Grade com ⌘1–⌘4 no grupo atual](2026-12-16-barra-lateral/grade-expandida-larga.png);
- [lista longa a 860 pt](2026-12-16-barra-lateral/overflow-estreita.png), com 4 jogos e 10 sessões.

## 6. Moldura e cabeçalhos dos quadros da Grade (#276)

Base `17bba1625a0087a4d64b7908adfb7062b81c8b27`, com o [tema da #274](../../app/src/macos_app/theme.rs), a [barra lateral da #275](../../app/src/macos_app/sidebar.rs) e a [especificação da #273](../design/2026-12-15-foco-grade/especificacao.md) (§ 4, § 6 e § 10). Os quadros ficam em [`grid.rs`](../../app/src/macos_app/grid.rs). A geometria do cabeçalho e do anel fica em [`layout.rs`](../../app/src/layout.rs), coberta por testes.

### 6.1 Comportamento

- **Moldura:** quadro com raio 10 e contorno de 1 pt em `tile-border`. O fundo do quadro é o do cabeçalho, e a WebView cobre o resto, com os cantos inferiores arredondados. A seleção ganha anel de 2 pt em `accent` por fora do quadro. O anel cabe no `GRID_PADDING` e na metade do `GRID_GAP`, sem cobrir outro quadro.
- **Cabeçalho:** a faixa vai do contorno superior até o topo da WebView, sem nada por baixo do jogo. Da esquerda para a direita: estado · ✓ · ⌘N · monograma do jogo · conta · jogo … etiqueta · ⤢.
  - Ponto, ✓, ⌘N, monograma e ⤢ têm lugar fixo. Só a conta e o jogo encolhem, e o jogo sai antes da conta.
  - A etiqueta (`2/3`, `Login`, `Atenção`) é a mesma da linha da conta.
  - Num quadro muito estreito (painel de lives aberto com 4 quadros), o monograma e depois o ⌘N saem antes de cobrir o ⤢.
- **Seleção:** anel, véu `tile-header-selected` composto sobre `tile-header`, ✓ e nome em semibold. O ⌘N usa `accent-soft`/`accent-text`. Há também o valor acessível “…, selecionado”.
- **⌘N:** o rótulo do quadro vem de `shortcut_account_ids`, a mesma fonte da lista, do trilho e do menu. Com até 4 sessões, a Grade mistura jogos, e as contas de outro grupo ficam sem ⌘N. O subtítulo da barra superior cita os jogos dos quadros, não só o grupo atual.
- **Focar:**
  - Pelo ponteiro: o clique no cabeçalho seleciona e mantém a Grade, com o teclado indo para o jogo. O duplo clique e o ⤢ (alvo de 28 × 28) focam.
  - Pelo teclado: os ⤢ entram na ordem de Tab depois da barra lateral, na ordem dos quadros. O quadro em si não recebe foco. Com o ⤢ em foco, Espaço foca a conta. ⌘N seguido de ⌘⌥1 (ou ⌘G) faz o mesmo pelo menu.
- **Acessibilidade:** o quadro é um `group` “Quadro n: {conta}” com o estado no valor. O ⤢ é “Focar {conta}”, com a ajuda “Duplo clique no cabeçalho faz o mesmo”. O nome completo, o jogo, o estado e o ⌘N ficam na dica do cabeçalho.
- **WebViews:** trocar de modo, de estado da barra lateral ou de tamanho só muda frames e a máscara de cantos da camada. As instâncias são as mesmas.

### 6.2 Desvios da especificação

| Especificação | Implementação | Motivo |
| --- | --- | --- |
| Faixa de 26 pt no quadro com **Tentar agora** / **Abrir cofre** | Etiqueta de estado no cabeçalho, como na linha da conta | A faixa pertence aos estados da sessão, fora desta tarefa. As ações seguem na barra lateral e no menu da conta. |
| RAM no cabeçalho a partir de 300 pt | Sem leitura de RAM | A leitura é da #279 |
| Véu `tile-header-selected` translúcido | Cor opaca já composta (`#dae4f4` / `#252e3d`) | O quadro arredonda o fundo, e o véu não vaza pelos cantos. É o mesmo par usado na tabela de contraste. |
| Monograma não citado no cabeçalho | Monograma de 18 pt antes do nome | Identifica o jogo mesmo quando o nome do jogo sai por falta de largura |

### 6.3 Execução

Em macOS 26.6 (Apple Silicon), com Rust 1.100.1:

```sh
cd app
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cargo build --release --locked
python3 scripts/validate_focus_grid_frames.py --bin target/release/idle-hub --out /tmp/validation_276.json --shots /tmp/shots_276
python3 scripts/validate_focus_grid_menubar.py --bin target/release/idle-hub --out /tmp/validation_262.json
python3 scripts/validate_sidebar_redesign.py --bin target/release/idle-hub --out /tmp/validation_275.json
```

Formatação e Clippy passaram, e os 96 testes também. Os novos testes cobrem:

- o anel dentro da área e fora dos outros quadros, de 1 a 4 quadros, nas larguras da barra expandida, compacta e oculta;
- as peças do cabeçalho sem sobreposição e dentro dele, de 96 a 1222 pt;
- o jogo saindo antes da conta;
- os comandos novos do socket.

O socket de controle ganhou três comandos de teste:

- `pointer_click` põe na fila do app cliques reais (`NSEvent`, simples ou duplo) no centro de um controle e confere antes que nada o cobre no hit-testing;
- `post_key` põe na fila teclas reais, que passam pelo menu e pelo first responder;
- `focus_control` move o foco do teclado.

O status passou a trazer `grid_area`, `window_number`, `window_on_screen` e, por quadro, os frames do anel, do cabeçalho e de cada peça.

O [`validate_focus_grid_frames.py`](../../app/scripts/validate_focus_grid_frames.py) usa o isolamento da suíte #275: `--state-dir` e socket temporários, Keychain de teste, `--skip-activation-for-testing` e o hub em `127.0.0.1:9`. Resultado: **passou (exit 0)**.

| Cenário | Verificações |
| --- | --- |
| A: 1 a 4 sessões, Evolve (título e conta longos) + Trimps | 24 combinações: 1–4 sessões × expandida, compacta e oculta × 860 × 540 e 1240 × 780, com uma conta de cada jogo selecionada. Quadros e anéis dentro da área dos jogos. Nenhum quadro, anel ou peça do cabeçalho sobreposto. Cabeçalho encostado na WebView. Conta, jogo, monograma, ✓, anel, rótulos acessíveis e ⌘N conferidos. Lista, Grade e menu com o mesmo ⌘N. |
| A: espaço da barra lateral | A largura somada dos quadros cresceu de expandida para compacta e de compacta para oculta. Com 4 quadros em 860 pt: 308, 390 e 418 pt. |
| A: identidade | As 4 WebViews (`webview_instance_id` 1–4) e um marcador só em RAM JS por conta ficaram iguais após cada troca de barra, de tamanho e de Foco ↔ Grade. Uma recarga apagaria o marcador. |
| B: Focar, 2 + 2 sessões, a 1240 pt expandida e a 860 pt compacta | O clique real no cabeçalho 3 selecionou, manteve a Grade e mandou o teclado para o jogo. O duplo clique no cabeçalho 2 e o clique no ⤢ 4 focaram. Ordem de Tab: barra superior → barra lateral → `grid:0..3:focus`. Espaço no ⤢ 1 focou. ⌘2 selecionou na Grade, e ⌘⌥1 focou a mesma conta. As WebViews e os marcadores ficaram intactos. |

### 6.4 Regressão das suítes #262 e #275

O [`validate_focus_grid_menubar.py`](../../app/scripts/validate_focus_grid_menubar.py) agora roda isolado, sem a cópia temporária descrita em 5.4:

- abre o app com Keychain e cofre de teste, `--skip-activation-for-testing` e o hub em `127.0.0.1:9`;
- conta com a tabela `catalog_snapshot`;
- exige `visibilityState=visible` na Grade quando a janela aparece na tela (`window_on_screen`, de `NSWindow.occlusionState`). Coberta por outra janela, a leitura vai para `grid_visibility_warnings_window_occluded`.

Resultado: **passou (exit 0)**. Isso inclui Foco ↔ Grade com as mesmas 4 WebViews, PIDs e estado em RAM, o botão Focar, ⌘1–⌘4, ⌘[ e ⌘], Tab e Shift-Tab, minimizado, sem janela, Sair e o reinício em Grade. Nesta execução, a janela do teste ficou coberta, e as 4 leituras da Grade foram registradas como aviso.

O `validate_sidebar_redesign.py` também passou (exit 0), com o mesmo `shortcut_label` por quadro no status.

### 6.5 Capturas

Capturas da janela real, em Dark Aqua:

- [4 quadros, expandida, 860 pt](2026-12-16-foco-grade-quadros/quatro-expandida-estreita.png), com o Trimps como grupo atual: as contas do Evolve ficam sem ⌘N;
- [4 quadros, compacta, 1240 pt](2026-12-16-foco-grade-quadros/quatro-compacta-larga.png);
- [4 quadros, oculta, 1240 pt](2026-12-16-foco-grade-quadros/quatro-oculta-larga.png);
- [2 quadros, expandida, 860 pt](2026-12-16-foco-grade-quadros/duas-expandida-estreita.png);
- [4 quadros com o Evolve como grupo atual](2026-12-16-foco-grade-quadros/quatro-grupo-atual-larga.png).
