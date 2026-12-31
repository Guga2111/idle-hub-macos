# Idle Hub — Product Context

## What It Is
Idle Hub is a native macOS desktop command center (Rust + AppKit + WKWebView) for running multiple isolated browser-based idle and MMO game sessions side by side — with deep, passive read-only companion analytics for **pokeAFK** (`pokeafk.io`).

## Audience & Usage Pattern
- **Primary users:** macOS desktop gamers managing 2–8 concurrent idle/MMO accounts for hours at a time, often in a 2×2 Grid, Focus view, secondary pop-out windows, or an always-on-top Hunt Monitor on a second display.
- **Core mode:** **Operate** (high-frequency workspace utility) with **Read** reference surfaces (Guia, Tier List, Type Matrix). Users glance at telemetry (RAM, session uptime, XP/h, kills/h, safety risk, bag stock, market alerts) and act in 1–2 clicks without losing game focus or reloading sessions.

## Key Surfaces
1. **Native macOS Shell (AppKit):**
   - Collapsible 3-mode Sidebar (Expanded / Compact Rail / Hidden) with per-game cards, isolated account profiles, `⌘1–⌘4` shortcuts, live RAM/session readouts, and Mac link status.
   - Unified Top Bar with Foco / Grade mode switch, audio mute mode, group refresh, pop-out, Central pokeAFK, Hunt Monitor, Catalog, History, Lives, and Settings (`⌘,`).
   - 2×2 Multi-account Grid with selection rings, sync Leader/Follower indicators, per-tile controls, and Pop-out windows.
   - Settings panel with live 6-theme switcher, auto-recovery, RAM optimization, audio/alerts, and game modules.
2. **Central pokeAFK (Embedded WKWebView — Full & Side-Panel modes):**
   - **Hunts:** Pokémon dossier, editable 2×2 move loadout, best-farm hero recommendation, Top-4 quick-switch strip, sortable hunt simulation table, Compare-All owned roster, and single-route deep simulator.
   - **Calculadora:** PvP / Farm / Coringa build fichas, Top-5 leaderboards, and side-by-side Pokémon A × B comparison.
   - **Farm XP & Analisador:** Real vs Model efficiency breakdown, session logging, and ranking bars.
   - **Radar & Alertas:** Market rules, live deal comparison badges, and low-stock/faint/boost thresholds.
   - **Bolsa:** Multi-account inventory consolidated view with zero-stock warnings.
   - **Lives, Histórico (with SVG XP chart), Guia / Tier List / 19×19 Type Matrix, and Diagnóstico.**
3. **Hunt Monitor (Floating WKWebView HUD):**
   - Compact always-on-top window showing aggregate KPIs (`Ativas`, `XP/h`, `Abates/h`, `Ações`) and per-account hunt status, XP progress bar, and one-click action queue (`Focar`, `Votar`).

## Non-Negotiable Constraints
- Passive, read-only game integration — never injects automation or alters game requests.
- Zero WebView reloads when switching Focus/Grid, sidebar modes, pop-outs, or themes.
- Strict WCAG AA contrast (`≥ 4.5:1` text, `≥ 3:1` icons/indicators) across all 6 themes × Light & Dark appearances + macOS Increased Contrast.
- Full keyboard navigation (`⌘1–4`, `⌘T`, `⌘K`, `⌘Y`, `⌘,`, `1–9` tabs, `/` search, `Esc`) and VoiceOver accessibility continuity.
