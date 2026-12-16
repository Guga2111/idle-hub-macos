# #272 — Mockups dos modos Foco e Grade

A [especificação de aparência e estados da #273](especificacao.md) registra a paleta, a geometria e a acessibilidade para o AppKit. Os PNGs de `proposta/` usam essa paleta e incluem as folhas de estados em [claro](proposta/c1-estados-componentes-claro.png) e [escuro](proposta/c2-estados-componentes-escuro.png).

- **Data:** 15/12/2026
- **Tarefa Oriens:** #272 (Projeto 5 — Idle Hub para macOS, Objetivo 36 — direção visual nativa)
- **Interface inicial (referência para #278):** `d50b76721b32ed84fdaadfe0d69d7460c26f8b74` (`main`, “docs(validation): mede reprodução e consumo do painel de lives (#270)”). As capturas de [`atual/`](atual/) foram tiradas desse SHA.

Este documento reúne:

- **capturas do app atual** com perfis de teste;
- uma **proposta visual original** para Foco e Grade nos temas claro e escuro, em janela larga e estreita;
- **versões anotadas** com seleção, estados, áreas clicáveis e atalhos;
- as **medidas de referência** que #278 deve seguir ao implementar.

Na proposta, a área do jogo continua tendo prioridade: em Foco ela ocupa tudo abaixo da barra de ferramentas, sem moldura nem cabeçalho próprio.

---

## 1. Referências e como cada uma entrou

| Referência | O que foi aproveitado | O que **não** foi copiado |
| --- | --- | --- |
| [Kylmora](https://kylmora.com/) | Hierarquia da sidebar. Cada grupo de nível superior tem cor própria (aqui, um monograma colorido por jogo). A linha selecionada vira uma placa elevada. Atalhos numéricos indicam a posição dentro do grupo. | Fundos tingidos por espaço, borda colorida da janela e gradientes. |
| [Rowboat](https://apps.apple.com/al/app/rowboat-sqlite-editor/id6832358629?mt=12) | Só controles AppKit reais: segmented control, botões de barra de ferramentas, lista de origem, contador por item (como as contagens de linhas por tabela). Também respeita o Modo Escuro e o VoiceOver. | Inspetor e diagrama, que não se aplicam aqui. |
| [Tarn Solid](https://github.com/Quavon-dev/tarn-browser#screenshots) | Paleta neutra de ardósia, botões elevados, trilho de controles em pílula e grade de painéis com espaçamento uniforme. Mostrar/ocultar a sidebar por atalho. | Barra de endereço, escudo e abas verticais de navegador. |
| IdleDeck (app local “PokeIdle Deck”) | Só o **comportamento ao recolher**: expandida → trilho de ícones → oculta, com um controle fixo para voltar. | Não há documentação pública. O visual daqui é próprio do Idle Hub, e nenhuma captura do IdleDeck está versionada. |

---

## 2. Capturas do app atual (`atual/`)

Geradas pelo [`ferramentas/capturar_app_atual.py`](ferramentas/capturar_app_atual.py) com o binário real `idle-hub` (`cargo build --release --locked` no SHA acima). O estado ficou isolado: `--state-dir` temporário, serviços de Keychain exclusivos de teste (`com.idlehub.macos.redesign272-test*`), servidor do hub inalcançável (`127.0.0.1:9`) e `--skip-activation-for-testing`. Os jogos são reais, com nomes longos: **Evolve Idle — Universo de teste com nome longo** (4 contas) e **Trimps** (2 contas). Tema do sistema: escuro. A captura da sidebar enviada pelo usuário serviu só como referência de trabalho. Ela não está versionada nem entra em nenhuma montagem: todas as imagens de `atual/` vêm dos perfis de teste. O binário recusa argumentos desconhecidos, como `-AppleInterfaceStyle`, então capturar o tema claro exigiria mudar a aparência global do Mac. Por isso as capturas claras existem só na proposta.

| Arquivo | Estado | Janela |
| --- | --- | --- |
| [`01-vazio-larga.png`](atual/01-vazio-larga.png) | Vazio | 1240 × 780 |
| [`02-vazio-estreita.png`](atual/02-vazio-estreita.png) | Vazio | 860 × 540 (mínimo) |
| [`03-foco-4-contas-larga.png`](atual/03-foco-4-contas-larga.png) | Foco, 4 contas, nomes longos | 1240 × 780 |
| [`04-foco-4-contas-estreita.png`](atual/04-foco-4-contas-estreita.png) | Foco, 4 contas, nomes longos | 860 × 540 |
| [`05-grade-4-larga.png`](atual/05-grade-4-larga.png) | Grade 2×2 | 1240 × 780 |
| [`06-grade-4-estreita.png`](atual/06-grade-4-estreita.png) | Grade 2×2 | 860 × 540 |
| [`07-grade-2-larga.png`](atual/07-grade-2-larga.png) | Grade com 2 (6 sessões → escopo do grupo Trimps) | 1240 × 780 |
| [`08-grade-2-estreita.png`](atual/08-grade-2-estreita.png) | Grade com 2 | 860 × 540 |

### Problemas medidos na sidebar atual

1. **Foco/Grade** são dois `NSButton` dentro de uma caixa cujo recuo não bate com os botões: a caixa sobra 4 pt abaixo e os botões vazam para a direita.
2. **Histórico, Catálogo e Lives** ocupam três botões de largura total, cerca de 90 pt de altura, acima da lista de jogos.
3. **Cabeçalho do grupo**: o domínio fica acima do nome, e o nome trunca cedo (“Evolve Idle — Universo de t…”). O botão `+` aparece como um quadrado cinza vazio sobre a barra de rolagem.
4. **Linha da conta** (32 pt): chave do cofre, `⌘N` e `×` têm largura fixa. O nome trunca em cerca de 19 caracteres e o `×` é cortado pela barra de rolagem em toda janela.
5. A **seleção** é uma faixa azul que passa da borda direita.
6. O **rodapé** tem 72 pt para uma única linha (“Modo local de teste”).
7. A barra de rolagem fica sempre visível, mesmo sem conteúdo para rolar.
8. A **largura** é fixa em 276 pt: 32% da janela mínima de 860 pt.
9. O **ponto de estado** é cinza para sessões ativas. Estado só aparece por texto entre parênteses no nome.

---

## 3. Proposta (`proposta/`)

Fonte versionada: [`fonte/mockup.html`](fonte/mockup.html) + [`mockup.css`](fonte/mockup.css) + [`mockup.js`](fonte/mockup.js). Cada estado é um fragmento de URL, por exemplo `mockup.html#s=grade&n=4&sb=compacta&t=claro&w=860&h=540&anno=1`. A página abre direto no Safari para inspeção.

O PNG 2x é gerado por [`ferramentas/renderizar_mockups.sh`](ferramentas/renderizar_mockups.sh), que usa o WebKit do sistema via [`ferramentas/snapshot.swift`](ferramentas/snapshot.swift), sem rede.

Os dados de teste são os mesmos das capturas. As contas têm estados diferentes:

- `Conta principal com nome bem longo para truncar`: **ativa**;
- `Farm 2`: **ativa** (selecionada);
- `Farm 3 — reserva`: **reconectando 2/3**;
- `Farm 4`: **precisa de login**;
- Trimps `Principal`: ativa;
- Trimps `Alt com nome longo de teste`: **encerrada**.

As leituras de RAM são valores de exemplo para o espaço reservado de #279.

### 3.1 Matriz de estados

Todos os estados existem em claro e escuro. “Larga” = 1240 × 780 pt; “estreita” = 860 × 540 pt, o `setMinSize` atual.

| # | Modo | Sidebar | Janela | Destaque | Claro | Escuro |
| --- | --- | --- | --- | --- | --- | --- |
| 01 | Vazio | expandida | larga | CTA “Abrir jogo… ⌘T” e “Catálogo ⌘K” | [png](proposta/01-vazio-larga-claro.png) | [png](proposta/01-vazio-larga-escuro.png) |
| 02 | Vazio | expandida (220) | estreita | atalho de primeiro uso na sidebar | [png](proposta/02-vazio-estreita-claro.png) | [png](proposta/02-vazio-estreita-escuro.png) |
| 03 | Foco | expandida (244) | larga | seleção, grupo selecionado, 4 estados de sessão | [png](proposta/03-foco-expandida-larga-claro.png) | [png](proposta/03-foco-expandida-larga-escuro.png) |
| 04 | Foco | compacta (56) | larga | trilho + dica com nome, ⌘N e RAM | [png](proposta/04-foco-compacta-larga-claro.png) | [png](proposta/04-foco-compacta-larga-escuro.png) |
| 05 | Foco | oculta (0) | larga | seletor de conta na barra, botão de reabrir | [png](proposta/05-foco-recolhida-larga-claro.png) | [png](proposta/05-foco-recolhida-larga-escuro.png) |
| 06 | Foco | expandida (220) | estreita | **nome mais longo selecionado + ⌘1 + × juntos**, hover em outra linha | [png](proposta/06-foco-expandida-estreita-nome-longo-claro.png) | [png](proposta/06-foco-expandida-estreita-nome-longo-escuro.png) |
| 07 | Foco | compacta | estreita | faixa “Reconectando — tentativa 2 de 3” | [png](proposta/07-foco-compacta-estreita-reconectando-claro.png) | [png](proposta/07-foco-compacta-estreita-reconectando-escuro.png) |
| 08 | Foco | oculta | estreita | faixa “precisa entrar de novo” + **Abrir cofre** | [png](proposta/08-foco-recolhida-estreita-login-claro.png) | [png](proposta/08-foco-recolhida-estreita-login-escuro.png) |
| 09 | Grade 2 | expandida | larga | escopo do grupo selecionado (Trimps) | [png](proposta/09-grade-2-expandida-larga-claro.png) | [png](proposta/09-grade-2-expandida-larga-escuro.png) |
| 10 | Grade 2 | compacta | estreita | lado a lado com nome longo | [png](proposta/10-grade-2-compacta-estreita-claro.png) | [png](proposta/10-grade-2-compacta-estreita-escuro.png) |
| 11 | Grade 4 | expandida | larga | 2×2, nome longo, RAM no cabeçalho, estados no quadro | [png](proposta/11-grade-4-expandida-larga-claro.png) | [png](proposta/11-grade-4-expandida-larga-escuro.png) |
| 12 | Grade 4 | compacta | estreita | 2×2 com 390 × 204 pt por quadro | [png](proposta/12-grade-4-compacta-estreita-claro.png) | [png](proposta/12-grade-4-compacta-estreita-escuro.png) |
| 13 | Grade 4 | expandida | estreita | pior caso: 308 × 204 pt por quadro | [png](proposta/13-grade-4-expandida-estreita-claro.png) | [png](proposta/13-grade-4-expandida-estreita-escuro.png) |

### 3.2 Versões anotadas (áreas clicáveis, seleção, estados e atalhos)

| Arquivo | Estado |
| --- | --- |
| [`a1-foco-expandida-larga-anotada-escuro.png`](proposta/a1-foco-expandida-larga-anotada-escuro.png) | Foco, sidebar expandida: 17 áreas numeradas |
| [`a2-grade-4-expandida-larga-anotada-claro.png`](proposta/a2-grade-4-expandida-larga-anotada-claro.png) | Grade 4: anel de seleção, ⤢ Focar, RAM e estado no quadro |
| [`a3-foco-compacta-estreita-anotada-claro.png`](proposta/a3-foco-compacta-estreita-anotada-claro.png) | Trilho compacto em janela estreita, com dica e faixa de reconexão |
| [`a4-foco-recolhida-larga-anotada-escuro.png`](proposta/a4-foco-recolhida-larga-anotada-escuro.png) | Sidebar oculta: caminho visível para reabrir e trocar de conta |
| [`a5-vazio-larga-anotada-claro.png`](proposta/a5-vazio-larga-anotada-claro.png) | Estado vazio |

### 3.3 Sidebar: antes/depois e anatomia

- [`b1-sidebar-antes-depois.png`](proposta/b1-sidebar-antes-depois.png): a sidebar atual em Grade e em Foco a 860 pt (recortes de [`06`](atual/06-grade-4-estreita.png) e [`04`](atual/04-foco-4-contas-estreita.png), só perfis de teste) ao lado da proposta a 220 pt, com as 9 mudanças.
- [`b2-sidebar-anatomia-claro.png`](proposta/b2-sidebar-anatomia-claro.png) / [`b3-sidebar-anatomia-escuro.png`](proposta/b3-sidebar-anatomia-escuro.png): ampliação 2x com cotas medidas do próprio layout. Na janela mínima, a linha selecionada com o nome mais longo fica com **nome 118 + ⌘N 26 + × 18 pt**, sem corte.

---

## 4. Comportamento proposto

### 4.1 Três estados da sidebar

| Estado | Largura | Conteúdo | Como entrar / sair |
| --- | --- | --- | --- |
| **Expandida** | 244 pt (220 pt com janela < 1000 pt) | Seção “Jogos”, grupos com contas, rodapé da conta selecionada | Padrão. `⌥⌘S` ou o botão do rodapé compacta. |
| **Compacta** (trilho) | 56 pt | Só o essencial: monograma + contador por jogo, contas numeradas 1–4 com ponto de estado, `+` e expandir | `⌥⌘S` ou o botão no pé do trilho expande. A dica (tooltip) mostra nome, ⌘N, estado e RAM. |
| **Oculta** | 0 pt | Nada. O título da barra de ferramentas vira **seletor de conta** (ponto, nome, ⌘N, ⌄). | `⌃⌘S` ou o botão de sidebar alterna entre oculta e o último estado visível. |

- O **botão da sidebar** fica sempre no mesmo ponto, em x = 86 pt (logo após os semáforos), nos três estados. É um `NSToolbarItem` com rótulo acessível “Mostrar barra lateral” / “Ocultar barra lateral”, e repete o item do menu **Visualizar** com `⌃⌘S`. Esse é o caminho visível e acessível para reabrir a sidebar.
- Sem revelar pela borda ao passar o mouse: em Foco, a borda esquerda pertence ao jogo e não pode roubar cliques.
- O estado escolhido é lembrado entre execuções, junto do `view_mode` em `app_state`.
- O comportamento segue o IdleDeck: recolher em dois passos (trilho e depois oculta), um controle fixo para voltar e contas ainda acessíveis por número e atalho no trilho.

### 4.2 Grupo de jogo selecionável e ⌘1–⌘4

- Clicar no cabeçalho do grupo seleciona o jogo, que ganha fundo leve. **⌘1–⌘4 sempre apontam para as contas do grupo selecionado**, na ordem da lista. Só esse grupo mostra os rótulos `⌘N`; os outros grupos ficam sem rótulo. É a mesma regra de escopo que `select_grid_account_ids` já aplica quando há mais de 4 sessões.
- O contador `n/4` fica em âmbar no limite. O `+` do grupo só aparece no hover e some em 4/4.
- Em Grade, os quadros são as contas do grupo selecionado. Os rótulos `⌘N` dos quadros batem com os da sidebar.

### 4.3 Estados da sessão

| Estado | Ponto | Etiqueta na linha | No conteúdo |
| --- | --- | --- | --- |
| Ativa | círculo verde cheio | — | — |
| Reconectando | anel âmbar com centro | `2/3` | faixa âmbar “Reconectando … tentativa 2 de 3 em 5 s” + **Tentar agora** |
| Precisa de login / atenção | círculo vermelho cheio | `Login` | faixa vermelha + **Abrir cofre** |
| Encerrada | anel cinza vazado, nome em cinza | — | (fora da Grade) |

**Abrir cofre** só abre o cofre de login **já existente** da conta (`OpenLoginPanel`, que mostra usuário e nota, nunca a senha). Revelar ou copiar a senha continua exigindo autenticação local. O botão não preenche nada no jogo: o login no jogo continua manual.

A forma do ponto também muda (cheio, anel com centro, vazado), então o estado não depende só da cor. A faixa aparece só quando há ação a tomar e cobre 30 pt do topo do jogo, nunca a lateral.

### 4.4 Leitura de RAM (#279)

O espaço é discreto e não toma largura do nome:

1. no **rodapé** da sidebar expandida, na 2ª linha: “Ativa · RAM 212 MB · 2 h 13 min”;
2. na **dica** da conta no trilho compacto;
3. no **cabeçalho do quadro** na Grade, quando o quadro tem pelo menos 300 pt de largura.

Durante a reconexão, a leitura aparece como “—”.

### 4.5 Barra de ferramentas (sai da sidebar)

| Controle | AppKit | Atalho |
| --- | --- | --- |
| Mostrar/ocultar sidebar | `NSToolbarItem` (botão sem borda, 28 × 28) | `⌃⌘S` (novo) |
| Título / seletor de conta | rótulo em 2 linhas; com sidebar oculta, `NSPopUpButton` | — |
| Foco · Grade | `NSSegmentedControl` (seleção única, 28 pt, rótulos viram ícones abaixo de 720 pt de conteúdo) | `⌘⌥1` · `⌘⌥2` · `⌘G` alterna |
| Catálogo | botão de ícone | `⌘K` |
| Histórico (selo = sessões pedindo atenção) | botão de ícone com selo | `⌘Y` |
| Lives | botão de ícone | `⌘⌥L` |
| Nova aba | botão com borda | `⌘T` |
| Compactar/expandir sidebar | botão no rodapé / pé do trilho | `⌥⌘S` (novo) |
| Contas do grupo | linha / trilho / quadro | `⌘1`–`⌘4`, `⌘[` `⌘]` |
| Encerrar sessão | `×` na linha selecionada ou em hover | `⌘⇧W` |

`⌃⌘S` e `⌥⌘S` não colidem com `APP_SHORTCUTS` em `app/src/layout.rs` (`⌘Q ⌘T ⌘G ⌘⌥1 ⌘⌥2 ⌘Y ⌘K ⌘⌥L ⌘1–⌘4 ⌘[ ⌘] ⌘W ⌘⇧W ⌘M`). `⌃⌘S` é o atalho padrão do macOS para `toggleSidebar:`.

---

## 5. Medidas de referência (pt)

| Elemento | Medida |
| --- | --- |
| Janela mínima | 860 × 540 (atual, mantida) |
| Barra de ferramentas unificada | 52 de altura; semáforos em x 20; botão da sidebar em x 86, 28 × 28 |
| Sidebar | 244 expandida · 220 com janela < 1000 · 56 trilho · 0 oculta |
| Seção “Jogos” | 26 de altura, 11 semibold, cor terciária |
| Cabeçalho do grupo | 30; chevron 12; monograma 18 (raio 5, 9,5 bold branco); nome 13 semibold; contador 11 tabular; `+` 20 × 20 |
| Linha da conta | 28 (raio 6), margem lateral 8, recuo 26, ponto 8 em x 11; nome 13 (semibold na seleção) |
| Etiqueta de estado | 10,5 semibold, padding 1 × 5, raio 4 |
| Atalho ⌘N | 26 × 18, raio 4, 11 tabular; na seleção usa a cor de destaque |
| Botão `×` | alvo 18 × 18, ícone 9 |
| Rodapé | 52; nome 12 semibold + linha 11 com estado, RAM e tempo; botão 28 × 28 |
| Trilho | 56; grupo com 40 de largura e raio 10; monograma 26; conta 30 × 30 (raio 8) com ponto 7 no canto |
| Segmented Foco/Grade | 28 de altura, trilho com padding 2, segmentos com raio 6 |
| Faixa de estado | 30 (26 dentro do quadro), botão 22 |
| Grade | padding 8, espaço 8 (iguais a `GRID_PADDING`/`GRID_GAP`), quadro com raio 10, cabeçalho 28 (= `GRID_TILE_HEADER_HEIGHT`), anel de seleção 2 |
| Área do jogo (Foco) | 996 × 728 (larga, expandida, 75% da janela) · 1240 × 728 (larga, oculta, 93%) · 640 × 488 (estreita, expandida, 67%) · 804 × 488 (estreita, compacta, 84%) |
| Quadro (Grade 4) | 486 × 324 (larga, expandida) · 390 × 204 (estreita, compacta) · 308 × 204 (estreita, expandida) |

As áreas do jogo vêm do próprio layout e aparecem impressas em cada mockup. Para comparar: no app atual, a área do jogo em Foco mede 964 × 752 na janela larga e 584 × 512 na mínima, com a sidebar de 276 pt.

---

## 6. Reprodução e verificação

```sh
# Capturas do app atual (estado isolado; requer Gravação de Tela e Acessibilidade para o terminal)
cd app && cargo build --release --locked && cd ..
python3 docs/design/2026-12-15-foco-grade/ferramentas/capturar_app_atual.py \
  --bin app/target/release/idle-hub --out docs/design/2026-12-15-foco-grade/atual

# Proposta (WebKit do sistema, sem rede, PNG 2x)
docs/design/2026-12-15-foco-grade/ferramentas/renderizar_mockups.sh

# Higiene
git diff --check
```

Resultados desta entrega:

- Capturas: 8/8 estados gravados pelo binário real (`[OK]` para cada arquivo). O processo saiu por `⌘Q` e o diretório de estado temporário foi removido.
- Proposta: 34 PNG renderizados (26 da matriz claro/escuro, 5 anotados, 3 de sidebar) em cerca de 18 s.
- Todos os links deste documento apontam para arquivos existentes (verificação local listada no PR).
- Legibilidade em janela estreita, conferida nos PNG 06, 07, 08, 10, 12, 13 e a3:
  - nome, ⌘N e × cabem juntos na linha selecionada;
  - nomes longos truncam com reticências sem empurrar controles;
  - a Grade 4 a 860 pt mantém quadros de pelo menos 308 × 204 pt com o cabeçalho completo.
- `git diff --check`: sem saída (exit 0).
