# Design system da janela principal — tokens no estilo Tailwind

- **Data:** 16/12/2026
- **Escopo (1ª de 4 tarefas):** tokens + janela principal (barra lateral, barra superior e molduras de Foco/Grade). Métricas novas na barra lateral (feitas em [`2026-12-16-metricas-sidebar`](../2026-12-16-metricas-sidebar/README.md)), demais telas e painel lateral, e a versão 0.3.0 ficam para as tarefas seguintes.
- **Código:** [`app/src/macos_app/theme.rs`](../../../app/src/macos_app/theme.rs) é a única fonte dos valores. Este documento é a referência legível. Se os dois divergirem, vale o código, e o documento deve ser corrigido.
- **Base anterior:** a paleta e as métricas soltas da [especificação #273](../2026-12-15-foco-grade/especificacao.md). Para a janela principal, os valores abaixo substituem a seção de cores daquela especificação. A estrutura, os estados e a acessibilidade dela continuam valendo.

O app é nativo (Rust + AppKit + WebKit) e não tem CSS. A tradução do Tailwind é feita em três camadas, como um `tailwind.config` junto com variáveis CSS de tema:

1. **Paleta:** escalas 50…950 com os valores da paleta padrão do Tailwind CSS v3 (licença MIT). Só `theme.rs` lê a paleta.
2. **Papéis semânticos:** cada papel tem uma cor para Aqua (claro) e outra para Dark Aqua (escuro), resolvidas pelo `NSColor` dinâmico conforme a aparência do sistema. **Os componentes usam só os papéis.**
3. **Escalas:** espaçamento em múltiplos de 4 pt, raios, tipografia, bordas de 1 pt e uma sombra sutil.

Na notação das tabelas, `zinc-950/10` significa zinc-950 com 10% de opacidade, como o modificador de opacidade do Tailwind.

---

## 1. Paleta

| Escala | 50 | 100 | 200 | 300 | 400 | 500 | 600 | 700 | 800 | 900 | 950 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `zinc` (neutra) | `#fafafa` | `#f4f4f5` | `#e4e4e7` | `#d4d4d8` | `#a1a1aa` | `#71717a` | `#52525b` | `#3f3f46` | `#27272a` | `#18181b` | `#09090b` |
| `blue` (acento) | `#eff6ff` | `#dbeafe` | `#bfdbfe` | `#93c5fd` | `#60a5fa` | `#3b82f6` | `#2563eb` | `#1d4ed8` | `#1e40af` | `#1e3a8a` | `#172554` |
| `green` | `#f0fdf4` | `#dcfce7` | `#bbf7d0` | `#86efac` | `#4ade80` | `#22c55e` | `#16a34a` | `#15803d` | `#166534` | `#14532d` | `#052e16` |
| `amber` | `#fffbeb` | `#fef3c7` | `#fde68a` | `#fcd34d` | `#fbbf24` | `#f59e0b` | `#d97706` | `#b45309` | `#92400e` | `#78350f` | `#451a03` |
| `red` | `#fef2f2` | `#fee2e2` | `#fecaca` | `#fca5a5` | `#f87171` | `#ef4444` | `#dc2626` | `#b91c1c` | `#991b1b` | `#7f1d1d` | `#450a0a` |

`Scale::at(passo)` só aceita os 11 passos: um passo inexistente não compila.

**Monogramas dos jogos** (texto sempre branco, ≥ 4,5:1), na ordem de `tokens.json`: blue-700 `#1d4ed8`, violet-700 `#6d28d9`, pink-700 `#be185d`, green-700 `#15803d`, red-700 `#b91c1c`, slate-600 `#475569`, teal-700 `#0f766e`, amber-700 `#b45309`.

## 2. Papéis semânticos

### Superfícies

| Papel | Claro | Escuro | Uso |
| --- | --- | --- | --- |
| `BACKGROUND` | zinc-100 | zinc-950 | Fundo da janela e da Grade, atrás dos quadros |
| `SURFACE` | white | zinc-900 | Barra superior, cabeçalho dos quadros, controles com contorno |
| `SURFACE_SIDEBAR` | zinc-50 | zinc-900 | Barra lateral |
| `SURFACE_RAISED` | white | zinc-800 | Placa elevada: conta selecionada, segmento ativo de Foco/Grade, botão “+” |
| `SURFACE_SELECTED` | `#edf3fd` (white + blue-600/8) | `#1c2535` (zinc-900 + blue-500/12) | Cabeçalho do quadro selecionado. A cor já vem composta para o véu não vazar pelos cantos arredondados. |

### Bordas e estados

| Papel | Claro | Escuro | Uso |
| --- | --- | --- | --- |
| `BORDER` | zinc-950/10 | white/10 | Divisórias, contorno dos quadros e das placas |
| `BORDER_STRONG` | zinc-950/15 | white/15 | Contorno de controles (botão com borda, segmento ativo) |
| `HOVER` | zinc-950/5 | white/6 | Ponteiro sobre botão, linha ou segmento |
| `PRESSED` | zinc-950/10 | white/12 | Botão pressionado ou alternado ligado |
| `SELECTED` | zinc-950/5 | white/6 | Grupo atual na barra lateral |
| `MUTED` | zinc-950/6 | white/8 | Tecla ⌘N e trilho do controle Foco/Grade |

Os véus são translúcidos de propósito, como `bg-zinc-950/5` no Tailwind: acompanham a superfície por baixo, seja a barra lateral, a barra superior ou o cabeçalho de um quadro.

### Texto e acento

| Papel | Claro | Escuro | Uso |
| --- | --- | --- | --- |
| `TEXT_PRIMARY` | zinc-900 | zinc-50 | Nomes, títulos |
| `TEXT_SECONDARY` | zinc-600 | zinc-400 | Subtítulos, contadores, RAM, ⌘N, ícones de ferramenta |
| `TEXT_TERTIARY` | zinc-500 | zinc-500 | **Só ícones e indicadores** (chevron, sessão encerrada/conectando); nunca texto |
| `TEXT_DISABLED` | zinc-950/25 | white/25 | Segmento desabilitado |
| `ACCENT` | blue-600 | blue-500 | Anel de foco do teclado, anel do quadro selecionado |
| `ACCENT_TEXT` | blue-700 | blue-400 | ✓ de seleção e ⌘N selecionado |
| `ACCENT_FILL` | blue-600 | blue-600 | Fundo do botão primário |
| `ACCENT_SOFT` | blue-600/10 | blue-500/15 | Tecla ⌘N da conta selecionada |
| `ON_ACCENT` | white | white | Texto sobre `ACCENT_FILL` e sobre monogramas |

### Estado da sessão

| Papel | Claro | Escuro | Uso |
| --- | --- | --- | --- |
| `SUCCESS` | green-700 | green-500 | Sessão ativa (●) |
| `WARNING` | amber-700 | amber-400 | Reconectando (◉); contorno do aviso na lista |
| `DANGER` | red-600 | red-400 | Precisa de login (▲); contador de atenção |
| `WARNING_TEXT` / `WARNING_SOFT` | amber-800 / amber-500/15 | amber-300 / amber-400/15 | Etiqueta “Reconectando”, contador no limite, aviso |
| `DANGER_TEXT` / `DANGER_SOFT` | red-700 / red-500/12 | red-300 / red-400/15 | Etiqueta “Login” |
| `ON_DANGER` | white | zinc-950 | Número sobre o contador de atenção |

No claro, os indicadores de estado usam o passo 700 (e não o 500/600 de costume no Tailwind), porque precisam de 3:1 também sobre o cabeçalho azulado do quadro selecionado. A forma continua mudando junto com a cor (#273 § 7).

## 3. Escalas

| Grupo | Token | Valor | Tailwind | Onde |
| --- | --- | --- | --- | --- |
| Espaçamento | `SPACE_1` | 4 pt | `1` | Entre botões de ícone, entre linhas da lista |
| | `SPACE_2` | 8 pt | `2` | Recuo da lista, intervalo da Grade, entre nome e etiqueta |
| | `SPACE_3` | 12 pt | `3` | Recuo da barra superior, folga horizontal das etiquetas |
| | `SPACE_4` | 16 pt | `4` | Recuo do texto da barra lateral; altura de rótulos e etiquetas |
| | `SPACE_5` | 20 pt | `5` | Monograma, chevron, tecla ⌘N (altura), divisória vertical da barra superior |
| | `SPACE_6` | 24 pt | `6` | Botões pequenos (+ do grupo, vínculo), alvo do ×, tecla ⌘N (largura) |
| | `SPACE_8` | 32 pt | `8` | Cabeçalho de grupo, título da seção, botão de conta no trilho |
| Raio | `RADIUS_SM` | 4 pt | `rounded-sm` | Tecla ⌘N, monograma pequeno |
| | `RADIUS_MD` | 6 pt | `rounded-md` | Linhas, botões, segmentos, monograma grande |
| | `RADIUS_LG` | 8 pt | `rounded-lg` | Quadros da Grade, trilho de Foco/Grade, aviso, conta no trilho |
| | `RADIUS_XL` | 12 pt | `rounded-xl` | Bloco do grupo no trilho |
| | `radius_full(h)` | h / 2 | `rounded-full` | Etiquetas de estado, contador de atenção |
| Tipografia (SF Pro) | `TEXT_2XS` | 10 pt | — | Etiquetas de estado, monogramas, contador do trilho |
| | `TEXT_XS` | 11 pt | `text-xs` | Título da seção, subtítulo, contadores, RAM, ⌘N |
| | `TEXT_SM` | 12 pt | `text-sm` | Botões, nome no quadro, conta no rodapé |
| | `TEXT_BASE` | 13 pt | `text-base` | Nomes na lista |
| | `TEXT_LG` | 15 pt | `text-lg` | Título da barra superior |
| Peso | `Weight::{Regular, Medium, Semibold, Bold}` | — | `font-*` | `font(tamanho, peso)` e `font_tabular` (algarismos de largura fixa) |
| Ícones | `ICON_XS/SM/MD/LG` | 10/12/14/16 pt | — | ×/chevron, +, ⤢/segmentos/cofre, barra superior |
| Borda | `BORDER_WIDTH` | 1 pt | `border` | Todas as divisórias e contornos (antes 0,5 pt) |
| Foco | `FOCUS_WIDTH` | 2 pt | `ring-2` | Anel de foco e anel do quadro selecionado |
| Sombra | `SHADOW_SM` | y −1 pt, desfoque 2 pt; zinc-950/8 (claro), black/40 (escuro) | `shadow-sm` | Placa da conta selecionada, segmento ativo, botão “+” |

Medidas de componentes também saem das escalas: controle `CONTROL_HEIGHT` = 7 × 4 = 28 pt, barra superior 44 pt, rodapé 56 pt, cabeçalho de grupo 32 pt, linha de conta 28 pt + 4 pt (40 pt com sessão ativa, para a 2ª linha de métricas). As larguras da barra lateral (244/220/56 pt) já eram múltiplas de 4 e continuam iguais.

## 4. Estados uniformes

| Estado | Como aparece | Onde |
| --- | --- | --- |
| Hover | Véu `HOVER` em `RADIUS_MD` | Todo `theme::Button` sem borda ou alternável, e cada segmento |
| Pressionado / ligado | Véu `PRESSED` | Botões; Catálogo, Histórico e Lives quando abertos |
| Selecionado | Placa `SURFACE_RAISED` + `BORDER` + `shadow-sm` e ✓ `ACCENT_TEXT` | Conta (lista e trilho), segmento ativo |
| Grupo atual | Véu `SELECTED`, sem borda | Cabeçalho de grupo (lista e trilho) |
| Quadro selecionado | Anel `ACCENT` 2 pt + cabeçalho `SURFACE_SELECTED` + ✓ + nome em semibold | Grade |
| Foco do teclado | Anel `ACCENT` 2 pt dentro do controle | Botões e controle Foco/Grade |

**Correção junto do restyle:** o hover aparecia **em todos os botões ao mesmo tempo** (veja `antes/`, o fundo cinza fixo no botão da barra lateral, no rodapé e no trilho). Sem `clipsToBounds`, padrão desde o macOS 14, `visibleRect` passa dos limites da vista, e o teste de ponteiro aceitava qualquer ponto da janela. `hovered_point` agora exige o ponto dentro de `bounds`.

## 5. Acessibilidade

- **Contraste WCAG** é verificado pelo teste `theme::tests::roles_meet_wcag_contrast_in_both_appearances` (`cargo test`), nos dois temas. Texto precisa de ≥ 4,5:1 e ícones/indicadores de ≥ 3:1, sobre cada superfície e sobre as peças compostas (⌘N, ⌘N selecionado, etiquetas, botão primário, contador). Os papéis translúcidos entram compostos sobre o fundo real. Para confirmar que o teste reprova de verdade, rebaixei `TEXT_SECONDARY` para zinc-400 no claro: o teste falhou com 2,2–2,6:1.
- **Contraste aumentado** do macOS: as bordas dobram de opacidade (`Color::border`); as placas de seleção ganham contorno `TEXT_TERTIARY` (`theme::style_plate`); as divisórias da barra superior passaram a ser refeitas quando a opção muda (antes só as da barra lateral e dos quadros).
- **Claro/escuro** seguem o sistema: cada papel é um `NSColor` dinâmico.

## 6. Capturas antes e depois

Geradas com [`ferramentas/capturar.py`](ferramentas/capturar.py) a partir do build release (`cargo build --release --locked`): `antes/` no `main` `dbb7967`, `depois/` neste branch. O estado fica isolado: `--state-dir` temporário, Keychain só de teste (`com.idlehub.macos.design-system-test*`), hub inalcançável (`127.0.0.1:9`) e `--skip-activation-for-testing`. O tema escuro é o do sistema. O claro é forçado só no app com `NSRequiresAquaSystemAppearance`, apagado ao fim, e o script recusa rodar se o domínio `com.idlehub.macos` já existir. Perfis: *Evolve Idle — Universo de teste com nome longo* (3 contas, uma encerrada) e *Trimps* (1 conta), com a conta Farm 2 selecionada.

| Estado | Antes (claro) | Depois (claro) | Antes (escuro) | Depois (escuro) |
| --- | --- | --- | --- | --- |
| Foco, expandida, larga (1240 × 780) | [png](antes/claro-foco-expandida-larga.png) | [png](depois/claro-foco-expandida-larga.png) | [png](antes/escuro-foco-expandida-larga.png) | [png](depois/escuro-foco-expandida-larga.png) |
| Foco, compacta, larga | [png](antes/claro-foco-compacta-larga.png) | [png](depois/claro-foco-compacta-larga.png) | [png](antes/escuro-foco-compacta-larga.png) | [png](depois/escuro-foco-compacta-larga.png) |
| Grade, expandida, larga | [png](antes/claro-grade-expandida-larga.png) | [png](depois/claro-grade-expandida-larga.png) | [png](antes/escuro-grade-expandida-larga.png) | [png](depois/escuro-grade-expandida-larga.png) |
| Foco, expandida, estreita (860 × 540) | [png](antes/claro-foco-expandida-estreita.png) | [png](depois/claro-foco-expandida-estreita.png) | [png](antes/escuro-foco-expandida-estreita.png) | [png](depois/escuro-foco-expandida-estreita.png) |
| Grade, compacta, estreita | [png](antes/claro-grade-compacta-estreita.png) | [png](depois/claro-grade-compacta-estreita.png) | [png](antes/escuro-grade-compacta-estreita.png) | [png](depois/escuro-grade-compacta-estreita.png) |

Para regerar:

```sh
cd app && cargo build --release --locked && cd ..
python3 docs/design/2026-12-16-design-system/ferramentas/capturar.py \
    --bin app/target/release/idle-hub --out docs/design/2026-12-16-design-system/depois
```

## 8. Componentes das telas (2026-12-17)

Catálogo (`⌘K`), Nova aba (`⌘T`), cofre de logins (`⌘⇧L`), Histórico (`⌘Y`), vínculo do Mac, painel lateral (`⌘⌥L`), avisos e estados vazios passaram a usar só os tokens acima. `macos_app.rs` não tem mais `NSColor::system*`, `NSFont::systemFontOfSize*` nem medidas soltas nessas telas: tudo passa por `theme::Type`, `theme::Tone`, `SPACE_*`, `RADIUS_*` e pelos construtores abaixo.

### Botões (`theme::Button::text`)

| Variante | Visual | Uso |
| --- | --- | --- |
| `Primary` | Pílula `ACCENT_FILL`, texto `ON_ACCENT`, `RADIUS_MD` | A ação principal de cada tela: Abrir aba, Salvar login, Vincular, Adicionar conta, Abrir canal |
| `Bordered` | `SURFACE_RAISED` + borda `BORDER`, texto `TEXT_PRIMARY` | Ações secundárias: Cancelar, Fechar, Reconectar, Ranking, Abrir no navegador |
| `Destructive` | Pílula `DANGER_FILL` (red-600), texto `ON_ACCENT` | Só o que apaga dados: Excluir login |
| `Borderless` / `Toggle` | Sem placa, texto `TEXT_SECONDARY`, véu `HOVER`/`PRESSED` | Barra superior, barra lateral e Grade (já existiam) |

Todos têm `CONTROL_HEIGHT` (28 pt), fonte `TEXT_SM` medium e anel de foco `ACCENT`. **Desativado:** opacidade 50% (`DISABLED_OPACITY`) no botão inteiro, sem trocar a cor, então continua legível como “indisponível”. `fitting_width()` dá a largura do título + `px-3`, arredondada para múltiplos de 4. `set_style` troca a variante em uso (Abrir no navegador vira `Primary` quando a página do canal falha).

### Campos de texto (`theme::style_text_field`)

Bezel arredondado do sistema, fundo `SURFACE`, texto `TEXT_PRIMARY` em `TEXT_BASE` regular, com o rótulo em `Type::Label` acima (`space-1`). O anel de foco é o nativo do AppKit. Senha usa `NSSecureTextField` com o mesmo estilo.

### Tipos (`theme::Type`)

| Tipo | Fonte | Altura de linha | Uso |
| --- | --- | --- | --- |
| `Title` | `TEXT_XL` (18) bold | 24 | Título de cartão (Nova aba, vínculo, cofre) |
| `Heading` | `TEXT_LG` (15) semibold | 20 | Cabeçalho de tela (Catálogo, Histórico, painel); nome do jogo no cartão |
| `Section` | `TEXT_BASE` (13) semibold | 16 | Seções do Histórico (Sessões, Eventos) |
| `Label` | `TEXT_SM` (12) medium | 16 | Rótulos de campo, estado da sessão |
| `Body` | `TEXT_SM` regular | 16 | Texto corrido, estados vazios |
| `Caption` / `CaptionStrong` | `TEXT_XS` (11) regular / semibold | 16 | Detalhes, URLs, etiquetas de evento |
| `Tabular` | `TEXT_XS` medium, algarismos tabulares | 16 | Hora dos eventos |
| `Mono` | `TEXT_BASE` monoespaçada medium | 20 | Código de vínculo |

### Cartões e avisos

- **Cartão** (`theme::style_card`): `SURFACE` + borda `BORDER` 1 pt. `RADIUS_XL` nos cartões centrais (Nova aba 540, vínculo 560, cofre 540 pt, centrados com margem `space-5`); `RADIUS_LG` nos cartões de jogo do Catálogo e nas sessões do Histórico; `RADIUS_MD` nas linhas de evento. Padding `space-4`/`space-5`.
- **Aviso** (`theme::style_notice` + `theme::Tone`): véu do tom, borda do tom a 45%, `RADIUS_LG`, texto na cor do tom.

| Tom | Véu | Borda | Texto | Onde |
| --- | --- | --- | --- | --- |
| `Neutral` | `MUTED` | `BORDER` | `TEXT_SECONDARY` | Faixa de notificações do Histórico |
| `Info` | `ACCENT_SOFT` | `ACCENT` | `TEXT_PRIMARY` | Vínculo aguardando o navegador, orientação e confirmação do cofre |
| `Success` | `SUCCESS_SOFT` | `SUCCESS` | `SUCCESS_TEXT` (green-800 / green-400) | Texto de estado: sessão ativa, recuperação, jogo compatível, Mac vinculado |
| `Warning` | `WARNING_SOFT` | `WARNING` | `WARNING_TEXT` | Catálogo sem conexão (lista salva); texto de limite de contas, sessão reconectando, jogo com restrições |
| `Danger` | `DANGER_SOFT` | `DANGER` | `DANGER_TEXT` | Erros: URL inválida ou limite na Nova aba, falha do vínculo, erro do cofre, sessão com atenção, falha da página do canal |

O teste de contraste cobre os novos pares: texto de cada tom sobre o véu do tom (em `BACKGROUND` e `SURFACE`), o texto de estado sobre as superfícies e o botão destrutivo. Ele reprovou `SUCCESS_TEXT` em green-700 (4,15:1 sobre o véu verde no fundo claro), que passou a green-800.

## 9. Painel lateral redimensionável

O painel de lives e TopIdle (`⌘⌥L`) tem uma **divisória arrastável** à esquerda.

- **Visual:** zona de toque de 9 pt (`space-2` + borda) sobre a junção; linha `BORDER` de 1 pt, que vira `ACCENT` de 2 pt com o ponteiro em cima, no arraste ou com foco do teclado. O cursor ↔ aparece ao passar o ponteiro.
- **Limites:** mínimo **340 pt** (a coluna do chat da Twitch), máximo **960 pt**. A área do jogo **nunca fica abaixo de 360 pt**: quando a janela não comporta, o painel cede.
- **Largura padrão: 920 pt.** É a menor largura em que a página do canal da Twitch põe vídeo e chat lado a lado. Medida com a página real (twitch.tv/alanzoka), pela fração do vídeo que `elementFromPoint` encontra no player:

| Largura do painel | Vídeo à vista | Layout da Twitch |
| --- | --- | --- |
| **920 pt** (padrão) | **100%** (vídeo 530 × 298, chat 340 ao lado) | Vídeo e chat lado a lado |
| 915 pt | 67% | O chat (340 pt) já cobre a direita do vídeo |
| 640 pt | 44% | Chat sobreposto |
| 400 pt (largura antiga) | 0% | Só o chat |

- **Janela padrão (1240 × 780, barra lateral expandida):** sobram 995 pt para jogo + painel, então o painel abre com **635 pt** e o jogo fica com 360 pt. Com a barra compacta numa janela de 1440 pt ou mais, o painel tem os 920 pt.
- **Memória:** a largura escolhida fica em `app_state.live_panel_width` (SQLite, chave nova, sem migração) e vale nas próximas aberturas e após reiniciar. Depois que a pessoa ajusta, vale a largura dela, sempre dentro dos mesmos limites.
- **Sem recarregar:** arrastar só muda os quadros (`relayout_views`). O jogo mantém a mesma WebView e o mesmo WebContent, e a página do painel não navega de novo.
- **Teclado e VoiceOver:** a divisória entra na ordem do Tab do painel (… → Fechar → divisória). ← alarga e → estreita em 16 pt (com Option, 64 pt). `Esc` fecha o painel, como nos outros controles dele. Para o VoiceOver é um `AXSplitter` vertical, “Largura do painel lateral”, com valor “N pontos”, e as ações *aumentar*/*diminuir* (VO-Shift-↑/↓) mudam a largura em 16 pt.

## 10. Capturas das telas (antes e depois)

Geradas com [`../2026-12-17-telas-painel/ferramentas/capturar.py`](../2026-12-17-telas-painel/ferramentas/capturar.py): `antes/` com o release do `main` `5988529`, `depois/` com este branch. Estado isolado como na seção 6. O catálogo vem de um serviço local (`server/assets/catalog.json`), sem rede. O vínculo roda sem `--skip-activation-for-testing`, com hub inalcançável. A página do canal é a Twitch pública, sem login. O app roda com `--no-activate-for-testing`, e a captura (`screencapture -l`) não ativa a janela.

O vínculo usa `--device-name "Mac de teste"`, para não mostrar o nome real do Mac. Antes, o painel lateral ocupava 40% da área (398 pt na janela padrão, 553 pt na de 1440 pt), sem ajuste: a Twitch mostrava só o chat ou só o vídeo. Depois, na janela padrão ele cede para 635 pt e, na janela de 1440 pt, abre com os 920 pt padrão, com o vídeo ao lado do chat.

| Estado | Antes (claro) | Depois (claro) | Antes (escuro) | Depois (escuro) |
| --- | --- | --- | --- | --- |
| Vínculo do Mac (primeiro uso, hub inalcançável) | [png](../2026-12-17-telas-painel/antes/claro-vinculo.png) | [png](../2026-12-17-telas-painel/depois/claro-vinculo.png) | [png](../2026-12-17-telas-painel/antes/escuro-vinculo.png) | [png](../2026-12-17-telas-painel/depois/escuro-vinculo.png) |
| Nova aba | [png](../2026-12-17-telas-painel/antes/claro-nova-aba.png) | [png](../2026-12-17-telas-painel/depois/claro-nova-aba.png) | [png](../2026-12-17-telas-painel/antes/escuro-nova-aba.png) | [png](../2026-12-17-telas-painel/depois/escuro-nova-aba.png) |
| Nova aba com aviso de erro (URL HTTP) | [png](../2026-12-17-telas-painel/antes/claro-nova-aba-erro.png) | [png](../2026-12-17-telas-painel/depois/claro-nova-aba-erro.png) | [png](../2026-12-17-telas-painel/antes/escuro-nova-aba-erro.png) | [png](../2026-12-17-telas-painel/depois/escuro-nova-aba-erro.png) |
| Histórico sem contas | [png](../2026-12-17-telas-painel/antes/claro-historico-vazio.png) | [png](../2026-12-17-telas-painel/depois/claro-historico-vazio.png) | [png](../2026-12-17-telas-painel/antes/escuro-historico-vazio.png) | [png](../2026-12-17-telas-painel/depois/escuro-historico-vazio.png) |
| Histórico com duas sessões | [png](../2026-12-17-telas-painel/antes/claro-historico.png) | [png](../2026-12-17-telas-painel/depois/claro-historico.png) | [png](../2026-12-17-telas-painel/antes/escuro-historico.png) | [png](../2026-12-17-telas-painel/depois/escuro-historico.png) |
| Catálogo | [png](../2026-12-17-telas-painel/antes/claro-catalogo.png) | [png](../2026-12-17-telas-painel/depois/claro-catalogo.png) | [png](../2026-12-17-telas-painel/antes/escuro-catalogo.png) | [png](../2026-12-17-telas-painel/depois/escuro-catalogo.png) |
| Catálogo indisponível (503, lista salva) | [png](../2026-12-17-telas-painel/antes/claro-catalogo-indisponivel.png) | [png](../2026-12-17-telas-painel/depois/claro-catalogo-indisponivel.png) | [png](../2026-12-17-telas-painel/antes/escuro-catalogo-indisponivel.png) | [png](../2026-12-17-telas-painel/depois/escuro-catalogo-indisponivel.png) |
| Cofre de login | [png](../2026-12-17-telas-painel/antes/claro-cofre.png) | [png](../2026-12-17-telas-painel/depois/claro-cofre.png) | [png](../2026-12-17-telas-painel/antes/escuro-cofre.png) | [png](../2026-12-17-telas-painel/depois/escuro-cofre.png) |
| Painel lateral na janela padrão (1240 pt) | [png](../2026-12-17-telas-painel/antes/claro-painel-vazio.png) | [png](../2026-12-17-telas-painel/depois/claro-painel-vazio.png) | [png](../2026-12-17-telas-painel/antes/escuro-painel-vazio.png) | [png](../2026-12-17-telas-painel/depois/escuro-painel-vazio.png) |
| Página do canal da Twitch (janela 1440 pt, barra compacta) | [png](../2026-12-17-telas-painel/antes/claro-painel-canal.png) | [png](../2026-12-17-telas-painel/depois/claro-painel-canal.png) | [png](../2026-12-17-telas-painel/antes/escuro-painel-canal.png) | [png](../2026-12-17-telas-painel/depois/escuro-painel-canal.png) |

Para regerar (o sistema em Dark Aqua; o claro é forçado só no app):

```sh
cd app && cargo build --release --locked && cd ..
# antes: release do main 5988529 (git worktree add /tmp/ih-main 5988529 && cargo build --release --locked lá)
python3 docs/design/2026-12-17-telas-painel/ferramentas/capturar.py \
    --bin /tmp/ih-main/app/target/release/idle-hub --out docs/design/2026-12-17-telas-painel/antes
python3 docs/design/2026-12-17-telas-painel/ferramentas/capturar.py \
    --bin app/target/release/idle-hub --out docs/design/2026-12-17-telas-painel/depois
```

## 7. De → para (nomes antigos de `theme.rs`)

| Antes | Agora |
| --- | --- |
| `WINDOW` | `BACKGROUND` |
| `SIDEBAR` | `SURFACE_SIDEBAR` |
| `TOOLBAR`, `TILE_HEADER`, `CONTROL` | `SURFACE` |
| `PLATE` | `SURFACE_RAISED` |
| `TILE_HEADER_SELECTED` | `SURFACE_SELECTED` |
| `SEPARATOR`, `SIDEBAR_EDGE`, `TILE_BORDER` | `BORDER` |
| `CONTROL_BORDER` | `BORDER_STRONG` |
| `GROUP_SELECTED` | `SELECTED` |
| `KEYCAP_FILL`, `SEG_TRACK` | `MUTED` |
| `TEXT` | `TEXT_PRIMARY` |
| `KEYCAP_TEXT` | `TEXT_SECONDARY` |
| `ICON_TERTIARY` | `TEXT_TERTIARY` |
| `STATUS_OK` / `STATUS_WARN` / `STATUS_BAD` | `SUCCESS` / `WARNING` / `DANGER` |
| `STATUS_WARN_TEXT` / `STATUS_BAD_TEXT` | `WARNING_TEXT` / `DANGER_TEXT` |
| `TAG_WARN` / `TAG_BAD` | `WARNING_SOFT` / `DANGER_SOFT` |
| `BADGE_TEXT` | `ON_DANGER` |
| `DIVIDER_WIDTH` (0,5) | `BORDER_WIDTH` (1) |
| `CONTROL_RADIUS` (7), `ROW_RADIUS`, `SEGMENT_RADIUS` (6) | `RADIUS_MD` (6) |
| `SEGMENT_TRACK_RADIUS` (8) | `RADIUS_LG` |
| `GRID_TILE_RADIUS` (10) | `RADIUS_LG` (8) |
| `NAME_SIZE` / `CONTROL_TEXT_SIZE` / `SMALL_TEXT_SIZE` | `TEXT_BASE` / `TEXT_SM` / `TEXT_XS` |
| `TOOLBAR_ICON_SIZE` | `ICON_LG` |
| `apply_plate_contrast` (em `macos_app.rs`) | `theme::style_plate(placa, Plate::{Overlay, Raised})` |

As outras telas (Catálogo, Nova aba, cofre e painel lateral; tarefa 3) só tiveram os nomes trocados. Onde já usavam papéis do `theme`, herdam os novos valores. As cores de sistema (`NSColor::labelColor` e afins) e as medidas delas ficam para a tarefa 3.
