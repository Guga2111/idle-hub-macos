# #273 — Aparência e estados dos componentes (Foco e Grade)

> **Atualização de 16/12/2026:** na janela principal, as cores, os raios e a tipografia passaram a vir do [design system em tokens](../2026-12-16-design-system/README.md) (`theme.rs`). Os estados, a estrutura e as regras de acessibilidade descritos aqui continuam valendo.

- **Data:** 15/12/2026
- **Tarefa Oriens:** #273 (Projeto 5 — Idle Hub para macOS, Objetivo 36 — direção visual nativa)
- **Base:** `87a6878` (`main`, mockups da #272). Os mockups de [`proposta/`](proposta/) foram renderizados de novo com os valores desta especificação.
- **Fonte dos valores:** [`tokens.json`](tokens.json) para a paleta sRGB e §§ 3–8 para fonte, geometria, símbolos e uso por controle. O [validador](ferramentas/validar_especificacao.py) confere a paleta com as tabelas geradas e as variáveis CSS, além dos monogramas dos cenários em JavaScript.
- **Quem consome:** #278 (implementação da barra lateral, Foco e Grade) e #279 (leitura de RAM).

Este documento transforma os mockups da #272 ([`README.md`](README.md)) em valores aplicáveis no AppKit: papéis de cor em claro e escuro, tipografia, espaçamentos, bordas, fundos, ícones, a matriz de estados de cada componente, os estados de sessão, os rótulos acessíveis e a especificação da barra lateral.

---

## 1. Como aplicar no AppKit

1. Centralize as cores e as medidas reutilizadas em um módulo de tema no AppKit. Resolva as cores sRGB pela aparência efetiva da view com `bestMatch(from: [.aqua, .darkAqua])`. Ao trocar a aparência, atualize também as cores convertidas em `CGColor` nas camadas.
2. Componha cada cor com alfa sobre a superfície indicada. Para estados combinados, desenhe a base, a seleção e depois a interação. Em conta selecionada, a placa prevalece no hover. O anel de foco fica acima das camadas de fundo.
3. Mantenha seleção, acionamento, teclado e papéis acessíveis nos controles AppKit. Nos componentes redesenhados, aplique os tokens às superfícies marcadas nas matrizes e um contorno de 2 pt em `accent` no foco de teclado. Nas molduras do sistema, como os semáforos e os menus abertos, vale a aparência nativa.
4. Reaplique as preferências de acessibilidade ao receber `accessibilityDisplayOptionsDidChangeNotification`:
   - *Aumentar contraste*: contorno de 1 pt em `icon-tertiary` na placa da conta e no grupo selecionado. Dobre o alfa de `separator`, `control-border` e `tile-border`.
   - *Reduzir movimento*: aplique as transições da barra lateral e das faixas de estado de imediato.
   - *Diferenciar sem cor*: mantenha as marcas de seleção e as formas de estado em todas as aparências.

---

## 2. Papéis de cor (claro e escuro)

`#rrggbb/a` = cor com alfa `a`; `{token}/a` = outro token com alfa `a`. A coluna **Consumidores** registra os controles que leem cada valor.

<!-- gerado:cores -->
| Token | Claro | Escuro | Consumidores |
| --- | --- | --- | --- |
| `window` | `#f6f6f7` | `#1c1c1f` | NSWindow.backgroundColor; estado vazio |
| `sidebar` | `#ececee` | `#232327` | fundo da sidebar expandida e do trilho |
| `toolbar` | `#f8f8f9` | `#26262a` | faixa da barra de ferramentas; base das faixas de estado |
| `plate` | `#ffffff` | `#36363c` | placa da conta selecionada (linha e trilho) |
| `control` | `#ffffff` | `#3a3a40` | botão com borda (Nova aba, Tentar agora, Abrir cofre); segmento ativo de Foco/Grade |
| `tile-header` | `#f1f1f3` | `#232327` | cabeçalho do quadro na Grade |
| `game-placeholder` | `#e3e4e8` | `#141416` | fundo atrás do WKWebView enquanto o jogo carrega |
| `separator` | `#000000/0.10` | `#ffffff/0.09` | linha sob a barra de ferramentas, topo do rodapé, sob o cabeçalho do quadro e da faixa |
| `sidebar-edge` | `#000000/0.09` | `#000000/0.60` | borda direita da sidebar e do trilho (0,5 pt) |
| `control-border` | `#000000/0.14` | `#ffffff/0.10` | contorno 0,5 pt de botão com borda e do segmento ativo |
| `tile-border` | `#000000/0.12` | `#ffffff/0.10` | contorno 1 pt do quadro não selecionado |
| `hover` | `#000000/0.05` | `#ffffff/0.06` | hover de linha, cabeçalho de grupo, conta do trilho, botão sem borda; fundo do seletor de conta |
| `pressed` | `#000000/0.10` | `#ffffff/0.12` | clique mantido em botão sem borda e linha |
| `group-selected` | `#000000/0.045` | `#ffffff/0.05` | cabeçalho do grupo selecionado; grupo selecionado no trilho |
| `seg-track` | `#000000/0.06` | `#ffffff/0.07` | trilho do segmented Foco/Grade |
| `keycap-fill` | `#000000/0.06` | `#ffffff/0.08` | fundo do rótulo ⌘N fora da seleção |
| `text` | `#1d1d1f` | `#ececee` | nome da conta e do grupo, título, rótulos de botão, texto das faixas |
| `text-secondary` | `#535358` | `#bbbbc1` | seção Jogos, contador n/4, 2ª linha do título e do rodapé, RAM, nome de conta encerrada, ícones da barra, segmento inativo |
| `keycap-text` | `#4f4f54` | `#c4c4ca` | texto do rótulo ⌘N fora da seleção |
| `icon-tertiary` | `#6a6a70` | `#96969e` | chevron do grupo, ponto de sessão encerrada/conectando, ícone do estado vazio, contorno da placa com Aumentar contraste |
| `text-disabled` | `#000000/0.25` | `#ffffff/0.25` | rótulo e ícone de controle desabilitado (mesmo alfa de disabledControlTextColor) |
| `accent` | `#0a6cff` | `#3b8cff` | anel de foco do teclado (2 pt), anel do quadro selecionado (2 pt), base de accent-soft |
| `accent-soft` | `{accent}/0.12` | `{accent}/0.18` | fundo do rótulo ⌘N da conta selecionada |
| `accent-text` | `#004cbd` | `#98c4ff` | texto do rótulo ⌘N da conta selecionada |
| `accent-fill` | `#0a6cff` | `#1f6fe5` | botão primário (Abrir jogo… no estado vazio) |
| `on-accent` | `#ffffff` | `#ffffff` | texto sobre accent-fill |
| `tile-header-selected` | `{accent}/0.10` | `{accent}/0.10` | véu sobre tile-header no quadro selecionado |
| `status-ok` | `#187e35` | `#30d158` | ponto de sessão ativa |
| `status-warn` | `#996500` | `#ffb340` | ponto de reconexão; base de tag-warn e banner-warn |
| `status-bad` | `#d12e24` | `#ff5a4f` | ponto de atenção; base de tag-bad e banner-bad; fundo do selo do Histórico |
| `status-warn-text` | `#714700` | `#ffc35c` | texto da etiqueta 2/3; contador 4/4 |
| `status-bad-text` | `#981e17` | `#ff9d94` | texto das etiquetas Login e Atenção |
| `tag-warn` | `{status-warn}/0.14` | `{status-warn}/0.14` | fundo da etiqueta 2/3 |
| `tag-bad` | `{status-bad}/0.14` | `{status-bad}/0.14` | fundo das etiquetas Login e Atenção |
| `banner-warn` | `{status-warn}/0.16` | `{status-warn}/0.16` | véu sobre toolbar na faixa Reconectando |
| `banner-bad` | `{status-bad}/0.14` | `{status-bad}/0.14` | véu sobre toolbar nas faixas de atenção |
| `badge-text` | `#ffffff` | `#1d1d1f` | número no selo do Histórico (fundo status-bad) |

Monogramas (texto `#ffffff`, índice = soma dos bytes UTF-8 do domínio mod 8):

| Índice | Nome | Cor | Contraste do texto branco |
| --- | --- | --- | --- |
| 0 | azul | `#2f63c8` | 5,62:1 |
| 1 | violeta | `#7650c0` | 5,71:1 |
| 2 | rosa | `#b5336a` | 5,76:1 |
| 3 | verde | `#2f7a34` | 5,31:1 |
| 4 | vermelho | `#bf3a2f` | 5,44:1 |
| 5 | ardósia | `#5a6476` | 5,97:1 |
| 6 | verde-água — trimps.github.io (Trimps) | `#1d7a6e` | 5,17:1 |
| 7 | âmbar — pmotschmann.github.io (Evolve) | `#a65f14` | 4,92:1 |
<!-- /gerado:cores -->

Valores que mudaram em relação aos mockups da #272, todos por contraste (antes → agora):

| Token | Claro | Escuro | Motivo |
| --- | --- | --- | --- |
| `text-secondary` | `#6c6c71` → `#535358` | `#a2a2a8` → `#bbbbc1` | 4,43:1 na barra lateral clara; 4,42:1 sob hover no escuro |
| `icon-tertiary` (antigo `--text-3`) | `#9a9aa0` → `#6a6a70` | `#6d6d74` → `#96969e` | 2,37:1; deixou de ser cor de **texto** (seção “Jogos”, RAM e conta encerrada passam a `text-secondary`) |
| `keycap-text` | `#55555a` → `#4f4f54` | `#b8b8be` → `#c4c4ca` | folga sob hover |
| `accent-text` (novo) | `#0a6cff` → `#004cbd` | `#3b8cff` → `#98c4ff` | ⌘N da seleção: 3,87:1 (claro) e 2,84:1 (escuro) |
| `accent-fill` (novo) | — | `#3b8cff` → `#1f6fe5` | branco sobre o botão primário: 3,29:1 no escuro |
| `status-ok` | `#26a645` → `#187e35` | — | ponto: 2,69:1 |
| `status-warn` | `#c98a00` → `#996500` | — | ponto: 2,50:1 |
| `status-bad` | `#e0352b` → `#d12e24` | — | folga |
| `status-warn-text` / `status-bad-text` (novos) | `#714700` / `#981e17` | `#ffc35c` / `#ff9d94` | etiquetas `2/3` e `Login`: 2,21:1 e 3,12:1 no claro |
| ponto “encerrada” | `#a3a3a8` → `icon-tertiary` | `#6d6d74` → `icon-tertiary` | 2,13:1 |
| selo do Histórico | fundo âmbar + `#1d1d1f` → `status-bad` + `badge-text` | idem | selo = sessões pedindo atenção, mesmo papel do vermelho |
| monogramas | `#c47f2c`, `#2a9486` → paleta de 8 cores | idem | branco sobre o monograma: 3,27:1 e 3,70:1 |

---

## 3. Tipografia

Fonte do sistema (SF Pro) via `NSFont.systemFont(ofSize:weight:)`. Os números que mudam ao vivo (contador, ⌘N, RAM, tempo e tentativa) usam `NSFont.monospacedDigitSystemFont(ofSize:weight:)` para não tremer. Altura de linha padrão do AppKit; o texto de uma linha centraliza verticalmente na altura do contêiner.

| Papel | Tamanho / peso | Cor | Controles |
| --- | --- | --- | --- |
| Nome da conta | 13 regular · 13 semibold na seleção | `text` · `text-secondary` se encerrada | linha da conta |
| Nome do jogo | 13 semibold | `text` | cabeçalho do grupo |
| Título da janela (linha 1) | 13 semibold | `text` | barra de ferramentas, seletor de conta |
| Título da janela (linha 2) | 11 regular | `text-secondary` | barra de ferramentas |
| Seção “Jogos” e total | 11 semibold · total 11 medium tabular | `text-secondary` | cabeçalho da lista |
| Contador `n/4` | 11 regular tabular | `text-secondary` · `status-warn-text` em 4/4 | cabeçalho do grupo |
| Etiqueta de estado | 10,5 semibold | `status-warn-text` / `status-bad-text` | linha da conta |
| Rótulo ⌘N | 11 medium tabular | `keycap-text` · `accent-text` na seleção | linha, quadro, seletor |
| Monograma | 9,5 bold (18 pt) · 10,5 bold no trilho (26 pt) | `#ffffff` | cabeçalho do grupo, trilho |
| Número no trilho | 12 semibold | `text-secondary` · `text` na seleção | conta no trilho |
| Rodapé, linha 1 | 12 semibold | `text` | rodapé da barra lateral |
| Rodapé, linha 2 | 11 regular tabular | `text-secondary` | rodapé (estado · RAM · tempo) |
| Segmentos Foco/Grade | 12 medium | `text-secondary` · `text` no ativo | `NSSegmentedControl` |
| Faixa de estado e botões dela | 12 regular · botão 12 medium | `text` | faixa sobre o jogo e no quadro |
| Cabeçalho do quadro | 12 medium · 12 semibold na seleção · RAM 11 tabular | `text` · RAM `text-secondary` | Grade |
| Selo do Histórico | 9,5 bold | `badge-text` | botão Histórico |
| Estado vazio | título 17 semibold · texto 13 · botões 13 | `text` · `text-secondary` | estado vazio |

---

## 4. Espaçamentos, bordas e fundos

Medidas em pt; grade de 2 e 4 pt. Cada linha cita o token de fundo e de borda.

| Elemento | Medidas | Fundo / borda |
| --- | --- | --- |
| Janela | mínimo 860 × 540 | `window` |
| Barra de ferramentas | 52 de altura; padding 0 12 0 16; espaço entre itens 8; separador vertical 0,5 × 20 | `toolbar`; linha inferior 0,5 `separator` |
| Botão sem borda da barra | 28 × 28, raio 7, ícone 16 | sem fundo · `hover` · `pressed` · `pressed` e marca quando o painel está aberto |
| Botão com borda (Nova aba) | 28 × 28, raio 7 | `control` + contorno 0,5 `control-border` |
| Segmented Foco/Grade | altura 28, raio do trilho 8, padding 2, intervalo 2; segmentos com raio 6 e recuo horizontal 10. Abaixo de 720 pt disponíveis após a sidebar, use só ícones e recuo 8 | trilho `seg-track`; ativo `control` + 0,5 `control-border` e marca |
| Seletor de conta (barra oculta) | padding 3 8 3 6, raio 7 | `hover` |
| Barra lateral | ver seção 8 | `sidebar`; borda direita 0,5 `sidebar-edge` |
| Placa da seleção | raio 6 (linha) / 8 (trilho); sombra 0 1 3 a 12% (claro) e 0 1 2 a 50% (escuro) | `plate` |
| Etiqueta de estado | padding 1 × 5, raio 4 | `tag-warn` / `tag-bad` |
| Rótulo ⌘N | 26 × 18, raio 4 | `keycap-fill` · `accent-soft` na seleção |
| Faixa de estado (Foco) | 30 de altura, sobre o topo do jogo; padding 0 8 0 12; espaço 8; botão 22 de altura, raio 6, padding 0 10 | `toolbar` + `banner-warn` / `banner-bad`; linha inferior 0,5 `separator` |
| Faixa no quadro | 26 de altura, texto de uma linha; prioridade horizontal para o botão | igual à faixa do Foco |
| Grade | padding 8, espaço 8 (= `GRID_PADDING`, `GRID_GAP`) | `window` |
| Quadro | raio 10; contorno 1 (`GRID_TILE_BORDER_INSET`) | `tile-border` · anel 2 `accent` na seleção, por fora do quadro contra `window` |
| Cabeçalho do quadro | 28 (= `GRID_TILE_HEADER_HEIGHT`); padding 0 4 0 10; espaço 6; ⤢ 22 × 22 | `tile-header` · + `tile-header-selected`; linha inferior 0,5 `separator` |
| Área do jogo | todo o espaço restante, sem moldura em Foco | `game-placeholder` até o WKWebView pintar |
| Estado vazio | caixa de até 360; ícone 44; botões 28 de altura, padding 0 14 | `window`; primário `accent-fill` |
| Marca de seleção | 8 × 8. Absoluta no recuo de linha e no canto dos grupos, contas do trilho e botões de painel. Reserve a largura no segmento e no quadro | `accent-text` |
| Anel de foco | 2, por dentro em linhas e cabeçalhos e no perímetro dos demais controles, com espaço reservado no layout | `accent` |

---

## 5. Ícones

SF Symbols via `NSImage(systemSymbolName:accessibilityDescription:)` com `NSImage.SymbolConfiguration(pointSize:weight:)`. A cor vem de `contentTintColor` com o token da coluna. O [script de verificação](ferramentas/verificar_simbolos.swift) resolve os nomes no macOS local. A lista é para o app com `LSMinimumSystemVersion` 14.0, cuja verificação em execução fica para #278.

| Uso | Símbolo | Tamanho / peso | Cor |
| --- | --- | --- | --- |
| Mostrar/ocultar barra lateral | `sf:sidebar.left` | 16 regular | `text-secondary` |
| Compactar (rodapé) / expandir (trilho) | `sf:sidebar.squares.left` | 16 regular | `text-secondary` |
| Segmento Foco | `sf:rectangle` | 14 regular | cor do segmento |
| Segmento Grade | `sf:square.grid.2x2` | 14 regular | cor do segmento |
| Catálogo | `sf:books.vertical` | 16 regular | `text-secondary` |
| Histórico | `sf:clock.arrow.circlepath` | 16 regular | `text-secondary` |
| Lives | `sf:dot.radiowaves.left.and.right` | 16 regular | `text-secondary` |
| Nova aba / + do grupo / + do trilho | `sf:plus` | 16 · 12 no grupo, medium | `text` (Nova aba) · `text-secondary` |
| Encerrar sessão (×) | `sf:xmark` | 9 semibold | `text-secondary` |
| Disclosure do grupo | `sf:chevron.down` / `sf:chevron.right` | 9 semibold | `icon-tertiary` |
| Seletor de conta (⌄) | `sf:chevron.down` | 9 semibold | `text-secondary` |
| Abrir cofre | `sf:key` | 12 regular | `text` |
| Tentar agora / Tentar de novo | `sf:arrow.clockwise` | 12 regular (opcional, ao lado do rótulo) | `text` |
| Focar quadro (⤢) | `sf:arrow.up.left.and.arrow.down.right` | 13 regular | `text-secondary` |
| Estado vazio | `sf:rectangle.grid.2x2` | 44 light | `icon-tertiary` |
| Estado nos menus (seletor de conta, menu da barra de menus) | `sf:circle.fill` · `sf:diamond.fill` · `sf:circle.inset.filled` · `sf:triangle.fill` · `sf:circle` | 8 | token do estado, com o nome do estado também no título do item |
| Marca de seleção | `sf:checkmark` | 8 semibold | `accent-text` |

Desenhe os indicadores da lista, do trilho, do seletor e do quadro com `NSBezierPath`. Use caixa de 8 × 8 pt, ou 7 × 7 no canto inferior direito do trilho. O anel tem traço de 1,5 pt, com disco de 3,2 pt no centro da variante de reconexão. Desenhe o losango com vértices nos centros dos lados da caixa e o triângulo com a ponta para cima. Use raio 5 com o monograma de 18 pt e raio 7 com o de 26 pt.

---

## 6. Matriz de estados dos componentes

Referência visual: [`proposta/c1-estados-componentes-claro.png`](proposta/c1-estados-componentes-claro.png) e [`proposta/c2-estados-componentes-escuro.png`](proposta/c2-estados-componentes-escuro.png), renderizadas a partir de `fonte/mockup.html#s=estados` com estes tokens.

**Regras gerais**

- **Hover:** `NSTrackingArea` com `.mouseEnteredAndExited | .activeInKeyWindow | .inVisibleRect`, ativo na janela chave e suspenso durante arraste. A conta selecionada conserva a placa.
- **Pressionado:** substitua `hover` por `pressed` enquanto o botão do mouse estiver abaixado dentro do alvo. No cabeçalho selecionado, componha o véu de interação sobre a seleção. A conta selecionada mantém a placa, com realce de interação no × quando ele for o alvo. Dispare o comando ao soltar dentro do alvo.
- **Foco do teclado:** quem o tem é a lista (`NSOutlineView`), o trilho e os controles nativos. Nos controles próprios, o anel é de 2 pt em `accent` por dentro de linhas e cabeçalhos. Aplique o mesmo contorno ao redor dos alvos do trilho e dos controles AppKit redesenhados quando o acesso por teclado os focar. Na lista, o anel aparece na linha corrente quando a lista é o first responder e a janela é a principal (`NSTableRowView.isEmphasized`). As setas movem a seleção, Espaço/Enter ativam e ← → recolhem ou expandem o grupo.
- **Desabilitado:** rótulo e ícone em `text-disabled`; fundo e borda iguais ao normal; sem hover; fora do ciclo de Tab (comportamento padrão de `isEnabled = false`). O motivo vai em `toolTip`. O VoiceOver lê “esmaecido” sozinho.
- **Seleção sempre tem um sinal além da cor**, descrito na coluna **Sinal textual/ícone**.

| Componente (AppKit) | Normal | Hover | Pressionado | Selecionado | Foco | Desabilitado / limite | Sinal textual/ícone da seleção |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Linha da conta (linha de `NSOutlineView`, `NSTableRowView` próprio) | fundo transparente; nome `text` 13; ⌘N `keycap-fill`/`keycap-text` só no grupo selecionado; × oculto (espaço reservado) | véu `hover`; × aparece | véu `pressed` | placa `plate` + sombra + ✓; nome semibold; ⌘N `accent-soft`/`accent-text`; × visível | placa + anel 2 `accent` por dentro | não se aplica: encerrada é estado de sessão (seção 7) | ✓ no recuo esquerdo e nome no título/rodapé; `isAccessibilitySelected` |
| Cabeçalho do grupo (linha de nível 0) | transparente; `+` oculto | `hover`; `+` aparece (se < 4/4) | `pressed` | `group-selected` + ✓; ⌘1–⌘4 aparecem nas contas dele | anel 2 `accent` por dentro | 4/4: `+` some, contador em `status-warn-text`, item de menu “Adicionar conta” desabilitado com o motivo “Limite de 4 contas por jogo” | ✓ no canto superior esquerdo; rótulos ⌘N só neste grupo |
| Conta no trilho (`NSButton` próprio, 30 × 30) | número `text-secondary` + ponto | `hover` | `pressed` | `plate` + sombra + ✓, número `text` | `plate` + anel 2 `accent` por fora | — | ✓ no canto superior esquerdo; dica com nome, atalho e estado |
| Grupo no trilho (40 de largura) | transparente | `hover` | `pressed` | `group-selected` + ✓ | anel 2 `accent` por fora | 4/4: contador em `status-warn-text` | ✓ no canto superior esquerdo e dica com o nome do jogo |
| Botão sem borda da barra (`NSButton`, `.pushOnPushOff` nos painéis) | ícone `text-secondary` | `hover` | `pressed` | painel aberto: `pressed` + ícone `text` + ✓ | contorno de foco | ícone `text-disabled` | ✓ no canto inferior esquerdo e valor acessível “aberto” |
| × e + (`NSButton` sem borda dentro da linha) | `text-secondary`, oculto fora do hover/seleção | `hover` no alvo | `pressed` | — | não são paradas de Tab: o mesmo comando está em ações acessíveis da linha e nos atalhos | `+` some em 4/4 | — |
| Botão com borda (Nova aba, Tentar agora, Abrir cofre) | `control` + 0,5 `control-border`, texto `text` | sem mudança (nativo) | escurecido pelo sistema | — | contorno de foco | `text-disabled`; “Tentar agora” vira “Conectando…” desabilitado durante a tentativa | — |
| Segmented Foco/Grade (`NSSegmentedControl`, seleção única) | trilho `seg-track`; segmento ativo `control` | `hover` no segmento inativo | `pressed` | segmento ativo com ✓ | contorno de foco | `text-disabled` no segmento (nenhum caso hoje; o valor fica definido) | ✓ ao lado do rótulo ou ícone; com só ícones, `setToolTip(_:forSegment:)` e descrição acessível |
| Seletor de conta (`NSPopUpButton`, barra oculta) | fundo `hover`, ponto + nome + ⌘N `accent-text` sobre `accent-soft` + ⌄ | `pressed` | menu aberto | — | contorno de foco | — | nome da conta é o próprio rótulo |
| Quadro da Grade (view próprio) | contorno 1 `tile-border`; cabeçalho `tile-header` | `hover` no cabeçalho | `pressed` no cabeçalho | anel 2 `accent`; cabeçalho + `tile-header-selected` e ✓; nome semibold; ⌘N `accent-text` | o quadro não recebe foco: o teclado vai para o jogo (WKWebView) ou para o ⤢ | — | ✓ no cabeçalho; ⌘N igual ao da lista quando pertence ao grupo selecionado |
| Faixa de estado | ver seção 7 | — | — | — | botões nativos com contorno de foco | botão durante a tentativa: desabilitado | texto da faixa |

---

## 7. Estados da sessão

Mapeia `SessionHealthState` (`app/src/model.rs`) para cada superfície. Use as cinco formas abaixo em todas as superfícies com indicador. As variantes de atenção compartilham o triângulo e se distinguem pelo texto, inclusive na dica do trilho e no menu.

| `SessionHealthState` | Ponto (forma · token) | Etiqueta na linha | Nome | Trilho | Cabeçalho do quadro | Faixa sobre o jogo | Valor acessível | Anúncio VoiceOver |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `Active` | círculo cheio · `status-ok` | — | `text` | círculo cheio | ponto + RAM | — | “ativa” | — |
| `Connecting` | losango · `icon-tertiary` | — | `text` | idem | ponto; RAM “—” | — | “conectando” | — |
| `Reconnecting { attempt, max_attempts }` | anel com centro · `status-warn` | `attempt/max` (`status-warn-text` sobre `tag-warn`) | `text` | idem | ponto + faixa 26 “Reconectando — n de m” + **Tentar agora**; RAM “—” | `banner-warn`: “Reconectando {conta} — tentativa n de m em s s” + **Tentar agora** | “reconectando, tentativa n de m” | prioridade média, uma vez ao entrar no estado (não a cada contagem) |
| `AttentionRequired { LoginRequired }` | triângulo · `status-bad` | `Login` (`status-bad-text` sobre `tag-bad`) | `text` | idem | faixa “Precisa de login” + **Abrir cofre** | `banner-bad`: “{conta} precisa entrar de novo” + **Abrir cofre** | “precisa de login” | prioridade alta |
| `AttentionRequired { ReconnectExhausted }` | triângulo · `status-bad` | `Atenção` (`status-bad-text` sobre `tag-bad`) | `text` | idem | faixa “Falha na reconexão” + **Tentar de novo** | `banner-bad`: “{conta} não reconectou após n tentativas” + **Tentar de novo** | “atenção: não reconectou após n tentativas” | prioridade alta |
| `Closed` | anel vazado · `icon-tertiary` | — | `text-secondary` | anel vazado | — (fora da Grade) | — | “encerrada” | — |

- **Abrir cofre** mantém o limite da #272: só abre o cofre já salvo da conta (`OpenLoginPanel`). Revelar ou copiar a senha exige autenticação local, e o login no jogo continua manual.
- O selo do Histórico conta as sessões em `AttentionRequired`. Valor acessível: “n sessões pedindo atenção”.
- O anúncio usa `NSAccessibility.post(element: window, notification: .announcementRequested, userInfo: [.announcement: texto da faixa, .priority: …])`.
- O rodapé da barra lateral repete o estado em texto: “Ativa · RAM 212 MB · 2 h 13 min”, ou “Reconectando · RAM — · 2/3”.
- Ao focar o seletor ou uma conta do trilho, exponha nome completo e estado também na dica por teclado. O menu de contas apresenta o estado por escrito.

---

## 8. Barra lateral

### 8.1 Estados e larguras

| Estado | Largura | Limite / regra | Entra e sai por |
| --- | --- | --- | --- |
| Expandida | **244** com janela ≥ 1000; **220** com janela < 1000 | Larguras fixas por faixa, recalculadas em `windowDidResize`. Na largura mínima de 860 pt sobram 640 pt para o conteúdo. | padrão; `⌥⌘S` ou o botão do rodapé compactam |
| Compacta (trilho) | **56** | fixa em qualquer janela | `⌥⌘S` ou o botão no pé do trilho expandem |
| Recolhida (oculta) | **0** | o título da barra de ferramentas vira o seletor de conta quando há sessão | `⌃⌘S` ou o botão da barra alternam com o último estado visível |

A transição dura 0,2 s (`NSAnimationContext`, ease-in-out) e é instantânea com *Reduzir movimento*. O estado fica salvo em `app_state` junto do `view_mode`. O botão da barra lateral fica sempre em x 86, 28 × 28, nos três estados. Não há revelar pela borda: em Foco, a borda esquerda pertence ao jogo.

### 8.2 Topo, seção e rodapé

| Faixa | Medidas |
| --- | --- |
| Topo (sob a barra de ferramentas unificada) | 52; semáforos em x 20, y 20; botão da barra em x 86, y 12 |
| Seção “Jogos” | 26 de altura, margem superior 4, padding horizontal 16; total “n ativas” alinhado à direita |
| Lista | padding horizontal 8 (linha útil de 228 ou 204 pt). A lista expandida e a coluna de grupos no trilho rolam de forma independente, com `autohidesScrollers` e barra sobreposta. Topo, rodapé e controles do pé do trilho ficam fixos |
| Rodapé | 52; padding 0 8 0 16; espaço 8; duas linhas (12 semibold e 11) + botão 28 × 28 à direita; linha superior 0,5 `separator` |

### 8.3 Cabeçalho do grupo e linha da conta

| Peça | Medidas (pt) |
| --- | --- |
| Cabeçalho do grupo | altura 30, margem superior 6 (linha de 36 no outline com o desenho nos 30 de baixo), raio 6, padding 0 6 0 4, espaço 6 |
| └ itens, da esquerda para a direita | chevron 12 · monograma 18 · **nome (flexível)** · contador `n/4` (~22) · `+` 20 |
| Linha da conta | altura 28, margem superior 2 (linha de 30 no outline), raio 6, padding 0 4 0 26, espaço 6 |
| └ itens | ponto 8 em x 11, y 10 · **nome (flexível)** · etiqueta (opcional) · ⌘N 26 × 18 (só no grupo selecionado) · × 18 |
| Trilho | coluna de 56 com recuo superior de 8; grupo com 40 de largura, raio 10, padding vertical 6, espaço 4, margem inferior 6; monograma 26; contador 9,5; conta 30 × 30 (raio 8); separador 24 × 0,5; `+` e expandir 28 × 28 no pé, espaço 6 entre os botões, padding inferior 10 |

### 8.4 Área clicável

A área clicável é maior que o desenho onde o desenho é pequeno. Nenhuma fica abaixo de 20 × 20 pt (mínimo adotado nesta especificação), e nenhuma se sobrepõe a outra.

| Controle | Desenho | Alvo | Ação |
| --- | --- | --- | --- |
| Linha da conta | 28 × (largura − 16) | a linha inteira menos o alvo do × | seleciona e foca a conta |
| × | ícone 9 em 18 × 18 | **22 × 28**: 2 a mais de cada lado, ocupando os espaços vizinhos, e a altura inteira da linha | encerra a sessão (`⌘⇧W`) |
| Cabeçalho do grupo | 30 × (largura − 16) | o cabeçalho inteiro, menos chevron e `+` | seleciona o jogo |
| Chevron | 12 | **22 × 30** (do início da linha até o monograma) | recolhe ou expande as contas |
| `+` do grupo | 20 × 20 | **24 × 30** | nova conta neste jogo |
| Conta no trilho | 30 × 30 | **40 × 34** (largura do grupo; metade do espaço acima e abaixo) | seleciona e foca |
| Grupo no trilho (monograma) | 26 × 26 | 40 × 32 | seleciona o jogo |
| `+` / expandir no trilho, botão do rodapé, botões da barra | 28 × 28 | 28 × 28 | ver seção 4.5 da #272 |
| ⤢ no quadro | 22 × 22 | 28 × 28 (altura do cabeçalho) | foca o quadro |

O rótulo ⌘N e a etiqueta de estado **não** são clicáveis: o clique neles seleciona a linha.

### 8.5 Destaque do grupo selecionado

- O fundo `group-selected` (raio 6) fica **só no cabeçalho** do grupo, e no trilho no bloco de 40 pt do grupo. As linhas das contas não ganham fundo.
- Mostre ✓ no canto superior esquerdo do grupo selecionado, mesmo recolhido ou vazio. Mostre os rótulos ⌘1–⌘4 somente nas contas do grupo selecionado e o nome do jogo na segunda linha do título. Com *Aumentar contraste*, o cabeçalho ganha contorno de 1 pt em `icon-tertiary`.
- Selecionar uma conta seleciona o grupo dela. Clicar no cabeçalho seleciona o grupo sem trocar a conta em foco, a menos que a conta em foco seja de outro jogo: nesse caso foca a primeira conta ativa do grupo.

### 8.6 Truncamento de nomes longos

- Todo nome (conta, jogo, título, rodapé, cabeçalho do quadro) é `NSTextField` de uma linha, com `lineBreakMode = .byTruncatingTail`, `usesSingleLineMode = true` e `allowsDefaultTighteningForTruncation = false`. O nome completo vai em `toolTip` e no rótulo acessível.
- Prioridade de compressão horizontal: nome **250**; contador, ⌘N, etiqueta, ×, `+` e botões **1000**. O nome tem *hugging* 1 e é o único elemento que encolhe.
- O espaço do × e do `+` fica **reservado** mesmo quando ocultos (`alphaValue = 0`), então o nome não muda de largura no hover.
- Largura que sobra para o nome, calculada com as medidas acima:

| Barra | Linha selecionada sem etiqueta | Com `Login` (~37) | Com `Atenção` (~48) | Grupo (nome do jogo) |
| --- | --- | --- | --- | --- |
| 244 | 142 | 99 | 88 | 122 |
| 220 | 118 | 75 | 64 | 98 |

- Se uma tradução futura deixar o nome com menos de **60 pt**, a etiqueta esconde o texto e o estado fica no ponto e no valor acessível. Isso nunca empurra o ⌘N nem o ×. Com os textos atuais, o caso não ocorre.
- O título da barra de ferramentas trunca a 2ª linha (“jogo · domínio”) antes da 1ª.

### 8.7 Atalhos e leitura de memória sem empurrar as ações

- **⌘N** fica sempre logo antes do espaço do ×, à direita da etiqueta, e só no grupo selecionado. Nos outros grupos o espaço dele não é reservado, e o nome usa essa largura.
- **Leitura de RAM**
  1. na 2ª linha do rodapé, na ordem estado · RAM · tempo. Trunque o nome da primeira linha, descarte o tempo ao faltar espaço na segunda e reserve a largura da leitura de RAM. Se necessário, encurte o texto do estado preservando seu significado. O botão de compactar fica fixo à direita, com 28 × 28 pt;
  2. na dica nativa da conta no trilho (“Farm 2 · ⌘2 — Ativa · RAM 212 MB”);
  3. no cabeçalho do quadro, só quando o quadro tem ≥ 300 pt de largura. Abaixo de 300 pt, o cabeçalho omite a RAM e mantém o indicador, a marca de seleção, o atalho quando aplicável e o controle de foco. Mostre RAM — se a leitura ainda estiver indisponível.
- **Ações essenciais com lugar fixo:** × (encerrar), `+` (nova conta), o botão de compactar no rodapé e o botão da barra em x 86. Nenhuma depende da largura do nome, e no trilho, use o menu da conta para encerrar a sessão e o botão fixo para criar uma aba. Preserve os atalhos nos três modos.

---

## 9. Contraste

Fórmula da WCAG 2.x (luminância relativa em sRGB). Os véus translúcidos são compostos sobre a pilha de fundo indicada. Mínimos: **4,5:1** para texto e ícones com função de texto (todos aqui têm menos de 18 pt) e **3:1** para elementos gráficos que carregam estado (pontos, anel de foco, anel do quadro, contornos). A tabela é gerada; a verificação está na seção 11.

### 9.1 Pares exigidos

<!-- gerado:contraste -->
| Frente | Fundo (camadas) | Mínimo | Claro | Escuro | Uso |
| --- | --- | --- | --- | --- | --- |
| `text` | `window` | 4,5:1 | 15,58 | 14,41 | texto principal |
| `text` | `sidebar` | 4,5:1 | 14,26 | 13,27 | texto principal |
| `text` | `sidebar` + `hover` | 4,5:1 | 12,79 | 11,11 | texto principal |
| `text` | `sidebar` + `pressed` | 4,5:1 | 11,41 | 9,11 | texto principal |
| `text` | `sidebar` + `group-selected` + `hover` | 4,5:1 | 11,61 | 9,52 | texto principal |
| `text` | `toolbar` | 4,5:1 | 15,86 | 12,78 | texto principal |
| `text` | `plate` | 4,5:1 | 16,83 | 10,17 | texto principal |
| `text` | `control` | 4,5:1 | 16,83 | 9,57 | texto principal |
| `text` | `tile-header` | 4,5:1 | 14,92 | 13,27 | texto principal |
| `text` | `tile-header` + `tile-header-selected` | 4,5:1 | 13,10 | 11,64 | texto principal |
| `text` | `toolbar` + `banner-warn` | 4,5:1 | 12,90 | 9,00 | texto principal |
| `text` | `toolbar` + `banner-bad` | 4,5:1 | 12,84 | 10,66 | texto principal |
| `text` | `tile-header` + `pressed` | 4,5:1 | 11,93 | 9,11 | texto principal |
| `text` | `tile-header` + `tile-header-selected` + `pressed` | 4,5:1 | 10,50 | 7,97 | texto principal |
| `text-secondary` | `window` | 4,5:1 | 7,08 | 8,90 | texto e ícones secundários |
| `text-secondary` | `sidebar` | 4,5:1 | 6,48 | 8,20 | texto e ícones secundários |
| `text-secondary` | `sidebar` + `hover` | 4,5:1 | 5,81 | 6,86 | texto e ícones secundários |
| `text-secondary` | `sidebar` + `pressed` | 4,5:1 | 5,19 | 5,63 | texto e ícones secundários |
| `text-secondary` | `sidebar` + `group-selected` + `hover` | 4,5:1 | 5,27 | 5,88 | texto e ícones secundários |
| `text-secondary` | `toolbar` | 4,5:1 | 7,21 | 7,89 | texto e ícones secundários |
| `text-secondary` | `toolbar` + `hover` | 4,5:1 | 6,45 | 6,58 | texto e ícones secundários |
| `text-secondary` | `toolbar` + `seg-track` | 4,5:1 | 6,31 | 6,38 | texto e ícones secundários |
| `text-secondary` | `plate` | 4,5:1 | 7,65 | 6,28 | texto e ícones secundários |
| `text-secondary` | `tile-header` | 4,5:1 | 6,78 | 8,20 | texto e ícones secundários |
| `text-secondary` | `tile-header` + `tile-header-selected` | 4,5:1 | 5,95 | 7,19 | texto e ícones secundários |
| `text-secondary` | `toolbar` + `pressed` | 4,5:1 | 5,75 | 5,40 | texto e ícones secundários |
| `text-secondary` | `sidebar` + `group-selected` + `pressed` | 4,5:1 | 4,71 | 4,84 | texto e ícones secundários |
| `text-secondary` | `tile-header` + `pressed` | 4,5:1 | 5,42 | 5,63 | texto e ícones secundários |
| `text-secondary` | `tile-header` + `tile-header-selected` + `pressed` | 4,5:1 | 4,77 | 4,92 | texto e ícones secundários |
| `keycap-text` | `sidebar` + `keycap-fill` | 4,5:1 | 6,05 | 7,08 | rótulo ⌘N |
| `keycap-text` | `sidebar` + `hover` + `keycap-fill` | 4,5:1 | 5,43 | 5,88 | rótulo ⌘N |
| `keycap-text` | `sidebar` + `pressed` + `keycap-fill` | 4,5:1 | 4,86 | 4,86 | rótulo ⌘N |
| `keycap-text` | `tile-header` + `keycap-fill` | 4,5:1 | 6,33 | 7,08 | rótulo ⌘N |
| `keycap-text` | `window` + `keycap-fill` | 4,5:1 | 6,60 | 7,78 | rótulo ⌘N |
| `keycap-text` | `tile-header` + `pressed` + `keycap-fill` | 4,5:1 | 5,07 | 4,86 | rótulo ⌘N |
| `accent-text` | `plate` + `accent-soft` | 4,5:1 | 6,44 | 5,33 | ⌘N da seleção e marca de seleção |
| `accent-text` | `tile-header` + `tile-header-selected` + `accent-soft` | 4,5:1 | 5,11 | 5,95 | ⌘N da seleção e marca de seleção |
| `accent-text` | `toolbar` + `hover` + `accent-soft` | 4,5:1 | 5,49 | 5,55 | ⌘N da seleção e marca de seleção |
| `accent-text` | `plate` | 4,5:1 | 7,59 | 6,67 | ⌘N da seleção e marca de seleção |
| `accent-text` | `sidebar` + `group-selected` | 4,5:1 | 5,83 | 7,52 | ⌘N da seleção e marca de seleção |
| `accent-text` | `sidebar` + `group-selected` + `hover` | 4,5:1 | 5,23 | 6,25 | ⌘N da seleção e marca de seleção |
| `accent-text` | `control` | 4,5:1 | 7,59 | 6,28 | ⌘N da seleção e marca de seleção |
| `accent-text` | `toolbar` + `pressed` | 4,5:1 | 5,71 | 5,74 | ⌘N da seleção e marca de seleção |
| `accent-text` | `tile-header` + `tile-header-selected` | 4,5:1 | 5,91 | 7,63 | ⌘N da seleção e marca de seleção |
| `accent-text` | `tile-header` + `tile-header-selected` + `pressed` | 4,5:1 | 4,73 | 5,22 | ⌘N da seleção e marca de seleção |
| `accent-text` | `toolbar` + `pressed` + `accent-soft` | 4,5:1 | 4,94 | 4,70 | ⌘N da seleção e marca de seleção |
| `status-warn-text` | `sidebar` + `tag-warn` | 4,5:1 | 5,76 | 7,28 | etiqueta 2/3 e contador 4/4 |
| `status-warn-text` | `sidebar` + `hover` + `tag-warn` | 4,5:1 | 5,21 | 6,11 | etiqueta 2/3 e contador 4/4 |
| `status-warn-text` | `plate` + `tag-warn` | 4,5:1 | 6,71 | 5,65 | etiqueta 2/3 e contador 4/4 |
| `status-warn-text` | `sidebar` + `group-selected` | 4,5:1 | 6,20 | 8,51 | etiqueta 2/3 e contador 4/4 |
| `status-warn-text` | `sidebar` + `group-selected` + `hover` | 4,5:1 | 5,56 | 7,07 | etiqueta 2/3 e contador 4/4 |
| `status-warn-text` | `sidebar` + `pressed` + `tag-warn` | 4,5:1 | 4,70 | 5,12 | etiqueta 2/3 e contador 4/4 |
| `status-warn-text` | `sidebar` + `group-selected` + `pressed` | 4,5:1 | 4,97 | 5,82 | etiqueta 2/3 e contador 4/4 |
| `status-bad-text` | `sidebar` + `tag-bad` | 4,5:1 | 5,73 | 6,53 | etiquetas Login e Atenção |
| `status-bad-text` | `sidebar` + `hover` + `tag-bad` | 4,5:1 | 5,18 | 5,52 | etiquetas Login e Atenção |
| `status-bad-text` | `plate` + `tag-bad` | 4,5:1 | 6,69 | 5,10 | etiquetas Login e Atenção |
| `status-bad-text` | `sidebar` + `pressed` + `tag-bad` | 4,5:1 | 4,67 | 4,63 | etiquetas Login e Atenção |
| `on-accent` | `accent-fill` | 4,5:1 | 4,56 | 4,70 | botão primário |
| `badge-text` | `status-bad` | 4,5:1 | 5,09 | 5,47 | selo do Histórico |
| `status-ok` | `sidebar` | 3,0:1 | 4,37 | 7,74 | ponto ativa |
| `status-ok` | `sidebar` + `hover` | 3,0:1 | 3,92 | 6,48 | ponto ativa |
| `status-ok` | `plate` | 3,0:1 | 5,15 | 5,94 | ponto ativa |
| `status-ok` | `tile-header` | 3,0:1 | 4,57 | 7,74 | ponto ativa |
| `status-ok` | `tile-header` + `tile-header-selected` | 3,0:1 | 4,01 | 6,79 | ponto ativa |
| `status-ok` | `toolbar` + `hover` | 3,0:1 | 4,35 | 6,22 | ponto ativa |
| `status-ok` | `sidebar` + `pressed` | 3,0:1 | 3,50 | 5,32 | ponto ativa |
| `status-ok` | `sidebar` + `group-selected` + `pressed` | 3,0:1 | 3,18 | 4,57 | ponto ativa |
| `status-ok` | `tile-header` + `tile-header-selected` + `pressed` | 3,0:1 | 3,22 | 4,65 | ponto ativa |
| `status-ok` | `toolbar` + `pressed` | 3,0:1 | 3,88 | 5,10 | ponto ativa |
| `status-warn` | `sidebar` | 3,0:1 | 4,22 | 8,78 | ponto reconectando |
| `status-warn` | `sidebar` + `hover` | 3,0:1 | 3,79 | 7,35 | ponto reconectando |
| `status-warn` | `plate` | 3,0:1 | 4,98 | 6,73 | ponto reconectando |
| `status-warn` | `tile-header` | 3,0:1 | 4,42 | 8,78 | ponto reconectando |
| `status-warn` | `tile-header` + `tile-header-selected` | 3,0:1 | 3,88 | 7,70 | ponto reconectando |
| `status-warn` | `toolbar` + `hover` | 3,0:1 | 4,20 | 7,05 | ponto reconectando |
| `status-warn` | `sidebar` + `pressed` | 3,0:1 | 3,38 | 6,03 | ponto reconectando |
| `status-warn` | `sidebar` + `group-selected` + `pressed` | 3,0:1 | 3,07 | 5,18 | ponto reconectando |
| `status-warn` | `tile-header` + `tile-header-selected` + `pressed` | 3,0:1 | 3,11 | 5,27 | ponto reconectando |
| `status-warn` | `toolbar` + `pressed` | 3,0:1 | 3,75 | 5,79 | ponto reconectando |
| `status-warn` | `toolbar` + `banner-warn` | 3,0:1 | 3,82 | 5,95 | ponto reconectando |
| `status-bad` | `sidebar` | 3,0:1 | 4,31 | 5,09 | ponto atenção |
| `status-bad` | `sidebar` + `hover` | 3,0:1 | 3,87 | 4,26 | ponto atenção |
| `status-bad` | `plate` | 3,0:1 | 5,09 | 3,90 | ponto atenção |
| `status-bad` | `tile-header` | 3,0:1 | 4,51 | 5,09 | ponto atenção |
| `status-bad` | `tile-header` + `tile-header-selected` | 3,0:1 | 3,96 | 4,46 | ponto atenção |
| `status-bad` | `toolbar` + `hover` | 3,0:1 | 4,29 | 4,09 | ponto atenção |
| `status-bad` | `sidebar` + `pressed` | 3,0:1 | 3,45 | 3,50 | ponto atenção |
| `status-bad` | `sidebar` + `group-selected` + `pressed` | 3,0:1 | 3,14 | 3,01 | ponto atenção |
| `status-bad` | `tile-header` + `tile-header-selected` + `pressed` | 3,0:1 | 3,18 | 3,06 | ponto atenção |
| `status-bad` | `toolbar` + `pressed` | 3,0:1 | 3,83 | 3,36 | ponto atenção |
| `status-bad` | `toolbar` + `banner-bad` | 3,0:1 | 3,88 | 4,09 | ponto atenção |
| `icon-tertiary` | `sidebar` | 3,0:1 | 4,55 | 5,33 | ponto encerrada/conectando, chevron, contorno da placa (Aumentar contraste) |
| `icon-tertiary` | `sidebar` + `hover` | 3,0:1 | 4,08 | 4,46 | ponto encerrada/conectando, chevron, contorno da placa (Aumentar contraste) |
| `icon-tertiary` | `sidebar` + `group-selected` + `hover` | 3,0:1 | 3,71 | 3,83 | ponto encerrada/conectando, chevron, contorno da placa (Aumentar contraste) |
| `icon-tertiary` | `plate` | 3,0:1 | 5,37 | 4,09 | ponto encerrada/conectando, chevron, contorno da placa (Aumentar contraste) |
| `icon-tertiary` | `tile-header` | 3,0:1 | 4,76 | 5,33 | ponto encerrada/conectando, chevron, contorno da placa (Aumentar contraste) |
| `icon-tertiary` | `window` | 3,0:1 | 4,97 | 5,79 | ponto encerrada/conectando, chevron, contorno da placa (Aumentar contraste) |
| `icon-tertiary` | `sidebar` + `group-selected` + `pressed` | 3,0:1 | 3,31 | 3,15 | ponto encerrada/conectando, chevron, contorno da placa (Aumentar contraste) |
| `icon-tertiary` | `tile-header` + `tile-header-selected` + `pressed` | 3,0:1 | 3,35 | 3,20 | ponto encerrada/conectando, chevron, contorno da placa (Aumentar contraste) |
| `icon-tertiary` | `toolbar` + `pressed` | 3,0:1 | 4,04 | 3,52 | ponto encerrada/conectando, chevron, contorno da placa (Aumentar contraste) |
| `accent` | `window` | 3,0:1 | 4,23 | 5,17 | anel de foco e anel do quadro selecionado |
| `accent` | `sidebar` | 3,0:1 | 3,87 | 4,76 | anel de foco e anel do quadro selecionado |
| `accent` | `sidebar` + `hover` | 3,0:1 | 3,47 | 3,98 | anel de foco e anel do quadro selecionado |
| `accent` | `plate` | 3,0:1 | 4,56 | 3,65 | anel de foco e anel do quadro selecionado |
| `accent` | `toolbar` | 3,0:1 | 4,30 | 4,58 | anel de foco e anel do quadro selecionado |
| `accent` | `tile-header` | 3,0:1 | 4,05 | 4,76 | anel de foco e anel do quadro selecionado |
| `accent` | `toolbar` + `banner-warn` | 3,0:1 | 3,50 | 3,23 | anel de foco e anel do quadro selecionado |
| `accent` | `toolbar` + `banner-bad` | 3,0:1 | 3,48 | 3,82 | anel de foco e anel do quadro selecionado |
| `accent` | `sidebar` + `group-selected` | 3,0:1 | 3,51 | 4,11 | anel de foco e anel do quadro selecionado |
| `accent` | `tile-header` + `tile-header-selected` | 3,0:1 | 3,55 | 4,17 | anel de foco e anel do quadro selecionado |
| `accent` | `control` | 3,0:1 | 4,56 | 3,43 | anel de foco e anel do quadro selecionado |
| `accent` | `game-placeholder` | 3,0:1 | 3,59 | 5,59 | anel de foco e anel do quadro selecionado |
| `text-disabled` | `toolbar` | — | 1,83 | 2,27 | controle desabilitado (isento pela WCAG 1.4.3; só registro) |
| `text-disabled` | `control` | — | 1,83 | 2,14 | controle desabilitado (isento pela WCAG 1.4.3; só registro) |
| `text-disabled` | `toolbar` + `seg-track` | — | 1,81 | 2,18 | controle desabilitado (isento pela WCAG 1.4.3; só registro) |
| `plate` | `sidebar` | — | 1,18 | 1,30 | placa da seleção contra a sidebar: não carrega a seleção sozinha (ver texto e ícone na especificação) |
<!-- /gerado:contraste -->

### 9.2 Aplicação dos limites

- A placa, as divisórias e os véus servem de apoio visual. O ✓, os indicadores de sessão e os anéis de foco são as marcas medidas com mínimo de 3:1. Os rótulos e os atalhos ativos têm mínimo de 4,5:1.
- O texto de controles desabilitados aparece como registro, segundo a exceção para componentes inativos. O tema usa `accent` fixo para preservar os contrastes nas duas aparências.
- Os resultados são para os valores de projeto e as superfícies indicadas. A validação dos controles renderizados pelo AppKit, com VoiceOver e navegação por teclado, pertence à implementação #278.

Referências de cálculo e sinalização visual. [WCAG 2.2 — Contraste mínimo](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html), [Contraste não textual](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html), [Uso de cor](https://www.w3.org/WAI/WCAG22/Understanding/use-of-color.html).

---

## 10. Rótulos acessíveis

Papéis `NSAccessibility.Role`. **Rótulo** = `setAccessibilityLabel`; **valor** = `setAccessibilityValue`; **ajuda** = `setAccessibilityHelp`. Monogramas, pontos e rótulos ⌘N são decorativos (`setAccessibilityElement(false)`) porque o conteúdo deles está no valor da linha. Ações do × e do `+` aparecem também como `accessibilityCustomActions` da linha, para quem navega só com VoiceOver ou teclado.

| Elemento | Papel | Rótulo | Valor | Ajuda / ações |
| --- | --- | --- | --- | --- |
| Lista da barra lateral | `outline` | “Jogos e contas” | — | — |
| Cabeçalho do grupo | `row` (nível 0, `disclosed`) | nome do jogo | “3 de 4 contas ativas” · “4 de 4 contas ativas, limite atingido”; selecionado → `isAccessibilitySelected` | ajuda “⌘1 a ⌘4 abrem as contas deste jogo”; ação “Adicionar conta” (ausente em 4/4) |
| Linha da conta | `row` (nível 1) | nome da conta | estado da seção 7 + “, atalho Comando 2” no grupo selecionado; `isAccessibilitySelected` | ações “Encerrar sessão” (sessão em andamento), “Abrir cofre” (com login salvo), “Tentar agora” / “Tentar de novo” (quando há faixa) |
| × | `button` | “Encerrar sessão de {conta}” | — | “⌘⇧W” |
| `+` do grupo | `button` | “Adicionar conta em {jogo}” | — | — |
| Chevron | `disclosureTriangle` | “Mostrar contas de {jogo}” | expandido/recolhido | — |
| Grupo no trilho | `button` | nome do jogo | “3 de 4 contas ativas”; selecionado | — |
| Conta no trilho | `radioButton` | “{conta}, {jogo}” | estado; marcado = selecionado | “⌘2” no grupo selecionado; ações de sessão iguais às da lista |
| `+` no trilho / Nova aba | `button` | “Nova aba de jogo” | — | “⌘T” |
| Compactar / expandir | `button` | “Compactar barra lateral” / “Expandir barra lateral” | — | “⌥⌘S” |
| Mostrar/ocultar barra | `button` | “Ocultar barra lateral” / “Mostrar barra lateral” | — | “⌃⌘S” |
| Foco/Grade | `radioGroup` (`NSSegmentedControl`) | “Modo de exibição” | “Foco” ou “Grade” | segmentos com rótulo “Foco” e “Grade” mesmo com só ícones; “⌘⌥1”, “⌘⌥2” |
| Catálogo / Histórico / Lives | `button` (toggle) | “Catálogo” / “Histórico” / “Painel de lives” | “aberto” quando o painel está visível; Histórico: “2 sessões pedindo atenção” | “⌘K” / “⌘Y” / “⌘⌥L” |
| Seletor de conta | `popUpButton` | “Conta em foco” | “{conta}, {estado}” | itens do menu: nome da conta, imagem de estado com descrição e atalho ⌘N |
| Quadro da Grade | `group` | “Quadro {n}: {conta}” | estado (+ “, selecionado”); `isAccessibilitySelected` | — |
| ⤢ | `button` | “Focar {conta}” | — | “duplo clique no cabeçalho faz o mesmo” |
| Faixa de estado | `group` | texto da faixa | — | botões “Tentar agora”, “Abrir cofre”, “Tentar de novo”; anúncio da seção 7 |
| Área do jogo | (WKWebView) | “Jogo: {conta}” | — | — |

---

## 11. Conferência com os mockups

Os mockups foram renderizados de novo com os valores de [`tokens.json`](tokens.json) (36 PNG: os 34 da #272 e as 2 folhas de estado novas). Cada estado da especificação foi conferido na imagem indicada:

| Estado especificado | Onde aparece |
| --- | --- |
| Linha normal, hover (com ×), selecionada (placa, semibold, ⌘N `accent-text`) | [06 claro](proposta/06-foco-expandida-estreita-nome-longo-claro.png) / [escuro](proposta/06-foco-expandida-estreita-nome-longo-escuro.png); [c1](proposta/c1-estados-componentes-claro.png) / [c2](proposta/c2-estados-componentes-escuro.png) |
| Linha pressionada e com foco do teclado | c1 / c2 (novos na #273) |
| Grupo selecionado, 4/4 em `status-warn-text`, `+` no hover e ausente em 4/4 | [03 claro](proposta/03-foco-expandida-larga-claro.png), 06, c1 / c2 |
| Truncamento: nome mais longo + ⌘1 + × juntos a 220 pt | 06, [b2](proposta/b2-sidebar-anatomia-claro.png) / [b3](proposta/b3-sidebar-anatomia-escuro.png) |
| Trilho: normal, hover com dica, selecionado | [04](proposta/04-foco-compacta-larga-claro.png), [a3](proposta/a3-foco-compacta-estreita-anotada-claro.png), c1 / c2 (foco) |
| Barra oculta e seletor de conta | [05](proposta/05-foco-recolhida-larga-escuro.png), [a4](proposta/a4-foco-recolhida-larga-anotada-escuro.png) |
| Ativa, reconectando (2/3), precisa de login, encerrada | 03, 06, [07](proposta/07-foco-compacta-estreita-reconectando-claro.png), [08](proposta/08-foco-recolhida-estreita-login-claro.png), [11](proposta/11-grade-4-expandida-larga-claro.png) |
| Conectando e atenção por reconexão esgotada | c1 / c2 (novos na #273) |
| Faixas Reconectando / Abrir cofre / Tentar de novo | 07, 08, 11, c1 / c2 |
| Quadro selecionado (anel 2 `accent`), RAM ≥ 300 pt, RAM presente a 308 pt na janela mínima | 11, [13](proposta/13-grade-4-expandida-estreita-claro.png) |
| Botões da barra: normal, hover, pressionado, painel aberto, foco do teclado, desabilitado | c1 / c2 |
| Grupo no trilho, ações × / + e estados do seletor | c1 / c2 |
| Segmented, botão com borda e estados desabilitados | c1 / c2 |
| Selo do Histórico em `status-bad` | 03 e demais estados com sessões |
| Botão primário `accent-fill` | [01](proposta/01-vazio-larga-escuro.png), [a5](proposta/a5-vazio-larga-anotada-claro.png) |

Nas folhas, o contorno de foco usa os mesmos 2 pt em `accent` previstos para os controles redesenhados. Os SVGs dos mockups representam os SF Symbols especificados.

---

## 12. Reprodução e verificação

```sh
cd docs/design/2026-12-15-foco-grade

# Contraste (112 pares × 2 temas), paleta de monogramas, mockup.css/js e tabelas deste .md contra tokens.json
python3 -I ferramentas/validar_especificacao.py
# Depois de mudar tokens.json: regrava as tabelas geradas e reconfere
python3 -I ferramentas/validar_especificacao.py --escrever

# SF Symbols citados neste documento, em subprocesso com cache temporário
(
  cache=$(mktemp -d)
  trap 'rm -rf "$cache"' EXIT
  swift -module-cache-path "$cache" ferramentas/verificar_simbolos.swift especificacao.md
)

# Mockups (WebKit do sistema, sem rede, PNG 2x) — inclui c1/c2
ferramentas/renderizar_mockups.sh

cd - && git diff --check
```

No macOS 26.6 (arm64), os 112 pares exigidos passaram nas duas aparências, assim como os oito monogramas. As menores margens em relação aos limites foram 4,56:1 para o texto do CTA claro e 3,01:1 para o indicador de atenção escuro sobre o grupo pressionado. O AppKit resolveu os 21 símbolos. O WebKit renderizou 36 PNGs em uma cópia temporária e sem armazenamento persistente. Conferência visual das folhas clara e escura e dos cenários 06, 07, 08 e 13 na janela mínima. `node --check`, `bash -n` e `git diff --check` passaram.
