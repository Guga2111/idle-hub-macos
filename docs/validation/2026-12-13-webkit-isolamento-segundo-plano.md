# Validação #260 — Isolamento, execução em segundo plano e consumo do WebKit no macOS

**Data:** 13/12/2026  
**Tarefa Oriens:** #260 (Projeto 5 — Idle Hub para macOS, Objetivo 32)  
**SHA base:** `a83fc42` (`main`)  
**Documento de referência:** [Desenho da primeira versão](../plans/2026-12-13-idle-hub-macos-design.md)

---

## 1. Resumo executivo e decisão técnica

O protótipo mínimo em **Rust + AppKit + WebKit** (`app/`) foi construído, compilado e validado em Apple Silicon (**Apple M4, 16 GB RAM, macOS 26.6**). Todos os três critérios de aceite da tarefa #260 foram comprovados empiricamente:

1. **Isolamento persistente na mesma origem (`WKWebsiteDataStore` por UUID):** quatro sessões abertas simultaneamente na mesma origem (`http://127.0.0.1:47821`) mantiveram cookies `HttpOnly`, cookies JS (`document.cookie`), `localStorage` e `IndexedDB` completamente separados após alternar todas as vistas (incluindo grade 2×2) e após reiniciar o processo do app em modo somente leitura (`--verify-only`, zero gravações). Os quatro diretórios de perfil foram persistidos individualmente em `~/Library/WebKit/com.idlehub.webkit-probe/WebsiteDataStore/<UUID>/`.
2. **Execução em segundo plano e descoberta arquitetural crítica:**
   - A política padrão do WebKit (`WKInactiveSchedulingPolicy::Suspend` + App Nap padrão) **congelou 3 das 4 sessões** em `0,00 Hz` (tanto `setInterval` quanto `Web Worker`), inviabilizando um hub multi-conta sem configuração explícita.
   - A combinação **`WKInactiveSchedulingPolicy::None` + `NSProcessInfo` (`UserInitiatedAllowingIdleSystemSleep`) + `webview.setHidden(true)` ao ocultar a janela (`window.orderOut`)** manteve **100% das 4 sessões ativas** (`Web Worker` a ~1,0 Hz e `setInterval` a ~0,5–0,6 Hz) em todos os estados (visível, minimizado e barra de menus sem janela), enquanto zerou `requestAnimationFrame` (`0,0 fps`) fora de tela — reduzindo CPU em segundo plano de **45,82% para 4,03% (-91,2%)** e impacto energético (`POWER`) de **56,26 para 6,28 (-88,8%)** em carga Canvas 2D.
3. **Jogo real multi-conta e aprovação do WebKit para o MVP:** quatro sessões simultâneas e isoladas de **Evolve Idle** (`https://pmotschmann.github.io/Evolve/`) mantiveram saves independentes após reinício completo, continuaram progredindo em segundo plano sem janela (barra de menus) e consumiram **~9,3% de 1 núcleo CPU**, **~603 MiB de memória física total** (app + todos os processos WebKit) e **Energy Impact 11,4**.

**Decisão:** manter **AppKit + WebKit nativo do sistema** como motor do MVP (sem migrar para CEF), aplicando obrigatoriamente `WKWebsiteDataStore(forIdentifier:)`, `WKInactiveSchedulingPolicy::None`, asserção de atividade `NSActivityOptions::UserInitiatedAllowingIdleSystemSleep` e ocultação explícita das `WKWebView`s (`setHidden(true)`) ao fechar a janela para a barra de menus.

---

## 2. Ambiente e arquitetura do protótipo

### 2.1 Hardware e software de medição

| Item | Valor observado |
| --- | --- |
| Hardware | Apple M4 (10 núcleos: 4 desempenho + 6 eficiência), 16,0 GB RAM (`arm64`) |
| Sistema operacional | macOS 26.6 (build `25G72`) |
| SDK macOS | CommandLineTools `MacOSX15.2.sdk` (também presente `MacOSX14.5.sdk`; alvo mínimo `LSMinimumSystemVersion = 14.0`) |
| Toolchain Rust | `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1`, `rustfmt 1.11.0-stable`, `clippy 0.1.100` |
| Bindings nativos | `objc2 0.6.5`, `objc2-foundation 0.3.2`, `objc2-app-kit 0.3.2`, `objc2-web-kit 0.3.2`, `block2 0.6.2` |

### 2.2 Componentes entregues em `app/`

- `app/Info.plist` e `app/build.rs`: embutem `CFBundleIdentifier = com.idlehub.webkit-probe` e `LSMinimumSystemVersion = 14.0` na seção `__TEXT,__info_plist` do binário Mach-O para garantir persistência estável dos perfis `WKWebsiteDataStore` em `~/Library/WebKit/com.idlehub.webkit-probe/`.
- `app/src/profile.rs`: gera e persiste 4 perfis (`conta-1` a `conta-4`) com UUID v4 fixo em `profiles.json`.
- `app/src/probe_server.rs`: servidor HTTP local embutido (`127.0.0.1:47821`, porta fixa para preservar a mesma origem entre reinícios) que serve a página de sonda controlada, grava/lê cookies `HttpOnly` e JS, `localStorage`, `IndexedDB`, e coleta telemetria periódica (`setInterval`, `Web Worker`, `requestAnimationFrame` e `document.visibilityState`). Não expõe nenhum comando interno do hub.
- `app/src/macos_app.rs`: camada AppKit + WebKit com janela mínima, alternância de vistas (sessões 1–4 e grade 2×2), `NSStatusItem` na barra de menus, fechamento interceptado via `windowShouldClose:` (mantendo o app e as sessões vivos em segundo plano), `WKWebsiteDataStore::dataStoreForIdentifier`, `WKInactiveSchedulingPolicy` configurável e asserção `NSProcessInfo` contra App Nap sem bloquear a suspensão ociosa do Mac.
- `app/src/control.rs`: canal local de automação via socket Unix (completamente isolado da camada HTTP/WebKit) usado pela suíte de medição reproduzível.
- `app/scripts/measure_webkit.py`: orquestrador das três suítes (`isolation`, `matrix`, `real-game`).

