# Design system nas demais telas e painel lateral redimensionável — validação

Data: 2026-12-17. Branch `Guga2111/telas-painel-redimensionavel-v2`, a partir do `main` `5988529`.

## 1. O que mudou

- **Telas no design system:** Catálogo (`⌘K`), Nova aba (`⌘T`), cofre (`⌘⇧L`), Histórico (`⌘Y`), vínculo do Mac, painel lateral, avisos e estados vazios usam só os tokens de `theme.rs`. Os botões usam as variantes `Primary`, `Bordered` e `Destructive` (desativado = 50% de opacidade), os campos usam `style_text_field`, os tipos `theme::Type`, os cartões `style_card` e os avisos `style_notice` com `theme::Tone`. Detalhes nas seções 8–10 do [README do design system](../design/2026-12-16-design-system/README.md).
- **Painel redimensionável:** divisória arrastável (`panel_divider.rs`) com cursor ↔, limites de 340 a 960 pt, jogo nunca abaixo de 360 pt e largura padrão de 920 pt. A largura fica em `app_state.live_panel_width` (sem migração). O socket ganhou `set_live_panel_width` (a mesma rotina do fim do arraste); `eval_js` aceita `account_id = "panel"`.
- **Acessibilidade:** a divisória é um `AXSplitter` com rótulo, valor (“N pontos”) e as ações aumentar/diminuir. Entra na ordem do Tab do painel e aceita ←/→ (16 pt; com Option, 64 pt). `Esc` fecha o painel. A mudança de Contraste aumentado agora também refaz os cartões da Nova aba, do vínculo e do cofre, além do Histórico e do Catálogo.

## 2. Largura padrão: medição na Twitch

Página real `https://www.twitch.tv/alanzoka` (GET público, sem login), painel com várias larguras e a janela de 1400 × 800. A fração do vídeo à vista é a das amostras em grade sobre o maior `<video>` que `elementFromPoint` encontra dentro do player (o resto cai no chat sobreposto):

| Largura do painel | Vídeo à vista | Layout |
| --- | --- | --- |
| 960 / 940 / **920 pt** | **100%** (vídeo 530 × 298, chat 340 pt ao lado) | Lado a lado |
| 915 / 910 pt | 67% | O chat de 340 pt cobre a direita do vídeo |
| 900 pt | 56% | Chat sobreposto |
| 640 pt | 44% | Chat sobreposto |
| 440 pt | 11% | Quase só o chat |
| 400 / 360 pt | 0% | Só o chat (a situação do relatório de 2026-12-16) |

**Decisão (coordenação, opção A):** padrão 920 pt, máximo 960, mínimo 340, jogo nunca abaixo de 360 pt; o painel cede quando a janela não comporta. Na **janela padrão de 1240 pt** com a barra lateral expandida sobram 995 pt, então o painel abre com **635 pt** e o jogo com 360 pt. Com a barra compacta numa janela de 1440 pt ou mais, o painel tem 920 pt. Depois que a pessoa ajusta, vale a largura dela, dentro dos mesmos limites.

## 3. `validate_live_panel_resize.py` (novo)

`python3 scripts/validate_live_panel_resize.py --bin target/release/idle-hub --out <relatorio.json>`: **31 verificações, exit 0.** Binário release, `--state-dir` temporário, Keychain de teste, `--no-activate-for-testing`. Os perfis WebKit criados são apagados no fim.

| Passo | Resultado |
| --- | --- |
| Estado novo | Preferência 920 pt |
| Janela padrão 1240 pt | Painel 635 pt, jogo 360 pt |
| Divisória | `AXSplitter` “Largura do painel lateral”, valor “635 pontos”, visível |
| Janela 1440 pt, barra compacta | Painel 920 pt |
| Página da Twitch na largura padrão | Viewport 920 px; vídeo 530 × 298 com **100%** das amostras no player; chat ao lado (x = 581, 340 pt) |
| Soltar em 100 / 5000 / 640 pt | 340 / 960 / 640 pt |
| 640 pt | O chat cobre parte do vídeo (44%), como medido |
| Janela 1100 pt, pedido 5000 | O painel para no máximo da janela; jogo com 360 pt |
| Em cada mudança | Jogo com a mesma WebView, o mesmo PID de WebContent e o mesmo `performance.timeOrigin`; página do painel com o mesmo PID e `timeOrigin` (sem recarregar) |
| Teclado | Ordem do Tab `… → close_button → divider`; foco aceito (`panel_divider`); ← 640 → 656; Option+→ 656 → 592; valor do VoiceOver “592 pontos” |
| `Esc` na divisória | Painel fechado, WebView solta, jogo intacto |
| Reinício (mesmo estado) | `app_state.live_panel_width = 592`; o painel reabre com 592 pt |

