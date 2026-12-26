# Plano de Evolução Idle Hub macOS — Recursos Multi-Conta 2.0, Sincronização e Central pokeAFK

**Data:** 2026-12-25  
**Base:** `idle-hub-macos` v0.3.0 (Rust + AppKit + WebKit + SQLite + Keychain)  
**Objetivo:** Incorporar ao Idle Hub recursos avançados de multi-conta (inspirados no SkyAFK 2.4) mantendo o app como um **hub genérico para todos os jogos idle**, acrescido de uma arquitetura extensível de **módulos por jogo** inaugurada pela **Central pokeAFK** (`pokeafk.io`).

---

## Decisões Arquiteturais Consolidadas

1. **Identidade Genérica + Módulos por Jogo**
   - Recursos multi-conta (pop-out `⧉`, zoom por conta, mute global/individual, atualizar todas do grupo, limpar sessão/"Sair da conta", detecção de freeze 45 s / queda prolongada 2 min, downloads bloqueados + links externos no navegador, Ajustes `⌘,`, aviso de Nova Versão e `⇆ Sincronizar`) funcionam para **qualquer jogo**.
   - A **Central pokeAFK** aparece automaticamente como aba/botão dedicado na interface quando existe ao menos uma conta do grupo `pokeafk.io` (ou aberta), alternando entre **área principal** (overlay amplo sem recarregar jogos) e **painel lateral redimensionável** (lado a lado com o jogo).
   - `pokeAFK` (`https://pokeafk.io`) é incluído no catálogo oficial (`server/assets/catalog.json`).

2. **Stack de UI Híbrida**
   - **Chrome principal 100% AppKit nativo** (`app/src/macos_app/`): barra superior, barra lateral, grade 2×2, janelas pop-out, barra de controles, Ajustes (`⌘,`), diálogos de Nova Versão e banners de sincronização — usando `theme.rs` (claro/escuro).
   - **Telas internas da Central pokeAFK em `WKWebView` local embarcado**: HTML/CSS/JS offline empacotado no binário Rust (`include_str!`), comunicando-se bidirecionalmente com Rust via `WKScriptMessageHandler` + `evaluateJavaScript`, sincronizado com os tokens de tema claro/escuro de `theme.rs`.

3. **Segurança e Conformidade com Termos**
   - Leitura estritamente passiva do tráfego/estado que o cliente `pokeafk.io` já recebe (nunca envia comandos ao jogo, nunca atualiza Mercado sozinho, nunca compra).
   - `⇆ Sincronizar` é opcional, limitado ao grupo atual na grade 2×2, com bloqueio explícito em inputs/chat e em botões/textos sensíveis (`comprar`, `vender`, `anunciar`, `trocar`, `enviar`, `pagar`, `confirmar`, `buy`, `sell`, `trade`, `send`, `pay`, `confirm`).
   - Abas de jogo bloqueiam downloads e abrem links externos no navegador padrão, mantendo allowlist de fluxos OAuth conhecidos (ex.: `discord.com`, `accounts.google.com`, `appleid.apple.com`) para não quebrar login.
   - Persistência **100% local em SQLite** (sem alterações de schema no servidor), com exportação CSV do Histórico e backup/restauração JSON dos dados da Central pokeAFK.

4. **Estratégia de Execução Sequencial**
   - 4 Fases implementadas sequencialmente por agentes dedicados; cada fase garante compilação limpa (`cargo check --all-targets`) e formatação (`cargo fmt --check`), deixando a bateria completa de testes unitários, clippy, validações E2E e build release para o agente final de testes após a Fase 4.

---

## Contratos por Fase

### Fase 1 — Núcleo Multi-Conta 2.0 + Ajustes + Nova Versão
- **Schema SQLite (`PRAGMA user_version = 4` em `app/src/storage.rs`):**
  - Colunas/metadados por conta (ou tabela auxiliar `account_preferences`): `zoom_percent INTEGER NOT NULL DEFAULT 100` (clamp 50..=200), `is_muted INTEGER NOT NULL DEFAULT 0`.
  - Chaves em `app_state` para preferências globais (`audio_mute_mode`: `normal` | `mute_game` | `mute_all`, `auto_reopen_enabled`, `freeze_timeout_secs` padrão `45`, `disconnect_reopen_secs` padrão `120`, `open_accounts_on_startup`, `alerts_enabled`, `alert_sound_enabled`, `last_update_check_at`, `dismissed_update_version`).
