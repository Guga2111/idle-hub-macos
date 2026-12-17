# Métricas na barra lateral — RAM por conta, total do app e tempo de sessão

- **Data:** 16/12/2026
- **Escopo (2ª de 4 tarefas do design system):** a barra lateral mostra, sem passar o mouse, a RAM de cada conta ativa, a memória total do Idle Hub e o tempo de sessão de cada conta. Não inclui CPU, outras telas, versão/release nem o servidor.
- **Código:** [`sidebar.rs`](../../../app/src/macos_app/sidebar.rs) (linhas, rodapé fixo, status), [`tab_memory.rs`](../../../app/src/macos_app/tab_memory.rs) (amostragem), [`memory.rs`](../../../app/src/memory.rs) (rótulos), [`recovery.rs`](../../../app/src/recovery.rs) (abertura da sessão e formato do tempo). Tokens: [design system](../2026-12-16-design-system/README.md).

## 1. O que aparece

| Onde | Expandida (244/220 pt) | Compacta (trilho de 56 pt) |
| --- | --- | --- |
| Conta ativa | Linha de 40 pt em duas linhas: nome, etiqueta de estado e ⌘N em cima; **tempo de sessão** sob o nome e **RAM** (`memory::short_label`, ex.: `RAM 412 MiB`, `RAM ⇄ 412 MiB`, `RAM —`) alinhada à direita da coluna do ⌘N | Só na dica e no valor acessível do botão da conta (não há espaço para texto em 32 pt) |
| Conta encerrada | Linha de 28 pt, uma linha, **sem** RAM nem tempo | Sem métricas |
| Total do app | Rodapé fixo **“Memória do Idle Hub · 1.234 MiB”**, acima do vínculo do Mac, fora da lista que rola. A dica e a ajuda acessível trazem a origem (`memory::app_summary`: abas, rede/GPU, lives e o app, e o que ficou de fora) | Não aparece; expanda a barra para ver o total |

Tipografia e cores: `font_tabular(TEXT_XS, Regular)` em `TEXT_SECONDARY` para as métricas da linha e `font_tabular(TEXT_XS, Semibold)` em `TEXT_PRIMARY` para o total, com algarismos de largura fixa.

**Largura reservada.** O tempo de sessão ocupa uma coluna medida pelo maior valor curto (`88 h 88`), e a RAM fica num quadro fixo alinhado à direita, do fim dessa coluna até a coluna do ⌘N. Uma amostra nova muda só o texto dentro desse quadro: nada se desloca. O total ocupa 64 pt (até `99.999 MiB`). Na janela estreita (220 pt), nada trunca. A primeira tentativa reservava a largura de `RAM ⇄ 88.888 MiB`, e o glifo `⇄` (de fonte alternativa) cortava o tempo para `< 1…`; a reserva passou a ser do tempo.

## 2. Tempo de sessão: definição

**Tempo desde que a sessão foi aberta nesta execução do Idle Hub.** Reconexões automáticas (queda de rede, `WebContent` encerrado) e o despertar do Mac **não** zeram o tempo. Encerrar e reabrir a conta, ou reiniciar o app, começa do zero.

Por que esta e não “desde a última reconexão”: para quem deixa contas rodando, a pergunta útil é há quanto tempo a conta está no ar. Uma queda de segundos não deveria apagar essa informação. A reconexão já aparece de outro jeito: etiqueta `1/3` na linha, notificação e histórico (⌘Y).

**Fonte:** o `RecoveryManager`, que já é o dono do ciclo de vida da sessão nesta execução. `register_active_session` (chamado ao criar a WebView da conta) grava `opened_at` quando a sessão é nova ou reaberta depois de encerrada. Encerrar e desligar o app limpam o valor. Nada vai para o SQLite: não há migração de schema, e o valor não existia no histórico (o histórico só tem quedas e reconexões, e `account_profiles.updated_at` muda por outros motivos e sobrevive a reinícios).

**Formato** (`recovery::format_session_elapsed`, em minutos inteiros): `< 1 min`, `12 min`, `2 h 05`, `3 d 04`. Por extenso para o VoiceOver (`spoken_session_elapsed`): “sessão aberta há 2 horas e 5 minutos”.

## 3. Atualização e custo

