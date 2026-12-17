# Validação #279 — Consumo de memória por aba

**Data:** 16/12/2026  
**Tarefa Oriens:** #279 (depende de #275 e #276)  
**SHA base:** `a9b937c` (`main`)  
**Ambiente:** macOS 26.6 (25G72), Apple Silicon, Rust 1.100.1, build `release`  
**Referências:** [especificação #273 § 7 e § 8.7](../design/2026-12-15-foco-grade/especificacao.md), [validação #260 — medição do WebKit](./2026-12-13-webkit-isolamento-segundo-plano.md)

---

## 1. Resumo

Cada aba de jogo ativa mostra a memória física do processo WebContent que a renderiza, em MiB:

| Onde | O que aparece |
| --- | --- |
| Rodapé da barra lateral expandida (conta selecionada) | 2ª linha “estado · RAM 412 MiB · jogo”. O jogo trunca primeiro; o estado encurta antes da RAM (#273 § 8.7). Dica: origem do valor e memória medida do app. |
| Cabeçalho do quadro da Grade | “RAM 412 MiB” junto ao ⤢ em quadros com ≥ 300 pt. Sem espaço para etiqueta de estado e RAM, a RAM sai primeiro. |
| Linhas da lista e contas do trilho | Valor acessível (“ativa, atalho Comando 1, memória 412 MiB”) e dica (“… · RAM 412 MiB” + origem). |
| Total “n ativas” da barra lateral | Dica e ajuda acessível: “Memória medida do Idle Hub: … — soma dos processos medidos: abas …, serviços compartilhados (rede e GPU, quando informados) …, app …”, com o que ficou de fora (§ 2). |
| Socket de controle (`status.memory`) | Leituras por aba, memória medida do app (com `unmeasured`, `unassociated_tabs` e `shared_services_reported`) e custo da amostragem. |

Leituras especiais:

- **Compartilhada:** se o mesmo WebContent atende mais de uma aba (ou a aba e o painel de lives), cada aba mostra o valor do processo inteiro como compartilhado: “RAM ⇄ 412 MiB” no rodapé, “RAM 412 MiB compartilhada” no quadro e “processo compartilhado com outra aba” no valor acessível. O total do app conta o processo uma vez.
- **Indisponível:** “RAM —” e “memória indisponível”, com o motivo na dica, nos casos sem associação (WebKit sem a SPI), sem processo (encerrado, recarregando) ou sem medição (o sistema recusou).
- **Conta encerrada:** sem leitura. Fechar a aba apaga a leitura dela na hora.

## 2. Método

**Associação aba → processo.** Cada `WKWebView` informa o PID do próprio WebContent (`_webProcessIdentifier`) e dos serviços que usa (`_networkProcessIdentifier`, `_gpuProcessIdentifier`). São SPIs do WebKit. Cada chamada passa antes por `respondsToSelector:`. Sem a SPI, a leitura fica indisponível, e não há heurística por nome de processo. O código de diagnóstico que já lia o PID (`terminate_web_content` e o status) passou a usar o mesmo helper (`macos_app/tab_memory.rs::webkit_process`).

**Medição.** `proc_pid_rusage(pid, RUSAGE_INFO_V2)` → `ri_phys_footprint`, em `app/src/memory.rs::phys_footprint`. É a grandeza da coluna “Memória” do Monitor de Atividade, de `top -stats mem` e de `footprint -p`. Funciona sem privilégio para processos do mesmo usuário, como os WebContent do app. Para processos de outro usuário, devolve `EPERM`, e a leitura fica indisponível. O app não usa `task_for_pid`, entitlement nem sudo.

**Atribuição** (`memory::attribute`, função pura com testes). Cada PID distinto é medido uma vez por amostra, e o resultado é atribuído assim:

- abas: o WebContent de uma aba só é exclusivo; o usado por várias é compartilhado;
- painel de lives: o WebContent que não é de nenhuma aba entra só no total;
- rede e GPU: entram no total como serviços compartilhados, nunca na leitura de uma aba;
- app: o próprio processo entra no total;
- o total soma cada processo **medido** uma vez. Por isso o resumo diz “Memória medida do Idle Hub … soma dos processos medidos”, não “total”, e informa o que ficou de fora:
  - “n aba(s) sem processo associado ficaram fora”: aba sem PID, seja porque o WebKit não tem o seletor, seja porque a aba está sem processo;
  - “n processo(s) sem medição ficaram fora”: PID conhecido, mas o sistema recusou a medição;
  - “rede e GPU não informados pelo WebKit”: nenhum serviço compartilhado tem PID. Se só um dos dois for informado, o resumo diz “rede e GPU, quando informados”, porque a ausência de um deles não é detectável.

**Amostragem.** A amostra roda a cada 5 s, com tolerância de 1 s, no laço principal. Só ali as WebViews podem ser lidas. Ela só lê PIDs e faz uma chamada de sistema por processo, sem recarregar ou tocar as páginas. A RAM é atualizada no lugar:

- **Barra lateral:** valores acessíveis, dicas e rodapé mudam sem refazer a lista, então o foco do teclado e o do VoiceOver ficam onde estavam.
- **Depois desta validação:** a barra lateral expandida passou a mostrar a RAM em cada conta ativa (2ª linha), o tempo de sessão e a memória total do app num rodapé fixo. A dica do total saiu do contador “N ativas”. Veja [`docs/design/2026-12-16-metricas-sidebar`](../design/2026-12-16-metricas-sidebar/README.md).
- **Grade:** os rótulos mudam sem novo layout. O layout só é refeito quando a largura do rótulo muda.

O temporizador só existe com alguma leitura à vista (`memory::readings_in_view`). A janela precisa estar visível, não minimizada e não coberta (`occlusionState`), com uma aba ativa e a barra lateral visível ou a Grade à mostra. Fora disso, o temporizador é invalidado. Ao voltar, ou quando uma aba abre, fecha, termina de navegar ou perde o processo, a amostra sai na próxima volta do laço, sem esperar 5 s.

## 3. Resultados (build release, `app/scripts/validate_tab_memory.py`)

```sh
cd app
cargo build --release --locked
python3 scripts/validate_tab_memory.py --bin target/release/idle-hub --out /tmp/validation_279.json --shots <dir>
# === Cenário A: quatro sessões do mesmo jogo ===            [OK]
# === Cenário B: outro grupo, encerramento e troca de processo === [OK]
# === Cenário C: amostragem só com leitura à vista ===       [OK]
```

A janela de teste precisa aparecer na tela. Coberta, ela não tem leitura à vista e não amostra, como esperado. Por isso o script a traz para a frente com System Events (`front`).

### 3.1 Quatro sessões do mesmo jogo (Evolve)

Cada aba tem o próprio WebContent. A leitura de cada uma é do PID informado pela WebView dela (`web_content_pid` no status), e o mesmo valor aparece no quadro, na linha, no trilho e no rodapé.

**Comparação com o macOS** (mesmo PID, leituras feitas segundos depois da amostra):

| Conta | PID | Idle Hub | `footprint -p` | `top` MEM | `ps` RSS |
| --- | --- | --- | --- | --- | --- |
| Farm 1 | 42315 | 84,7 MiB | 85 MB | 85M | 129,6 MiB |
| Farm 2 | 42316 | 86,0 MiB | 86 MB | 86M | 132,2 MiB |
| Farm 3 | 42317 | 86,3 MiB | 86 MB | 86M | 134,0 MiB |
| Farm 4 | 42319 | 86,1 MiB | 86 MB | 86M | 133,8 MiB |

A diferença para `footprint`/`top` fica abaixo de 0,5 MiB, que é o arredondamento dessas ferramentas. O script aceita até max(16 MiB; 10%) por causa da defasagem de tempo. O RSS de `ps` é outra grandeza: conta páginas residentes compartilhadas, como as bibliotecas do sistema, e por isso fica acima. Não serve como referência.

**Valor da sessão certa.** O script alocou e tocou 256 MiB em JavaScript na aba Farm 3. Na amostra seguinte, a variação foi:

| Farm 1 | Farm 2 | Farm 3 | Farm 4 |
| --- | --- | --- | --- |
| +10,9 MiB | +11,9 MiB | **+266,6 MiB** | +11,3 MiB |

As outras abas variaram só o que o jogo variou sozinho no intervalo.

**Janela e barra.** O script repetiu as verificações em 1240 × 780 (barra expandida) e em 860 × 540 (barra expandida e compacta), além de 1240 com a barra compacta. A suíte de quadros da #276 (`check_grid`) não achou peça sobreposta, agora com a peça `ram`. Nas quatro combinações, todos os quadros tinham pelo menos 300 pt e mostraram a RAM; o script exige o rótulo em quadros de 300 pt ou mais e a ausência dele abaixo disso. No rodapé de 220 pt, a linha ficou “Ativa · RAM 102 MiB · Evol…”: o jogo truncou e a RAM ficou inteira. Capturas:

- [grade 1240, barra expandida](2026-12-16-memoria-por-aba/grade-4-larga-expandida.png)
- [grade 860, barra expandida](2026-12-16-memoria-por-aba/grade-4-estreita-expandida.png) (Farm 3 com os 256 MiB)
- [grade 860, barra compacta](2026-12-16-memoria-por-aba/grade-4-estreita-compacta.png)
- [Foco com o rodapé](2026-12-16-memoria-por-aba/foco-rodape-larga.png)

**Memória medida do app** (exemplo da execução): “Memória medida do Idle Hub: 808 MiB — soma dos processos medidos: abas 676 MiB, serviços compartilhados (rede e GPU, quando informados) 87 MiB, app 45 MiB”. O script confere o início do texto, que `tabs_bytes` é a soma das abas e que o total é a soma das quatro partes. O caso sem associação (WebKit sem os seletores: nenhuma aba nem serviço com PID, só o app medido) está nos testes unitários (`webkit_without_selectors_says_what_the_sum_leaves_out`).

**Fechar uma aba.** Depois de `close_session`, o status não tem mais a leitura da aba fechada, já na resposta. A linha dela (“Encerrada”) não tem RAM na dica nem no valor acessível, e as outras três continuam com as próprias leituras.

**Nada recarregou.** O `webview_instance_id` das WebViews ficou igual do começo ao fim, e o marcador só em RAM JS (`window.__ih276`) sobreviveu em todas.

### 3.2 Outro grupo, encerramento e troca de processo

Com duas abas do Evolve e duas do Trimps, a leitura de cada aba segue o próprio PID nos dois grupos (Evolve ~86 MiB, Trimps ~30 MiB). [Captura](2026-12-16-memoria-por-aba/grade-dois-grupos.png).

`terminate_web_content` encerrou o WebContent de Trimps “Alt 2” (PID 42520). A leitura virou “RAM —” na hora: valor acessível “memória indisponível” e dica “RAM indisponível: a aba está sem processo agora”. A recuperação (#262) recarregou a aba no processo 42572, e a leitura passou a ele na amostra seguinte, ainda exclusiva e igual ao `web_content_pid` do status. Num teste avulso, “RAM —” durou cerca de 2 s, de 0 s a 2,1 s, até o processo novo assumir.

### 3.3 Amostragem só com leitura à vista

| Situação | Resultado |
| --- | --- |
| Foco com a barra oculta | temporizador parado, nenhuma amostra em 7,5 s |
| Grade com a barra oculta | amostra em 0,03 s |
| Janela minimizada | parado, nenhuma amostra em 7,5 s |
| Janela de volta | amostra em 0,73 s, incluindo trazer a janela à frente |
| Janela oculta na barra de menus | parado |
| Janela visível de novo | amostra em 0,18 s |
| Janela coberta por outra (ocorreu sem querer na primeira execução) | `in_view = false`, nenhuma amostra |

### 3.4 Leitores de tela

Com a Grade e a barra expandida, o script leu a árvore de acessibilidade real do processo pela API `AXUIElement`, a mesma que o VoiceOver usa (`AXIsProcessTrusted = true`):

```
AXButton | Farm 1 | ativa, atalho Comando 1, memória 91 MiB | Farm 1 — Ativa · ⌘1 · RAM 91 MiB / RAM 91 MiB — memória física do processo WebContent 44275, só desta aba
AXGroup  | Quadro 2: Farm 2 | ativa, memória 91 MiB, selecionado |
AXButton | Farm 2, Evolve | ativa, atalho ⌘2, memória 91 MiB | Farm 2 — Evolve · Ativa · ⌘2. Duplo clique para focar / RAM 91 MiB — …
AXStaticText (total) | ajuda: Memória medida do Idle Hub: 299 MiB — soma dos processos medidos: abas 179 MiB, serviços compartilhados (rede e GPU, quando informados) 77 MiB, app 43 MiB
```

Com a barra compacta: `AXButton | Farm 1, Evolve | ativa, memória 107 MiB`. A seleção continua no fim do valor (“…, selecionada” e “…, selecionado”), como as suítes #275 e #276 esperam. A ordem de leitura com o VoiceOver ligado não foi conferida de ouvido nesta execução.

## 4. Custo da amostragem (para #278)

Os números vêm de `status.memory.sampling`, nas mesmas execuções:

| Execução | Processos por amostra | Amostra (média / máx.) | Atualização da interface (última) |
| --- | --- | --- | --- |
| 4 abas (A) | 6 | 41 µs / 85 µs | 343 µs |
| 4 abas em 2 grupos (B) | 7 | 29 µs / 70 µs | 279 µs |
| 1 aba (C) | 4 | 21 µs / 39 µs | 202 µs |

- A amostra inclui ler os PIDs das WebViews e uma chamada `proc_pid_rusage` por processo distinto: no máximo 85 µs. A atualização inclui valores acessíveis, dicas, o rodapé com a medida do texto e os rótulos dos quadros: 0,2–0,4 ms em regime. A primeira, com layout, chegou a 1,2 ms num teste avulso.
- Com ~0,4 ms a cada 5 s, o laço principal fica ocupado menos de 0,01% do tempo. Isso não bloqueia a interface nem compete com os jogos, que rodam nos próprios WebContent.
- Fora de vista, o custo é zero: o temporizador não existe. Com ele ativo, a tolerância de 1 s deixa o sistema agrupar os disparos.

## 5. Verificações

Em `app/`, Rust 1.100.1:

```sh
cargo fmt --check                                   # ok
cargo clippy --all-targets --locked -- -D warnings  # ok
cargo test --locked                                 # 105 passed (10 novos em memory.rs; layout com a peça RAM)
cargo build --release --locked                      # ok
python3 scripts/validate_tab_memory.py --bin target/release/idle-hub ...       # passou (3 cenários)
python3 scripts/validate_focus_grid_frames.py --bin target/release/idle-hub ...  # passou (#276, sem regressão)
python3 scripts/validate_sidebar_redesign.py --bin target/release/idle-hub ...   # passou (#275, sem regressão)
```

No Mac local, o `cargo build --release` avisa que o `rust-objcopy` do toolchain 1.100.1 não achou `libLLVM.dylib` ao tirar os símbolos. É um problema da instalação local e não afeta o binário nem a CI.

## 6. Limitações

- **SPIs do WebKit e macOS 14.** `_webProcessIdentifier`, `_networkProcessIdentifier` e `_gpuProcessIdentifier` são privadas. O app confere cada uma com `respondsToSelector:` antes de chamar. Sem o seletor, a aba mostra “RAM —” (“o WebKit desta versão do macOS não informa o processo da aba”), e o resumo diz que ela e os serviços ficaram fora da soma medida. A verificação em execução foi só no macOS 26.6. A CI (macos-15) roda só os testes unitários, não a interface. **O macOS 14, versão mínima do app, não foi validado em execução:** a presença dos seletores ali não foi conferida, e o comportamento esperado sem eles é o fallback acima, coberto por teste unitário.
- **Processo compartilhado.** Não foi reproduzido no app real. Cada sessão tem o próprio `WKWebsiteDataStore`, o painel de lives também, e o WebKit não divide WebContent entre stores diferentes. A atribuição e os rótulos estão cobertos por testes unitários (`memory.rs`), e a interface usa as mesmas funções de texto.
- **O que a leitura da aba não inclui.** Rede e GPU servem todas as abas e não são divididos entre elas. Ficam só no total, e a dica deixa isso explícito. Outros processos auxiliares que a WebView não informa ficam fora do total.
- **Grandeza.** `phys_footprint` é a memória suja do processo, incluindo a comprimida, como no Monitor de Atividade. Não é RSS. Memória de GPU compartilhada não entra.
- **Atualização.** A leitura tem até 5 s, com tolerância de 1 s. Com a janela coberta ou oculta, nada atualiza, e a leitura volta na hora quando a janela reaparece. No trilho, a RAM fica só na dica e no valor acessível, como manda a especificação. Em quadros com menos de 300 pt, ou com etiqueta de estado sem espaço para as duas, a RAM fica só no valor acessível e na dica.
