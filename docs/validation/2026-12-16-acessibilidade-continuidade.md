# Validação #277 — Acessibilidade e continuidade de sessões após o redesign

**Data:** 16/12/2026  
**Tarefa Oriens:** #277 (depois de #274, #275, #276 e #279)  
**SHA base:** `39aa1a8` (`main`)  
**Ambiente:** macOS 26.6 (25G72), Apple Silicon, Rust 1.100.1, build `release`, aparência do sistema Dark  
**Referências:** [especificação #273](../design/2026-12-15-foco-grade/especificacao.md), [foco, grade e barra de menus](./2026-12-13-foco-grade-barra-menus.md), [abas e perfis isolados](./2026-12-13-abas-perfis-isolados.md), [memória por aba](./2026-12-16-memoria-por-aba.md)

---

## 1. Resumo

O app em `main` passou em tudo o que esta tarefa pede verificar, e nenhuma mudança em `app/src/` foi necessária. As regressões encontradas estavam nas suítes de validação, que não acompanharam mudanças anteriores:

| Suíte | Antes (scripts de `main`, mesmo binário) | Causa | Depois |
| --- | --- | --- | --- |
| `validate_tabs_profiles.py` | **Falhou**: `Timeout aguardando socket` | Abria o app com o serviço de Keychain padrão. Com o vínculo real gravado no Mac, o binário recém-compilado fica parado no pedido de acesso às Chaves (`SecItemCopyMatching`, conferido com `sample`), antes de abrir o socket. | Passou |
| `validate_recovery_history_notifications.py` | **Falhou**: `Timeout aguardando socket` | Mesma causa. | Passou |
| `validate_tabs_profiles.py`, `validate_recovery_history_notifications.py`, `validate_device_linking.py` | **Falhou** (`validate_device_linking.py`): `tabelas SQLite inesperadas: […, 'catalog_snapshot', …]` | A lista de tabelas era anterior ao catálogo (#267), que guarda a última versão publicada pelo hub em `catalog_snapshot`. Não são dados de jogo. As outras duas falhariam no mesmo ponto depois do socket. | Passou |

Correções:

- `validate_tabs_profiles.py` e `validate_recovery_history_notifications.py` passaram a usar o mesmo isolamento das suítes #262/#275/#276/#279: serviços de Keychain e de cofre só de teste, `--skip-activation-for-testing` e hub inalcançável (`http://127.0.0.1:9`). Nenhuma delas depende do hub.
- `validate_device_linking.py`, que já tinha serviço de Keychain próprio, ganhou também o cofre de logins próprio. Antes, ele lia o índice do cofre real.
- As três aceitam `catalog_snapshot` na lista de tabelas. A checagem de que nenhum dado de jogo vaza para o SQLite continua a mesma.
- Nova suíte `app/scripts/validate_accessibility_continuity.py` cobre o que nenhuma outra cobria: o retorno do foco do teclado, o Esc de teclado real, a árvore de acessibilidade real (System Events) e as capturas em Dark Aqua e Aqua (§ 4 a § 6).

## 2. Comandos e resultados (build release)

```sh
cd app
cargo fmt --check                                  # ok
cargo clippy --all-targets --locked -- -D warnings # sem avisos
cargo test --locked                                # 105 testes passaram
cargo build --release --locked
B=target/release/idle-hub
python3 scripts/validate_tabs_profiles.py --bin $B --out /tmp/v261.json                    # exit 0
python3 scripts/validate_focus_grid_menubar.py --bin $B --out /tmp/v262.json               # exit 0
python3 scripts/validate_sidebar_redesign.py --bin $B --out /tmp/v275.json                 # exit 0
python3 scripts/validate_focus_grid_frames.py --bin $B --out /tmp/v276.json                # exit 0
python3 scripts/validate_tab_memory.py --bin $B --out /tmp/v279.json                       # exit 0
python3 scripts/validate_catalog.py --bin $B --out /tmp/v267.json                          # exit 0, 29 verificações
python3 scripts/validate_recovery_history_notifications.py --bin $B --out /tmp/v263.json   # exit 0
python3 scripts/validate_device_linking.py --server-bin ../server/target/debug/idle-hub-server \
  --app-bin $B --database-url postgres://…@127.0.0.1:<porta>/idlehub --out /tmp/v265.json  # exit 0
python3 scripts/validate_accessibility_continuity.py --bin $B --out /tmp/v277.json \
  --shots ../docs/validation/2026-12-16-acessibilidade-continuidade                        # exit 0
```

O vínculo rodou contra um PostgreSQL 17 descartável em contêiner (o mesmo `postgres:17.12-alpine` do CI), recriado vazio a cada execução e removido no fim. Todas as suítes usam `--state-dir` temporário e contas de teste (“Teste A”, “Farm 1”…), sem login real em jogo. Depois das execuções, as Chaves do macOS só tinham o item de vínculo que já existia antes: as suítes não deixam itens de teste.

## 3. Cobertura pedida

| Item | Onde | Resultado |
| --- | --- | --- |
| Abas e perfis: HTTPS, 4 sessões por jogo, limite independente por jogo, reabrir preservando perfis | `validate_tabs_profiles.py` | 4 WebContent distintos; cookies, `localStorage` e IndexedDB isolados; 5ª sessão bloqueada; reabertura restaura grupos, UUIDs e dados |
| Foco ⇄ Grade sem recarregar, barra de menus, minimizar, fechar e reabrir pelo Dock, Sair | `validate_focus_grid_menubar.py` | Mesmos PIDs e WebViews e marcador em RAM intacto; ⌘M e ⌘W mantêm 4/4 sessões progredindo; ⌘Q e Sair encerram 6/6 com exit 0 e sem WebContent órfão |
| Três estados da barra lateral pelo teclado (⌃⌘S, ⌥⌘S) e pelo ponteiro (barra, rodapé, trilho), reabertura e janela estreita | `validate_sidebar_redesign.py` (cenários A e B) | Sem recriar WebViews; o espaço volta ao jogo; em 860 × 540 nada sai da barra nem se sobrepõe; o estado volta após reiniciar |
| Dois jogos: selecionar o grupo muda o alvo de ⌘1–⌘4; posição vazia não seleciona outro jogo | `validate_sidebar_redesign.py` | Com 4 + 2 e com 2 + 2 sessões (Grade cheia), ⌘N numera só o grupo atual, e ⌘3/⌘4 não pulam para o outro jogo. Rótulos da lista, da Grade e do menu batem |
| Quadros da Grade: 1 a 4 sessões × 3 estados da barra × janela estreita/ampla; focar pelo ponteiro e pelo teclado | `validate_focus_grid_frames.py` | 24 combinações sem sobreposição; clique, duplo clique, ⤢, Tab/Espaço e ⌘N + ⌘⌥1 |
| Indicador de RAM (#279): leitura por aba, total, indisponível, amostragem só à vista | `validate_tab_memory.py` | Diferença < 0,5 MiB para `footprint`/`top`; “RAM —” após encerrar; a leitura segue o processo novo |
| RAM compartilhada | testes de unidade `memory::shared_process_is_marked_on_every_tab_and_counted_once` e `labels_distinguish_exclusive_shared_and_unavailable` | Passaram. O WebKit dá um WebContent por perfil, então o estado compartilhado não ocorre com abas isoladas e não dá para provocá-lo pela interface (ver § 7) |
| Troca de conta, atalhos, abertura e encerramento | suítes #261, #262 e #275, e cenário A da #277 | ⌘1–⌘4, ⌘[ / ⌘], ⌘T, ⌘⇧W, Tab/Shift-Tab |
| Histórico | `validate_recovery_history_notifications.py` e cenário A da #277 | ⌘Y/Esc sem recarregar; 25 eventos persistem entre reinícios sem cookies ou query |
| Catálogo | `validate_catalog.py` | 29 verificações, inclusive offline e após reabrir sem o serviço |
| Vínculo | `validate_device_linking.py` | PKCE/state, uso único, corrida 1 × 11, expiração, revogação e continuidade offline |

## 4. Retorno do foco do teclado (cenário A da nova suíte)

Evolve com 2 contas (A, B) e Trimps com 1 (C). Leitura do first responder pelo status após cada passo:

| Passo | Foco depois |
| --- | --- |
| Selecionar A | jogo A |
| ⌘Y → Esc (Histórico) | botão Fechar → jogo A |
| ⌘K → Esc (Catálogo) | botão Fechar → jogo A |
| ⌘T → Esc (Nova aba) | campo de URL → jogo A |
| Teclado na linha de B, Espaço | linha de B → jogo B |
| Linha com o foco, ⌃⌘S duas vezes | botão da barra lateral na barra superior (visível nos dois estados) |
| Linha com o foco, ⌥⌘S duas vezes | “Expandir barra lateral” no trilho → “Compactar barra lateral” no rodapé |
| ⌘2 e depois ⌘⇧W (encerra B, a sessão em foco) | jogo B → jogo A (a seleção passa para A) |
| ⌘1, depois ⌘⌥2 (Grade) | jogo A |
| Clique no cabeçalho do quadro de C, ⌘⌥1 | jogo C nos dois casos |
| Clique na linha de A | jogo A |

**Esc de teclado real (cenário B).** O Esc sintético da automação (`post_key`) não chega ao editor de campo da Nova aba como o de hardware. Por isso o cenário A usa o equivalente de tecla, e o cenário B envia `key code 53` pelo System Events, depois de confirmar que a janela de teste é a da frente. O Esc real fecha a Nova aba e devolve o foco ao jogo. Com o mesmo teste, o build anterior à #274 (`b991f25`) e o de `main` se comportam igual, e ⌘⇧W/⌘1 reais também.

## 5. Árvore de acessibilidade real (cenário C)

O que o VoiceOver recebe foi lido da árvore AX da janela pelo System Events. O status do app não serve aqui, porque só repete o que o próprio app gravou. A leitura cobriu a barra expandida e a compacta, em Foco e em Grade, com 3 sessões:

- Todo botão, botão de rádio e caixa de seleção tem rótulo. Os botões da janela (fechar, minimizar, tela cheia) são identificados pelo subrole.
- Linhas da barra expandida: rótulo com o nome da conta; `AXValueDescription` “ativa, atalho Comando 1, memória 118 MiB”; `AXSelected` só na conta selecionada; dica com estado, ⌘N e RAM.
- Trilho da barra compacta: rótulo “Teste A, Evolve” e valor “ativa, memória 103 MiB, selecionada”; contas de outro jogo sem ⌘N.
- Grupos: valor “2 de 4 contas ativas”, `AXSelected` no grupo atual; botão de recolher com valor “expandido”.
- Grade: cabeçalho de cada quadro (“Teste A, Evolve”, com a dica “Duplo clique para focar”) e ⤢ “Focar Teste A”.
- Barra superior: “Modo de exibição” é `AXRadioGroup` com Foco e Grade; Catálogo, Histórico e Painel de lives são `AXCheckBox` com o estado aberto/fechado; cada controle tem a dica do atalho falado (“Comando K”).

## 6. Aparência clara e escura, janela estreita e ampla

As capturas mostram a janela real, com contas de teste e sem dados pessoais. A aparência do sistema estava em Dark. A Aqua foi forçada só no app, com `NSRequiresAquaSystemAppearance` no domínio `com.idlehub.macos`, que não existia antes e foi apagado no fim, sem mudar a aparência global.

| | Dark Aqua | Aqua |
| --- | --- | --- |
| Foco, barra expandida, 1240 pt | [escuro](2026-12-16-acessibilidade-continuidade/escuro-foco-expandida-larga.png) | [claro](2026-12-16-acessibilidade-continuidade/claro-foco-expandida-larga.png) |
| Grade, barra expandida, 1240 pt | [escuro](2026-12-16-acessibilidade-continuidade/escuro-grade-expandida-larga.png) | [claro](2026-12-16-acessibilidade-continuidade/claro-grade-expandida-larga.png) |
| Grade, barra compacta, 860 pt | [escuro](2026-12-16-acessibilidade-continuidade/escuro-grade-compacta-estreita.png) | [claro](2026-12-16-acessibilidade-continuidade/claro-grade-compacta-estreita.png) |
| Foco, barra expandida, 860 pt | [escuro](2026-12-16-acessibilidade-continuidade/escuro-foco-expandida-estreita.png) | [claro](2026-12-16-acessibilidade-continuidade/claro-foco-expandida-estreita.png) |
| Foco, barra oculta, 860 pt | [escuro](2026-12-16-acessibilidade-continuidade/escuro-foco-oculta-estreita.png) | [claro](2026-12-16-acessibilidade-continuidade/claro-foco-oculta-estreita.png) |

Conferido nas capturas: as duas aparências trocam fundo, placas, etiquetas ⌘N, monogramas e anel do quadro selecionado sem perder contraste. O ✓ fica no canto superior esquerdo do grupo selecionado, como pede a especificação (§ 8.5). Em 860 pt, o seletor de modo mostra só os ícones, o rodapé trunca o jogo antes da RAM e o seletor da barra oculta mostra “Teste A — Evolve · ⌘1 (ativa)”. Nas duas aparências, a RAM aparece no rodapé e no cabeçalho dos quadros com ≥ 300 pt.

## 7. Verificações que dependem de acesso humano

| Verificação | Por que não foi automatizada | O que já está coberto |
| --- | --- | --- |
| Fala do VoiceOver (ordem de leitura com o cursor do VO, rotor, anúncios ao trocar de conta) | Ligar o VoiceOver toma o teclado e o áudio da sessão do usuário | A árvore AX que o VoiceOver lê (§ 5) |
| Anel de foco com “Navegação por teclado” do macOS ligada | É uma preferência global do sistema | Cadeia `nextKeyView`, Tab/Shift-Tab e first responder (#262, #275, § 4) |
| Aparência do sistema trocada de verdade, *Aumentar contraste*, *Reduzir movimento* | Mudam preferências globais | Dark Aqua (sistema) e Aqua (forçada no app), § 6 |
| RAM compartilhada na interface | Cada perfil isolado tem o próprio WebContent | Testes de unidade (§ 3) |
| Permissão real de notificação e abertura do navegador padrão (vínculo, Votar no TopIdle) | Diálogos e janelas do sistema fora do app | As suítes registram a URL (`--capture-browser-url-for-testing`) e o backend de notificação |
| Suspensão e despertar reais do Mac | Exige dormir a máquina | `NSWorkspaceDidWakeNotification` disparada pela suíte #263 |
| Hover do ponteiro e gestos de trackpad | Eventos de dispositivo físico | Cliques reais na fila do AppKit (`pointer_click`) |

## 8. Observações

- **Automação:** `post_key` envia os caracteres como recebe. ⌘⇧W precisa ser enviado como `"W"` com `shift`; com `"w"`, o AppKit entende ⌘W e fecha a janela para a barra de menus.
- **Processos presos:** `validate_tabs_profiles.py`, `validate_focus_grid_menubar.py` e `validate_recovery_history_notifications.py` não encerravam o app quando o socket não abria, porque `__exit__` não roda se `__enter__` falha. Agora encerram. Duas instâncias assim (`ih-261`, `ih-262`, iniciadas às 08:39 por outra sessão) seguiam paradas no pedido de acesso às Chaves durante esta validação. Esta tarefa não as iniciou e não as encerrou.
