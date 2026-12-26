use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::WindowState;
use crate::model::{AccountProfile, SidebarMode, ViewMode};

pub const MAX_GRID_TILES: usize = 4;
/// `⌘1`–`⌘4`: posições numéricas do grupo atual.
pub const ACCOUNT_SHORTCUT_SLOTS: usize = 4;

/// Larguras da barra lateral (#273 § 8.1).
pub const SIDEBAR_EXPANDED_WIDTH: f64 = 244.0;
pub const SIDEBAR_EXPANDED_NARROW_WIDTH: f64 = 220.0;
/// Abaixo desta largura de janela, a barra expandida usa 220 pt.
pub const SIDEBAR_NARROW_WINDOW_WIDTH: f64 = 1000.0;
pub const SIDEBAR_RAIL_WIDTH: f64 = 56.0;

/// Largura da barra lateral para o estado e a largura atual da janela.
pub fn sidebar_width(mode: SidebarMode, window_width: f64) -> f64 {
    match mode {
        SidebarMode::Expanded if window_width < SIDEBAR_NARROW_WINDOW_WIDTH => {
            SIDEBAR_EXPANDED_NARROW_WIDTH
        }
        SidebarMode::Expanded => SIDEBAR_EXPANDED_WIDTH,
        SidebarMode::Compact => SIDEBAR_RAIL_WIDTH,
        SidebarMode::Hidden => 0.0,
    }
}

/// Texto do monograma do jogo: as duas primeiras letras ou dígitos do nome, em maiúsculas.
pub fn monogram_text(game_name: &str) -> String {
    let text: String = game_name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect();
    if text.is_empty() {
        "?".to_string()
    } else {
        text
    }
}

/// Posição da cor do monograma na paleta de 8 (#273): soma dos bytes UTF-8 do domínio mod 8.
pub fn monogram_palette_index(group_key: &str) -> usize {
    group_key.bytes().map(usize::from).sum::<usize>() % 8
}

/// Destinos de `⌘1`–`⌘4`: as sessões ativas do grupo atual, na ordem da barra lateral.
///
/// É independente do preenchimento da Grade (`select_grid_account_ids`): com até 4 sessões
/// no total a Grade mostra jogos diferentes juntos, mas os números só alcançam o grupo atual.
/// Uma posição sem sessão fica sem destino.
pub fn select_shortcut_account_ids(
    active_accounts: &[AccountProfile],
    current_group_id: Option<Uuid>,
) -> Vec<Uuid> {
    let Some(group_id) = current_group_id else {
        return Vec::new();
    };
    active_accounts
        .iter()
        .filter(|acc| acc.is_active && acc.group_id == group_id)
        .take(ACCOUNT_SHORTCUT_SLOTS)
        .map(|acc| acc.id)
        .collect()
}