- **Módulos novos / estendidos em `app/src/`:**
  - `app/src/settings.rs`: modelo `AppSettings`, `AudioMuteMode`, defaults, validação e serialização.
  - `app/src/updater.rs`: cliente nativo leve consultando GitHub Releases API (`releases/latest`), comparação semver, download assíncrono do `.dmg` e `.sha256` em `~/Library/Caches/IdleHub/updates/`, validação SHA-256 em Rust puro e abertura do `.dmg` validado via `NSWorkspace`.
  - `app/src/url_policy.rs`: política para abas de jogo (`GameNavigationDecision`: permitir mesmo grupo/host, permitir fluxos OAuth conhecidos, abrir externos no navegador padrão, bloquear downloads).
  - `app/src/recovery.rs`: estender máquina de estados com detecção de página congelada (`FreezeDetected`, heartbeat JS a cada 15 s com limiar configurável de 45 s) e queda prolongada (`ProlongedDisconnect`, padrão 120 s) acionando reabertura automática quando habilitado.
  - `app/src/notifications.rs`: respeitar `AudioMuteMode` (`MuteGame` mantém som de alertas; `MuteAll` silencia tudo) + suporte a sons distintos (`AlertSoundKind`: `Default`, `Shiny`, `Radar`) e payload de `account_id` para focar a conta ao clicar na notificação.
  - `app/src/macos_app/`:
    - **Pop-out (`⧉`)** (`popout.rs` + integração em `macos_app.rs` e `grid.rs`): `NSWindow` secundária por conta com barra compacta (zoom `-`/`%`/`+`, mute individual, recarregar, status, botão "Devolver à grade"); fechar devolve o `WKWebView` à grade/foco sem recarregar; minimizar/fechar janela principal para a barra de menus oculta pop-outs ativos e restaura ao reabrir.
    - **Zoom por conta**: `WKWebView::setPageZoom`, atalhos `⌘+`/`⌘-`/`⌘0` na conta focada, controles na barra/pop-out e persistência.
    - **Mute global (3 estados) + individual**: botão no topo (*Som* / *Mute jogo* / *Mute tudo*) + toggle individual no quadro/pop-out, aplicando `_setPageMuted:` (guardado com `respondsToSelector:`) + fallback JS (`<audio>`/`<video>` + `AudioContext`).
    - **Atualizar todas (escopo do grupo atual)**: botão na barra superior que ativa contas fechadas do grupo atual, recarrega todas juntas, iguala o `zoom_percent` pela 1ª conta do grupo e dispara hook para módulos de jogo (usado na Fase 3 pelo pokeAFK).
    - **Sair da conta (limpar login)**: limpa o `WKWebsiteDataStore` da conta (`removeDataOfTypes` / recria store limpo) mantendo o `AccountProfile` e o histórico.
    - **Navegação & downloads**: implementar `decidePolicyForNavigationAction` e bloqueio de downloads (`decidePolicyForNavigationResponse` quando `!canShowMIMEType` / attachment) nos `WKWebView` de jogo.
    - **Tela de Ajustes (`⌘,`)**: novo `MainOverlay::Settings` nativo em AppKit com seções: Recuperação/Freeze, Inicialização, Áudio e Notificações, Sessões ("Sair da conta" por conta), Atualizações e espaço reservado para Módulos de Jogo (estado do motor/diagnóstico).
    - **Badge "Nova Versão"** na barra superior + sheet/overlay de atualização.
- **Catálogo (`server/assets/catalog.json`):** adicionar entrada oficial do `pokeAFK` (`https://pokeafk.io`).

---

### Fase 2 — Sincronização de Controles (`⇆ Sincronizar`)
- **Módulo `app/src/sync.rs`:**
  - Máquina de estados `InputSyncState` (`leader_account_id`, `group_id`, `follower_ids`, `safety_blocked_terms`, contador de bloqueios de segurança).
  - Regras de segurança pura (testáveis em Rust): detecção de texto/atributo sensível (`comprar`, `vender`, `anunciar`, `trocar`, `enviar`, `pagar`, `confirmar`, `buy`, `sell`, `trade`, `send`, `pay`, `confirm`, `market`, `checkout`, `delete`, `excluir`) e bloqueio de campos editáveis (`INPUT`, `TEXTAREA`, `SELECT`, `contentEditable`, chat).
  - Normalização de coordenadas proporcionais `(nx, ny)` em `[0.0, 1.0]`.