### 2.3 Metodologia de medição

- **Atribuição de processos WebKit:** combina os PIDs retornados diretamente pelas `WKWebView`s (`_webProcessIdentifier` protegido com `respondsToSelector:`) com o snapshot diferencial de processos `com.apple.WebKit.{WebContent,Networking,GPU}` criados após a inicialização do protótipo.
- **CPU e memória física (`phys_footprint`):** coletados via chamada de kernel `proc_pid_rusage(pid, RUSAGE_INFO_V4)` calibrada com `mach_timebase_info` (`125/3` ns/tick no Apple M4), reportando a mesma métrica de memória física exibida pelo Monitor de Atividade do macOS (`ri_phys_footprint`). CPU % segue a convenção do macOS (`100% = 1 núcleo`).
- **Impacto energético (`POWER`) e wakeups:** coletados sem privilégios de `root` via `/usr/bin/top -l <N> -s 1 -stats pid,command,cpu,mem,power,idlew` (descartando a primeira amostra cumulativa e tirando média sobre 12 segundos em regime estacionário após 5–8 s de estabilização), complementados por `ri_pkg_idle_wkups/s` do `proc_pid_rusage`. Observação: `powermetrics` exige `sudo`, portanto `top` `POWER` (mesmo índice Energy Impact do Monitor de Atividade) + `idle_wakeups/s` foi utilizado como métrica reproduzível em ambiente de usuário padrão.

---

## 3. Comandos executados e resultados de build, lint, formatação e testes

Todos os comandos foram executados a partir de `app/` no worktree da tarefa:

```sh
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
| `cargo test` | Passou (exit 0) | `10 passed; 0 failed` (`config`, `profile`, `telemetry`, `probe_server`, `control`) |
| `cargo build` | Passou (exit 0) | Compilação `dev` limpa com `Info.plist` embutido |
| `cargo build --release` | Passou (exit 0) | Binário otimizado `app/target/release/idle-hub-webkit-probe` usado nas medições |

---

## 4. Evidência de isolamento entre os 4 perfis (Critério 1)

**Comando executado:**

```sh
python3 app/scripts/measure_webkit.py isolation \
  --bin app/target/release/idle-hub-webkit-probe \
  --out isolation_final.json
```

**Protocolo em duas execuções independentes na mesma origem (`http://127.0.0.1:47821`):**

1. **Execução 1 (`seed=1`, `boot1 = b422fed1f2e0473bacd5a13feb28f1e3`):** abre 4 `WKWebView`s simultâneas, cada uma vinculada ao seu UUID persistente em `WKWebsiteDataStore::dataStoreForIdentifier`. Cada perfil grava seu próprio cookie `HttpOnly` (`idle_hub_httponly`), cookie JS (`idle_hub_client`), `localStorage` e `IndexedDB`. Em seguida, o teste alterna todas as vistas (`Sessão 2 → Sessão 3 → Sessão 4 → Grade 2×2 → Sessão 1`) validando ausência de contaminação a cada troca, e encerra o processo completamente (`quit`).
2. **Execução 2 (`--verify-only` / `seed=0`, `boot2 = bd6034b53cae469187eae3a2702db11c`):** reinicia o processo reutilizando o mesmo `profiles.json` sem passar tokens na URL e **sem efetuar nenhuma gravação** em cookies, `localStorage` ou `IndexedDB`. Cada sessão apenas lê o que o WebKit persistiu e envia telemetria; as vistas são alternadas novamente (`Sessão 3 → Sessão 4 → Sessão 2 → Sessão 1`).

### 4.1 Resultado consolidado por perfil após reinício (`--verify-only`)

| Perfil | UUID persistente (`WKWebsiteDataStore`) | Cookie `HttpOnly` recebido pelo servidor | `document.cookie` | `localStorage` (`boot_origin` / ticks) | `IndexedDB` (`boot_origin` / ticks) | Diretório WebKit em disco |
| --- | --- | --- | --- | --- | --- | --- |
| `conta-1` | `218a7506-39bf-470c-928e-8e950c24b574` | `conta-1:tok-1-218a7506` | `idle_hub_client=conta-1:tok-1-218a7506` | `b422fed1` (Run 1) / `12` | `b422fed1` (Run 1) / `12` | Confirmado em `WebsiteDataStore/218a7506-...` |
| `conta-2` | `df066cfe-5161-4b4b-b326-9f2988e544f7` | `conta-2:tok-2-df066cfe` | `idle_hub_client=conta-2:tok-2-df066cfe` | `b422fed1` (Run 1) / `12` | `b422fed1` (Run 1) / `12` | Confirmado em `WebsiteDataStore/df066cfe-...` |
| `conta-3` | `abbbd972-e8cc-434e-9900-d814a5fb261d` | `conta-3:tok-3-abbbd972` | `idle_hub_client=conta-3:tok-3-abbbd972` | `b422fed1` (Run 1) / `11` | `b422fed1` (Run 1) / `9` | Confirmado em `WebsiteDataStore/abbbd972-...` |
| `conta-4` | `0c6651b1-0268-4fc0-9a19-5d8cdb841da9` | `conta-4:tok-4-0c6651b1` | `idle_hub_client=conta-4:tok-4-0c6651b1` | `b422fed1` (Run 1) / `12` | `b422fed1` (Run 1) / `12` | Confirmado em `WebsiteDataStore/0c6651b1-...` |

**Conclusão do Critério 1:** `PASSED_ALL = true`, `boot_origin_preserved_across_restart = true`, 0 colisões ou vazamentos entre perfis, com 4 processos `com.apple.WebKit.WebContent` distintos (1 por conta) e 4 diretórios `WebsiteDataStore/<UUID>` persistidos em disco.