/// Limites da largura do painel lateral (lives e TopIdle), ajustada pela divisória.
pub const LIVE_PANEL_MIN_WIDTH: f64 = 340.0;
pub const LIVE_PANEL_MAX_WIDTH: f64 = 960.0;
/// Largura do painel antes de o usuário arrastar a divisória.
pub const LIVE_PANEL_DEFAULT_WIDTH: f64 = 920.0;
/// Passo do ajuste pelo teclado e pelo VoiceOver (setas; com Option, o passo largo).
pub const LIVE_PANEL_STEP: f64 = 16.0;
pub const LIVE_PANEL_LARGE_STEP: f64 = 64.0;
/// Largura mínima preservada para a área dos jogos com o painel aberto.
pub const LIVE_PANEL_MIN_GAME_WIDTH: f64 = 360.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl RectF {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f64 {
        self.x + self.width
    }

    pub fn top(self) -> f64 {
        self.y + self.height
    }

    pub fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && self.right() > other.x
            && self.y < other.top()
            && self.top() > other.y
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridTileGeometry {
    pub slot_index: usize,
    pub tile_frame: RectF,
    pub webview_frame: RectF,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebViewVisibilityPlan {
    pub visible_account_ids: Vec<Uuid>,
    pub hidden_account_ids: Vec<Uuid>,
}

impl WebViewVisibilityPlan {
    pub fn is_hidden(&self, account_id: Uuid) -> bool {
        !self.visible_account_ids.contains(&account_id)
    }
}

/// Seleciona até `MAX_GRID_TILES` (4) contas ativas para exibição lado a lado na grade.
///
/// Regras:
/// - Com até 4 sessões ativas no total: exibe todas na ordem determinística da sidebar,
///   mantendo a grade estável ao alternar foco entre elas.
/// - Com mais de 4 sessões ativas no total (ex.: 4 no Jogo A + 4 no Jogo B): exibe as
///   sessões ativas do grupo de jogo da conta selecionada (até 4). Se esse grupo tiver
///   apenas 1 sessão ativa, completa com outras sessões ativas até 4 preservando a ordem.
pub fn select_grid_account_ids(
    active_accounts: &[AccountProfile],
    selected_account_id: Option<Uuid>,
) -> Vec<Uuid> {
    if active_accounts.is_empty() {
        return Vec::new();
    }

    if active_accounts.len() <= MAX_GRID_TILES {
        return active_accounts.iter().map(|acc| acc.id).collect();
    }

    let anchor = selected_account_id
        .and_then(|id| active_accounts.iter().find(|acc| acc.id == id))
        .unwrap_or(&active_accounts[0]);

    let same_group: Vec<Uuid> = active_accounts
        .iter()
        .filter(|acc| acc.group_id == anchor.group_id)
        .take(MAX_GRID_TILES)
        .map(|acc| acc.id)
        .collect();

    if same_group.len() >= 2 {
        return same_group;
    }

    let mut chosen: HashSet<Uuid> = same_group.into_iter().collect();
    for acc in active_accounts {
        if chosen.len() >= MAX_GRID_TILES {
            break;
        }
        chosen.insert(acc.id);
    }

    active_accounts
        .iter()
        .filter(|acc| chosen.contains(&acc.id))
        .map(|acc| acc.id)
        .collect()
}

/// Calcula a geometria responsiva dos quadros da grade em coordenadas AppKit (origem inferior esquerda).
///
/// - 1 sessão: 1×1 preenchendo a área.
/// - 2 sessões: 2 colunas lado a lado em janelas largas (ou 2 linhas em janelas muito estreitas).
/// - 3 sessões: 2 quadros na linha superior + 1 quadro na linha inferior ocupando a largura total.
/// - 4 sessões: grade 2×2 clássica (topo-esq, topo-dir, base-esq, base-dir).
pub fn compute_grid_tile_rects(
    bounds_width: f64,
    bounds_height: f64,
    count: usize,
    padding: f64,
    gap: f64,
    header_height: f64,
    border_inset: f64,
) -> Vec<GridTileGeometry> {
    let clamped = count.min(MAX_GRID_TILES);
    if clamped == 0 {
        return Vec::new();
    }

    let avail_w = (bounds_width - padding * 2.0).max(1.0);
    let avail_h = (bounds_height - padding * 2.0).max(1.0);

    let tile_frames: Vec<RectF> = match clamped {
        1 => vec![RectF::new(padding, padding, avail_w, avail_h)],
        2 => {
            if avail_w >= 560.0 || avail_w >= avail_h * 0.9 {
                let left_w = ((avail_w - gap) / 2.0).floor().max(1.0);
                let right_w = (avail_w - gap - left_w).max(1.0);
                vec![
                    RectF::new(padding, padding, left_w, avail_h),
                    RectF::new(padding + left_w + gap, padding, right_w, avail_h),
                ]
            } else {
                let bot_h = ((avail_h - gap) / 2.0).floor().max(1.0);
                let top_h = (avail_h - gap - bot_h).max(1.0);
                vec![
                    RectF::new(padding, padding + bot_h + gap, avail_w, top_h),
                    RectF::new(padding, padding, avail_w, bot_h),
                ]
            }
        }
        3 => {
            let bot_h = ((avail_h - gap) / 2.0).floor().max(1.0);
            let top_h = (avail_h - gap - bot_h).max(1.0);
            let left_w = ((avail_w - gap) / 2.0).floor().max(1.0);
            let right_w = (avail_w - gap - left_w).max(1.0);
            vec![
                RectF::new(padding, padding + bot_h + gap, left_w, top_h),
                RectF::new(
                    padding + left_w + gap,
                    padding + bot_h + gap,
                    right_w,
                    top_h,
                ),
                RectF::new(padding, padding, avail_w, bot_h),
            ]
        }
        _ => {
            let bot_h = ((avail_h - gap) / 2.0).floor().max(1.0);
            let top_h = (avail_h - gap - bot_h).max(1.0);
            let left_w = ((avail_w - gap) / 2.0).floor().max(1.0);
            let right_w = (avail_w - gap - left_w).max(1.0);
            vec![
                RectF::new(padding, padding + bot_h + gap, left_w, top_h),
                RectF::new(
                    padding + left_w + gap,
                    padding + bot_h + gap,
                    right_w,
                    top_h,
                ),
                RectF::new(padding, padding, left_w, bot_h),
                RectF::new(padding + left_w + gap, padding, right_w, bot_h),
            ]
        }
    };

    tile_frames
        .into_iter()
        .enumerate()
        .map(|(slot_index, tile_frame)| {
            let webview_frame = RectF::new(
                tile_frame.x + border_inset,
                tile_frame.y + border_inset,
                (tile_frame.width - 2.0 * border_inset).max(1.0),
                (tile_frame.height - header_height - border_inset).max(1.0),
            );
            GridTileGeometry {
                slot_index,
                tile_frame,
                webview_frame,
            }
        })
        .collect()
}

/// Anel de seleção do quadro: por fora do quadro, contra o fundo da janela (#273 § 4).
/// Cabe no `GRID_PADDING` e na metade do `GRID_GAP`, então não cobre outro quadro.
pub fn grid_selection_ring_frame(tile_frame: RectF, ring_width: f64) -> RectF {
    RectF::new(
        tile_frame.x - ring_width,
        tile_frame.y - ring_width,
        tile_frame.width + 2.0 * ring_width,
        tile_frame.height + 2.0 * ring_width,
    )
}

/// Medidas do cabeçalho do quadro da Grade (#273 § 4 e § 8.4).
pub const TILE_HEADER_PADDING_LEFT: f64 = 10.0;
pub const TILE_HEADER_GAP: f64 = 6.0;
pub const TILE_STATUS_SIZE: f64 = 8.0;
/// Espaço da marca ✓, reservado mesmo sem seleção para o nome não pular.
pub const TILE_MARK_SIZE: f64 = 10.0;
pub const TILE_KEYCAP_WIDTH: f64 = 26.0;
pub const TILE_KEYCAP_HEIGHT: f64 = 18.0;
pub const TILE_MONOGRAM_SIZE: f64 = 18.0;
pub const TILE_LABEL_HEIGHT: f64 = 16.0;
/// ⤢ de 22 pt num alvo de 28 × altura do cabeçalho, colado à direita.
pub const TILE_FOCUS_TARGET: f64 = 28.0;
/// Abaixo disso o nome do jogo sai da linha; o monograma continua identificando o jogo.
pub const TILE_MIN_GAME_WIDTH: f64 = 40.0;
/// Abaixo disso a etiqueta de estado sai da linha; o estado continua no ponto e no valor acessível.
pub const TILE_MIN_NAME_WIDTH: f64 = 60.0;
/// A leitura de RAM só entra no cabeçalho de quadros com esta largura ou mais (#273 § 8.7).
pub const TILE_RAM_MIN_TILE_WIDTH: f64 = 300.0;

/// Larguras naturais do conteúdo do cabeçalho de um quadro.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileHeaderContent {
    pub has_shortcut: bool,
    /// Largura da etiqueta de estado (`2/3`, `Login`, `Atenção`), se houver.
    pub tag_width: Option<f64>,
    /// Largura da leitura de RAM; `None` em quadros com menos de
    /// [`TILE_RAM_MIN_TILE_WIDTH`].
    pub ram_width: Option<f64>,
    pub name_width: f64,
    pub game_width: f64,
}

/// Posição de cada peça do cabeçalho, em coordenadas do cabeçalho (origem inferior esquerda).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileHeaderLayout {
    pub status: RectF,
    pub mark: RectF,
    pub shortcut: Option<RectF>,
    pub monogram: Option<RectF>,
    pub name: Option<RectF>,
    pub game: Option<RectF>,
    pub tag: Option<RectF>,
    pub ram: Option<RectF>,
    /// Alvo de seleção: todo o cabeçalho à esquerda do ⤢.
    pub select_target: RectF,
    pub focus_target: RectF,
}

impl TileHeaderLayout {
    /// Peças visíveis, para conferir sobreposição e limites.
    pub fn visible_parts(&self) -> Vec<(&'static str, RectF)> {
        let mut parts = vec![
            ("status", self.status),
            ("mark", self.mark),
            ("focus", self.focus_target),
        ];
        parts.extend(self.monogram.map(|r| ("monogram", r)));
        parts.extend(self.name.map(|r| ("name", r)));
        parts.extend(self.shortcut.map(|r| ("shortcut", r)));
        parts.extend(self.game.map(|r| ("game", r)));
        parts.extend(self.tag.map(|r| ("tag", r)));
        parts.extend(self.ram.map(|r| ("ram", r)));
        parts
    }
}

