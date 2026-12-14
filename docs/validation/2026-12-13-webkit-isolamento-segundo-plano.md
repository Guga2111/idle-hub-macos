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