---

## 5. Medições de CPU, memória e impacto energético (Critério 2)

**Comando executado:**

```sh
python3 app/scripts/measure_webkit.py matrix \
  --bin app/target/release/idle-hub-webkit-probe \
  --sample-secs 12 \
  --out matrix_v2.json
```

### 5.1 Matriz principal — 0, 1 e 4 sessões (`WKInactiveSchedulingPolicy::None`, anti-App-Nap ativo, `setHidden(true)` ao fechar janela)

| Sessões | Estado da janela | Processos WebKit associados | CPU App (%) | CPU WebKit (%) | **CPU Total (%)** | Mem App (MiB) | Mem WebKit (MiB) | **Mem Total (MiB)** | **Energy Impact (`POWER`)** | Idle wakeups (/s) | Execução JS observada (`interval` / `worker` / `rAF`) |
| ---: | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| **0** | Visível / foco | nenhum | 0,01 | 0,00 | **0,01** | 19,2 | 0,0 | **19,2** | **0,00** | 0,0 | — |
| **0** | Minimizada | nenhum | 0,03 | 0,00 | **0,03** | 19,3 | 0,0 | **19,3** | **0,03** | 0,1 | — |
| **0** | Sem janela (menu bar) | nenhum | 0,00 | 0,00 | **0,00** | 19,3 | 0,0 | **19,3** | **0,00** | 0,0 | — |
| **1** | Visível / foco | 1 `WebContent`, 1 `GPU`, 1 `Networking` | 2,37 | 4,08 | **6,46** | 27,6 | 84,7 | **112,4** | **12,48** | 122,8 | `1,05 Hz` / `1,05 Hz` / `63,0 fps` |
| **1** | Minimizada | 1 `WebContent`, 1 `GPU`, 1 `Networking` | 0,19 | 1,12 | **1,31** | 27,8 | 42,5 | **70,3** | **2,18** | 20,2 | `0,45 Hz` / `0,90 Hz` / `0,0 fps` |
| **1** | Sem janela (menu bar) | 1 `WebContent`, 1 `GPU`, 1 `Networking` | 0,15 | 0,92 | **1,06** | 27,7 | 38,7 | **66,4** | **1,95** | 20,4 | `0,45 Hz` / `0,90 Hz` / `0,0 fps` |
| **4** | Visível / foco (1 ativa + 3 ocultas) | 4 `WebContent`, 1 `GPU`, 1 `Networking` | 2,72 | 6,21 | **8,93** | 28,9 | 152,6 | **181,5** | **16,59** | 157,4 | Ativa: `0,97 Hz` / `1,05 Hz` / `63,0 fps`; ocultas: `0,45–0,60 Hz` / `0,90–1,12 Hz` / `0,0 fps` |
| **4** | Minimizada | 4 `WebContent`, 1 `GPU`, 1 `Networking` | 0,73 | 4,02 | **4,75** | 29,1 | 165,4 | **194,5** | **7,55** | 63,5 | Todas 4: `0,59 Hz` / `1,04–1,12 Hz` / `0,0 fps` |
| **4** | Sem janela (menu bar) | 4 `WebContent`, 1 `GPU`, 1 `Networking` | 0,67 | 3,38 | **4,05** | 28,0 | 158,3 | **186,3** | **6,99** | 65,9 | Todas 4: `0,45–0,60 Hz` / `0,89–1,12 Hz` / `0,0 fps` |

**Detalhamento por tipo de processo WebKit em 4 sessões (sem janela / barra de menus):**

- `App` (1 processo): `0,67% CPU`, `28,0 MiB`, `POWER 2,73`
- `com.apple.WebKit.WebContent` (4 processos): `1,69% CPU` total (~`0,42%` por conta), `86,5 MiB` total (~`21,6 MiB` por conta), `POWER 2,32`
- `com.apple.WebKit.GPU` (1 processo compartilhado): `0,64% CPU`, `61,1 MiB`, `POWER 0,77`
- `com.apple.WebKit.Networking` (1 processo compartilhado): `1,06% CPU`, `10,6 MiB`, `POWER 1,18`

Um ponto positivo importante da arquitetura do WebKit no macOS: **`WebKit.GPU` e `WebKit.Networking` permanecem únicos e compartilhados entre os 4 perfis**, enquanto apenas `WebContent` escala linearmente (1 processo isolado por conta).

### 5.2 Carga Canvas 2D animado (4 sessões em Grade 2×2)

| Estado da janela | CPU App (%) | CPU WebKit (%) | **CPU Total (%)** | **Mem Total (MiB)** | **Energy Impact (`POWER`)** | Idle wakeups (/s) | Taxa `rAF` / `Web Worker` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Visível (Grade 2×2) | 9,37 | 40,49 | **49,86** | **189,9** | **57,70** | 161,1 | `62,9 fps` / `1,05 Hz` (todas 4) |
| Minimizada | 0,66 | 3,91 | **4,57** | **177,3** | **7,01** | 56,3 | `0,0 fps` / `0,89–1,12 Hz` (todas 4) |
| Sem janela (menu bar) | 0,63 | 3,40 | **4,03** | **171,2** | **6,28** | 51,2 | `0,0 fps` / `1,05–1,12 Hz` (todas 4) |

### 5.3 Achado crítico: impacto de ocultar as `WKWebView`s ao fechar a janela para a barra de menus

Na primeira rodada de medições (`orderOut(None)` sem chamar `webview.setHidden(true)`), descobrimos um comportamento importante do AppKit + WebKit quando `WKInactiveSchedulingPolicy::None` está ativo: mesmo com a janela fora da tela (`orderOut`), as `WKWebView`s que permaneciam com `isHidden == false` continuavam reportando `document.visibilityState === "visible"` e executando `requestAnimationFrame` / `CVDisplayLink` a **60 fps**.