/// Distribui o cabeçalho do quadro da esquerda para a direita:
/// estado · ✓ · ⌘N · monograma · conta · jogo … etiqueta · RAM · ⤢.
///
/// Estado, ✓, ⌘N, monograma e ⤢ têm lugar fixo; só a conta e o jogo encolhem,
/// e o jogo sai antes da conta. A etiqueta e a RAM só entram se a conta mantiver
/// [`TILE_MIN_NAME_WIDTH`]; sem espaço para as duas, a RAM sai primeiro (o estado também
/// está no ponto). Nenhuma peça se sobrepõe a outra nem sai do cabeçalho.
pub fn compute_tile_header_layout(
    width: f64,
    height: f64,
    content: TileHeaderContent,
) -> TileHeaderLayout {
    let centered = |x: f64, w: f64, h: f64| RectF::new(x, ((height - h) / 2.0).floor(), w, h);

    let focus_target = RectF::new(
        (width - TILE_FOCUS_TARGET).max(0.0),
        0.0,
        TILE_FOCUS_TARGET.min(width),
        height,
    );
    // Peças de largura fixa só entram se couberem antes do ⤢ (quadro muito estreito
    // com o painel de lives aberto); o ponto, a ✓ e o ⤢ nunca saem.
    let fixed_limit = focus_target.x - TILE_HEADER_GAP;
    let mut x = TILE_HEADER_PADDING_LEFT;
    let status = centered(x, TILE_STATUS_SIZE, TILE_STATUS_SIZE);
    x += TILE_STATUS_SIZE + TILE_HEADER_GAP;
    let mark = centered(x, TILE_MARK_SIZE, TILE_MARK_SIZE);
    x += TILE_MARK_SIZE + TILE_HEADER_GAP;
    let shortcut = (content.has_shortcut && x + TILE_KEYCAP_WIDTH <= fixed_limit).then(|| {
        let rect = centered(x, TILE_KEYCAP_WIDTH, TILE_KEYCAP_HEIGHT);
        x += TILE_KEYCAP_WIDTH + TILE_HEADER_GAP;
        rect
    });
    let monogram = (x + TILE_MONOGRAM_SIZE <= fixed_limit).then(|| {
        let rect = centered(x, TILE_MONOGRAM_SIZE, TILE_MONOGRAM_SIZE);
        x += TILE_MONOGRAM_SIZE + TILE_HEADER_GAP;
        rect
    });

    let leaves_name = |right: f64| right - TILE_HEADER_GAP - x >= TILE_MIN_NAME_WIDTH;
    let tag_w = content
        .tag_width
        .filter(|tag_w| leaves_name(fixed_limit - tag_w));
    let tag_room = tag_w.map_or(0.0, |w| w + TILE_HEADER_GAP);
    let ram_w = content
        .ram_width
        .filter(|ram_w| leaves_name(fixed_limit - ram_w - tag_room));
    let mut text_right = fixed_limit;
    let ram = ram_w.map(|w| {
        text_right -= w;
        let rect = centered(text_right, w, TILE_LABEL_HEIGHT);
        text_right -= TILE_HEADER_GAP;
        rect
    });
    let tag = tag_w.map(|w| {
        text_right -= w;
        let rect = centered(text_right, w, TILE_LABEL_HEIGHT);
        text_right -= TILE_HEADER_GAP;
        rect
    });
    let available = (text_right - x).max(0.0);

    let name_w = content.name_width.min(available);
    let name = (name_w >= 1.0).then(|| centered(x, name_w, TILE_LABEL_HEIGHT));
    let game_room = available - name_w - TILE_HEADER_GAP;
    let game = (game_room >= TILE_MIN_GAME_WIDTH).then(|| {
        centered(
            x + name_w + TILE_HEADER_GAP,
            content.game_width.min(game_room),
            TILE_LABEL_HEIGHT,
        )
    });

    TileHeaderLayout {
        status,
        mark,
        shortcut,
        monogram,
        name,
        game,
        tag,
        ram,
        select_target: RectF::new(0.0, 0.0, focus_target.x, height),
        focus_target,
    }
}

/// Política única de visibilidade de `WKWebView`s (fonte da verdade para AppKit e testes).
///
/// Diretriz #260 / #262:
/// - Quando a janela está `Hidden` (barra de menus) ou `Minimized`, ou quando o painel
///   `Nova aba` está aberto, TODAS as `WKWebView`s recebem `setHidden(true)`.
/// - Quando a janela está `Visible` e exibindo sessões:
///   - `ViewMode::Focus`: apenas a conta selecionada fica visível (`setHidden(false)`).
///   - `ViewMode::Grid`: apenas as contas da grade (até 4) ficam visíveis (`setHidden(false)`).
pub fn compute_webview_visibility(
    window_state: WindowState,
    is_new_tab_open: bool,
    view_mode: ViewMode,
    active_accounts: &[AccountProfile],
    selected_account_id: Option<Uuid>,
) -> WebViewVisibilityPlan {
    if active_accounts.is_empty()
        || is_new_tab_open
        || !matches!(window_state, WindowState::Visible)
    {
        return WebViewVisibilityPlan {
            visible_account_ids: Vec::new(),
            hidden_account_ids: active_accounts.iter().map(|acc| acc.id).collect(),
        };
    }

    let visible_account_ids = match view_mode {
        ViewMode::Focus => {
            let resolved = selected_account_id
                .filter(|id| active_accounts.iter().any(|acc| acc.id == *id))
                .unwrap_or(active_accounts[0].id);
            vec![resolved]
        }
        ViewMode::Grid => select_grid_account_ids(active_accounts, selected_account_id),
    };

    let visible_set: HashSet<Uuid> = visible_account_ids.iter().copied().collect();
    let hidden_account_ids = active_accounts
        .iter()
        .filter(|acc| !visible_set.contains(&acc.id))
        .map(|acc| acc.id)
        .collect();

    WebViewVisibilityPlan {
        visible_account_ids,
        hidden_account_ids,
    }
}

/// Largura preferida do painel, como é guardada: dentro de [`LIVE_PANEL_MIN_WIDTH`,
/// `LIVE_PANEL_MAX_WIDTH`], em pontos inteiros. Um valor não finito volta ao padrão.
pub fn clamp_live_panel_preference(width: f64) -> f64 {
    if !width.is_finite() {
        return LIVE_PANEL_DEFAULT_WIDTH;
    }
    width
        .clamp(LIVE_PANEL_MIN_WIDTH, LIVE_PANEL_MAX_WIDTH)
        .round()
}