- **Ponte WebKit (`WKUserContentController` + `WKUserScript` + `WKScriptMessageHandler`):**
  - Habilitar `WKUserContentController`, `WKUserScript`, `WKScriptMessageHandler`, `WKScriptMessage` em `app/Cargo.toml`.
  - Script de captura injetado na conta Líder (quando sync ativo) que observa clique primário (`pointerdown`/`mousedown`/`click` botão 0), rolagem (`wheel`) e atalhos de teclado (`keydown` fora de inputs/chat e sem conflito com atalhos `⌘` do macOS), valida a trava de segurança no DOM alvo e envia payload JSON ao Rust via `window.webkit.messageHandlers.idleHubSync.postMessage(...)`.
  - Rust redistribui o evento para os `WKWebView` seguidores abertos no mesmo grupo na grade 2×2 via script de replay proporcional (`document.elementFromPoint(nx * innerWidth, ny * innerHeight)`), revalidando a trava de segurança **também no destino** antes de disparar o evento!
- **UX na Grade 2×2 (`app/src/macos_app/grid.rs` e `macos_app.rs`):**
  - Botão `⇆ Sincronizar` no cabeçalho de cada quadro na grade 2×2 + atalho global `⌘⇧S` para alternar/desligar.
  - Ao ligar: exige modo Grade com ≥2 contas abertas do mesmo grupo; iguala automaticamente o zoom das seguidoras ao zoom da Líder; exibe borda/selo destacado **LÍDER** (dourado/accent) e **SINCRONIZADO** (ciano/suave); desliga automaticamente ao sair da grade, trocar de grupo ou fechar a conta Líder.
  - Seção de palavras/status da trava de segurança visível em Ajustes (`⌘,`).

---

### Fase 3 — Central pokeAFK: Base + Ponte Passiva + Diagnóstico + Histórico & Radar
- **Arquitetura de Módulos por Jogo (`app/src/game_modules/mod.rs`):**
  - Trait/registro genérico de módulos de jogo keyed por `group_key` (`pokeafk.io`), hooks de ciclo de vida (conta aberta, mensagem recebida, "Atualizar todas", renderização da aba/painel).
- **Schema SQLite (`PRAGMA user_version = 5` em `app/src/storage.rs`):**
  - `pokeafk_trainer_state` (account_id PK, trainer_name, trainer_level, trainer_xp, vip_active, badges_json, party_json, pc_json, current_hunt_json, updated_at).
  - `pokeafk_encounters` (id, account_id, kind `capture|flee|shiny`, species, level, iv_pct, nature, ball, location, is_shiny, raw_meta_json, occurred_at).
  - `pokeafk_xp_snapshots` (id, account_id, trainer_level, trainer_xp, hunt_name, measured_xp_per_hour, recorded_at).
  - `pokeafk_radar_rules` (id, name, species_filter, shiny_only, max_price_pokedollars, max_price_gems, min_iv, min_level, enabled, created_at, updated_at).
  - `pokeafk_radar_hits` (id, rule_id, account_id, species, level, iv_pct, is_shiny, price_pokedollars, price_gems, seller, listing_fingerprint, seen_at).
  - `pokeafk_diagnostic_samples` (id, account_id, transport `ws|fetch|dom`, event_name, sanitized_schema_json, captured_at — sem tokens/senhas/cookies, ring buffer limitado).
- **Ponte Passiva & Diagnóstico (`app/src/game_modules/pokeafk/bridge.rs` + `pokeafk_observer.js`):**
  - `WKUserScript` (`AtDocumentStart`) injetado exclusivamente em abas `pokeafk.io`: envolve somente leitura `WebSocket` (`addEventListener('message')` / `onmessage`) e `window.fetch` (clone de resposta) + observação passiva do estado de DOM quando aplicável. **Nunca envia frames nem altera requisições.**
  - Parser tolerante a evolução do protocolo (extrai `party`, `pc`, `trainer/level/badges/vip`, encontros/capturas/fugas/shinies, anúncios do Mercado com preço em ₽ ou gemas, hunt atual/Analisador).
  - **Modo Diagnóstico Local Sanitizado** (ativável em Ajustes / Central pokeAFK): redige automaticamente campos sensíveis (`token`, `password`, `email`, `cookie`, `auth`, `jwt`, `session`) e registra a estrutura/amostra sanitizada para validação ao vivo com a conta do usuário + exportação JSON do diagnóstico.
- **Alertas & Radar (`app/src/game_modules/pokeafk/radar.rs`):**
  - Avaliação em tempo real de anúncios observados no Mercado contra `pokeafk_radar_rules` com deduplicação por fingerprint.
  - Dispara som distinto (`AlertSoundKind::Shiny` vs `AlertSoundKind::Radar`) + notificação nativa macOS com nome da conta (clicar foca direto aquela conta).