- Tudo anda no ritmo da amostra de memória já existente (#279): a cada 5 s (tolerância 1 s) e **só com alguma leitura à vista** (`readings_in_view`). Com a barra oculta em Foco, a janela minimizada, oculta ou coberta, o temporizador para; ao voltar, há uma amostra imediata. Nenhuma WebView é recarregada.
- A amostra atualiza as linhas no lugar, sem refazer a lista. O texto só é reescrito quando muda: o tempo, uma vez por minuto; a RAM, quando o valor em MiB muda.
- Custo medido em `validate_tab_memory.py` (4 abas): amostra média de 27 µs (máximo 63 µs) e aplicação na interface de 0,16 ms.

## 4. Acessibilidade

- O VoiceOver lê RAM e tempo no **valor** do botão da conta, junto ao nome. Exemplo: *“Farm 1, ativa, atalho Comando 1, memória 115 MiB, sessão aberta há 1 minuto”*. No trilho, o valor termina com “, selecionada” quando for o caso.
- As legendas visíveis da 2ª linha são decorativas (fora da árvore AX), para não haver leitura em dobro.
- Sem notificação de acessibilidade a cada amostra. O valor só é reescrito quando o texto muda, e o VoiceOver lê o valor atual ao chegar à conta, sem anúncios repetidos.
- O total do rodapé é lido como “Memória do Idle Hub, 1.234 MiB”, com a origem do número na ajuda (`AXHelp`).

## 5. Validação

Build release, estado isolado (`--state-dir` temporário, Keychain só de teste, hub inalcançável) e **`--no-activate-for-testing`** (seção 6).

| Script | Resultado |
| --- | --- |
| `validate_tab_memory.py` | Passou. Quatro sessões: a RAM da linha é igual à leitura. Abas e app ficam a menos de 0,5 MiB de `footprint -p`/`top` (ex.: aba 90,7 vs 91,0 MiB; app 36,6 vs 37,0 MiB). A soma das abas bate com o `footprint`. O total do rodapé é igual a `format_mib(total)`, e a dica é igual a `app_summary`. O tempo passou de `< 1 min` a `1 min` aos 65 s, sem refazer a lista. A reconexão após encerrar o WebContent manteve `opened_at`. Conta encerrada não mostra métricas. Barra oculta, janela minimizada e janela oculta param a amostragem. |
| `validate_sidebar_redesign.py` | Passou. Agora também confere: 2ª linha só nas contas ativas da lista expandida (40 pt; encerradas 28 pt), nenhuma peça sobreposta nos dois eixos (`ram` e `session` incluídas), rodapé da memória visível só na expandida, sem truncar e sem cobrir a lista, em 860 × 540 e 1240 × 780. |
| `validate_accessibility_continuity.py` | Saída 0. Cenário A (20 passos de foco do teclado) passou sem ativar o app. Os cenários B (Esc de hardware) e C (árvore AX pelo System Events) ficaram **registrados como pulados**, não aprovados. A janela de teste, sem ativação, ficou fora do Space em uso (o dono estava com um app em tela cheia), e o System Events não a enxerga. Eles rodam com `--real-screen`, no fim e numa execução curta que ativa o app. O valor acessível com RAM e tempo foi conferido pelo `validate_tab_memory.py` (via status do app). Na árvore AX real, ele **ainda não foi conferido** nesta tarefa. |

## 6. Testes sem tirar o foco de quem usa o Mac

`--no-activate-for-testing` (só para suítes locais, desligada por padrão) mostra a janela com `orderFront`, sem `makeKeyAndOrderFront` nem `activateIgnoringOtherApps`. O app ativo e o teclado continuam com o usuário. Como a janela pode ficar atrás das outras ou em outro Space, a decisão de leitura à vista **ignora só a cobertura** com essa flag; oculta, minimizada e barra oculta continuam pausando a amostragem. O status informa `window_occlusion_ignored_for_testing`. Por isso, a pausa por janela **coberta** (validada na #279) não é reexercitada nestas execuções.

O `IdleHub` das suítes usa a flag por padrão, e o `front()` deixou de ativar o app pelo System Events. As capturas são da janela pelo ID (`screencapture -l`) e saem completas mesmo com ela atrás das outras.

## 7. Capturas

Geradas com [`../2026-12-16-design-system/ferramentas/capturar.py`](../2026-12-16-design-system/ferramentas/capturar.py) a partir do build release, com o mesmo isolamento. O tema claro é forçado só no app, e o domínio `com.idlehub.macos` é apagado ao fim (conferido). Perfis: Evolve com nome longo (3 contas, uma encerrada) e Trimps (1 conta), com Farm 2 selecionada.

| Estado | Claro | Escuro |
| --- | --- | --- |
| Foco, expandida, larga (1240 × 780) | [png](capturas/claro-foco-expandida-larga.png) | [png](capturas/escuro-foco-expandida-larga.png) |
| Foco, expandida, estreita (860 × 540) | [png](capturas/claro-foco-expandida-estreita.png) | [png](capturas/escuro-foco-expandida-estreita.png) |
| Foco, compacta, larga | [png](capturas/claro-foco-compacta-larga.png) | [png](capturas/escuro-foco-compacta-larga.png) |
| Grade, expandida, larga | [png](capturas/claro-grade-expandida-larga.png) | [png](capturas/escuro-grade-expandida-larga.png) |
| Grade, compacta, estreita | [png](capturas/claro-grade-compacta-estreita.png) | [png](capturas/escuro-grade-compacta-estreita.png) |