/// Maior largura que o painel pode ocupar em `available_width` (a área à direita da sidebar,
/// menos a divisória): a área dos jogos nunca fica com menos de [`LIVE_PANEL_MIN_GAME_WIDTH`].
pub fn live_panel_max_width(available_width: f64) -> f64 {
    LIVE_PANEL_MAX_WIDTH
        .min(available_width - LIVE_PANEL_MIN_GAME_WIDTH)
        .max(0.0)
        .floor()
}

/// Largura efetiva do painel: a preferida (guardada pela divisória), limitada pela área
/// disponível. Em janelas estreitas o painel cede espaço antes do jogo, abaixo até do mínimo,
/// e a preferência continua guardada para quando a janela voltar a crescer.
pub fn live_panel_width(available_width: f64, preferred: f64) -> f64 {
    clamp_live_panel_preference(preferred).min(live_panel_max_width(available_width))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowLifecycleEvent {
    CloseWindowRequested,
    MinimizeRequested,
    ReopenWindowRequested,
    QuitRequested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowLifecycleEffect {
    pub next_window_state: WindowState,
    pub hide_all_webviews: bool,
    pub keep_sessions_running: bool,
    pub keep_activity_assertion: bool,
    pub terminate_app: bool,
}

/// Modela o ciclo de vida da janela e execução na barra de menus (Critério 2 e 3 da #262).
pub fn evaluate_window_lifecycle(
    event: WindowLifecycleEvent,
    has_active_sessions: bool,
) -> WindowLifecycleEffect {
    match event {
        WindowLifecycleEvent::CloseWindowRequested => WindowLifecycleEffect {
            next_window_state: WindowState::Hidden,
            hide_all_webviews: true,
            keep_sessions_running: has_active_sessions,
            keep_activity_assertion: has_active_sessions,
            terminate_app: false,
        },
        WindowLifecycleEvent::MinimizeRequested => WindowLifecycleEffect {
            next_window_state: WindowState::Minimized,
            hide_all_webviews: true,
            keep_sessions_running: has_active_sessions,
            keep_activity_assertion: has_active_sessions,
            terminate_app: false,
        },
        WindowLifecycleEvent::ReopenWindowRequested => WindowLifecycleEffect {
            next_window_state: WindowState::Visible,
            hide_all_webviews: false,
            keep_sessions_running: has_active_sessions,
            keep_activity_assertion: has_active_sessions,
            terminate_app: false,
        },
        WindowLifecycleEvent::QuitRequested => WindowLifecycleEffect {
            next_window_state: WindowState::Hidden,
            hide_all_webviews: true,
            keep_sessions_running: false,
            keep_activity_assertion: false,
            terminate_app: true,
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortcutAction {
    QuitApp,
    NewTab,
    ToggleViewMode,
    SetFocusView,
    SetGridView,
    ToggleHistoryPanel,
    ToggleCatalogPanel,
    ToggleLivePanel,
    ToggleSidebar,
    ToggleSidebarCompact,
    OpenSettings,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ToggleMuteAccount,
    PopOutAccount,
    RefreshGroup,
    ToggleInputSync,
    SelectAccountSlot(usize),
    SelectPreviousAccount,
    SelectNextAccount,
    CloseSelectedSession,
    CloseWindowToMenuBar,
    MinimizeWindow,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ShortcutModifiers {
    pub command: bool,
    pub shift: bool,
    pub option: bool,
    pub control: bool,
}

impl ShortcutModifiers {
    pub const CMD: Self = Self {
        command: true,
        shift: false,
        option: false,
        control: false,
    };

    pub const CMD_SHIFT: Self = Self {
        command: true,
        shift: true,
        option: false,
        control: false,
    };

    pub const CMD_OPTION: Self = Self {
        command: true,
        shift: false,
        option: true,
        control: false,
    };

    pub const CMD_CONTROL: Self = Self {
        command: true,
        shift: false,
        option: false,
        control: true,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutBinding {
    pub action: ShortcutAction,
    pub key: &'static str,
    pub modifiers: ShortcutModifiers,
    pub menu_title: &'static str,
}

pub const APP_SHORTCUTS: &[ShortcutBinding] = &[
    ShortcutBinding {
        action: ShortcutAction::QuitApp,
        key: "q",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Sair do Idle Hub",
    },
    ShortcutBinding {
        action: ShortcutAction::NewTab,
        key: "t",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Nova aba de jogo",
    },
    ShortcutBinding {
        action: ShortcutAction::ToggleViewMode,
        key: "g",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Alternar foco e grade",
    },
    ShortcutBinding {
        action: ShortcutAction::SetFocusView,
        key: "1",
        modifiers: ShortcutModifiers::CMD_OPTION,
        menu_title: "Visão em foco",
    },
    ShortcutBinding {
        action: ShortcutAction::SetGridView,
        key: "2",
        modifiers: ShortcutModifiers::CMD_OPTION,
        menu_title: "Visão em grade",
    },
    ShortcutBinding {
        action: ShortcutAction::ToggleHistoryPanel,
        key: "y",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Histórico de sessões",
    },
    ShortcutBinding {
        action: ShortcutAction::ToggleCatalogPanel,
        key: "k",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Catálogo de jogos",
    },
    ShortcutBinding {
        action: ShortcutAction::ToggleLivePanel,
        key: "l",
        modifiers: ShortcutModifiers::CMD_OPTION,
        menu_title: "Painel de lives",
    },
    ShortcutBinding {
        action: ShortcutAction::ToggleSidebar,
        key: "s",
        modifiers: ShortcutModifiers::CMD_CONTROL,
        menu_title: "Mostrar ou ocultar barra lateral",
    },
    ShortcutBinding {
        action: ShortcutAction::ToggleSidebarCompact,
        key: "s",
        modifiers: ShortcutModifiers::CMD_OPTION,
        menu_title: "Compactar ou expandir barra lateral",
    },
    ShortcutBinding {
        action: ShortcutAction::OpenSettings,
        key: ",",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Ajustes…",
    },
    ShortcutBinding {
        action: ShortcutAction::ZoomIn,
        key: "=",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Aumentar zoom",
    },
    ShortcutBinding {
        action: ShortcutAction::ZoomOut,
        key: "-",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Diminuir zoom",
    },
    ShortcutBinding {
        action: ShortcutAction::ZoomReset,
        key: "0",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Zoom padrão (100%)",
    },
    ShortcutBinding {
        action: ShortcutAction::ToggleMuteAccount,
        key: "M",
        modifiers: ShortcutModifiers::CMD_SHIFT,
        menu_title: "Silenciar ou ativar som da conta",
    },
    ShortcutBinding {
        action: ShortcutAction::PopOutAccount,
        key: "P",
        modifiers: ShortcutModifiers::CMD_SHIFT,
        menu_title: "Destacar conta em janela",
    },
    ShortcutBinding {
        action: ShortcutAction::RefreshGroup,
        key: "R",
        modifiers: ShortcutModifiers::CMD_SHIFT,
        menu_title: "Atualizar todas do grupo",
    },
    ShortcutBinding {
        action: ShortcutAction::ToggleInputSync,
        key: "S",
        modifiers: ShortcutModifiers::CMD_SHIFT,
        menu_title: "Sincronizar controles (⇆)",
    },
    ShortcutBinding {
        action: ShortcutAction::SelectAccountSlot(0),
        key: "1",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Conta 1",
    },
    ShortcutBinding {
        action: ShortcutAction::SelectAccountSlot(1),
        key: "2",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Conta 2",
    },
    ShortcutBinding {
        action: ShortcutAction::SelectAccountSlot(2),
        key: "3",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Conta 3",
    },
    ShortcutBinding {
        action: ShortcutAction::SelectAccountSlot(3),
        key: "4",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Conta 4",
    },
    ShortcutBinding {
        action: ShortcutAction::SelectPreviousAccount,
        key: "[",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Conta anterior",
    },
    ShortcutBinding {
        action: ShortcutAction::SelectNextAccount,
        key: "]",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Próxima conta",
    },
    ShortcutBinding {
        action: ShortcutAction::CloseSelectedSession,
        key: "W",
        modifiers: ShortcutModifiers::CMD_SHIFT,
        menu_title: "Encerrar sessão atual",
    },
    ShortcutBinding {
        action: ShortcutAction::CloseWindowToMenuBar,
        key: "w",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Fechar janela",
    },
    ShortcutBinding {
        action: ShortcutAction::MinimizeWindow,
        key: "m",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Minimizar",
    },
    ShortcutBinding {
        action: ShortcutAction::Undo,
        key: "z",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Desfazer",
    },
    ShortcutBinding {
        action: ShortcutAction::Redo,
        key: "Z",
        modifiers: ShortcutModifiers::CMD_SHIFT,
        menu_title: "Refazer",
    },
    ShortcutBinding {
        action: ShortcutAction::Cut,
        key: "x",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Recortar",
    },
    ShortcutBinding {
        action: ShortcutAction::Copy,
        key: "c",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Copiar",
    },
    ShortcutBinding {
        action: ShortcutAction::Paste,
        key: "v",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Colar",
    },
    ShortcutBinding {
        action: ShortcutAction::SelectAll,
        key: "a",
        modifiers: ShortcutModifiers::CMD,
        menu_title: "Selecionar tudo",
    },
];

pub fn find_shortcut_action(key: &str, modifiers: ShortcutModifiers) -> Option<ShortcutAction> {
    APP_SHORTCUTS
        .iter()
        .find(|binding| binding.key.eq_ignore_ascii_case(key) && binding.modifiers == modifiers)
        .map(|binding| binding.action)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_account(group_id: Uuid, name: &str, sort_order: i64) -> AccountProfile {
        AccountProfile {
            id: Uuid::new_v4(),
            group_id,
            account_name: name.to_string(),
            url: "https://example.com/game".to_string(),
            data_store_uuid: Uuid::new_v4(),
            is_active: true,
            sort_order,
            zoom_percent: crate::settings::DEFAULT_ZOOM_PERCENT,
            is_muted: false,
            custom_tag: None,
            accent_color_idx: None,
            last_voted_at: None,
            created_at: 1000,
            updated_at: 1000,
        }
    }

    #[test]
    fn grid_selection_shows_all_when_four_or_fewer_and_scopes_to_selected_group_above_four() {
        let group_a = Uuid::new_v4();
        let group_b = Uuid::new_v4();

        let a1 = make_account(group_a, "A1", 0);
        let a2 = make_account(group_a, "A2", 1);
        let b1 = make_account(group_b, "B1", 0);
        let b2 = make_account(group_b, "B2", 1);

        // Até 4 sessões totais (2+2): mostra todas as 4 lado a lado sem trocar ao selecionar outra.
        let four_mixed = vec![a1.clone(), a2.clone(), b1.clone(), b2.clone()];
        assert_eq!(
            select_grid_account_ids(&four_mixed, Some(a1.id)),
            vec![a1.id, a2.id, b1.id, b2.id]
        );
        assert_eq!(
            select_grid_account_ids(&four_mixed, Some(b2.id)),
            vec![a1.id, a2.id, b1.id, b2.id]
        );

        // Com 8 sessões (4 no Grupo A + 4 no Grupo B): exibe as 4 contas do grupo selecionado.
        let a3 = make_account(group_a, "A3", 2);
        let a4 = make_account(group_a, "A4", 3);
        let b3 = make_account(group_b, "B3", 2);
        let b4 = make_account(group_b, "B4", 3);
        let eight = vec![
            a1.clone(),
            a2.clone(),
            a3.clone(),
            a4.clone(),
            b1.clone(),
            b2.clone(),
            b3.clone(),
            b4.clone(),
        ];

        assert_eq!(
            select_grid_account_ids(&eight, Some(a2.id)),
            vec![a1.id, a2.id, a3.id, a4.id]
        );
        assert_eq!(
            select_grid_account_ids(&eight, Some(b3.id)),
            vec![b1.id, b2.id, b3.id, b4.id]
        );

        // Se o grupo selecionado tiver apenas 1 conta e houver >4 ativas no total, inclui a selecionada e completa até 4.
        let group_c = Uuid::new_v4();
        let c1 = make_account(group_c, "C1", 0);
        let nine = vec![a1.clone(), a2.clone(), a3.clone(), a4.clone(), c1.clone()];
        let picked = select_grid_account_ids(&nine, Some(c1.id));
        assert_eq!(picked.len(), 4);
        assert!(picked.contains(&c1.id));
    }

    #[test]
    fn grid_geometry_never_overlaps_and_respects_header_insets() {
        for count in 1..=4 {
            let tiles = compute_grid_tile_rects(960.0, 720.0, count, 8.0, 8.0, 28.0, 1.0);
            assert_eq!(tiles.len(), count);
            for (i, t) in tiles.iter().enumerate() {
                assert!(t.tile_frame.x >= 8.0 && t.tile_frame.y >= 8.0);
                assert!(t.tile_frame.right() <= 952.001 && t.tile_frame.top() <= 712.001);
                assert!(t.webview_frame.width > 100.0 && t.webview_frame.height > 100.0);
                // WebView nunca invade a barra de título de 28px no topo do quadro.
                assert!((t.webview_frame.top() - (t.tile_frame.top() - 28.0)).abs() < 0.01);

                for other in tiles.iter().skip(i + 1) {
                    assert!(
                        !t.tile_frame.intersects(other.tile_frame),
                        "quadros {i} e {} sobrepostos para count={count}",
                        other.slot_index
                    );
                }
            }
        }

        // Em janela estreita com 2 contas, empilha verticalmente; em janela larga, lado a lado.
        let wide_two = compute_grid_tile_rects(960.0, 720.0, 2, 8.0, 8.0, 28.0, 1.0);
        assert!(wide_two[1].tile_frame.x > wide_two[0].tile_frame.right());
        assert!((wide_two[0].tile_frame.y - wide_two[1].tile_frame.y).abs() < 0.01);

        let narrow_two = compute_grid_tile_rects(420.0, 760.0, 2, 8.0, 8.0, 28.0, 1.0);
        assert!(narrow_two[0].tile_frame.y > narrow_two[1].tile_frame.top());
    }

    #[test]
    fn visibility_policy_hides_all_webviews_when_minimized_hidden_or_new_tab() {
        let group_a = Uuid::new_v4();
        let accounts: Vec<AccountProfile> = (0..4)
            .map(|i| make_account(group_a, &format!("Conta {}", i + 1), i))
            .collect();
        let selected = accounts[1].id;

        // Visível em foco: apenas a selecionada visível, 3 ocultas.
        let focus_visible = compute_webview_visibility(
            WindowState::Visible,
            false,
            ViewMode::Focus,
            &accounts,
            Some(selected),
        );
        assert_eq!(focus_visible.visible_account_ids, vec![selected]);
        assert_eq!(focus_visible.hidden_account_ids.len(), 3);
        assert!(!focus_visible.is_hidden(selected));
        assert!(focus_visible.is_hidden(accounts[0].id));

        // Visível em grade: todas as 4 visíveis, 0 ocultas.
        let grid_visible = compute_webview_visibility(
            WindowState::Visible,
            false,
            ViewMode::Grid,
            &accounts,
            Some(selected),
        );
        assert_eq!(grid_visible.visible_account_ids.len(), 4);
        assert!(grid_visible.hidden_account_ids.is_empty());

        // Minimizada (tanto em foco quanto em grade): TODAS ocultas (setHidden(true)).
        for mode in [ViewMode::Focus, ViewMode::Grid] {
            let minimized = compute_webview_visibility(
                WindowState::Minimized,
                false,
                mode,
                &accounts,
                Some(selected),
            );
            assert!(minimized.visible_account_ids.is_empty());
            assert_eq!(minimized.hidden_account_ids.len(), 4);

            // Sem janela (barra de menus): TODAS ocultas (setHidden(true)).
            let hidden = compute_webview_visibility(
                WindowState::Hidden,
                false,
                mode,
                &accounts,
                Some(selected),
            );
            assert!(hidden.visible_account_ids.is_empty());
            assert_eq!(hidden.hidden_account_ids.len(), 4);

            // Painel Nova Aba aberto: TODAS ocultas.
            let new_tab = compute_webview_visibility(
                WindowState::Visible,
                true,
                mode,
                &accounts,
                Some(selected),
            );
            assert!(new_tab.visible_account_ids.is_empty());
            assert_eq!(new_tab.hidden_account_ids.len(), 4);
        }
    }

    #[test]
    fn lifecycle_policy_distinguishes_close_window_minimize_reopen_and_quit() {
        let close = evaluate_window_lifecycle(WindowLifecycleEvent::CloseWindowRequested, true);
        assert_eq!(close.next_window_state, WindowState::Hidden);
        assert!(close.hide_all_webviews);
        assert!(close.keep_sessions_running);
        assert!(close.keep_activity_assertion);
        assert!(!close.terminate_app);

        let minimize = evaluate_window_lifecycle(WindowLifecycleEvent::MinimizeRequested, true);
        assert_eq!(minimize.next_window_state, WindowState::Minimized);
        assert!(minimize.hide_all_webviews);
        assert!(minimize.keep_sessions_running);
        assert!(minimize.keep_activity_assertion);
        assert!(!minimize.terminate_app);

        let reopen = evaluate_window_lifecycle(WindowLifecycleEvent::ReopenWindowRequested, true);
        assert_eq!(reopen.next_window_state, WindowState::Visible);
        assert!(!reopen.hide_all_webviews);
        assert!(reopen.keep_sessions_running);
        assert!(reopen.keep_activity_assertion);
        assert!(!reopen.terminate_app);

        let quit = evaluate_window_lifecycle(WindowLifecycleEvent::QuitRequested, true);
        assert!(quit.hide_all_webviews);
        assert!(!quit.keep_sessions_running);
        assert!(!quit.keep_activity_assertion);
        assert!(quit.terminate_app);
    }

    #[test]
    fn selection_ring_stays_in_padding_and_gap_without_covering_other_tiles() {
        // 860 × 540 com barra expandida (220), compacta (56) e oculta; mais uma janela larga.
        for (w, h) in [
            (640.0, 496.0),
            (804.0, 496.0),
            (860.0, 496.0),
            (1240.0, 736.0),
        ] {
            for count in 1..=4 {
                let tiles = compute_grid_tile_rects(w, h, count, 8.0, 8.0, 28.0, 1.0);
                for tile in &tiles {
                    let ring = grid_selection_ring_frame(tile.tile_frame, 2.0);
                    assert!(ring.x >= 0.0 && ring.y >= 0.0);
                    assert!(ring.right() <= w && ring.top() <= h);
                    for other in tiles.iter().filter(|t| t.slot_index != tile.slot_index) {
                        assert!(!ring.intersects(other.tile_frame));
                        let other_ring = grid_selection_ring_frame(other.tile_frame, 2.0);
                        assert!(!ring.intersects(other_ring));
                    }
                }
            }
        }
    }

    #[test]
    fn tile_header_keeps_fixed_parts_and_never_overlaps() {
        let long = TileHeaderContent {
            has_shortcut: true,
            tag_width: Some(48.0),
            ram_width: Some(72.0),
            name_width: 320.0,
            game_width: 260.0,
        };
        // Quadro mais estreito (308, janela mínima com barra expandida) até o mais largo.
        for width in [96.0, 120.0, 200.0, 306.0, 398.0, 612.0, 1222.0] {
            for content in [
                long,
                TileHeaderContent {
                    has_shortcut: false,
                    tag_width: None,
                    ram_width: Some(150.0),
                    name_width: 40.0,
                    game_width: 60.0,
                },
            ] {
                let layout = compute_tile_header_layout(width, 27.0, content);
                let parts = layout.visible_parts();
                for (name, rect) in &parts {
                    assert!(
                        rect.x >= 0.0 && rect.right() <= width,
                        "{name} fora em {width}"
                    );
                    assert!(
                        rect.y >= 0.0 && rect.top() <= 27.0,
                        "{name} fora em {width}"
                    );
                }
                for (i, (a_name, a)) in parts.iter().enumerate() {
                    for (b_name, b) in &parts[i + 1..] {
                        assert!(!a.intersects(*b), "{a_name} cobre {b_name} em {width}");
                    }
                }
                assert_eq!(layout.focus_target.width, 28.0_f64.min(width));
                assert_eq!(layout.select_target.right(), layout.focus_target.x);
                if width >= 120.0 {
                    assert_eq!(layout.shortcut.is_some(), content.has_shortcut);
                }
                if width >= 200.0 {
                    assert!(layout.monogram.is_some() && layout.name.is_some());
                }
            }
        }

        // No quadro mínimo (306 de cabeçalho) a etiqueta e o jogo cabem ao lado da conta.
        let narrow = compute_tile_header_layout(306.0, 27.0, long);
        assert!(narrow.tag.is_some());
        assert!(narrow.name.unwrap().width >= TILE_MIN_NAME_WIDTH);
        // Sem espaço para etiqueta e RAM juntas, a RAM sai e a etiqueta fica colada ao ⤢.
        assert!(narrow.ram.is_none());
        assert_eq!(
            narrow.tag.unwrap().right(),
            narrow.focus_target.x - TILE_HEADER_GAP
        );
        // Sem etiqueta, a RAM ocupa o lugar dela junto ao ⤢ e a conta mantém o mínimo.
        let ram_only = compute_tile_header_layout(
            306.0,
            27.0,
            TileHeaderContent {
                tag_width: None,
                ..long
            },
        );
        let ram = ram_only.ram.expect("RAM visível no quadro mínimo");
        assert_eq!(ram.right(), ram_only.focus_target.x - TILE_HEADER_GAP);
        assert!(ram_only.name.unwrap().width >= TILE_MIN_NAME_WIDTH);
        assert!(ram_only.name.unwrap().right() <= ram.x - TILE_HEADER_GAP);
        // Com espaço, as duas: etiqueta à esquerda da RAM.
        let wide = compute_tile_header_layout(612.0, 27.0, long);
        let (tag, ram) = (wide.tag.unwrap(), wide.ram.unwrap());
        assert_eq!(tag.right() + TILE_HEADER_GAP, ram.x);
        // O jogo sai antes da conta: abaixo do mínimo, a conta ocupa o espaço.
        let tight = compute_tile_header_layout(200.0, 27.0, long);
        assert!(tight.game.is_none());
        assert!(tight.tag.is_none());
        assert!(tight.name.unwrap().width > 0.0);
        // Nome curto: o jogo vem logo depois e usa só a própria largura.
        let short = compute_tile_header_layout(
            612.0,
            27.0,
            TileHeaderContent {
                has_shortcut: true,
                tag_width: None,
                ram_width: None,
                name_width: 50.0,
                game_width: 70.0,
            },
        );
        let game = short.game.expect("jogo visível");
        let name = short.name.expect("conta visível");
        assert_eq!(name.width, 50.0);
        assert_eq!(game.x, name.right() + TILE_HEADER_GAP);
        assert_eq!(game.width, 70.0);
    }

    #[test]
    fn keyboard_shortcuts_have_zero_conflicts_and_cover_core_macos_bindings() {
        let mut seen = HashSet::new();
        for binding in APP_SHORTCUTS {
            assert!(
                seen.insert((binding.key.to_ascii_lowercase(), binding.modifiers)),
                "conflito de atalho encontrado: {} ({:?})",
                binding.key,
                binding.modifiers
            );
            // Regra AppKit NSMenuItem: atalhos alfabéticos com Shift devem usar letra maiúscula
            // para que performKeyEquivalent não confunda ⌘⇧W com ⌘W ou ⌘⇧Z com ⌘Z.
            if binding.modifiers.shift && binding.key.len() == 1 {
                let ch = binding.key.chars().next().unwrap();
                if ch.is_ascii_alphabetic() {
                    assert!(
                        ch.is_ascii_uppercase(),
                        "atalho AppKit com Shift deve usar keyEquivalent maiúsculo: {}",
                        binding.key
                    );
                }
            }
        }

        assert_eq!(
            find_shortcut_action("t", ShortcutModifiers::CMD),
            Some(ShortcutAction::NewTab)
        );
        assert_eq!(
            find_shortcut_action("g", ShortcutModifiers::CMD),
            Some(ShortcutAction::ToggleViewMode)
        );
        assert_eq!(
            find_shortcut_action("1", ShortcutModifiers::CMD),
            Some(ShortcutAction::SelectAccountSlot(0))
        );
        assert_eq!(
            find_shortcut_action("4", ShortcutModifiers::CMD),
            Some(ShortcutAction::SelectAccountSlot(3))
        );
        assert_eq!(
            find_shortcut_action("[", ShortcutModifiers::CMD),
            Some(ShortcutAction::SelectPreviousAccount)
        );
        assert_eq!(
            find_shortcut_action("]", ShortcutModifiers::CMD),
            Some(ShortcutAction::SelectNextAccount)
        );
        assert_eq!(
            find_shortcut_action("w", ShortcutModifiers::CMD),
            Some(ShortcutAction::CloseWindowToMenuBar)
        );
        assert_eq!(
            find_shortcut_action("w", ShortcutModifiers::CMD_SHIFT),
            Some(ShortcutAction::CloseSelectedSession)
        );
        assert_eq!(
            find_shortcut_action("m", ShortcutModifiers::CMD),
            Some(ShortcutAction::MinimizeWindow)
        );
        assert_eq!(
            find_shortcut_action("q", ShortcutModifiers::CMD),
            Some(ShortcutAction::QuitApp)
        );
        assert_eq!(
            find_shortcut_action("y", ShortcutModifiers::CMD),
            Some(ShortcutAction::ToggleHistoryPanel)
        );
        assert_eq!(
            find_shortcut_action("k", ShortcutModifiers::CMD),
            Some(ShortcutAction::ToggleCatalogPanel)
        );
        assert_eq!(
            find_shortcut_action("l", ShortcutModifiers::CMD_OPTION),
            Some(ShortcutAction::ToggleLivePanel)
        );
    }

    #[test]
    fn shortcut_slots_follow_current_group_and_never_reach_another_game() {
        let group_a = Uuid::new_v4();
        let group_b = Uuid::new_v4();
        let a1 = make_account(group_a, "A1", 0);
        let a2 = make_account(group_a, "A2", 1);
        let b1 = make_account(group_b, "B1", 0);
        let b2 = make_account(group_b, "B2", 1);
        let mut closed_a = make_account(group_a, "A fechada", 2);
        closed_a.is_active = false;

        // 2 + 2 sessões: a Grade mostra as 4, mas ⌘1–⌘4 só alcançam o grupo atual.
        let mixed = vec![a1.clone(), a2.clone(), closed_a, b1.clone(), b2.clone()];
        let active: Vec<AccountProfile> = mixed.iter().filter(|a| a.is_active).cloned().collect();
        assert_eq!(
            select_grid_account_ids(&active, Some(a1.id)),
            vec![a1.id, a2.id, b1.id, b2.id]
        );
        assert_eq!(
            select_shortcut_account_ids(&mixed, Some(group_a)),
            vec![a1.id, a2.id]
        );
        assert_eq!(
            select_shortcut_account_ids(&mixed, Some(group_b)),
            vec![b1.id, b2.id]
        );
        assert!(select_shortcut_account_ids(&mixed, None).is_empty());
        assert!(select_shortcut_account_ids(&mixed, Some(Uuid::new_v4())).is_empty());

        // Grupo com mais de 4 contas salvas: só as 4 primeiras ativas recebem número.
        let five: Vec<AccountProfile> = (0..5)
            .map(|idx| make_account(group_a, &format!("A{idx}"), idx))
            .collect();
        let ids = select_shortcut_account_ids(&five, Some(group_a));
        assert_eq!(
            ids,
            five[..ACCOUNT_SHORTCUT_SLOTS]
                .iter()
                .map(|a| a.id)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn monograms_follow_the_specification_examples() {
        assert_eq!(monogram_text("Evolve Idle — Universo"), "EV");
        assert_eq!(monogram_text("Trimps"), "TR");
        assert_eq!(monogram_text("  é-jogo"), "ÉJ");
        assert_eq!(monogram_text("—"), "?");
        // Exemplos da paleta em tokens.json: âmbar (7) e verde-água (6).
        assert_eq!(monogram_palette_index("pmotschmann.github.io"), 7);
        assert_eq!(monogram_palette_index("trimps.github.io"), 6);
    }

    #[test]
    fn sidebar_width_follows_mode_and_window_width() {
        assert_eq!(sidebar_width(SidebarMode::Expanded, 1240.0), 244.0);
        assert_eq!(sidebar_width(SidebarMode::Expanded, 1000.0), 244.0);
        assert_eq!(sidebar_width(SidebarMode::Expanded, 999.0), 220.0);
        assert_eq!(sidebar_width(SidebarMode::Expanded, 860.0), 220.0);
        assert_eq!(sidebar_width(SidebarMode::Compact, 860.0), 56.0);
        assert_eq!(sidebar_width(SidebarMode::Compact, 1600.0), 56.0);
        assert_eq!(sidebar_width(SidebarMode::Hidden, 1240.0), 0.0);
        // Na janela mínima, a barra expandida deixa 640 pt para o conteúdo.
        assert_eq!(860.0 - sidebar_width(SidebarMode::Expanded, 860.0), 640.0);
    }

    #[test]
    fn sidebar_shortcuts_toggle_between_states() {
        assert_eq!(
            find_shortcut_action("s", ShortcutModifiers::CMD_CONTROL),
            Some(ShortcutAction::ToggleSidebar)
        );
        assert_eq!(
            find_shortcut_action("s", ShortcutModifiers::CMD_OPTION),
            Some(ShortcutAction::ToggleSidebarCompact)
        );
        assert_eq!(find_shortcut_action("s", ShortcutModifiers::CMD), None);
    }

    #[test]
    fn live_panel_width_is_bounded_and_preserves_game_area() {
        let default = LIVE_PANEL_DEFAULT_WIDTH;
        // Janela padrão (1240 pt - barra lateral 244 pt - divisória): o padrão de 920 pt não
        // cabe; o painel cede e o jogo fica com o mínimo.
        assert_eq!(
            live_panel_width(995.0, default),
            995.0 - LIVE_PANEL_MIN_GAME_WIDTH
        );
        // Com espaço (barra lateral compacta, janela larga), vale o padrão.
        assert_eq!(live_panel_width(1400.0, default), default);
        assert_eq!(live_panel_width(995.0, 480.0), 480.0);
        // Telas largas: a preferência vale até o máximo.
        assert_eq!(live_panel_width(2400.0, 5000.0), LIVE_PANEL_MAX_WIDTH);
        assert_eq!(live_panel_width(2400.0, 10.0), LIVE_PANEL_MIN_WIDTH);
        // Área estreita: o painel cede para manter o jogo com a largura mínima.
        assert_eq!(
            live_panel_width(615.0, default),
            615.0 - LIVE_PANEL_MIN_GAME_WIDTH
        );
        assert_eq!(live_panel_width(100.0, default), 0.0);
        for available in [0.0, 240.0, 615.0, 995.0, 1600.0, 4000.0] {
            for preferred in [0.0, LIVE_PANEL_MIN_WIDTH, default, 900.0, f64::NAN] {
                let panel = live_panel_width(available, preferred);
                assert!((0.0..=LIVE_PANEL_MAX_WIDTH).contains(&panel));
                assert!(available - panel >= LIVE_PANEL_MIN_GAME_WIDTH.min(available));
                assert_eq!(panel, panel.floor());
            }
        }
    }

    #[test]
    fn live_panel_preference_is_clamped_and_whole() {
        assert_eq!(
            clamp_live_panel_preference(f64::NAN),
            LIVE_PANEL_DEFAULT_WIDTH
        );
        assert_eq!(
            clamp_live_panel_preference(f64::INFINITY),
            LIVE_PANEL_DEFAULT_WIDTH
        );
        assert_eq!(clamp_live_panel_preference(1.0), LIVE_PANEL_MIN_WIDTH);
        assert_eq!(clamp_live_panel_preference(99_999.0), LIVE_PANEL_MAX_WIDTH);
        assert_eq!(clamp_live_panel_preference(600.4), 600.0);
        const {
            assert!(LIVE_PANEL_MIN_WIDTH <= LIVE_PANEL_DEFAULT_WIDTH);
            assert!(LIVE_PANEL_DEFAULT_WIDTH <= LIVE_PANEL_MAX_WIDTH);
        }
    }
}