- **UI Híbrida Central pokeAFK (`app/src/macos_app/pokeafk_hub.rs` + `app/assets/pokeafk/`):**
  - Botão/aba **pokeAFK** aparece na barra superior quando existe conta `pokeafk.io`.
  - Botão de alternância dentro da Central: **Tela Principal** ↔ **Painel Lateral** (reutilizando `panel_divider.rs` sem recarregar jogos).
  - Sub-abas implementadas na Fase 3: **Histórico** (filtros por conta/tipo/espécie/shiny, totais, gráfico SVG/Canvas de XP do treinador, sessões/eventos, exportação CSV e backup/restauração JSON), **Radar** (CRUD de regras + feed de alertas), **Diagnóstico** (inspeção de pacotes sanitizados + estado lido de Time/PC/Treinador), além de placeholders integrados para as abas da Fase 4.

---

### Fase 4 — Motor de Cálculo + Hunts + Calculadora + Farm XP + Guia
- **Schema SQLite (`PRAGMA user_version = 6` em `app/src/storage.rs`):**
  - `pokeafk_farm_sessions` (id, account_id, hunt_name, source `auto|analyzer|manual`, active_minutes, idle_minutes, kills, faints, total_xp, xp_per_hour_active, xp_per_hour_real, model_xp_per_hour, notes, started_at, ended_at).
  - `pokeafk_engine_cache` (key PK, payload_json, game_version, updated_at).
- **Motor de Cálculo Headless (`app/src/game_modules/pokeafk/engine.rs` + `engine_inject.js`):**
  - `WKWebView` oculta com `WKWebsiteDataStore::nonPersistentDataStore()` (sem login) carregando `https://pokeafk.io` e descobrindo/executando as funções públicas de cálculo do cliente (stats, dano, recarga, bandos, golpes em área, XP, lista de espécies/hunts/golpes).
  - **Auto-verificação de referência** na inicialização (ex.: Blastoise Nv. 133 no Magcargo = 1.385 abates/h ou referência calibrada do cliente atual), publicando `EngineHealthStatus` (`Ok`, `DegradedFormulaChanged`, `OfflineFallback`, `Loading`) exibido no indicador no topo e em Ajustes.
  - **Cache local + fallback determinístico em Rust/JS** para manter Calculadora/Guia/Hunts utilizáveis mesmo offline ou se o bundle do jogo mudar temporariamente.
- **Sub-abas completas na Central pokeAFK (`app/src/game_modules/pokeafk/` + `app/assets/pokeafk/`):**
  - **Hunts:** simulador completo (espécie, nível, IVs, natureza, golpes), filtros (nível treinador, regiões, passes, insígnias, risco ≤25% seguro / ≤50% perigo / faixa alta com desconto estimado substituído pelo medido), colunas XP/h, abates/h, dano/abate, tempo até próximo nível/meta, seletor direto do Time e PC lidos do jogo, **"Comparar todos os meus Pokémon"**, **"Caçando agora"** com XP/h real do Analisador e promoção automática de sessões ≥ 5 min para a coluna **Medido**.
  - **Calculadora:** dois Pokémon lado a lado, atributos finais, total, resistência e comparação nas melhores hunts de cada um.
  - **Farm XP:** registro manual + **importador do texto do Analisador (`H → COPIAR`)** em `app/src/game_modules/pokeafk/analyzer.rs`, minutos caçando vs parado, abates e desmaios, XP/h real contando tempo parado, comparação entre caçadas e comparativo Real vs Modelo mostrando onde está a perda.
  - **Guia:** Guia do iniciante (começo, farm de XP, farm de ₽, alts dentro das regras), **Tier list** calculada pelo motor (378+ espécies, Nv. 100 e Nv. 150), tabela de **Naturezas**, **Calculadora de tipos** (19 tipos — 2×, 4×, ½×, ¼×, imune, ataque e defesa) e resumo das mecânicas.

---

### Etapa Final — Testes e Validação Completa
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` em `app/` e `server/`.
- Testes unitários cobrindo: settings/mute, updater semver+SHA-256, url_policy/OAuth/downloads, freeze/prolonged recovery, sync safety rules/coords, pokeAFK parser/sanitização, radar matching/dedup, CSV/JSON export-import, analyzer (`H → COPIAR`) parser, XP curve/farm real vs modelo, calculadora de 19 tipos e schema migrations (`v3 -> v4 -> v5 -> v6`).
- Build `--release` e execução das suítes de validação existentes + novas validações E2E em `app/scripts/`.