As setas e o `Esc` vão para a fila de eventos do app (`post_key`), sem teclado real e sem ativar o app.

## 4. Aceite

| Comando (em `app/`) | Resultado |
| --- | --- |
| `cargo fmt --check` | ok |
| `cargo clippy --all-targets --locked -- -D warnings` | ok |
| `cargo test --locked` | 120 testes ok |
| `cargo build --release --locked` | ok |
| `python3 scripts/validate_catalog.py --bin target/release/idle-hub` | 46 verificações, exit 0 |
| `python3 scripts/validate_login_vault.py --bin target/release/idle-hub` | 20 verificações, exit 0 |
| `python3 scripts/validate_live_channel_page.py --bin target/release/idle-hub` | 35 verificações, exit 0 |
| `python3 scripts/validate_accessibility_continuity.py --bin target/release/idle-hub --out …` | exit 0 (cenário A: 20 passos ok; B e C pulados, ver seção 5) |
| `python3 scripts/validate_tab_memory.py --bin target/release/idle-hub --out …` | exit 0 (cenários A, B e C ok) |
| `python3 scripts/validate_live_panel_resize.py --bin target/release/idle-hub` | 31 verificações, exit 0 |

Ajustes nos scripts: `validate_catalog.py` e `validate_login_vault.py` passaram a lançar o app com `--no-activate-for-testing`; `validate_live_channel_page.py` espera a divisória no fim da ordem do Tab.

Novo teste de contraste: os pares dos avisos (texto do tom sobre o véu do tom) e o botão destrutivo. Ele reprovou o `SUCCESS_TEXT` em green-700 (4,15:1 sobre o véu verde no fundo claro), que virou green-800.

## 5. Pulados (exigem foco real)

Por regra desta task, nada roubou o foco da tela do dono: todos os lançamentos usam `--no-activate-for-testing` e nenhum passo usa `osascript … activate`, teclado ou mouse reais. Para rodar depois, com a tela livre:

| Cenário | Comando (em `app/`) |
| --- | --- |
| Esc de teclado real na Nova aba e árvore AX real (cenários B e C) | `python3 scripts/validate_accessibility_continuity.py --bin target/release/idle-hub --out /tmp/a11y.json --real-screen` |
| Arraste real da divisória e cursor ↔ | Roteiro manual abaixo |
| VoiceOver real na divisória | Roteiro manual abaixo |

**Roteiro manual:**

1. `cd app && cargo run --release`, abra um jogo, `⌘⌥L`.
2. Passe o ponteiro na borda esquerda do painel: o cursor vira ↔ e a linha fica azul. Arraste até o fim para os dois lados: para em 340 pt e no máximo (o jogo fica com ≥ 360 pt). O jogo não recarrega.
3. Feche (`Esc`) e reabra (`⌘⌥L`): a largura volta. Encerre o app e abra de novo: a largura continua.
4. Tab até a divisória (com o Acesso Total pelo Teclado ligado): ← e → mudam a largura; `Esc` fecha o painel.
5. VoiceOver (`⌘F5`) na divisória: lê “Largura do painel lateral, divisória, N pontos”; VO-Shift-↑/↓ alargam ou estreitam.
6. Cole `https://www.twitch.tv/<canal>` e pressione Return: na largura padrão (janela ≥ 1440 pt com a barra compacta), vídeo e chat aparecem lado a lado.

## 6. Capturas

Geradas com a tela desbloqueada, sem ativar o app (`--no-activate-for-testing`, `screencapture -l`), em claro e escuro: 10 estados × 2 temas em `docs/design/2026-12-17-telas-painel/antes/` (release do `main` `5988529`) e `depois/` (este branch). A tabela está na seção 10 do [README do design system](../design/2026-12-16-design-system/README.md#10-capturas-das-telas-antes-e-depois). O domínio `com.idlehub.macos` foi apagado ao fim, e os perfis WebKit das capturas também.