Ao ocultar explicitamente as `WKWebView`s (`setHidden(true)`) antes de `window.orderOut(None)` — e restaurar o layout ao reabrir a janela — obtivemos o seguinte ganho no estado **sem janela (barra de menus)**:

| Cenário (`hidden` / barra de menus) | Sem `setHidden(true)` (`orderOut` ingênuo) | Com `setHidden(true)` + `orderOut` | Redução |
| --- | --- | --- | --- |
| 1 sessão (sonda padrão) | `5,95% CPU` · `114,9 MiB` · `POWER 12,33` · `rAF 63 fps` | `1,06% CPU` · `66,4 MiB` · `POWER 1,95` · `rAF 0 fps` | **-82,2% CPU · -42,2% RAM · -84,2% energia** |
| 4 sessões (sonda padrão) | `8,25% CPU` · `194,6 MiB` · `POWER 14,98` · `rAF 63 fps` (ativa) | `4,05% CPU` · `186,3 MiB` · `POWER 6,99` · `rAF 0 fps` | **-50,9% CPU · -53,3% energia** |
| 4 sessões Canvas 2D (Grade 2×2) | `45,82% CPU` · `206,9 MiB` · `POWER 56,26` · `rAF 62 fps` (4×) | `4,03% CPU` · `171,2 MiB` · `POWER 6,28` · `rAF 0 fps` | **-91,2% CPU · -17,3% RAM · -88,8% energia** |

### 5.4 Comparação de `WKInactiveSchedulingPolicy` em 4 sessões sem janela

| Política (`WKInactiveSchedulingPolicy`) | Anti-App-Nap (`NSProcessInfo`) | CPU Total (%) | Mem Total (MiB) | Energy Impact (`POWER`) | Comportamento das 4 contas |
| --- | --- | ---: | ---: | ---: | --- |
| `none` **(recomendada padrão)** | Sim | 4,05 | 186,3 | 6,99 | **4/4 ativas** (`worker 0,89–1,12 Hz`, `interval 0,45–0,60 Hz`) |
| `throttle` (economia opcional) | Sim | 2,79 | 134,0 | 3,75 | **4/4 ativas** com leve cadência reduzida (`worker 0,82 Hz`, `interval 0,45 Hz`) |
| `suspend` (padrão macOS) | Não | 1,57 | 180,9 | 2,31 | **Inviável: 3/4 contas congelaram em `0,00 Hz`** (`conta-2`, `conta-3`, `conta-4` suspensas) |

