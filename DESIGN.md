# Idle Hub — Design System (`DESIGN.md`)

## Direction & Inspirations
Idle Hub merges **precision macOS developer-tool clarity** with **indie game HUD craftsmanship**:

- **Desktop Shell & Component Craft (`Linear`, `Raycast`, `shadcn.io`, `21st.dev`):**
  - Flat, single-elevation surfaces: subtle background-to-surface tone steps paired with crisp `1px` hairline borders (`border` / `border-strong`). Drop shadows are reserved for floating modals, toasts, and elevated segmented pills (or crisp hard pixel shadows in Arcade themes).
  - Calm monochrome chrome so the live game WebViews and semantic telemetry own the color budget.
  - Tactile Raycast-grade keyboard keycaps (`⌘1`–`⌘4`) with hairline borders and tabular numerals.
  - Clean compound cards, hairline-divided KPI strips, sticky sortable data tables, and honest zero/empty states.
- **Indie Game UI / HUD Craft:**
  - **Hades:** Crisp peripheral telemetry and subtle `25% / 50% / 75%` threshold ticks inside XP and efficiency progress bars so progress reads at a glance without visual noise.
  - **Balatro:** Weighty tactile hover/active press feedback (`1px` press shift, crisp border lock), high-contrast mathematical legibility, and unmistakable S/A/B/C/D tier hierarchy.
  - **Slay the Spire:** Predictive clarity — risk/intent badges (`Seguro`, `Atenção`, `Perigo`, `Alto risco`) and actionable task buttons anchored directly to the entity they govern.
  - **Melvor Idle & Factorio:** Spreadsheet-grade idle command density — right-aligned `tabular-nums`, compact multi-account tables, and zero wasted chrome in 340–420 px side-panel mode.
  - **Hollow Knight:** Atmospheric restraint — chrome recedes when the game is running; zero decorative gradients, ambient glows, or noisy background textures.

## Theme Matrix (6 Themes × Light & Dark + High Contrast)
Every surface, border, badge, and accent is defined through semantic tokens synchronized between native AppKit (`app/src/macos_app/theme.rs`) and WebKit (`app/assets/pokeafk/hub.css` + `monitor.html`).

| Theme ID | Name | Inspiration | Character | Corners & Borders |
| :--- | :--- | :--- | :--- | :--- |
| `linear` | **Obsidiana** | Linear / Raycast | Cool obsidian neutral + indigo accent | `4 / 6 / 8 / 12 px`, `1 px` hairline, SF Pro |
| `supabase` | **Esmeralda** | Supabase | Deep carbon neutral + emerald accent | `4 / 6 / 8 / 12 px`, `1 px` hairline, SF Pro |
| `claude` | **Âmbar** | Claude | Warm parchment/charcoal + terracotta accent | `4 / 6 / 8 / 12 px`, `1 px` hairline, SF Pro |
| `arcade` | **GBA Clássico** | Game Boy Advance | Cartridge indigo slate + crisp mono type | `2–3 px` pixel bevel, `2 px` border, hard offset shadow |
| `arcade_crimson` | **Pokébola Arcade** | Handheld RPG | Deep graphite + Pokéball crimson accent | `2–3 px` pixel bevel, `2 px` border, hard offset shadow |
| `arcade_cyber` | **Fliperama Neon** | Indie Arcade CRT | Midnight navy + high-contrast cyan accent | `2–3 px` pixel bevel, `2 px` border, hard offset shadow |

## Color & Contrast Rules
- **Single source of truth:** All WebKit colors use CSS custom properties (`--bg`, `--surface`, `--surface-raised`, `--surface-selected`, `--border`, `--border-strong`, `--text-primary`, `--text-secondary`, `--accent`, `--accent-text`, `--accent-fill`, `--accent-soft`, `--success*`, `--warning*`, `--danger*`, `--shiny*`, `--tier-s..d*`). **Zero hardcoded hex colors** inside component rules or inline JS styles.
- **WCAG AA enforced by tests:** Normal text `≥ 4.5:1`; icons, borders, and status glyphs `≥ 3.0:1` across all 12 modes (tested automatically by `theme::tests::roles_meet_wcag_contrast_in_both_appearances`).
- **Never color alone:** Status indicators pair hue with distinct shapes (`circle.fill`, `diamond.fill`, `circle.inset.filled`, `triangle.fill`, `circle`) and explicit labels.

## Typography & Spacing
- **Modern themes:** System sans (`-apple-system, BlinkMacSystemFont, "SF Pro Text"`), tabular figures (`font-variant-numeric: tabular-nums`) on all KPIs, tables, timers, RAM, and shortcuts.
- **Arcade themes:** System monospace (`SF Mono, ui-monospace`) for crisp cartridge/pixel alignment.
- **4 pt / 4 px spacing grid:** `4, 8, 12, 16, 20, 24, 32`.
- **No eyebrows / kickers:** Never place tiny all-caps labels above headings; let headings, clear pills, and inline metadata carry hierarchy.

## Iconography & States
- **Consistent SVG / SF Symbols:** Native AppKit uses SF Symbols exclusively (no emoji in buttons); WebKit uses unified `stroke-width: 1.75–2` inline SVGs (`14–16 px` grid) — never raw Unicode arrows/symbols or emoji as UI icons.
- **Complete interactive states:** Every button, tab, row, pill, and input defines distinct default, `:hover`, `:active`, `:focus-visible` (2 px `--accent` ring), and `:disabled` states.
- **Honest empty & zero states:** Show `—` for absent/unmeasured metrics, `0` for real zero counts, and concise action-guiding copy when a section has no data yet.