**Implicação para o MVP (#261/#262):** configurar `WKInactiveSchedulingPolicy::None` por padrão (garantindo responsividade máxima e zero congelamento de sessões), somado a `setHidden(true)` quando a janela fecha para a barra de menus. Uma opção futura de “Modo econômico em segundo plano” pode alternar para `WKInactiveSchedulingPolicy::Throttle` para reduzir o `POWER` em quase 50% mantendo as contas vivas.

---

## 6. Teste com jogo real multi-conta (Critério 3)

### 6.1 Jogo validado automaticamente: Evolve Idle (`https://pmotschmann.github.io/Evolve/`)

Escolhemos **Evolve Idle** (`https://pmotschmann.github.io/Evolve/`) como primeiro jogo real de referência por ser um jogo idle de navegador moderno, servido em HTTPS sem CAPTCHA/wall de login, com loop contínuo em **Web Worker**, atualizações dinâmicas de DOM (Vue) e persistência de estado em `localStorage` (save comprimido via LZString na chave `evolved`).

**Comando executado:**

```sh
python3 app/scripts/measure_webkit.py real-game \
  --bin app/target/release/idle-hub-webkit-probe \
  --url "https://pmotschmann.github.io/Evolve/" \
  --sample-secs 12 \
  --out real_game_evolve.json
```

**Comportamento observado em 4 contas simultâneas e independentes:**

- Cada uma das 4 `WKWebView`s carregou `Evolve` (`v1.4.10`) com um `WKWebsiteDataStore` próprio e recebeu interações distintas (3, 6, 9 e 12 cliques iniciais de geração de RNA nas contas 1 a 4, além de marcador distinto em `localStorage`).
- Cada perfil gerou um payload `localStorage['evolved']` distinto (`5314`, `5307`, `5311` e `5304` bytes respectivamente, com assinaturas de conteúdo distintas).
- Durante a execução sem janela (`visibilityState: "hidden"`, `hidden: true`), o jogo manteve a simulação e o autosave ativos no Web Worker sem desconexão nem congelamento.
- Após encerramento completo e reinício do app, **os 4 perfis restauraram exatamente seus respectivos saves e marcadores (`['conta-1', 'conta-2', 'conta-3', 'conta-4']`, `real_game_isolation_passed = true`)**, sem nenhuma mistura entre contas.

### 6.2 Medições com Evolve Idle (1 e 4 sessões)

| Sessões (Evolve Idle) | Estado da janela | Processos WebKit | CPU App (%) | CPU WebKit (%) | **CPU Total (%)** | Mem App (MiB) | Mem WebKit (MiB) | **Mem Total (MiB)** | **Energy Impact (`POWER`)** | Idle wakeups (/s) |
| ---: | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **1** | Visível / foco | 1 `WebContent` (`99,3M`), 1 `GPU` (`61,8M`), 1 `Networking` (`9,1M`) | 0,19 | 2,41 | **2,59** | 28,6 | 170,2 | **198,8** | **3,24** | 15,7 |
| **1** | Minimizada | 1 `WebContent` (`103,7M`), 1 `GPU` (`66,2M`), 1 `Networking` (`9,1M`) | 0,21 | 2,60 | **2,80** | 28,9 | 179,1 | **207,9** | **3,41** | 15,3 |
| **1** | Sem janela (menu bar) | 1 `WebContent` (`111,9M`), 1 `GPU` (`59,8M`), 1 `Networking` (`10,2M`) | 0,19 | 2,02 | **2,21** | 28,1 | 181,9 | **210,0** | **3,02** | 19,2 |
| **4** | Visível / foco | 4 `WebContent` (`453,7M`), 1 `GPU` (`85,2M`), 1 `Networking` (`16,9M`) | 0,49 | 8,42 | **8,91** | 29,3 | 555,7 | **585,0** | **10,95** | 46,8 |
| **4** | Minimizada | 4 `WebContent` (`490,0M`), 1 `GPU` (`85,0M`), 1 `Networking` (`16,8M`) | 0,57 | 9,79 | **10,36** | 28,6 | 591,8 | **620,4** | **12,88** | 58,2 |
| **4** | Sem janela (menu bar) | 4 `WebContent` (`486,0M`), 1 `GPU` (`71,6M`), 1 `Networking` (`16,8M`) | 1,79 | 7,53 | **9,32** | 28,7 | 574,4 | **603,1** | **11,43** | 47,9 |

**Observação técnica:** como o Evolve Idle realiza a lógica principal em Web Worker (e não em `requestAnimationFrame`), o consumo permanece praticamente constante (~`2,2–2,8%` CPU e ~`115–125 MiB` por processo `WebContent`) entre janela visível, minimizada e barra de menus — exatamente o comportamento esperado para manter 4 contas progredindo 100% em segundo plano.

### 6.3 Procedimento interativo para jogos multi-conta com login (ex.: catálogo do TopIdle)

Para jogos idle online que exigem login interativo (como MMORPGs idle com autenticação por conta listados no TopIdle), o mesmo binário do protótipo pode ser executado manualmente sem alterar código:

```sh
cd app
cargo run --release -- \
  --sessions 4 \
  --url "https://<url-do-jogo-multi-conta>" \
  --state-dir "$HOME/Library/Application Support/IdleHubWebKitProbe/real-login-test"
```

Checklist de validação manual:

1. Em cada botão **Conta 1** a **Conta 4**, autenticar uma conta distinta permitida pelas regras do jogo.
2. Alternar entre **Conta 1–4** e **Grade 2×2**; confirmar que nenhuma sessão desconecta ou sobrescreve o cookie da outra.
3. Clicar em **Segundo plano** (ou fechar a janela com `⌘W`) por pelo menos 10 minutos; reabrir pelo ícone **IdleHub** na barra de menus e confirmar progressão contínua e conexão ativa (WebSocket/HTTP).
4. Encerrar com **Sair (`⌘Q`)**, reexecutar o comando com o mesmo `--state-dir` e confirmar que as 4 contas permanecem autenticadas em seus perfis isolados (respeitando a expiração de sessão do jogo).
5. Caso algum jogo apresente bloqueio de login por anti-bot/Cloudflare, incompatibilidade WebGL ou suspensão de loop dependente exclusivamente de `rAF`, registrar o jogo na matriz de compatibilidade do lançamento e avaliar exceções por jogo antes de considerar CEF.

---

## 7. Orçamento de recursos definido para o MVP

Com base nas medições em Apple Silicon (Apple M4, 16 GB RAM, macOS 26.6), ficam estabelecidas as metas numéricas abaixo como orçamento operacional do MVP do Idle Hub (limite de até 4 sessões simultâneas por jogo):

| Dimensão | Cenário | Medido (sonda / Evolve) | **Orçamento alvo do MVP** | Teto de alerta / regressão |
| --- | --- | --- | --- | --- |
| **Memória física** (host + WebKit) | 0 sessões (app em repouso) | `19,3 MiB` | **`≤ 40 MiB`** | `> 60 MiB` |
| **Memória física** (host + WebKit) | 1 sessão de jogo real | `199–210 MiB` | **`≤ 300 MiB`** | `> 400 MiB` |
| **Memória física** (host + WebKit) | 4 sessões simultâneas (mesmo jogo) | `585–620 MiB` | **`≤ 900 MiB`** (típico) | `> 1,2 GiB` (jogos Canvas/WebGL pesados) |
| **Memória física** (somente host Rust/AppKit) | 0 a 4 sessões | `19–30 MiB` | **`≤ 60 MiB`** | `> 100 MiB` |
| **CPU** (`100% = 1 núcleo`) | 0 sessões | `0,00–0,03%` | **`≤ 0,5%`** | `> 1,5%` |
| **CPU** (`100% = 1 núcleo`) | 4 sessões em segundo plano (minimizado / barra de menus) | `4,05%` (sonda) · `9,32–10,36%` (Evolve) | **`≤ 15%`** (~1,5% do chip 10-core) | `> 25%` |
| **CPU** (`100% = 1 núcleo`) | 4 sessões visível em foco (1 ativa + 3 ocultas) | `8,93%` (sonda) · `8,91%` (Evolve) | **`≤ 20%`** | `> 35%` |
| **CPU** (`100% = 1 núcleo`) | 4 sessões em grade 2×2 com Canvas 2D ativo | `49,86%` visível · `4,03%` sem janela | **`≤ 65%`** visível / **`≤ 15%`** sem janela | `> 85%` visível / `> 25%` sem janela |
| **Energy Impact** (`top` `POWER`) | 0 sessões | `0,00–0,03` | **`≤ 0,5`** | `> 2,0` |
| **Energy Impact** (`top` `POWER`) | 4 sessões em segundo plano (barra de menus / minimizado) | `6,28–7,55` (sonda/Canvas) · `11,43–12,88` (Evolve) | **`≤ 15`** | `> 25` |
| **Energy Impact** (`top` `POWER`) | 4 sessões visível em foco (1 aba ativa) | `16,59` (sonda) · `10,95` (Evolve) | **`≤ 20`** | `> 35` |
| **Execução em segundo plano** | 4 sessões minimizadas ou sem janela | `4/4` ativas (`worker ~1 Hz`, `interval ~0,5 Hz`) | **`100%` ativas (`0` suspensas)** | Qualquer sessão em `0,00 Hz` |

### Diretrizes obrigatórias derivadas desta validação para as próximas tarefas (#261, #262, #263)

1. **Sempre gerar e persistir `NSUUID` estável por conta** e selecionar o perfil via `WKWebsiteDataStore(forIdentifier:)`, com `CFBundleIdentifier` fixo no bundle `.app`.
2. **Aplicar `WKInactiveSchedulingPolicy::None` por padrão** e manter asserção `NSProcessInfo` com `NSActivityOptions::UserInitiatedAllowingIdleSystemSleep` apenas enquanto houver pelo menos 1 sessão ativa (liberando a asserção quando 0 sessões estiverem abertas para manter o consumo em `0,00% CPU` / `0,00 POWER`).
3. **Ocultar todas as `WKWebView`s (`setHidden(true)`) ao fechar a janela para a barra de menus (`orderOut`)**, evitando que WebViews fora de tela consumam 60 fps de GPU/`rAF`, e restaurar somente as vistas visíveis do layout ativo (foco ou grade) ao reabrir a janela.
4. **Não reutilizar nem expor endpoints de controle interno na origem web dos jogos:** toda comunicação interna do hub permanece nativa no processo AppKit/Rust.

## 8. Comparativo do app antes e depois do redesign (#278)

### 8.1 Builds e protocolo

| Build `release` do `idle-hub` | SHA medido |
| --- | --- |
| Antes do redesign ([referência da #272](../design/2026-12-15-foco-grade/README.md)) | `d50b76721b32ed84fdaadfe0d69d7460c26f8b74` |
| Redesign integrado até #277, incluindo o indicador da #279 | `46c1f0ba879f537cc7f0b439ee3e9357922837d5` |

Medição local de 16/12/2026 no mesmo Mac, Apple M4 (arm64), 16 GiB, macOS 26.6 (25G72), ligado à tomada, com a janela no monitor principal de 1920 × 1080 pt a 180 Hz. Ambos os builds usaram Rust 1.100.1, o mesmo `Cargo.lock` e `cargo build --release --locked`. Cada processo começou com SQLite e socket temporários, perfis WebKit novos, serviços de Keychain de teste, hub inacessível em `127.0.0.1:9` e `--skip-activation-for-testing`. O painel de lives ficou fechado. A política de segundo plano foi `none` com a asserção de atividade padrão do app.

- Para medir a **abertura sem sessão**, o cronômetro começa imediatamente antes do `Popen`. O helper consulta o WindowServer em intervalos de 10 ms até aparecer a primeira janela de camada 0 do processo. A medição ocorre antes do redimensionamento e da abertura do jogo. O processo usa estado novo em cada execução e o cache do sistema operacional permanece disponível entre execuções.
- A **carga** foi Evolve Idle 1.4.10 em `https://pmotschmann.github.io/Evolve/`, com perfis novos sem interação e a mesma sequência de estados para cada build. A janela ficou com 1240 × 780 pt nas posições X 80 e Y 60. Em Foco, uma conta fica visível. Na Grade, todas ficam visíveis. Para segundo plano, a janela em Grade foi minimizada, restaurada e então recolhida à barra de menus pelo manipulador do botão de fechar. O script espera a página real carregar e registra título, visibilidade, viewport e tamanho do save antes e depois de cada coleta. A área disponível ao jogo varia com a interface de cada build.
- Cada coleta em **regime estacionário** teve 8 s de estabilização e 12 amostras a aproximadamente 1 Hz. A memória física vem do `ri_phys_footprint` de `proc_pid_rusage` em bytes, convertida para MiB. CPU (`100% = 1 núcleo`), `POWER` (índice de impacto energético do macOS) e wakeups vêm do `top -c d` após descarte da primeira leitura, que serve de referência para os deltas. A coleta é externa ao app e soma seus processos mesmo quando o indicador da #279 está parado.
- Para **atribuir os processos**, o script cruza o PID conhecido de cada WebContent com os processos WebKit criados após o início da execução. Exige exatamente um WebContent por sessão, um GPU e um Networking compartilhados quando há sessões. Em repouso, só o processo do app entra na soma. O script verifica que a atribuição permaneceu igual no início e no fim da coleta.
- Para **comparar a amostragem do indicador**, o build redesenhado mantém 4 sessões abertas em Foco e alterna a sidebar na ordem expandida → oculta → oculta → expandida. O trilho compacto é medido separadamente, pois ainda oferece RAM em dicas e no valor acessível. Os contadores internos da #279 confirmam se ocorreram amostras, e a leitura externa continua somando app, GPU, rede e todas as abas em cada estado.

```sh
# Em cada checkout, definir o SHA do build em IDLE_HUB_GIT_SHA.
cd app
cargo build --release --locked
cd ..
python3 app/scripts/measure_redesign.py --base "$BASE_BIN" --candidate "$REDESIGN_BIN" \
  --out "$RESULTADOS" --pass-number 1
python3 app/scripts/measure_redesign.py --base "$BASE_BIN" --candidate "$REDESIGN_BIN" \
  --out "$RESULTADOS" --pass-number 2
```

### 8.2 Amostras e capturas

Os JSONs registram cada intervalo com PID, função do processo, bytes de memória física, CPU, `POWER` e wakeups. Cada cenário inclui estado da janela, geometria quando visível e observações do jogo. No redesign, os contadores internos da #279 também ficam registrados antes e depois de cada coleta. Na primeira rodada, o ensaio de quatro sessões do redesign foi repetido após uma interrupção de visibilidade. O comparativo usa a repetição completa.

| Sessões | Base → redesign | Redesign → base |
| ---: | --- | --- |
| 0 | [Base](2026-12-16-desempenho-redesign/p1-base-0.json) · [Redesign](2026-12-16-desempenho-redesign/p1-redesign-0.json) | [Redesign](2026-12-16-desempenho-redesign/p2-redesign-0.json) · [Base](2026-12-16-desempenho-redesign/p2-base-0.json) |
| 1 | [Base](2026-12-16-desempenho-redesign/p1-base-1.json) · [Redesign](2026-12-16-desempenho-redesign/p1-redesign-1.json) | [Redesign](2026-12-16-desempenho-redesign/p2-redesign-1.json) · [Base](2026-12-16-desempenho-redesign/p2-base-1.json) |
| 4 | [Base](2026-12-16-desempenho-redesign/p1-base-4.json) · [Redesign](2026-12-16-desempenho-redesign/p1-redesign-4.json) | [Redesign](2026-12-16-desempenho-redesign/p2-redesign-4.json) · [Base](2026-12-16-desempenho-redesign/p2-base-4.json) |

| Capturas de janela da primeira rodada | Base | Redesign |
| --- | --- | --- |
| 0 sessões | [Foco](2026-12-16-desempenho-redesign/base-0-foco.png) | [Foco](2026-12-16-desempenho-redesign/redesign-0-foco.png) |
| 1 sessão | [Foco](2026-12-16-desempenho-redesign/base-1-foco.png) · [Grade](2026-12-16-desempenho-redesign/base-1-grade.png) | [Foco](2026-12-16-desempenho-redesign/redesign-1-foco.png) · [Grade](2026-12-16-desempenho-redesign/redesign-1-grade.png) |
| 4 sessões | [Foco](2026-12-16-desempenho-redesign/base-4-foco.png) · [Grade](2026-12-16-desempenho-redesign/base-4-grade.png) | [Foco](2026-12-16-desempenho-redesign/redesign-4-foco.png) · [Grade](2026-12-16-desempenho-redesign/redesign-4-grade.png) |
| Indicador da #279 em Foco, 4 sessões | — | [Expandida](2026-12-16-desempenho-redesign/redesign-4-ram-visivel-a.png) · [Trilho compacto](2026-12-16-desempenho-redesign/redesign-4-ram-trilho.png) · [Oculta](2026-12-16-desempenho-redesign/redesign-4-ram-oculta-a.png) |

Os estados minimizado e recolhido ficam demonstrados nos JSONs, com `window_bounds: null`, e Evolve `hidden` nas sessões.

### 8.3 Memória, CPU e energia

Cada cenário reúne 24 intervalos por revisão. A memória média por cenário separa o app do conjunto WebKit. A faixa mostra o mínimo e o máximo da soma por intervalo. CPU e `POWER` são médias da soma de todos os PIDs atribuídos. A seta vai da base ao redesign.

| Sessões | Estado | Base app / WebKit / total (MiB) | Redesign app / WebKit / total (MiB) | Faixa total base → redesign (MiB) | CPU total (%) | `POWER` total |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 0 | Foco | 30,2 / 0,0 / 30,2 | 31,0 / 0,0 / 31,0 | 29,5–31,5 → 29,8–31,3 | 0,35 → 0,44 | 0,35 → 0,46 |
| 1 | Foco | 37,0 / 183,4 / 220,4 | 38,1 / 183,8 / 221,9 | 211,7–239,8 → 216,0–247,3 | 1,96 → 3,76 | 2,35 → 4,54 |
| 1 | Grade | 37,5 / 195,7 / 233,2 | 38,4 / 192,3 / 230,7 | 218,5–250,5 → 213,2–245,4 | 1,92 → 2,30 | 2,60 → 2,91 |
| 1 | Minimizada | 37,9 / 211,0 / 248,9 | 38,7 / 191,8 / 230,4 | 225,4–276,2 → 181,2–243,7 | 1,95 → 2,33 | 2,56 → 3,16 |
| 1 | Barra de menus | 37,5 / 222,0 / 259,5 | 38,5 / 191,4 / 229,9 | 226,1–294,3 → 225,5–234,4 | 2,14 → 2,36 | 2,68 → 3,18 |
| 4 | Foco | 40,6 / 532,6 / 573,2 | 41,0 / 529,0 / 569,9 | 559,6–590,9 → 549,2–595,0 | 7,29 → 8,53 | 8,69 → 10,38 |
| 4 | Grade | 40,6 / 498,7 / 539,3 | 41,9 / 537,6 / 579,5 | 524,2–570,2 → 567,1–591,5 | 7,65 → 7,61 | 9,06 → 9,66 |
| 4 | Minimizada | 39,4 / 509,7 / 549,1 | 41,8 / 550,1 / 591,9 | 538,7–555,9 → 579,7–613,8 | 9,21 → 9,51 | 11,51 → 12,15 |
| 4 | Barra de menus | 39,2 / 510,7 / 549,9 | 41,6 / 538,8 / 580,4 | 539,2–565,0 → 536,4–616,0 | 9,07 → 8,98 | 10,90 → 11,61 |

Os picos totais do redesign ficaram em **31,3 MiB de 40 MiB** sem sessões, **247,3 MiB de 300 MiB** com um jogo e **616,0 MiB de 900 MiB** com quatro sessões. Nenhuma amostra das duas revisões excedeu os limites de RAM.

A abertura sem sessão foi medida seis vezes por revisão durante a matriz. A mediana foi de 215 ms na base (197–676 ms) e 445 ms no redesign (201–745 ms). Como a posição na sequência variou, o ensaio dedicado intercalou os builds na ordem base → redesign → redesign → base, em três blocos e com estado novo a cada lançamento. As medianas foram de 224 ms na base (185–830 ms) e 253 ms no redesign (237–286 ms), uma diferença de 29 ms. O primeiro lançamento da base teve 830 ms. O tempo inclui processo, inicialização AppKit e observação no WindowServer. [Amostras dos 12 lançamentos intercalados](2026-12-16-desempenho-redesign/diagnostico-abertura.json).

Em Foco com uma sessão, a primeira rodada concentrou no redesign quatro picos do processo do app entre 4,4% e 12,6% de CPU. A CPU média total foi de 1,57% → 5,22% na primeira rodada e de 2,35% → 2,31% na segunda. Com quatro sessões em Foco, a direção também se inverteu, de 6,03% → 9,17% e de 8,56% → 7,88%. O WebKit responde por aproximadamente 1,00 dos 1,24 pontos de diferença na média conjunta com quatro sessões. Na Grade e na barra de menus, as médias de CPU total com quatro sessões ficaram a até 0,09 ponto de distância.

Com quatro sessões, os principais aumentos de memória foram na Grade (+40,2 MiB) e na janela minimizada (+42,8 MiB). O WebContent respondeu por +39,8 MiB e +40,7 MiB respectivamente. O processo do app cresceu +1,3 e +2,4 MiB nesses estados. Na minimização o indicador registrou zero amostras em ambas as rodadas. Em Foco, com as mesmas quatro sessões e o indicador ativo, a média total caiu 3,3 MiB em relação à base.

### 8.4 Custo da leitura de RAM por aba (#279)

Quatro sessões em Foco no build redesenhado. A comparação reúne 48 intervalos com a sidebar expandida, 48 com a sidebar oculta e 24 no trilho compacto. Cada bloco tem 12 intervalos externos de aproximadamente 1 s.

| Sidebar | MiB médios app / WebKit / total | Total mín.–máx. (MiB) | CPU app (%) | CPU total (%) | `POWER` total | Amostras internas por bloco |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Expandida, RAM no rodapé | 41,6 / 534,4 / 576,0 | 562,3–593,7 | 0,53 | 7,48 | 9,46 | 3 / 3 / 3 / 3 |
| Oculta | 40,9 / 530,6 / 571,5 | 557,0–588,4 | 0,49 | 7,07 | 9,41 | 0 / 0 / 0 / 0 |
| Trilho compacto, RAM acessível | 41,1 / 529,4 / 570,5 | 564,3–575,6 | 0,54 | 7,45 | 10,02 | 3 / 3 |

Expandir a sidebar em relação a ocultá-la coincidiu com +0,04 ponto percentual de CPU do app, +0,41 ponto de CPU total e +4,5 MiB totais (+0,7 MiB no app). Esse delta inclui a mudança de viewport do Evolve de 1240 × 708 para 996 × 708. Na última amostra de cada bloco expandido, a leitura interna consumiu 49–87 µs e a aplicação à interface consumiu 241–593 µs. Essas duas etapas somaram 290–677 µs na respectiva amostra. O trilho mantém o temporizador pelas dicas e valores acessíveis. Minimizar ou recolher a janela também zerou o contador durante as coletas correspondentes.

### 8.5 Investigação da memória com quatro sessões

Cada execução de diagnóstico abriu quatro perfis novos e mediu Foco → Grade → minimizada com os mesmos 8 s de estabilização e 12 intervalos por estado. Primeiro foi repetido o release do redesign. Depois, um build temporário da mesma revisão retirou apenas as duas chamadas a `grid::round_game_corners` em `app/src/macos_app.rs`. Por último, o release original foi medido com janela de 1207 × 824 pt para equiparar o viewport do jogo ao da base. Em Foco, ambos os viewports ficaram em 963 × 752. Na Grade, ficaram em 467–468 × 335 por conta. O build temporário serviu para testar o recorte da camada, e a matriz principal mantém o tamanho de janela fixo de 1240 × 780 pt.

| Diagnóstico | Foco WebContent / total (MiB) | Grade WebContent / total (MiB) | Minimizada WebContent / total (MiB) |
| --- | ---: | ---: | ---: |
| [Redesign original, 1240 × 780](2026-12-16-desempenho-redesign/diagnostico-redesign-controle.json) | 436,2 / 568,5 | 416,0 / 543,0 | 414,3 / 539,7 |
| [Sem recorte, 1240 × 780](2026-12-16-desempenho-redesign/diagnostico-sem-recorte.json) | 416,6 / 543,7 | 408,7 / 533,3 | 410,6 / 535,8 |
| [Redesign com viewport pareado, 1207 × 824](2026-12-16-desempenho-redesign/diagnostico-viewport-pareado.json) | 441,4 / 574,3 | 409,7 / 537,5 | 413,7 / 540,9 |

O release original repetido ficou em 543,0 MiB na Grade e 539,7 MiB minimizado. Foi cerca de 37 e 52 MiB abaixo das próprias médias na matriz principal, respectivamente. A diferença na Grade entre o controle e a variante sem recorte foi de 9,7 MiB, menor que a diferença entre execuções do mesmo release. Equiparar o viewport alterou a média total em −5,6 MiB na Grade e +1,2 MiB minimizado em relação ao controle. Os ensaios confirmaram a variação concentrada em WebContent. A origem do aumento visto na matriz principal ficou indeterminada, e o controle adicional colocou o próprio redesign na faixa da base.

### 8.6 Verificações locais

Executados com Rust 1.100.1, diretórios de build temporários e estado de teste isolado.

| Comando | Resultado |
| --- | --- |
| `cargo build --release --locked` em cada checkout | Builds locais de base e redesign compilados |
| `cargo fmt --check` em `app/` | Passou |
| `cargo clippy --all-targets --locked -- -D warnings` em `app/` | Passou |
| `cargo test --locked` em `app/` | 105 testes aprovados |
| `python3 -m py_compile app/scripts/measure_redesign.py app/scripts/validate_sidebar_redesign.py app/scripts/validate_tab_memory.py` | Passou |
| `python3 app/scripts/validate_tab_memory.py --bin "$REDESIGN_BIN" --out "$VALIDACAO_279"` | Cenários A, B e C aprovados |
