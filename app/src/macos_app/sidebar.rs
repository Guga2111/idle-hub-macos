//! Barra lateral de jogos e contas e barra superior da janela (#275, especificação #273 § 8).
//!
//! A barra lateral tem três estados: lista expandida (244/220 pt), trilho compacto (56 pt) e
//! oculta. Os comandos globais (modo, Catálogo, Histórico, Lives e Nova aba) ficam na barra
//! superior, que continua visível nos três estados. Alternar o estado só muda frames: as
//! `WKWebView`s das sessões continuam as mesmas.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, DefinedClass, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSBox, NSButton, NSCellImagePosition, NSControlSize, NSEvent,
    NSEventModifierFlags, NSEventType, NSFontWeightRegular, NSFontWeightSemibold, NSImageView,
    NSLineBreakMode, NSMenu, NSMenuItem, NSScrollView, NSScroller, NSScrollerStyle,
    NSTextAlignment, NSTextField, NSView,
};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSPoint, NSProcessInfo, NSRect, NSSize, NSString,
};
use serde_json::{json, Value};
use uuid::Uuid;

use super::theme::{
    self, font, font_tabular, ButtonStyle, Plate, Weight, BORDER_WIDTH, CONTROL_HEIGHT, ICON_LG,
    ICON_MD, ICON_SM, ICON_XS, RADIUS_LG, RADIUS_MD, RADIUS_SM, RADIUS_XL, SPACE_1, SPACE_2,
    SPACE_3, SPACE_4, SPACE_5, SPACE_6, SPACE_8, TEXT_2XS, TEXT_LG, TEXT_SM, TEXT_XS,
};
use super::{
    make_custom_box, make_label_with, make_wrapping_label_with, ns_rect_to_json, AppDelegate,
    FlippedView, MainOverlay,
};
use crate::game_modules::{has_module_accounts, GameModuleId};
use crate::layout::{monogram_palette_index, monogram_text, sidebar_width};
use crate::memory::{self, TabMemory};
use crate::model::{
    AccountProfile, AttentionKind, GameGroupView, SessionHealthState, SidebarMode, SidebarState,
    ViewMode,
};
use crate::recovery::{format_session_elapsed, spoken_session_elapsed, SessionHealthSnapshot};
use crate::topidle::VoteStatus;

// Métricas da barra superior e da barra lateral, todas na escala de 4 pt de `theme`.

/// Barra superior dentro da janela: botão da barra lateral, título e comandos globais.
pub(super) const TOP_BAR_HEIGHT: f64 = 11.0 * SPACE_1;
const TOP_BAR_PADDING_X: f64 = SPACE_3;
/// Entre grupos da barra superior (título, modo, ferramentas).
const TOP_BAR_GAP: f64 = SPACE_2;
/// Entre botões de ícone vizinhos.
const TOOL_GAP: f64 = SPACE_1;
const TOOLS_SEPARATOR_HEIGHT: f64 = SPACE_5;
/// Recuo do texto da barra lateral (título da seção, vínculo e rodapé).
const INSET_X: f64 = SPACE_4;
const SECTION_HEIGHT: f64 = SPACE_8;
const TOTAL_LABEL_WIDTH: f64 = 22.0 * SPACE_1;
const LABEL_HEIGHT: f64 = SPACE_4;
const FOOTER_HEIGHT: f64 = 14.0 * SPACE_1;
const LINK_STRIP_HEIGHT: f64 = CONTROL_HEIGHT;
const SMALL_BUTTON: f64 = SPACE_6;
const LIST_PADDING_X: f64 = SPACE_2;
const CARD_PAD_X: f64 = SPACE_2;
const GROUP_HEADER_HEIGHT: f64 = 46.0;
const GROUP_MARGIN_TOP: f64 = SPACE_2;
const DISCLOSURE_WIDTH: f64 = 18.0;
const GROUP_DOT_SIZE: f64 = 10.0;
const AVATAR_SIZE: f64 = 28.0;
const AVATAR_DOT_SIZE: f64 = 9.0;
const DASHED_ADD_HEIGHT: f64 = 32.0;
const ROW_HEIGHT: f64 = 38.0;
/// Conta com sessão ativa: avatar 28×28 com status no canto, nome/atalho e tempo/RAM.
const ACTIVE_ROW_HEIGHT: f64 = 46.0;
/// Maior tempo de sessão curto: a 2ª linha reserva esta largura para o tempo, e a RAM fica
/// num quadro fixo alinhado à direita, sem “pular” a cada amostra (algarismos de largura fixa).
const WIDEST_SESSION_LABEL: &str = "88 h 88";
/// Faixa fixa da memória do app, acima do vínculo do Mac; o total cabe até `99.999 MiB`.
const MEMORY_STRIP_HEIGHT: f64 = CONTROL_HEIGHT;
const MEMORY_VALUE_WIDTH: f64 = 16.0 * SPACE_1;
const ROW_MARGIN_TOP: f64 = SPACE_1;
const DOT_SIZE: f64 = SPACE_2;
const CLOSE_TARGET: f64 = 20.0;
const KEYCAP_WIDTH: f64 = SPACE_6;
const KEYCAP_HEIGHT: f64 = 18.0;
const NAME_HEIGHT: f64 = 18.0;
/// ✓ de seleção: 2 pt para dentro do canto da placa.
const MARK_INSET: f64 = 2.0;
const RAIL_GROUP_X: f64 = SPACE_2;
const RAIL_GROUP_WIDTH: f64 = 10.0 * SPACE_1;
const RAIL_HEADER_HEIGHT: f64 = 12.0 * SPACE_1;
const RAIL_MONOGRAM_SIZE: f64 = SPACE_6;
const RAIL_ACCOUNT_SIZE: f64 = SPACE_8;
const RAIL_ACCOUNT_STEP: f64 = SPACE_8 + SPACE_1;
const RAIL_FOOTER_HEIGHT: f64 = 20.0 * SPACE_1;

/// Origem vertical que centra uma peça de altura `h` numa faixa de altura `band` em `y`.
fn centered(y: f64, band: f64, h: f64) -> f64 {
    y + ((band - h) / 2.0).floor()
}

pub(super) struct SidebarControls {
    pub(super) container: Retained<NSBox>,
    pub(super) edge: Retained<NSBox>,
    section_label: Retained<NSTextField>,
    total_label: Retained<NSTextField>,
    pub(super) scroll_view: Retained<NSScrollView>,
    link_separator: Retained<NSBox>,
    /// Rodapé fixo com a memória medida do Idle Hub (só na barra expandida).
    memory_strip: Retained<NSView>,
    memory_title: Retained<NSTextField>,
    memory_value: Retained<NSTextField>,
    optimize_ram_button: Retained<theme::Button>,
    link_strip: Retained<NSView>,
    pub(super) account_status_label: Retained<NSTextField>,
    pub(super) verify_link_button: Retained<theme::Button>,
    pub(super) unlink_button: Retained<theme::Button>,
    footer: Retained<NSView>,
    footer_title: Retained<NSTextField>,
    footer_detail: Retained<NSTextField>,
    /// Conta ativa do rodapé, com o estado e o jogo, para refazer a 2ª linha a cada leitura.
    footer_memory: RefCell<Option<(Uuid, String, String)>>,
    login_button: Retained<theme::Button>,
    compact_button: Retained<theme::Button>,
    rail_add_button: Retained<theme::Button>,
    rail_expand_button: Retained<theme::Button>,
    pub(super) horizontal_dividers: Vec<Retained<NSBox>>,
    pub(super) selected_plates: RefCell<Vec<(Retained<NSBox>, Plate)>>,
    /// Estado e largura da última construção da lista, para refazê-la ao mudar.
    built: Cell<Option<(SidebarMode, f64)>>,
    /// Controles da lista na ordem de Tab.
    key_views: RefCell<Vec<Retained<NSView>>>,
    /// Altura do conteúdo da lista; o documento ocupa ao menos a área visível.
    content_height: Cell<f64>,
    /// A lista foi refeita mais estreita para a barra de rolagem clássica.
    narrowed: Cell<bool>,
}

/// Largura mínima do título da conta antes de a pill de voto encolher para o ícone.
const VOTE_PILL_MIN_TITLE: f64 = 120.0;

pub(super) struct TopBarControls {
    pub(super) bar: Retained<NSBox>,
    pub(super) separator: Retained<NSBox>,
    pub(super) tools_separator: Retained<NSBox>,
    sidebar_button: Retained<theme::Button>,
    title_label: Retained<NSTextField>,
    subtitle_label: Retained<NSTextField>,
    pub(super) account_picker: Retained<theme::Button>,
    pub(super) pokeafk_button: Retained<theme::Button>,
    pub(super) monitor_button: Retained<theme::Button>,
    pub(super) update_button: Retained<theme::Button>,
    /// Voto da conta em foco no TopIdle: espera restante ou "Votar".
    pub(super) vote_button: Retained<theme::Button>,
    pub(super) mode_control: Retained<theme::ModeControl>,
    pub(super) mute_button: Retained<theme::Button>,
    pub(super) refresh_group_button: Retained<theme::Button>,
    pub(super) popout_button: Retained<theme::Button>,
    pub(super) catalog_button: Retained<theme::Button>,
    pub(super) history_button: Retained<theme::Button>,
    pub(super) live_button: Retained<theme::Button>,
    pub(super) settings_button: Retained<theme::Button>,
    pub(super) add_button: Retained<theme::Button>,
}

/// Linha desenhada na barra lateral, com as peças usadas no status e nos testes de clique.
pub(super) struct SidebarRowRecord {
    kind: &'static str,
    id: Uuid,
    title: String,
    selected: bool,
    shortcut: Option<String>,
    tag: Option<String>,
    parts: Vec<(&'static str, Retained<NSView>)>,
    /// Métricas da conta ativa (RAM e tempo de sessão), que mudam com as amostras.
    metrics: Option<RowMetrics>,
    /// Subtítulo dinâmico do card de jogo (`2/4 · 319 MiB` / `4/4 · 1,4 GiB`).
    group_meta: Option<GroupMeta>,
}

struct GroupMeta {
    account_ids: Vec<Uuid>,
    active_count: usize,
    max_sessions: usize,
    counter_label: Retained<NSTextField>,
}

fn format_compact_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    if bytes >= 1024 * 1024 * 1024 {
        let gib = (bytes as f64) / GIB;
        format!("{:.1} GiB", gib).replace('.', ",")
    } else {
        let mib = ((bytes as f64) / MIB).round() as u64;
        format!("{mib} MiB")
    }
}

/// Iniciais de 2 caracteres para o avatar da conta (`Principal` -> `PR`, `Conta 1` -> `C1`).
fn account_initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| !w.is_empty()).collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('?');
        let b = words[1].chars().next().unwrap_or('?');
        return format!("{}{}", a.to_uppercase(), b.to_uppercase());
    }
    let mut chars = name.trim().chars();
    let a = chars.next().unwrap_or('?');
    let b = chars.next();
    match b {
        Some(ch) => format!("{}{}", a.to_uppercase(), ch.to_uppercase()),
        None => a.to_uppercase().to_string(),
    }
}

/// Valor acessível e dica da conta ativa sem as métricas, e os textos visíveis delas.
struct RowMetrics {
    value: String,
    tip: String,
    /// ", selecionada" do trilho, mantido no fim do valor, depois das métricas.
    selected_suffix: &'static str,
    /// 2ª linha da lista expandida; no trilho as métricas ficam só na dica e no valor.
    ram: Option<Retained<NSTextField>>,
    session: Option<Retained<NSTextField>>,
}

/// Troca o texto só quando ele muda: a amostra de 5 s não reescreve nem anuncia o mesmo valor.
fn set_text_if_changed(label: &NSTextField, text: &str) {
    if label.stringValue().to_string() != text {
        label.setStringValue(&NSString::from_str(text));
    }
}

impl RowMetrics {
    /// Junta RAM e tempo de sessão ao controle da conta e às legendas da 2ª linha.
    /// `elapsed` é o tempo desde a abertura da sessão nesta execução, em segundos.
    fn apply(
        &self,
        control: &NSView,
        reading: Option<&TabMemory>,
        elapsed: Option<i64>,
        ram_alert_threshold_mb: u32,
    ) {
        let ram = memory::short_label(reading);
        let session = elapsed.map(format_session_elapsed);
        let mut value = format!("{}, {}", self.value, memory::spoken(reading));
        let mut tip = format!("{} · {ram}\n{}", self.tip, memory::detail(reading));
        if let Some(secs) = elapsed {
            value.push_str(&format!(", {}", spoken_session_elapsed(secs)));
            tip.push_str(&format!(
                "\nSessão: {} — {} nesta execução do Idle Hub; reconexões automáticas não zeram o tempo",
                format_session_elapsed(secs),
                spoken_session_elapsed(secs)
            ));
        }
        value.push_str(self.selected_suffix);
        if control
            .accessibilityValueDescription()
            .map(|s| s.to_string())
            != Some(value.clone())
        {
            control.setAccessibilityValueDescription(Some(&NSString::from_str(&value)));
        }
        if control.toolTip().map(|s| s.to_string()) != Some(tip.clone()) {
            control.setToolTip(Some(&NSString::from_str(&tip)));
        }
        if let Some(label) = &self.ram {
            let compact_ram = ram.strip_prefix("RAM ").unwrap_or(&ram);
            set_text_if_changed(label, compact_ram);
            let ram_color = match reading.and_then(TabMemory::bytes) {
                Some(bytes) => {
                    let mb = (bytes as f64) / (1024.0 * 1024.0);
                    let warn = f64::from(ram_alert_threshold_mb.max(256));
                    let crit = (warn * 1.6).max(1200.0);
                    if mb >= crit {
                        theme::DANGER_TEXT
                    } else if mb >= warn {
                        theme::WARNING_TEXT
                    } else {
                        theme::TEXT_SECONDARY
                    }
                }
                None => theme::TEXT_SECONDARY,
            };
            label.setTextColor(Some(&ram_color.color()));
        }
        if let (Some(label), Some(text)) = (&self.session, &session) {
            set_text_if_changed(label, text);
        }
    }
}

/// Dados lidos do hub uma vez por construção da barra.
struct SidebarData {
    groups: Vec<GameGroupView>,
    /// Conta selecionada no hub.
    selected_id: Option<Uuid>,
    /// Conta em exibição (selecionada e sem painel por cima do jogo).
    shown_id: Option<Uuid>,
    current_group: Option<Uuid>,
    shortcut_ids: Vec<Uuid>,
    total_active: usize,
}

impl SidebarData {
    fn shortcut_label(&self, account_id: Uuid) -> Option<String> {
        self.shortcut_ids
            .iter()
            .position(|id| *id == account_id)
            .map(|idx| format!("⌘{}", idx + 1))
    }

    fn find_account(&self, account_id: Uuid) -> Option<(&GameGroupView, &AccountProfile)> {
        self.groups.iter().find_map(|g| {
            g.accounts
                .iter()
                .find(|acc| acc.id == account_id)
                .map(|acc| (g, acc))
        })
    }
}

/// Etiqueta de estado da linha: texto e se é de atenção (vermelha) ou reconexão (âmbar).
pub(super) fn session_tag(
    account: &AccountProfile,
    health: &SessionHealthSnapshot,
) -> Option<(String, bool)> {
    if !account.is_active {
        return None;
    }
    match &health.state {
        SessionHealthState::Reconnecting {
            attempt,
            max_attempts,
            ..
        } => Some((format!("{attempt}/{max_attempts}"), false)),
        SessionHealthState::AttentionRequired {
            kind: AttentionKind::LoginRequired,
            ..
        } => Some(("Login".to_string(), true)),
        SessionHealthState::AttentionRequired {
            kind: AttentionKind::ReconnectExhausted,
            ..
        } => Some(("Atenção".to_string(), true)),
        _ => None,
    }
}

fn session_state_for(
    account: &AccountProfile,
    health: &SessionHealthSnapshot,
) -> SessionHealthState {
    if account.is_active {
        health.state.clone()
    } else {
        SessionHealthState::Closed
    }
}

fn state_label(account: &AccountProfile, health: &SessionHealthSnapshot) -> String {
    if account.is_active {
        health.display_label.clone()
    } else {
        "Encerrada".to_string()
    }
}

/// Fundo de seleção, ou transparente fora dela.
fn fill_if(selected: bool, color: theme::Color) -> Retained<objc2_app_kit::NSColor> {
    if selected {
        color.color()
    } else {
        objc2_app_kit::NSColor::clearColor()
    }
}

fn as_view(view: &NSView) -> Retained<NSView> {
    view.retain()
}

/// Retângulo em coordenadas da lista (origem no topo).
fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w.max(0.0), h.max(0.0)))
}

fn decorative(view: &NSView) {
    view.setAccessibilityElement(false);
}

fn single_line(label: &NSTextField) {
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    label.setUsesSingleLineMode(true);
    label.setAllowsDefaultTighteningForTruncation(false);
}

impl AppDelegate {
    pub(super) fn sidebar_state(&self) -> SidebarState {
        self.ivars()
            .context
            .borrow()
            .as_ref()
            .map(|ctx| ctx.hub.sidebar_state())
            .unwrap_or_default()
    }

    fn icon_button(
        &self,
        mtm: MainThreadMarker,
        symbol: &str,
        label: &str,
        size: f64,
        style: ButtonStyle,
        action: Sel,
    ) -> Retained<theme::Button> {
        let button = self.make_chrome_button(mtm, "", NSRect::ZERO, style, action, -1);
        button.set_symbol(symbol, label, size, unsafe { NSFontWeightRegular });
        button.set_icon_color(theme::TEXT_SECONDARY);
        button.setToolTip(Some(&NSString::from_str(label)));
        button
    }

    pub(super) fn build_top_bar(&self, mtm: MainThreadMarker) -> TopBarControls {
        let bar = make_custom_box(mtm, NSRect::ZERO, &theme::SURFACE.color(), 0.0);
        bar.setContentViewMargins(NSSize::ZERO);
        let separator = make_custom_box(mtm, NSRect::ZERO, &theme::BORDER.border(), 0.0);
        bar.addSubview(&separator);
        let tools_separator = make_custom_box(mtm, NSRect::ZERO, &theme::BORDER.border(), 0.0);
        bar.addSubview(&tools_separator);

        let sidebar_button = self.icon_button(
            mtm,
            "sidebar.left",
            "Ocultar barra lateral",
            ICON_LG,
            ButtonStyle::Borderless,
            sel!(toggleSidebar:),
        );
        sidebar_button.setAccessibilityHelp(Some(ns_string!("Controle Comando S")));
        bar.addSubview(&sidebar_button);

        let title_label = make_label_with(
            mtm,
            "Idle Hub",
            NSRect::ZERO,
            &font(TEXT_LG, Weight::Semibold),
            &theme::TEXT_PRIMARY.color(),
        );
        single_line(&title_label);
        bar.addSubview(&title_label);
        let subtitle_label = make_label_with(
            mtm,
            "",
            NSRect::ZERO,
            &font(TEXT_XS, Weight::Regular),
            &theme::TEXT_SECONDARY.color(),
        );
        single_line(&subtitle_label);
        bar.addSubview(&subtitle_label);

        let account_picker = self.make_button(
            mtm,
            "Selecionar conta ▾",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(openAccountPickerMenu:),
            -1,
        );
        account_picker.setAccessibilityLabel(Some(ns_string!("Conta em foco")));
        account_picker.set_themed_font(TEXT_SM, Weight::Semibold);
        account_picker.setHidden(true);
        bar.addSubview(&account_picker);

        let pokeafk_button = self.make_button(
            mtm,
            "pokeAFK",
            NSRect::ZERO,
            ButtonStyle::Toggle,
            sel!(togglePokeAfkHub:),
            -1,
        );
        pokeafk_button.set_themed_font(TEXT_XS, Weight::Semibold);
        pokeafk_button.setToolTip(Some(ns_string!(
            "Abrir Central pokeAFK — Radar, Histórico, Diagnóstico e ferramentas (⌘⇧K)"
        )));
        pokeafk_button.setAccessibilityLabel(Some(ns_string!("Central pokeAFK")));
        pokeafk_button.setAccessibilityHelp(Some(ns_string!("Comando Maiúsculas K")));
        pokeafk_button.setHidden(true);
        bar.addSubview(&pokeafk_button);

        let monitor_button = self.make_button(
            mtm,
            "Monitor",
            NSRect::ZERO,
            ButtonStyle::Toggle,
            sel!(toggleHuntMonitor:),
            -1,
        );
        monitor_button.set_themed_font(TEXT_XS, Weight::Semibold);
        monitor_button.setToolTip(Some(ns_string!(
            "Abrir o monitor de caçadas em janela separada: o que fazer em cada conta (⌥⌘M)"
        )));
        monitor_button.set_symbol(
            "list.bullet.rectangle",
            "Monitor de caçadas",
            TEXT_XS,
            unsafe { NSFontWeightRegular },
        );
        monitor_button.setAccessibilityHelp(Some(ns_string!("Comando Opção M")));
        monitor_button.setHidden(true);
        bar.addSubview(&monitor_button);

        let update_button = self.make_button(
            mtm,
            "Nova versão",
            NSRect::ZERO,
            ButtonStyle::Primary,
            sel!(openUpdateDialog:),
            -1,
        );
        update_button.set_themed_font(TEXT_XS, Weight::Semibold);
        update_button.setHidden(true);
        bar.addSubview(&update_button);

        let vote_button = self.make_button(
            mtm,
            "Votar",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(voteFromTopBar:),
            -1,
        );
        vote_button.set_themed_font(TEXT_XS, Weight::Semibold);
        vote_button.setHidden(true);
        bar.addSubview(&vote_button);

        let mode_control = theme::ModeControl::new(
            mtm,
            NSRect::new(NSPoint::ZERO, NSSize::new(45.0 * SPACE_1, CONTROL_HEIGHT)),
        );
        unsafe {
            mode_control.setTarget(Some(self));
            mode_control.setAction(Some(sel!(selectViewMode:)));
        }
        bar.addSubview(&mode_control);

        let mute_button = self.icon_button(
            mtm,
            "speaker.wave.2",
            "Áudio: Som ativo",
            ICON_LG,
            ButtonStyle::Borderless,
            sel!(cycleGlobalAudioMuteMode:),
        );
        mute_button.setToolTip(Some(ns_string!(
            "Alternar áudio global: Som ativo / Mute jogo / Mute tudo"
        )));
        bar.addSubview(&mute_button);

        let refresh_group_button = self.icon_button(
            mtm,
            "arrow.triangle.2.circlepath",
            "Atualizar todas do grupo",
            ICON_LG,
            ButtonStyle::Borderless,
            sel!(refreshCurrentGroup:),
        );
        refresh_group_button.setToolTip(Some(ns_string!(
            "Atualizar todas as contas do grupo atual, ativar fechadas e igualar o zoom (⌘⇧R)"
        )));
        refresh_group_button.setAccessibilityHelp(Some(ns_string!("Comando Maiúsculas R")));
        bar.addSubview(&refresh_group_button);

        let popout_button = self.icon_button(
            mtm,
            "macwindow.on.rectangle",
            "Destacar conta em janela (⧉)",
            ICON_LG,
            ButtonStyle::Borderless,
            sel!(togglePopoutFocusedAccount:),
        );
        popout_button.setToolTip(Some(ns_string!(
            "Destacar a conta atual em janela separada sem recarregar (⌘⇧P)"
        )));
        popout_button.setAccessibilityHelp(Some(ns_string!("Comando Maiúsculas P")));
        bar.addSubview(&popout_button);

        let catalog_button = self.icon_button(
            mtm,
            "books.vertical",
            "Catálogo",
            ICON_LG,
            ButtonStyle::Toggle,
            sel!(toggleCatalogPanel:),
        );
        catalog_button.setToolTip(Some(ns_string!(
            "Jogos testados no Mac, com URL oficial e compatibilidade (⌘K)"
        )));
        catalog_button.setAccessibilityHelp(Some(ns_string!("Comando K")));
        bar.addSubview(&catalog_button);

        let history_button = self.icon_button(
            mtm,
            "clock.arrow.circlepath",
            "Histórico",
            ICON_LG,
            ButtonStyle::Toggle,
            sel!(toggleHistoryPanel:),
        );
        history_button.setToolTip(Some(ns_string!(
            "Ver estado das sessões e histórico local (⌘Y)"
        )));
        history_button.setAccessibilityHelp(Some(ns_string!("Comando Y")));
        bar.addSubview(&history_button);

        let live_button = self.icon_button(
            mtm,
            "dot.radiowaves.left.and.right",
            "Painel de lives",
            ICON_LG,
            ButtonStyle::Toggle,
            sel!(toggleLivePanel:),
        );
        live_button.setToolTip(Some(ns_string!(
            "Lives da Twitch e da Kick ao lado do jogo, sem recarregar as sessões (⌘⌥L)"
        )));
        live_button.setAccessibilityHelp(Some(ns_string!("Comando Opção L")));
        bar.addSubview(&live_button);

        let settings_button = self.icon_button(
            mtm,
            "gearshape",
            "Ajustes",
            ICON_LG,
            ButtonStyle::Toggle,
            sel!(toggleSettingsPanel:),
        );
        settings_button.setToolTip(Some(ns_string!(
            "Ajustes do Idle Hub: recuperação, áudio, sessões e atualizações (⌘,)"
        )));
        settings_button.setAccessibilityHelp(Some(ns_string!("Comando Vírgula")));
        bar.addSubview(&settings_button);

        let add_button = self.icon_button(
            mtm,
            "plus",
            "Nova aba de jogo",
            ICON_LG,
            ButtonStyle::Bordered,
            sel!(openNewTab:),
        );
        add_button.set_icon_color(theme::TEXT_PRIMARY);
        add_button.setToolTip(Some(ns_string!("Nova aba de jogo (⌘T)")));
        add_button.setAccessibilityHelp(Some(ns_string!("Comando T")));
        bar.addSubview(&add_button);

        TopBarControls {
            bar,
            separator,
            tools_separator,
            sidebar_button,
            title_label,
            subtitle_label,
            account_picker,
            pokeafk_button,
            monitor_button,
            update_button,
            vote_button,
            mode_control,
            mute_button,
            refresh_group_button,
            popout_button,
            catalog_button,
            history_button,
            live_button,
            settings_button,
            add_button,
        }
    }

    pub(super) fn build_sidebar(&self, mtm: MainThreadMarker) -> SidebarControls {
        let container = make_custom_box(mtm, NSRect::ZERO, &theme::SURFACE_SIDEBAR.color(), 0.0);
        container.setContentViewMargins(NSSize::ZERO);
        let edge = make_custom_box(mtm, NSRect::ZERO, &theme::BORDER.color(), 0.0);

        let section_label = make_label_with(
            mtm,
            "Jogos",
            NSRect::ZERO,
            &font(TEXT_XS, Weight::Semibold),
            &theme::TEXT_SECONDARY.color(),
        );
        container.addSubview(&section_label);
        let total_label = make_label_with(
            mtm,
            "",
            NSRect::ZERO,
            &font_tabular(TEXT_XS, Weight::Medium),
            &theme::TEXT_SECONDARY.color(),
        );
        total_label.setAlignment(NSTextAlignment::Right);
        container.addSubview(&total_label);

        let scroll_view = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::ZERO);
        scroll_view.setBorderType(objc2_app_kit::NSBorderType::NoBorder);
        scroll_view.setHasVerticalScroller(true);
        scroll_view.setAutohidesScrollers(true);
        scroll_view.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll_view.setDrawsBackground(false);
        scroll_view.setAccessibilityLabel(Some(ns_string!("Jogos e contas")));
        container.addSubview(&scroll_view);

        // Vínculo do Mac: estado e ações, acima do rodapé da conta.
        let link_separator = make_custom_box(mtm, NSRect::ZERO, &theme::BORDER.border(), 0.0);
        container.addSubview(&link_separator);

        // Memória medida do Idle Hub (jogos, painel lateral, rede/GPU e o app), fixa no rodapé.
        let memory_strip = NSView::initWithFrame(NSView::alloc(mtm), NSRect::ZERO);
        let memory_title = make_label_with(
            mtm,
            "Memória do Idle Hub",
            NSRect::ZERO,
            &font(TEXT_XS, Weight::Regular),
            &theme::TEXT_SECONDARY.color(),
        );
        single_line(&memory_title);
        decorative(&memory_title);
        memory_strip.addSubview(&memory_title);
        let memory_value = make_label_with(
            mtm,
            "—",
            NSRect::ZERO,
            &font_tabular(TEXT_XS, Weight::Semibold),
            &theme::TEXT_PRIMARY.color(),
        );
        memory_value.setAlignment(NSTextAlignment::Right);
        single_line(&memory_value);
        // O VoiceOver lê o total como “Memória do Idle Hub, 1.234 MiB”, com a origem na ajuda.
        memory_value.setAccessibilityLabel(Some(ns_string!("Memória do Idle Hub")));
        memory_strip.addSubview(&memory_value);
        let optimize_ram_button = self.icon_button(
            mtm,
            "bolt.fill",
            "Otimizar RAM",
            ICON_SM,
            ButtonStyle::Borderless,
            sel!(optimizeMemoryNow:),
        );
        optimize_ram_button.setToolTip(Some(ns_string!(
            "Otimizar RAM — recarrega abas pesadas (ou todas se nenhuma exceder o limite) para liberar memória do WebKit"
        )));
        memory_strip.addSubview(&optimize_ram_button);
        container.addSubview(&memory_strip);

        let link_strip = NSView::initWithFrame(NSView::alloc(mtm), NSRect::ZERO);
        let account_status_label = make_label_with(
            mtm,
            "○ Mac não vinculado",
            NSRect::ZERO,
            &font(TEXT_XS, Weight::Regular),
            &theme::TEXT_SECONDARY.color(),
        );
        single_line(&account_status_label);
        link_strip.addSubview(&account_status_label);
        let verify_link_button = self.icon_button(
            mtm,
            "arrow.clockwise",
            "Verificar hub",
            ICON_SM,
            ButtonStyle::Borderless,
            sel!(verifyDeviceLink:),
        );
        verify_link_button.setToolTip(Some(ns_string!(
            "Consultar status do vínculo deste Mac no servidor do Idle Hub"
        )));
        link_strip.addSubview(&verify_link_button);
        let unlink_button = self.icon_button(
            mtm,
            "minus.circle",
            "Desvincular este Mac",
            ICON_SM,
            ButtonStyle::Borderless,
            sel!(unlinkDevice:),
        );
        unlink_button.setToolTip(Some(ns_string!(
            "Remover credencial deste Mac das Chaves do macOS e desvincular"
        )));
        link_strip.addSubview(&unlink_button);
        container.addSubview(&link_strip);

        // Rodapé: conta em foco, cofre e compactar.
        let footer = NSView::initWithFrame(NSView::alloc(mtm), NSRect::ZERO);
        let footer_title = make_label_with(
            mtm,
            "",
            NSRect::ZERO,
            &font(TEXT_SM, Weight::Semibold),
            &theme::TEXT_PRIMARY.color(),
        );
        single_line(&footer_title);
        footer.addSubview(&footer_title);
        let footer_detail = make_label_with(
            mtm,
            "",
            NSRect::ZERO,
            &font_tabular(TEXT_XS, Weight::Regular),
            &theme::TEXT_SECONDARY.color(),
        );
        single_line(&footer_detail);
        footer.addSubview(&footer_detail);
        let login_button = self.icon_button(
            mtm,
            "key",
            "Abrir cofre",
            ICON_MD,
            ButtonStyle::Borderless,
            sel!(toggleLoginForSelectedAccount:),
        );
        login_button.setAccessibilityHelp(Some(ns_string!("Comando Maiúsculas L")));
        footer.addSubview(&login_button);
        let compact_button = self.icon_button(
            mtm,
            "sidebar.squares.left",
            "Compactar barra lateral",
            ICON_LG,
            ButtonStyle::Borderless,
            sel!(toggleSidebarCompact:),
        );
        compact_button.setToolTip(Some(ns_string!("Compactar barra lateral (⌥⌘S)")));
        compact_button.setAccessibilityHelp(Some(ns_string!("Opção Comando S")));
        footer.addSubview(&compact_button);
        container.addSubview(&footer);

        // Pé do trilho: nova aba e expandir.
        let rail_add_button = self.icon_button(
            mtm,
            "plus",
            "Nova aba de jogo",
            ICON_LG,
            ButtonStyle::Borderless,
            sel!(openNewTab:),
        );
        rail_add_button.setToolTip(Some(ns_string!("Nova aba de jogo (⌘T)")));
        rail_add_button.setAccessibilityHelp(Some(ns_string!("Comando T")));
        container.addSubview(&rail_add_button);
        let rail_expand_button = self.icon_button(
            mtm,
            "sidebar.squares.left",
            "Expandir barra lateral",
            ICON_LG,
            ButtonStyle::Borderless,
            sel!(toggleSidebarCompact:),
        );
        rail_expand_button.setToolTip(Some(ns_string!("Expandir barra lateral (⌥⌘S)")));
        rail_expand_button.setAccessibilityHelp(Some(ns_string!("Opção Comando S")));
        container.addSubview(&rail_expand_button);

        SidebarControls {
            container,
            edge,
            section_label,
            total_label,
            scroll_view,
            link_separator: link_separator.clone(),
            memory_strip,
            memory_title,
            memory_value,
            optimize_ram_button,
            link_strip,
            account_status_label,
            verify_link_button,
            unlink_button,
            footer,
            footer_title,
            footer_detail,
            footer_memory: RefCell::new(None),
            login_button,
            compact_button,
            rail_add_button,
            rail_expand_button,
            horizontal_dividers: vec![link_separator],
            selected_plates: RefCell::new(Vec::new()),
            built: Cell::new(None),
            key_views: RefCell::new(Vec::new()),
            content_height: Cell::new(0.0),
            narrowed: Cell::new(false),
        }
    }

    /// `(x, largura, altura)` da área à direita da barra lateral, abaixo da barra superior,
    /// sem mover nada.
    pub(super) fn content_area(&self) -> Option<(f64, f64, f64)> {
        let root = self.ivars().window.get()?.contentView()?.bounds();
        let (w, h) = (root.size.width, root.size.height);
        // A divisória fica dentro da largura da barra: o jogo começa em ponto inteiro.
        let content_x = sidebar_width(self.sidebar_state().mode, w);
        Some((
            content_x,
            (w - content_x).max(0.0),
            (h - TOP_BAR_HEIGHT).max(0.0),
        ))
    }

    /// Posiciona barra lateral e barra superior e devolve `(x, largura, altura)` da área
    /// à direita da barra lateral, abaixo da barra superior.
    pub(super) fn layout_chrome(&self) -> Option<(f64, f64, f64)> {
        let root_view = self.ivars().window.get()?.contentView()?;
        let root = root_view.bounds();
        let (w, h) = (root.size.width, root.size.height);
        let mode = self.sidebar_state().mode;
        let sw = sidebar_width(mode, w);
        let (content_x, content_w, content_h) = self.content_area()?;

        if let Some(sb) = self.ivars().sidebar_controls.get() {
            let expanded = mode == SidebarMode::Expanded;
            let compact = mode == SidebarMode::Compact;
            sb.container.setHidden(sw == 0.0);
            sb.edge.setHidden(sw == 0.0);
            sb.container
                .setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(sw, h)));
            sb.edge.setFrame(NSRect::new(
                NSPoint::new(sw - BORDER_WIDTH, 0.0),
                NSSize::new(BORDER_WIDTH, h),
            ));
            for view in [
                &*sb.section_label as &NSView,
                &sb.total_label,
                &sb.link_separator,
                &sb.memory_strip,
                &sb.link_strip,
                &sb.footer,
            ] {
                view.setHidden(!expanded);
            }
            sb.rail_add_button.setHidden(!compact);
            sb.rail_expand_button.setHidden(!compact);

            if expanded {
                let label_y = centered(h - SECTION_HEIGHT, SECTION_HEIGHT, LABEL_HEIGHT);
                sb.section_label.setFrame(rect(
                    INSET_X,
                    label_y,
                    sw - 2.0 * INSET_X - TOTAL_LABEL_WIDTH,
                    LABEL_HEIGHT,
                ));
                sb.total_label.setFrame(rect(
                    sw - INSET_X - TOTAL_LABEL_WIDTH,
                    label_y,
                    TOTAL_LABEL_WIDTH,
                    LABEL_HEIGHT,
                ));
                // Rodapé: conta em foco à esquerda; cofre e compactar à direita.
                sb.footer.setFrame(rect(0.0, 0.0, sw, FOOTER_HEIGHT));
                let button_y = centered(0.0, FOOTER_HEIGHT, CONTROL_HEIGHT);
                let compact_x = sw - SPACE_2 - CONTROL_HEIGHT;
                let login_x = compact_x - TOOL_GAP - CONTROL_HEIGHT;
                sb.compact_button.setFrame(rect(
                    compact_x,
                    button_y,
                    CONTROL_HEIGHT,
                    CONTROL_HEIGHT,
                ));
                sb.login_button
                    .setFrame(rect(login_x, button_y, CONTROL_HEIGHT, CONTROL_HEIGHT));
                let text_w = login_x - SPACE_2 - INSET_X;
                let text_y = centered(0.0, FOOTER_HEIGHT, 2.0 * LABEL_HEIGHT);
                sb.footer_title.setFrame(rect(
                    INSET_X,
                    text_y + LABEL_HEIGHT,
                    text_w,
                    LABEL_HEIGHT,
                ));
                sb.footer_detail
                    .setFrame(rect(INSET_X, text_y, text_w, LABEL_HEIGHT));
                // Vínculo do Mac, acima do rodapé.
                sb.link_strip
                    .setFrame(rect(0.0, FOOTER_HEIGHT, sw, LINK_STRIP_HEIGHT));
                let link_y = centered(0.0, LINK_STRIP_HEIGHT, SMALL_BUTTON);
                let unlink_x = sw - SPACE_2 - SMALL_BUTTON;
                let verify_x = unlink_x - TOOL_GAP - SMALL_BUTTON;
                sb.unlink_button
                    .setFrame(rect(unlink_x, link_y, SMALL_BUTTON, SMALL_BUTTON));
                sb.verify_link_button
                    .setFrame(rect(verify_x, link_y, SMALL_BUTTON, SMALL_BUTTON));
                sb.account_status_label.setFrame(rect(
                    INSET_X,
                    centered(0.0, LINK_STRIP_HEIGHT, LABEL_HEIGHT),
                    verify_x - SPACE_1 - INSET_X,
                    LABEL_HEIGHT,
                ));
                // Memória do app, acima do vínculo: título à esquerda, total + botão Otimizar à direita.
                let memory_y = FOOTER_HEIGHT + LINK_STRIP_HEIGHT;
                sb.memory_strip
                    .setFrame(rect(0.0, memory_y, sw, MEMORY_STRIP_HEIGHT));
                let memory_label_y = centered(0.0, MEMORY_STRIP_HEIGHT, LABEL_HEIGHT);
                let opt_btn_x = sw - SPACE_2 - SMALL_BUTTON;
                sb.optimize_ram_button.setFrame(rect(
                    opt_btn_x,
                    centered(0.0, MEMORY_STRIP_HEIGHT, SMALL_BUTTON),
                    SMALL_BUTTON,
                    SMALL_BUTTON,
                ));
                let value_w = MEMORY_VALUE_WIDTH;
                let value_x = opt_btn_x - SPACE_1 - value_w;
                sb.memory_value
                    .setFrame(rect(value_x, memory_label_y, value_w, LABEL_HEIGHT));
                sb.memory_title.setFrame(rect(
                    INSET_X,
                    memory_label_y,
                    (value_x - INSET_X - SPACE_1).max(40.0),
                    LABEL_HEIGHT,
                ));
                let list_bottom = memory_y + MEMORY_STRIP_HEIGHT;
                sb.link_separator
                    .setFrame(rect(0.0, list_bottom, sw, BORDER_WIDTH));
                // Em pontos inteiros: meia linha a mais faria a lista rolar sem precisar.
                let list_y = (list_bottom + BORDER_WIDTH).ceil();
                sb.scroll_view.setFrame(rect(
                    0.0,
                    list_y,
                    sw,
                    (h - SECTION_HEIGHT - list_y).floor(),
                ));
            } else if compact {
                let x = (sw - CONTROL_HEIGHT) / 2.0;
                sb.rail_expand_button
                    .setFrame(rect(x, SPACE_3, CONTROL_HEIGHT, CONTROL_HEIGHT));
                sb.rail_add_button.setFrame(rect(
                    x,
                    SPACE_3 + CONTROL_HEIGHT + SPACE_1,
                    CONTROL_HEIGHT,
                    CONTROL_HEIGHT,
                ));
                sb.scroll_view
                    .setFrame(rect(0.0, RAIL_FOOTER_HEIGHT, sw, h - RAIL_FOOTER_HEIGHT));
            }
        }

        if let Some(tb) = self.ivars().top_bar_controls.get() {
            let bar_w = content_w;
            tb.bar
                .setFrame(rect(content_x, content_h, bar_w, TOP_BAR_HEIGHT));
            tb.separator.setFrame(rect(0.0, 0.0, bar_w, BORDER_WIDTH));
            let control_y = centered(0.0, TOP_BAR_HEIGHT, CONTROL_HEIGHT);
            let size = CONTROL_HEIGHT;
            tb.sidebar_button
                .setFrame(rect(TOP_BAR_PADDING_X, control_y, size, size));
            // Nova aba (com contorno) fica separada das ferramentas por um intervalo maior.
            let mut right = bar_w - TOP_BAR_PADDING_X - size;
            tb.add_button.setFrame(rect(right, control_y, size, size));
            right -= TOP_BAR_GAP;
            for button in [
                &tb.settings_button,
                &tb.live_button,
                &tb.history_button,
                &tb.catalog_button,
            ] {
                right -= size;
                button.setFrame(rect(right, control_y, size, size));
                right -= TOOL_GAP;
            }
            right -= TOP_BAR_GAP - TOOL_GAP + BORDER_WIDTH;
            tb.tools_separator.setFrame(rect(
                right,
                centered(0.0, TOP_BAR_HEIGHT, TOOLS_SEPARATOR_HEIGHT),
                BORDER_WIDTH,
                TOOLS_SEPARATOR_HEIGHT,
            ));
            right -= TOP_BAR_GAP;
            for button in [&tb.refresh_group_button, &tb.popout_button, &tb.mute_button] {
                right -= size;
                button.setFrame(rect(right, control_y, size, size));
                right -= TOOL_GAP;
            }
            right -= TOP_BAR_GAP - TOOL_GAP;
            let mode_w = tb.mode_control.update_available_width(bar_w);
            right -= mode_w;
            tb.mode_control
                .setFrame(rect(right, control_y, mode_w, size));
            right -= TOP_BAR_GAP;
            let title_x = TOP_BAR_PADDING_X + size + TOP_BAR_GAP;
            for button in [&tb.monitor_button, &tb.pokeafk_button] {
                if button.isHidden() {
                    continue;
                }
                let full_width =
                    |b: &theme::Button| (b.fittingSize().width.ceil() + SPACE_4).clamp(72.0, 108.0);
                let mut width = full_width(button);
                if std::ptr::eq(button, &tb.monitor_button) {
                    // Como a pill de voto: sem espaço para o título da conta, fica só o ícone.
                    button.setTitle(ns_string!("Monitor"));
                    button.setImagePosition(NSCellImagePosition::ImageLeft);
                    width = full_width(button);
                    let others = full_width(&tb.pokeafk_button) + size + 3.0 * TOP_BAR_GAP;
                    if right - width - others - title_x < VOTE_PILL_MIN_TITLE {
                        button.setTitle(ns_string!(""));
                        button.setImagePosition(NSCellImagePosition::ImageOnly);
                        width = size;
                    }
                }
                right -= width;
                button.setFrame(rect(
                    right,
                    centered(0.0, TOP_BAR_HEIGHT, 24.0),
                    width,
                    24.0,
                ));
                right -= TOP_BAR_GAP;
            }
            if !tb.update_button.isHidden() {
                let upd_w =
                    (tb.update_button.fittingSize().width.ceil() + SPACE_4).clamp(96.0, 156.0);
                right -= upd_w;
                tb.update_button.setFrame(rect(
                    right,
                    centered(0.0, TOP_BAR_HEIGHT, 24.0),
                    upd_w,
                    24.0,
                ));
                right -= TOP_BAR_GAP;
            }
            if !tb.vote_button.isHidden() {
                // Sem espaço para o título da conta, a pill fica só com o ícone.
                tb.vote_button
                    .setImagePosition(NSCellImagePosition::ImageLeft);
                let full_w = tb.vote_button.fittingSize().width.ceil() + SPACE_4;
                let vote_w = if right - full_w - TOP_BAR_GAP - title_x >= VOTE_PILL_MIN_TITLE {
                    full_w
                } else {
                    tb.vote_button
                        .setImagePosition(NSCellImagePosition::ImageOnly);
                    size
                };
                right -= vote_w;
                tb.vote_button.setFrame(rect(
                    right,
                    centered(0.0, TOP_BAR_HEIGHT, 24.0),
                    vote_w,
                    24.0,
                ));
                right -= TOP_BAR_GAP;
            }
            let title_w = (right - title_x).max(0.0);
            // Título `lg` sobre o subtítulo `xs`, o par centrado na barra.
            let (title_h, subtitle_h) = (SPACE_5, LABEL_HEIGHT);
            let subtitle_y = centered(0.0, TOP_BAR_HEIGHT, title_h + subtitle_h);
            tb.title_label
                .setFrame(rect(title_x, subtitle_y + subtitle_h, title_w, title_h));
            tb.subtitle_label
                .setFrame(rect(title_x, subtitle_y, title_w, subtitle_h));
            tb.account_picker
                .setFrame(rect(title_x, control_y, title_w.min(80.0 * SPACE_1), size));
        }

        if let Some(sb) = self.ivars().sidebar_controls.get() {
            if sb.built.get() != Some((mode, sw)) || needs_narrow_list(sb) != sb.narrowed.get() {
                self.rebuild_sidebar();
            } else {
                fit_document(sb);
            }
        }
        Some((content_x, content_w, content_h))
    }

    fn sidebar_data(&self) -> Option<SidebarData> {
        let guard = self.ivars().context.borrow();
        let ctx = guard.as_ref()?;
        let groups = ctx.hub.sidebar_groups().unwrap_or_default();
        let total_active = groups.iter().map(|g| g.active_count).sum();
        let selected_id = ctx.hub.selected_account_id();
        let shown_id = selected_id.filter(|_| self.ivars().overlay.get() == MainOverlay::None);
        Some(SidebarData {
            total_active,
            selected_id,
            shown_id,
            current_group: ctx.hub.current_group_id(),
            shortcut_ids: ctx.hub.shortcut_account_ids().unwrap_or_default(),
            groups,
        })
    }

    pub(super) fn rebuild_sidebar(&self) {
        let mtm = MainThreadMarker::from(self);
        let Some(sidebar) = self.ivars().sidebar_controls.get() else {
            return;
        };
        let Some(data) = self.sidebar_data() else {
            return;
        };
        let root_w = self
            .ivars()
            .window
            .get()
            .and_then(|w| w.contentView())
            .map_or(0.0, |v| v.bounds().size.width);
        let mode = self.sidebar_state().mode;
        let width = sidebar_width(mode, root_w);
        sidebar.built.set(Some((mode, width)));

        sidebar
            .total_label
            .setStringValue(&NSString::from_str(&match data.total_active {
                0 => "nenhuma ativa".to_string(),
                1 => "1 ativa".to_string(),
                n => format!("{n} ativas"),
            }));
        self.sync_sidebar_footer(sidebar, &data);
        self.sync_app_memory_strip(sidebar);

        let mut builder = ListBuilder::default();
        let build = |list_w: f64, builder: &mut ListBuilder| match mode {
            SidebarMode::Expanded => Some(self.build_expanded_list(mtm, &data, list_w, builder)),
            SidebarMode::Compact => Some(self.build_rail(mtm, &data, list_w, builder)),
            SidebarMode::Hidden => None,
        };
        let mut doc_view = build(width, &mut builder);
        // A barra de rolagem clássica (mouse conectado) ocupa largura: se a lista rola,
        // ela é refeita mais estreita para a barra não cobrir o × nem o ⌘N.
        let content_h = doc_view.as_ref().map_or(0.0, |doc| doc.frame().size.height);
        sidebar.content_height.set(content_h);
        sidebar.narrowed.set(needs_narrow_list(sidebar));
        if sidebar.narrowed.get() {
            let scroller_w = NSScroller::scrollerWidthForControlSize_scrollerStyle(
                NSControlSize::Regular,
                NSScrollerStyle::Legacy,
                mtm,
            );
            builder = ListBuilder::default();
            doc_view = build(width - scroller_w, &mut builder);
        }
        sidebar
            .content_height
            .set(doc_view.as_ref().map_or(0.0, |doc| doc.frame().size.height));
        match doc_view {
            Some(doc) => {
                sidebar.scroll_view.setDocumentView(Some(&doc));
                fit_document(sidebar);
            }
            None => sidebar.scroll_view.setDocumentView(None),
        }

        // Ordem de Tab: barra superior → lista → rodapé ou pé do trilho → barra superior.
        let mut chain = builder.key_views.clone();
        match mode {
            SidebarMode::Expanded => {
                for button in [
                    &sidebar.login_button,
                    &sidebar.compact_button,
                    &sidebar.verify_link_button,
                    &sidebar.unlink_button,
                ] {
                    chain.push(as_view(button));
                }
            }
            SidebarMode::Compact => {
                chain.push(as_view(&sidebar.rail_add_button));
                chain.push(as_view(&sidebar.rail_expand_button));
            }
            SidebarMode::Hidden => {}
        }
        *sidebar.key_views.borrow_mut() = chain;
        *sidebar.selected_plates.borrow_mut() = builder.plates;
        *self.ivars().sidebar_rows.borrow_mut() = builder.records;
        *self.ivars().sidebar_account_ids.borrow_mut() = builder.account_ids;
        *self.ivars().sidebar_group_ids.borrow_mut() = builder.group_ids;
        self.sync_top_bar();
    }

    fn sync_sidebar_footer(&self, sidebar: &SidebarControls, data: &SidebarData) {
        let selected = data.selected_id.and_then(|id| data.find_account(id));
        match selected {
            Some((group, account)) => {
                let health = self.ivars().recovery.borrow().health_snapshot(account.id);
                sidebar
                    .footer_title
                    .setStringValue(&NSString::from_str(&account.account_name));
                sidebar
                    .footer_title
                    .setToolTip(Some(&NSString::from_str(&account.account_name)));
                let state = state_label(account, &health);
                *sidebar.footer_memory.borrow_mut() = account
                    .is_active
                    .then(|| (account.id, state.clone(), group.group.name.clone()));
                if !account.is_active {
                    let detail = format!("{state} · {}", group.group.name);
                    sidebar
                        .footer_detail
                        .setStringValue(&NSString::from_str(&detail));
                    sidebar
                        .footer_detail
                        .setToolTip(Some(&NSString::from_str(&detail)));
                }
                self.sync_footer_memory(sidebar);
                let label = format!("Abrir cofre de {}", account.account_name);
                sidebar
                    .login_button
                    .setAccessibilityLabel(Some(&NSString::from_str(&label)));
                sidebar
                    .login_button
                    .setToolTip(Some(&NSString::from_str(&format!("{label} (⌘⇧L)"))));
                sidebar.login_button.setEnabled(true);
            }
            None => {
                *sidebar.footer_memory.borrow_mut() = None;
                sidebar
                    .footer_title
                    .setStringValue(ns_string!("Nenhuma conta em foco"));
                sidebar.footer_title.setToolTip(None);
                sidebar
                    .footer_detail
                    .setStringValue(ns_string!("⌘T abre um jogo"));
                sidebar.footer_detail.setToolTip(None);
                sidebar
                    .login_button
                    .setAccessibilityLabel(Some(ns_string!("Abrir cofre")));
                sidebar
                    .login_button
                    .setToolTip(Some(ns_string!("Selecione uma conta para abrir o cofre")));
                sidebar.login_button.setEnabled(false);
            }
        }
    }

    /// 2ª linha do rodapé na ordem estado · RAM · jogo (#273 § 8.7). O texto trunca pelo fim,
    /// então o jogo sai antes da RAM; a dica traz a origem do valor e o total do app.
    fn sync_footer_memory(&self, sidebar: &SidebarControls) {
        let Some((account_id, state, game)) = sidebar.footer_memory.borrow().clone() else {
            return;
        };
        let reading = self.tab_memory(account_id);
        let ram = memory::short_label(reading.as_ref());
        // A RAM tem a largura reservada: se estado · RAM não cabe, o estado encurta.
        let label = &sidebar.footer_detail;
        let room = label.frame().size.width;
        let fits = |text: &str| {
            label.setStringValue(&NSString::from_str(text));
            label.fittingSize().width <= room
        };
        let mut short_state = state.clone();
        while !fits(&format!("{short_state} · {ram}")) && short_state.chars().count() > 2 {
            short_state = short_state.trim_end_matches('…').to_string();
            short_state.pop();
            short_state = format!("{}…", short_state.trim_end());
        }
        label.setStringValue(&NSString::from_str(&format!(
            "{short_state} · {ram} · {game}"
        )));
        let mut tip = format!("{state} · {game}\n{}", memory::detail(reading.as_ref()));
        if let Some(summary) = self.app_memory_summary() {
            tip.push_str(&format!("\n{summary}"));
        }
        sidebar
            .footer_detail
            .setToolTip(Some(&NSString::from_str(&tip)));
    }

    /// Segundos desde a abertura da sessão nesta execução, se ela está aberta.
    fn session_elapsed(&self, account_id: Uuid) -> Option<i64> {
        let opened = self
            .ivars()
            .recovery
            .borrow()
            .session_opened_at(account_id)?;
        Some((super::unix_now() - opened).max(0))
    }

    /// RAM e tempo de sessão de uma conta no controle e na 2ª linha dela.
    fn apply_row_metrics(&self, account_id: Uuid, metrics: &RowMetrics, control: &NSView) {
        let threshold_mb = self.current_app_settings().ram_alert_threshold_mb;
        metrics.apply(
            control,
            self.tab_memory(account_id).as_ref(),
            self.session_elapsed(account_id),
            threshold_mb,
        );
    }

    /// Atualiza as métricas da barra lateral no lugar, a cada amostra de memória (5 s, só com
    /// leitura à vista), sem refazer a lista: o foco do teclado e o do VoiceOver continuam onde
    /// estavam. O tempo de sessão, em minutos, só reescreve o texto quando ele muda.
    pub(super) fn refresh_sidebar_memory(&self) {
        let Some(sidebar) = self.ivars().sidebar_controls.get() else {
            return;
        };
        for record in self.ivars().sidebar_rows.borrow().iter() {
            if let Some(meta) = &record.group_meta {
                self.apply_group_meta(meta);
            }
            let Some(metrics) = &record.metrics else {
                continue;
            };
            if let Some((_, control)) = record.parts.iter().find(|(part, _)| *part == "select") {
                self.apply_row_metrics(record.id, metrics, control);
            }
        }
        self.sync_footer_memory(sidebar);
        self.sync_app_memory_strip(sidebar);
        self.sync_status_item_title();
    }

    fn apply_group_meta(&self, meta: &GroupMeta) {
        let mut seen_pids = Vec::new();
        let mut total_bytes: u64 = 0;
        let mut has_measured = false;
        for &acc_id in &meta.account_ids {
            if let Some(mem) = self.tab_memory(acc_id) {
                if let (Some(pid), Some(bytes)) = (mem.pid(), mem.bytes()) {
                    if !seen_pids.contains(&pid) {
                        seen_pids.push(pid);
                        total_bytes = total_bytes.saturating_add(bytes);
                        has_measured = true;
                    }
                }
            }
        }
        let text = if has_measured && total_bytes > 0 {
            format!(
                "{}/{} · {}",
                meta.active_count,
                meta.max_sessions,
                format_compact_bytes(total_bytes)
            )
        } else {
            format!("{}/{} ativas", meta.active_count, meta.max_sessions)
        };
        set_text_if_changed(&meta.counter_label, &text);
    }

    /// Total medido do Idle Hub no rodapé fixo, com a origem do número na dica e na ajuda
    /// acessível. Sem sessão ativa não há amostra (#279), e o total mostra “—”.
    fn sync_app_memory_strip(&self, sidebar: &SidebarControls) {
        let has_tabs = !self.ivars().webviews.borrow().is_empty();
        let app = self.app_memory().filter(|_| has_tabs);
        set_text_if_changed(
            &sidebar.memory_value,
            &memory::app_total_label(app.as_ref()),
        );
        let tip = match &app {
            Some(app) => memory::app_summary(app),
            None if has_tabs => "Memória do Idle Hub ainda não medida".to_string(),
            None => "Memória do Idle Hub: medida enquanto há sessões de jogo ativas".to_string(),
        };
        if sidebar.memory_value.toolTip().map(|s| s.to_string()) != Some(tip.clone()) {
            let tip = NSString::from_str(&tip);
            sidebar.memory_value.setToolTip(Some(&tip));
            sidebar.memory_title.setToolTip(Some(&tip));
            sidebar.memory_value.setAccessibilityHelp(Some(&tip));
        }
    }

    fn add_notice_and_empty_state(
        &self,
        mtm: MainThreadMarker,
        doc: &NSView,
        data: &SidebarData,
        width: f64,
        y: &mut f64,
    ) {
        let inner_w = width - 2.0 * LIST_PADDING_X;
        // Aviso na lista (ex.: reabrir a 5ª conta de um jogo já em 4/4).
        if let Some(notice) = self.ivars().sidebar_notice.borrow().clone() {
            // Alerta (`warning-soft`, borda `warning`/30, `rounded-lg`).
            let banner_h = 18.0 * SPACE_1;
            let banner = make_custom_box(
                mtm,
                rect(LIST_PADDING_X, *y, inner_w, banner_h),
                &theme::WARNING_SOFT.color(),
                RADIUS_LG,
            );
            banner.setBorderWidth(BORDER_WIDTH);
            banner.setBorderColor(&theme::WARNING.with_alpha(0.3, 0.3).border());
            let label = make_wrapping_label_with(
                mtm,
                &notice,
                rect(
                    SPACE_2,
                    SPACE_2,
                    inner_w - SPACE_2 - SMALL_BUTTON - SPACE_2,
                    banner_h - SPACE_3,
                ),
                &font(TEXT_XS, Weight::Regular),
                &theme::TEXT_PRIMARY.color(),
            );
            banner.addSubview(&label);
            let dismiss = self.make_chrome_button(
                mtm,
                "",
                rect(
                    inner_w - SMALL_BUTTON - SPACE_1,
                    banner_h - SMALL_BUTTON - SPACE_1,
                    SMALL_BUTTON,
                    SMALL_BUTTON,
                ),
                ButtonStyle::Borderless,
                sel!(dismissSidebarNotice:),
                -1,
            );
            dismiss.set_symbol("xmark", "Fechar aviso", ICON_XS, unsafe {
                NSFontWeightSemibold
            });
            dismiss.setToolTip(Some(ns_string!("Fechar aviso")));
            banner.addSubview(&dismiss);
            doc.addSubview(&banner);
            *y += banner_h + SPACE_2;
        }
        if data.groups.is_empty() && width > 100.0 {
            let empty_h = 28.0 * SPACE_1;
            let empty = make_wrapping_label_with(
                mtm,
                "Nenhum jogo aberto ainda.\n\nUse + na barra superior ou ⌘T para abrir uma URL HTTPS em um perfil isolado, ou ⌘K para o catálogo.",
                rect(INSET_X, *y + SPACE_3, width - 2.0 * INSET_X, empty_h),
                &font(TEXT_SM, Weight::Regular),
                &theme::TEXT_SECONDARY.color(),
            );
            doc.addSubview(&empty);
            *y += SPACE_3 + empty_h + SPACE_1;
        }
    }

    fn build_expanded_list(
        &self,
        mtm: MainThreadMarker,
        data: &SidebarData,
        width: f64,
        out: &mut ListBuilder,
    ) -> Retained<FlippedView> {
        let doc = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, width, 100.0));
        let row_w = width - 2.0 * LIST_PADDING_X;
        // Largura da coluna do tempo de sessão, medida uma vez por construção da lista.
        out.session_width = make_label_with(
            mtm,
            WIDEST_SESSION_LABEL,
            NSRect::ZERO,
            &font_tabular(TEXT_XS, Weight::Regular),
            &theme::TEXT_SECONDARY.color(),
        )
        .fittingSize()
        .width
        .ceil();
        let x0 = LIST_PADDING_X;
        let mut y = 0.0;
        self.add_notice_and_empty_state(mtm, &doc, data, width, &mut y);

        for group_view in &data.groups {
            let group = &group_view.group;
            let group_idx = out.group_ids.len() as isize;
            out.group_ids.push(group.id);
            y += GROUP_MARGIN_TOP;
            let card_y = y;
            let selected = data.current_group == Some(group.id);
            let collapsed = self.ivars().collapsed_groups.borrow().contains(&group.id);
            let at_limit = group_view.active_count >= group_view.max_concurrent_sessions;

            let attention_count = group_view
                .accounts
                .iter()
                .filter(|acc| {
                    if !acc.is_active {
                        return false;
                    }
                    let h = self.ivars().recovery.borrow().health_snapshot(acc.id);
                    matches!(
                        h.state,
                        SessionHealthState::AttentionRequired { .. }
                            | SessionHealthState::Reconnecting { .. }
                    )
                })
                .count();

            // Card externo do grupo (estilo shadcn/21st.dev): altura final ajustada após filhos.
            let card = make_custom_box(
                mtm,
                rect(x0, card_y, row_w, GROUP_HEADER_HEIGHT),
                &theme::SURFACE.color(),
                RADIUS_LG,
            );
            theme::style_card(&card, RADIUS_LG);
            if selected {
                let accent_border = if theme::active_design_theme().is_arcade() {
                    theme::ACCENT.color()
                } else {
                    theme::ACCENT.with_alpha(0.55, 0.55).border()
                };
                card.setBorderColor(&accent_border);
            }
            doc.addSubview(&card);

            // Cabeçalho de 2 linhas do card do jogo:
            // Linha 1: [⌄] [●] Nome do jogo        [! N]
            // Linha 2:         4/4 · 1,4 GiB
            let header_y = card_y;
            let inner_x = x0 + CARD_PAD_X;
            let inner_right = x0 + row_w - CARD_PAD_X;
            let dot_x = inner_x + DISCLOSURE_WIDTH + 2.0;
            let dot_color = theme::monogram_color(monogram_palette_index(&group.group_key));
            let dot_r = if theme::active_design_theme().is_arcade() {
                2.0
            } else {
                GROUP_DOT_SIZE / 2.0
            };
            let game_dot = make_custom_box(
                mtm,
                rect(dot_x, header_y + 10.0, GROUP_DOT_SIZE, GROUP_DOT_SIZE),
                &dot_color,
                dot_r,
            );
            decorative(&game_dot);
            doc.addSubview(&game_dot);

            let menu_btn_w = 22.0;
            let menu_btn_x = inner_right - menu_btn_w;
            let group_menu_btn = self.make_chrome_button(
                mtm,
                "",
                rect(
                    menu_btn_x,
                    centered(header_y, GROUP_HEADER_HEIGHT, 22.0),
                    menu_btn_w,
                    22.0,
                ),
                ButtonStyle::Borderless,
                sel!(openGroupCardMenu:),
                group_idx,
            );
            let menu_label = format!("Opções de {}", group.name);
            group_menu_btn.set_symbol("ellipsis", &menu_label, ICON_SM, unsafe {
                NSFontWeightSemibold
            });
            group_menu_btn.set_icon_color(theme::TEXT_SECONDARY);
            group_menu_btn.setToolTip(Some(&NSString::from_str(&format!(
                "Opções rápidas de {} (atualizar, otimizar RAM, grade, mute, ordem)",
                group.name
            ))));
            group_menu_btn.setRefusesFirstResponder(true);
            doc.addSubview(&group_menu_btn);

            let mut title_right = menu_btn_x - SPACE_1;
            if attention_count > 0 {
                let badge_text = format!("! {attention_count}");
                let badge_w = 30.0;
                let badge_h = 18.0;
                let badge_x = title_right - badge_w;
                let badge_y = header_y + 7.0;
                let badge_r = if theme::active_design_theme().is_arcade() {
                    2.0
                } else {
                    theme::radius_full(badge_h)
                };
                let badge = make_custom_box(
                    mtm,
                    rect(badge_x, badge_y, badge_w, badge_h),
                    &theme::DANGER.color(),
                    badge_r,
                );
                decorative(&badge);
                doc.addSubview(&badge);
                let badge_lbl = make_label_with(
                    mtm,
                    &badge_text,
                    rect(badge_x, badge_y + 2.0, badge_w, 14.0),
                    &font_tabular(TEXT_2XS, Weight::Bold),
                    &theme::ON_DANGER.color(),
                );
                badge_lbl.setAlignment(NSTextAlignment::Center);
                decorative(&badge_lbl);
                doc.addSubview(&badge_lbl);
                title_right = badge_x - SPACE_1;
            }

            let name_x = dot_x + GROUP_DOT_SIZE + SPACE_2;
            let name = make_label_with(
                mtm,
                &group.name,
                rect(
                    name_x,
                    header_y + 6.0,
                    (title_right - name_x).max(40.0),
                    NAME_HEIGHT,
                ),
                &font(TEXT_SM, Weight::Semibold),
                &theme::TEXT_PRIMARY.color(),
            );
            single_line(&name);
            decorative(&name);
            doc.addSubview(&name);

            let counter = make_label_with(
                mtm,
                &format!(
                    "{}/{} ativas",
                    group_view.active_count, group_view.max_concurrent_sessions
                ),
                rect(
                    name_x,
                    header_y + 24.0,
                    (inner_right - name_x).max(40.0),
                    LABEL_HEIGHT,
                ),
                &font_tabular(TEXT_XS, Weight::Medium),
                &if at_limit {
                    theme::WARNING_TEXT
                } else {
                    theme::TEXT_SECONDARY
                }
                .color(),
            );
            single_line(&counter);
            decorative(&counter);
            doc.addSubview(&counter);

            let group_meta = GroupMeta {
                account_ids: group_view.accounts.iter().map(|a| a.id).collect(),
                active_count: group_view.active_count,
                max_sessions: group_view.max_concurrent_sessions,
                counter_label: counter.clone(),
            };
            self.apply_group_meta(&group_meta);

            // Alvo clicável do cabeçalho do card (entre o chevron e o botão ⋯).
            let select = self.make_chrome_button(
                mtm,
                "",
                rect(
                    dot_x,
                    header_y,
                    (menu_btn_x - dot_x - 2.0).max(40.0),
                    GROUP_HEADER_HEIGHT,
                ),
                ButtonStyle::Borderless,
                sel!(selectGroupFromSidebar:),
                group_idx,
            );
            let group_value = if at_limit {
                format!(
                    "{} de {} contas ativas, limite atingido",
                    group_view.active_count, group_view.max_concurrent_sessions
                )
            } else {
                format!(
                    "{} de {} contas ativas",
                    group_view.active_count, group_view.max_concurrent_sessions
                )
            };
            select.setAccessibilityLabel(Some(&NSString::from_str(&group.name)));
            select.setAccessibilityValueDescription(Some(&NSString::from_str(&group_value)));
            select.setAccessibilitySelected(selected);
            select.setAccessibilityHelp(Some(ns_string!(
                "Comando 1 a Comando 4 abrem as contas deste jogo"
            )));
            select.setToolTip(Some(&NSString::from_str(&format!(
                "{} · {} — {group_value}",
                group.name, group.group_key
            ))));
            doc.addSubview(&select);
            out.key_views.push(as_view(&select));

            let chevron = self.make_chrome_button(
                mtm,
                "",
                rect(inner_x, header_y, DISCLOSURE_WIDTH, GROUP_HEADER_HEIGHT),
                ButtonStyle::Borderless,
                sel!(toggleGroupDisclosure:),
                group_idx,
            );
            let chevron_label = format!("Mostrar contas de {}", group.name);
            chevron.set_symbol(
                if collapsed {
                    "chevron.right"
                } else {
                    "chevron.down"
                },
                &chevron_label,
                ICON_XS,
                unsafe { NSFontWeightSemibold },
            );
            chevron.set_icon_color(theme::TEXT_TERTIARY);
            chevron.setAccessibilityValueDescription(Some(if collapsed {
                ns_string!("recolhido")
            } else {
                ns_string!("expandido")
            }));
            chevron.setRefusesFirstResponder(true);
            doc.addSubview(&chevron);

            y += GROUP_HEADER_HEIGHT;

            let mut add_part: Option<Retained<NSView>> = None;
            if !collapsed {
                // Divisória interna entre cabeçalho do jogo e lista de contas.
                let divider = make_custom_box(
                    mtm,
                    rect(inner_x, y, row_w - 2.0 * CARD_PAD_X, BORDER_WIDTH),
                    &theme::BORDER.border(),
                    0.0,
                );
                decorative(&divider);
                doc.addSubview(&divider);
                y += SPACE_1 + 1.0;

                for account in &group_view.accounts {
                    y += self.build_account_row(
                        mtm,
                        &doc,
                        data,
                        account,
                        &group.name,
                        &group.group_key,
                        inner_x,
                        y,
                        row_w - 2.0 * CARD_PAD_X,
                        out,
                    );
                    y += ROW_MARGIN_TOP;
                }

                if !at_limit {
                    y += SPACE_1;
                    let add_btn = theme::DashedAddButton::new(
                        mtm,
                        "Nova conta",
                        rect(inner_x, y, row_w - 2.0 * CARD_PAD_X, DASHED_ADD_HEIGHT),
                    );
                    let add_label = format!("Adicionar conta em {}", group.name);
                    add_btn.setTag(group_idx);
                    add_btn.setAccessibilityLabel(Some(&NSString::from_str(&add_label)));
                    add_btn.setToolTip(Some(&NSString::from_str(&add_label)));
                    unsafe {
                        add_btn.setTarget(Some(self));
                        add_btn.setAction(Some(sel!(openNewTabForGroup:)));
                    }
                    doc.addSubview(&add_btn);
                    out.key_views.push(as_view(&add_btn));
                    add_part = Some(as_view(&add_btn));
                    y += DASHED_ADD_HEIGHT;
                }
                y += CARD_PAD_X;
            }

            // Ajusta altura final do card externo para envolver todo o grupo.
            card.setFrame(rect(
                x0,
                card_y,
                row_w,
                (y - card_y).max(GROUP_HEADER_HEIGHT),
            ));

            let mut group_parts = vec![
                ("row", as_view(&card)),
                ("select", as_view(&select)),
                ("name", as_view(&name)),
                ("counter", as_view(&counter)),
                ("chevron", as_view(&chevron)),
            ];
            if let Some(ap) = add_part {
                group_parts.push(("add", ap));
            }
            out.records.push(SidebarRowRecord {
                kind: "group",
                id: group.id,
                title: group.name.clone(),
                selected,
                shortcut: None,
                tag: None,
                parts: group_parts,
                metrics: None,
                group_meta: Some(group_meta),
            });
        }

        doc.setFrame(rect(0.0, 0.0, width, y + SPACE_2));
        doc
    }

    #[allow(clippy::too_many_arguments)]
    fn build_account_row(
        &self,
        mtm: MainThreadMarker,
        doc: &NSView,
        data: &SidebarData,
        account: &AccountProfile,
        game_name: &str,
        group_key: &str,
        x0: f64,
        y: f64,
        row_w: f64,
        out: &mut ListBuilder,
    ) -> f64 {
        let acc_idx = out.account_ids.len() as isize;
        out.account_ids.push(account.id);
        let health = self.ivars().recovery.borrow().health_snapshot(account.id);
        let state = session_state_for(account, &health);
        let selected = data.shown_id == Some(account.id);
        let shortcut = data.shortcut_label(account.id);
        let tag = session_tag(account, &health);
        let can_vote_now = account.is_active
            && self.current_app_settings().vote_reminder_enabled
            && self
                .topidle_vote_link_for_group_key(group_key, Some(game_name))
                .is_some()
            && VoteStatus::at(account.last_voted_at, super::unix_now()) == VoteStatus::Ready;
        let row_h = if account.is_active {
            ACTIVE_ROW_HEIGHT
        } else {
            ROW_HEIGHT
        };

        let background = make_custom_box(
            mtm,
            rect(x0, y, row_w, row_h),
            &fill_if(selected, theme::SURFACE_RAISED),
            RADIUS_MD,
        );
        if selected {
            out.plate(&background, Plate::Raised);
        }
        doc.addSubview(&background);

        // Avatar 28×28 com iniciais (PR, C1, C2...) + cor opcional + bolinha de status no canto.
        let avatar_x = x0 + SPACE_2;
        let avatar_y = centered(y, row_h, AVATAR_SIZE);
        let avatar_fill = match account.accent_color_idx {
            Some(cidx) => theme::monogram_color(usize::from(cidx)),
            None if selected => theme::ACCENT_SOFT.color(),
            None => theme::MUTED.color(),
        };
        let avatar_bg = make_custom_box(
            mtm,
            rect(avatar_x, avatar_y, AVATAR_SIZE, AVATAR_SIZE),
            &avatar_fill,
            RADIUS_MD,
        );
        avatar_bg.setBorderWidth(theme::BORDER_WIDTH);
        let avatar_border = if selected {
            theme::ACCENT.with_alpha(0.55, 0.55).border()
        } else {
            theme::BORDER.border()
        };
        avatar_bg.setBorderColor(&avatar_border);
        decorative(&avatar_bg);
        doc.addSubview(&avatar_bg);

        let initials = account_initials(&account.account_name);
        let avatar_lbl_color = if account.accent_color_idx.is_some() {
            theme::ON_ACCENT
        } else if selected {
            theme::ACCENT_TEXT
        } else if account.is_active {
            theme::TEXT_PRIMARY
        } else {
            theme::TEXT_SECONDARY
        };
        let avatar_lbl = make_label_with(
            mtm,
            &initials,
            rect(
                avatar_x,
                centered(avatar_y, AVATAR_SIZE, 14.0),
                AVATAR_SIZE,
                14.0,
            ),
            &font(TEXT_2XS, Weight::Bold),
            &avatar_lbl_color.color(),
        );
        avatar_lbl.setAlignment(NSTextAlignment::Center);
        decorative(&avatar_lbl);
        doc.addSubview(&avatar_lbl);

        // Bolinha de status com aro recortado na cor da superfície (estilo avatar online/offline).
        let dot_color = match state {
            SessionHealthState::Active => theme::SUCCESS,
            SessionHealthState::Reconnecting { .. } => theme::WARNING,
            SessionHealthState::AttentionRequired { .. } => theme::DANGER,
            SessionHealthState::Connecting | SessionHealthState::Closed => theme::TEXT_TERTIARY,
        };
        let dot_ring_color = if selected {
            theme::SURFACE_RAISED
        } else {
            theme::SURFACE
        };
        let dot_r = if theme::active_design_theme().is_arcade() {
            2.0
        } else {
            AVATAR_DOT_SIZE / 2.0
        };
        let status_badge = make_custom_box(
            mtm,
            rect(
                avatar_x + AVATAR_SIZE - AVATAR_DOT_SIZE + 2.0,
                avatar_y + AVATAR_SIZE - AVATAR_DOT_SIZE + 2.0,
                AVATAR_DOT_SIZE,
                AVATAR_DOT_SIZE,
            ),
            &dot_color.color(),
            dot_r,
        );
        status_badge.setBorderWidth(1.5);
        status_badge.setBorderColor(&dot_ring_color.color());
        decorative(&status_badge);
        doc.addSubview(&status_badge);

        // Colunas de texto à direita do avatar:
        // Linha 1: Nome da conta [⌘1] [×]
        // Linha 2: Estado / tempo      RAM [×]
        let close_hit_x = x0 + row_w - CLOSE_TARGET - 2.0;
        let keycap_x = close_hit_x - SPACE_1 - KEYCAP_WIDTH;
        let name_x = avatar_x + AVATAR_SIZE + SPACE_2;
        let name_right = if shortcut.is_some() {
            keycap_x - SPACE_1
        } else {
            close_hit_x - SPACE_1
        };
        let line1_y = if account.is_active { y + 6.0 } else { y + 4.0 };
        let line2_y = line1_y + NAME_HEIGHT;

        let name = make_label_with(
            mtm,
            &account.account_name,
            rect(
                name_x,
                line1_y,
                (name_right - name_x).max(36.0),
                NAME_HEIGHT,
            ),
            &font(TEXT_SM, Weight::Semibold),
            &if account.is_active {
                theme::TEXT_PRIMARY
            } else {
                theme::TEXT_SECONDARY
            }
            .color(),
        );
        single_line(&name);
        decorative(&name);
        doc.addSubview(&name);

        let mut parts: Vec<(&'static str, Retained<NSView>)> =
            vec![("row", as_view(&background)), ("name", as_view(&name))];

        // Linha 2: se há alerta/reconexão, destaca na esquerda em vermelho/âmbar; senão mostra tempo.
        // À direita da linha 2: RAM tabular compacta (ex.: 310 MiB).
        let ram_w = 56.0;
        let ram_x = (close_hit_x - SPACE_1 - ram_w).max(name_x + 48.0);
        let left2_w = (ram_x - SPACE_1 - name_x).max(36.0);

        let metric_labels = if account.is_active {
            let metrics_font = font_tabular(TEXT_XS, Weight::Regular);
            let session_lbl = if let Some((tag_text, bad)) = &tag {
                let lbl = make_label_with(
                    mtm,
                    tag_text,
                    rect(name_x, line2_y, left2_w, LABEL_HEIGHT),
                    &font(TEXT_XS, Weight::Medium),
                    &if *bad {
                        theme::DANGER_TEXT
                    } else {
                        theme::WARNING_TEXT
                    }
                    .color(),
                );
                single_line(&lbl);
                decorative(&lbl);
                doc.addSubview(&lbl);
                parts.push(("tag", as_view(&lbl)));
                None
            } else if can_vote_now {
                let lbl = make_label_with(
                    mtm,
                    "votar",
                    rect(name_x, line2_y, left2_w, LABEL_HEIGHT),
                    &font(TEXT_XS, Weight::Semibold),
                    &theme::WARNING_TEXT.color(),
                );
                single_line(&lbl);
                decorative(&lbl);
                doc.addSubview(&lbl);
                parts.push(("tag", as_view(&lbl)));
                None
            } else if let Some(ref custom_tag) = account.custom_tag {
                let lbl = make_label_with(
                    mtm,
                    custom_tag,
                    rect(name_x, line2_y, left2_w, LABEL_HEIGHT),
                    &font(TEXT_XS, Weight::Medium),
                    &theme::ACCENT_TEXT.color(),
                );
                single_line(&lbl);
                decorative(&lbl);
                doc.addSubview(&lbl);
                parts.push(("tag", as_view(&lbl)));
                None
            } else {
                let lbl = make_label_with(
                    mtm,
                    "",
                    rect(name_x, line2_y, left2_w, LABEL_HEIGHT),
                    &metrics_font,
                    &theme::TEXT_SECONDARY.color(),
                );
                single_line(&lbl);
                decorative(&lbl);
                doc.addSubview(&lbl);
                parts.push(("session", as_view(&lbl)));
                Some(lbl)
            };

            let ram = make_label_with(
                mtm,
                "",
                rect(ram_x, line2_y, ram_w, LABEL_HEIGHT),
                &font_tabular(TEXT_XS, Weight::Medium),
                &theme::TEXT_SECONDARY.color(),
            );
            ram.setAlignment(NSTextAlignment::Right);
            single_line(&ram);
            decorative(&ram);
            doc.addSubview(&ram);
            parts.push(("ram", as_view(&ram)));
            Some((ram, session_lbl))
        } else {
            let closed_lbl = make_label_with(
                mtm,
                "encerrada",
                rect(name_x, line2_y, left2_w + ram_w, LABEL_HEIGHT),
                &font(TEXT_XS, Weight::Regular),
                &theme::TEXT_SECONDARY.color(),
            );
            single_line(&closed_lbl);
            decorative(&closed_lbl);
            doc.addSubview(&closed_lbl);
            None
        };

        if let Some(text) = &shortcut {
            let keycap_y = centered(line1_y, NAME_HEIGHT, KEYCAP_HEIGHT);
            let keycap = make_custom_box(
                mtm,
                rect(keycap_x, keycap_y, KEYCAP_WIDTH, KEYCAP_HEIGHT),
                &if selected {
                    theme::ACCENT_SOFT
                } else {
                    theme::MUTED
                }
                .color(),
                RADIUS_SM,
            );
            theme::style_keycap(&keycap, selected);
            decorative(&keycap);
            doc.addSubview(&keycap);
            let keycap_label = make_label_with(
                mtm,
                text,
                rect(
                    keycap_x,
                    centered(keycap_y, KEYCAP_HEIGHT, 14.0),
                    KEYCAP_WIDTH,
                    14.0,
                ),
                &font_tabular(TEXT_2XS, Weight::Semibold),
                &if selected {
                    theme::ACCENT_TEXT
                } else {
                    theme::TEXT_SECONDARY
                }
                .color(),
            );
            keycap_label.setAlignment(NSTextAlignment::Center);
            decorative(&keycap_label);
            doc.addSubview(&keycap_label);
            parts.push(("shortcut", as_view(&keycap_label)));
        }

        // Alvo da linha: a linha inteira menos o ×.
        let select = self.make_chrome_button(
            mtm,
            "",
            rect(x0, y, close_hit_x - x0, row_h),
            ButtonStyle::Borderless,
            sel!(selectAccountFromSidebar:),
            acc_idx,
        );
        let label = state_label(account, &health);
        let value = match &shortcut {
            Some(_) => format!(
                "{}, atalho Comando {}",
                label.to_lowercase(),
                data.shortcut_ids
                    .iter()
                    .position(|id| *id == account.id)
                    .map_or(0, |idx| idx + 1)
            ),
            None => label.to_lowercase(),
        };
        select.setAccessibilityLabel(Some(&NSString::from_str(&account.account_name)));
        select.setAccessibilitySelected(selected);
        let mut tip = format!("{} — {label}", account.account_name);
        if let Some(text) = &shortcut {
            tip.push_str(&format!(" · {text}"));
        }
        if let Some(reason) = health.state.reason().filter(|_| account.is_active) {
            tip.push_str(&format!(" ({reason})"));
        }
        if !account.is_active {
            tip.push_str(" · clique para reabrir no perfil salvo");
        }
        // Conta ativa: RAM e tempo de sessão na 2ª linha, na dica e no valor acessível.
        let row_metrics = metric_labels.map(|(ram, session)| RowMetrics {
            value: value.clone(),
            tip: tip.clone(),
            selected_suffix: "",
            ram: Some(ram),
            session,
        });
        match &row_metrics {
            Some(metrics) => self.apply_row_metrics(account.id, metrics, &select),
            None => {
                select.setAccessibilityValueDescription(Some(&NSString::from_str(&value)));
                select.setToolTip(Some(&NSString::from_str(&tip)));
            }
        }
        let menu = self.account_context_menu(mtm, account, acc_idx);
        unsafe { select.setMenu(Some(&menu)) };
        doc.addSubview(&select);
        out.key_views.push(as_view(&select));
        parts.push(("select", as_view(&select)));

        // Se o lembrete "votar" estiver visível na 2ª linha, torna o texto clicável em 1 clique.
        if can_vote_now && tag.is_none() {
            let vote_hit = self.make_chrome_button(
                mtm,
                "",
                rect(name_x - 2.0, line2_y - 2.0, 56.0, LABEL_HEIGHT + 4.0),
                ButtonStyle::Borderless,
                sel!(voteFromSidebarAccount:),
                acc_idx,
            );
            vote_hit.setToolTip(Some(ns_string!(
                "Abrir TopIdle no painel lateral para votar (⌘+clique abre no navegador)"
            )));
            vote_hit.setRefusesFirstResponder(true);
            doc.addSubview(&vote_hit);
        }

        let close = if account.is_active {
            let close = self.make_chrome_button(
                mtm,
                "",
                rect(close_hit_x, y, CLOSE_TARGET, row_h),
                ButtonStyle::Borderless,
                sel!(closeSessionFromSidebar:),
                acc_idx,
            );
            let close_label = format!("Encerrar sessão de {}", account.account_name);
            close.set_symbol("xmark", &close_label, ICON_XS, unsafe {
                NSFontWeightSemibold
            });
            close.setAccessibilityHelp(Some(ns_string!("Comando Maiúsculas W")));
            close.setToolTip(Some(&NSString::from_str(&format!(
                "{close_label} (mantém o perfil salvo)"
            ))));
            close
        } else {
            let delete = self.make_chrome_button(
                mtm,
                "",
                rect(close_hit_x, y, CLOSE_TARGET, row_h),
                ButtonStyle::Borderless,
                sel!(deleteAccountFromSidebar:),
                acc_idx,
            );
            let delete_label = format!("Remover perfil de {}", account.account_name);
            delete.set_symbol("trash", &delete_label, ICON_XS, unsafe {
                NSFontWeightRegular
            });
            delete.setToolTip(Some(&NSString::from_str(&format!(
                "{delete_label} permanentemente"
            ))));
            delete
        };
        close.set_icon_color(theme::TEXT_SECONDARY);
        close.setRefusesFirstResponder(true);
        doc.addSubview(&close);
        parts.push(("close", as_view(&close)));

        out.records.push(SidebarRowRecord {
            kind: "account",
            id: account.id,
            title: format!("{game_name} · {}", account.account_name),
            selected,
            shortcut,
            tag: tag.map(|(text, _)| text),
            parts,
            metrics: row_metrics,
            group_meta: None,
        });
        row_h
    }

    /// Menu da conta (clique secundário): otimizar RAM, hibernar, votar, etiqueta/cor, ordem e cofre.
    fn account_context_menu(
        &self,
        mtm: MainThreadMarker,
        account: &AccountProfile,
        acc_idx: isize,
    ) -> Retained<NSMenu> {
        let menu = NSMenu::initWithTitle(
            NSMenu::alloc(mtm),
            &NSString::from_str(&account.account_name),
        );
        let add = |target_menu: &NSMenu, title: &str, action: Sel, item_tag: isize| {
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    Some(action),
                    ns_string!(""),
                )
            };
            item.setTag(item_tag);
            unsafe { item.setTarget(Some(self)) };
            target_menu.addItem(&item);
        };
        if account.is_active {
            add(
                &menu,
                "Otimizar RAM (recarregar aba)",
                sel!(optimizeAccountRamFromSidebar:),
                acc_idx,
            );
            let pop_title = if self.is_account_popped_out(account.id) {
                "Devolver à grade"
            } else {
                "Destacar em janela (⧉)"
            };
            add(
                &menu,
                pop_title,
                sel!(togglePopoutAccountFromSidebar:),
                acc_idx,
            );
            add(
                &menu,
                if account.is_muted {
                    "Ativar som da conta"
                } else {
                    "Silenciar conta"
                },
                sel!(toggleMuteAccountFromSidebar:),
                acc_idx,
            );
            add(
                &menu,
                &format!("Zoom padrão (100% · atual {}%)", account.zoom_percent),
                sel!(resetZoomAccountFromSidebar:),
                acc_idx,
            );
            add(
                &menu,
                "Votar no TopIdle",
                sel!(voteFromSidebarAccount:),
                acc_idx,
            );
            add(
                &menu,
                "Pausar / Hibernar aba (libera RAM)",
                sel!(closeSessionFromSidebar:),
                acc_idx,
            );
        } else {
            add(
                &menu,
                "Reabrir sessão",
                sel!(selectAccountFromSidebar:),
                acc_idx,
            );
            add(
                &menu,
                "Remover perfil…",
                sel!(deleteAccountFromSidebar:),
                acc_idx,
            );
        }

        menu.addItem(&NSMenuItem::separatorItem(mtm));

        // Submenu Etiqueta & Cor do avatar (codifica acc_idx * 16 + code)
        let custom_item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!("Etiqueta e Cor"),
                None,
                ns_string!(""),
            )
        };
        let custom_sub = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Etiqueta e Cor"));
        for (code, label) in [
            (0isize, "Etiqueta: Principal"),
            (1, "Etiqueta: Alt Farm"),
            (2, "Etiqueta: Mercado"),
            (3, "Etiqueta: Shiny"),
            (4, "Limpar etiqueta"),
        ] {
            add(
                &custom_sub,
                label,
                sel!(setAccountTagPresetFromSidebar:),
                acc_idx * 16 + code,
            );
        }
        custom_sub.addItem(&NSMenuItem::separatorItem(mtm));
        for (code, label) in [
            (0isize, "Cor: Azul"),
            (1, "Cor: Roxo"),
            (2, "Cor: Rosa"),
            (3, "Cor: Verde"),
            (4, "Cor: Vermelho"),
            (6, "Cor: Ciano"),
            (7, "Cor: Âmbar"),
            (15, "Cor padrão do tema"),
        ] {
            add(
                &custom_sub,
                label,
                sel!(setAccountColorPresetFromSidebar:),
                acc_idx * 16 + code,
            );
        }
        custom_item.setSubmenu(Some(&custom_sub));
        menu.addItem(&custom_item);
        menu.addItem(&self.extensions_submenu(mtm, account.id, acc_idx));

        add(
            &menu,
            "Subir conta ↑",
            sel!(moveAccountUpFromSidebar:),
            acc_idx,
        );
        add(
            &menu,
            "Descer conta ↓",
            sel!(moveAccountDownFromSidebar:),
            acc_idx,
        );

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(
            &menu,
            "Sair da conta (limpar login)",
            sel!(clearAccountLoginFromSidebar:),
            acc_idx,
        );
        add(&menu, "Abrir cofre", sel!(openLoginFromSidebar:), acc_idx);
        menu
    }

    pub(super) fn show_group_card_menu(&self, sender: &NSButton) {
        let mtm = MainThreadMarker::from(self);
        let group_idx = sender.tag();
        let Some(group_id) = usize::try_from(group_idx)
            .ok()
            .and_then(|idx| self.ivars().sidebar_group_ids.borrow().get(idx).copied())
        else {
            return;
        };
        let (group_name, group_key, any_unmuted) = {
            let guard = self.ivars().context.borrow();
            let Some(ctx) = guard.as_ref() else {
                return;
            };
            let Some(group) = ctx.hub.storage().find_group(group_id).ok().flatten() else {
                return;
            };
            let accounts = ctx.hub.accounts_in_group(group_id).unwrap_or_default();
            let any_unmuted = accounts.iter().any(|a| !a.is_muted);
            (group.name, group.group_key, any_unmuted)
        };

        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&group_name));
        let add = |title: &str, action: Sel| {
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    Some(action),
                    ns_string!(""),
                )
            };
            item.setTag(group_idx);
            unsafe { item.setTarget(Some(self)) };
            menu.addItem(&item);
        };
        add(
            "Atualizar todas deste jogo",
            sel!(refreshGroupFromCardMenu:),
        );
        add(
            "Otimizar RAM deste jogo",
            sel!(optimizeGroupRamFromCardMenu:),
        );
        add("Abrir em Grade 2×2", sel!(openGroupInGridFromCardMenu:));
        add(
            if any_unmuted {
                "Silenciar todas deste jogo"
            } else {
                "Ativar som deste jogo"
            },
            sel!(toggleMuteGroupFromCardMenu:),
        );
        if self
            .topidle_vote_link_for_group_key(&group_key, Some(&group_name))
            .is_some()
        {
            add("Votar no TopIdle", sel!(openGroupTopIdleVoteFromCardMenu:));
        } else {
            add(
                "Abrir TopIdle (Ranking)",
                sel!(openGroupTopIdleVoteFromCardMenu:),
            );
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("Subir jogo ↑", sel!(moveGroupUpFromCardMenu:));
        add("Descer jogo ↓", sel!(moveGroupDownFromCardMenu:));

        let origin = NSPoint::new(0.0, sender.bounds().size.height);
        let _ = menu.popUpMenuPositioningItem_atLocation_inView(None, origin, Some(sender));
    }

    pub(super) fn show_account_picker_menu(&self, sender: &NSButton) {
        let mtm = MainThreadMarker::from(self);
        let Some(data) = self.sidebar_data() else {
            return;
        };
        let picker_ids = self.ivars().picker_account_ids.borrow().clone();
        if picker_ids.is_empty() {
            return;
        }
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Contas ativas"));
        for (idx, id) in picker_ids.iter().enumerate() {
            let Some((group, account)) = data.find_account(*id) else {
                continue;
            };
            let health = self.ivars().recovery.borrow().health_snapshot(*id);
            let mut item_title = format!("{} — {}", account.account_name, group.group.name);
            if let Some(text) = data.shortcut_label(*id) {
                item_title.push_str(&format!(" · {text}"));
            }
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(&item_title),
                    Some(sel!(selectAccountFromPicker:)),
                    ns_string!(""),
                )
            };
            item.setTag(idx as isize);
            if let Some(image) = theme::session_image(&health.state, DOT_SIZE) {
                item.setImage(Some(&image));
            }
            if data.selected_id == Some(*id) {
                item.setState(objc2_app_kit::NSControlStateValueOn);
            }
            unsafe { item.setTarget(Some(self)) };
            menu.addItem(&item);
        }
        let origin = NSPoint::new(0.0, 0.0);
        let _ = menu.popUpMenuPositioningItem_atLocation_inView(None, origin, Some(sender));
    }

    fn build_rail(
        &self,
        mtm: MainThreadMarker,
        data: &SidebarData,
        width: f64,
        out: &mut ListBuilder,
    ) -> Retained<FlippedView> {
        let doc = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, width, 100.0));
        let mut y = SPACE_2;
        let gx = ((width - RAIL_GROUP_WIDTH) / 2.0).clamp(0.0, RAIL_GROUP_X);
        for (index, group_view) in data.groups.iter().enumerate() {
            let group = &group_view.group;
            let group_idx = out.group_ids.len() as isize;
            out.group_ids.push(group.id);
            let selected = data.current_group == Some(group.id);
            let at_limit = group_view.active_count >= group_view.max_concurrent_sessions;
            let block_h =
                RAIL_HEADER_HEIGHT + SPACE_1 + group_view.accounts.len() as f64 * RAIL_ACCOUNT_STEP;

            let background = make_custom_box(
                mtm,
                rect(gx, y, RAIL_GROUP_WIDTH, block_h),
                &fill_if(selected, theme::SELECTED),
                RADIUS_XL,
            );
            if selected {
                out.plate(&background, Plate::Overlay);
            }
            doc.addSubview(&background);
            doc.addSubview(&monogram_view(
                mtm,
                group_view,
                rect(
                    gx + (RAIL_GROUP_WIDTH - RAIL_MONOGRAM_SIZE) / 2.0,
                    y + SPACE_2,
                    RAIL_MONOGRAM_SIZE,
                    RAIL_MONOGRAM_SIZE,
                ),
                TEXT_XS,
            ));
            let counter = make_label_with(
                mtm,
                &format!(
                    "{}/{}",
                    group_view.active_count, group_view.max_concurrent_sessions
                ),
                rect(
                    gx,
                    y + SPACE_2 + RAIL_MONOGRAM_SIZE + 2.0,
                    RAIL_GROUP_WIDTH,
                    13.0,
                ),
                &font_tabular(TEXT_2XS, Weight::Medium),
                &if at_limit {
                    theme::WARNING_TEXT
                } else {
                    theme::TEXT_SECONDARY
                }
                .color(),
            );
            counter.setAlignment(NSTextAlignment::Center);
            decorative(&counter);
            doc.addSubview(&counter);
            if selected {
                doc.addSubview(&mark_label(mtm, gx + MARK_INSET, y + MARK_INSET));
            }
            let select = self.make_chrome_button(
                mtm,
                "",
                rect(gx, y, RAIL_GROUP_WIDTH, RAIL_HEADER_HEIGHT),
                ButtonStyle::Borderless,
                sel!(selectGroupFromSidebar:),
                group_idx,
            );
            let value = format!(
                "{} de {} contas ativas",
                group_view.active_count, group_view.max_concurrent_sessions
            );
            select.setAccessibilityLabel(Some(&NSString::from_str(&group.name)));
            select.setAccessibilityValueDescription(Some(&NSString::from_str(&value)));
            select.setAccessibilitySelected(selected);
            select.setToolTip(Some(&NSString::from_str(&format!(
                "{} — {value}",
                group.name
            ))));
            doc.addSubview(&select);
            out.key_views.push(as_view(&select));
            out.records.push(SidebarRowRecord {
                kind: "rail_group",
                id: group.id,
                title: group.name.clone(),
                selected,
                shortcut: None,
                tag: None,
                parts: vec![("row", as_view(&background)), ("select", as_view(&select))],
                metrics: None,
                group_meta: None,
            });

            // Contas numeradas pela posição entre as ativas do grupo: no grupo atual, é o ⌘N.
            let mut active_pos = 0;
            let mut ay = y + RAIL_HEADER_HEIGHT + SPACE_1;
            for account in &group_view.accounts {
                let acc_idx = out.account_ids.len() as isize;
                out.account_ids.push(account.id);
                let health = self.ivars().recovery.borrow().health_snapshot(account.id);
                let state = session_state_for(account, &health);
                let is_selected = data.shown_id == Some(account.id);
                let number = account.is_active.then(|| {
                    active_pos += 1;
                    active_pos
                });
                let shortcut = data.shortcut_label(account.id);
                let ax = gx + (RAIL_GROUP_WIDTH - RAIL_ACCOUNT_SIZE) / 2.0;
                if is_selected {
                    let plate = make_custom_box(
                        mtm,
                        rect(ax, ay, RAIL_ACCOUNT_SIZE, RAIL_ACCOUNT_SIZE),
                        &theme::SURFACE_RAISED.color(),
                        RADIUS_LG,
                    );
                    out.plate(&plate, Plate::Raised);
                    doc.addSubview(&plate);
                    doc.addSubview(&mark_label(mtm, ax + MARK_INSET, ay + MARK_INSET));
                }
                // Com número, o ponto vai para o canto; sem número, ao centro.
                let dot_frame = if number.is_some() {
                    let corner = RAIL_ACCOUNT_SIZE - SPACE_1 - DOT_SIZE;
                    rect(ax + corner, ay + corner, DOT_SIZE, DOT_SIZE)
                } else {
                    let middle = (RAIL_ACCOUNT_SIZE - DOT_SIZE) / 2.0;
                    rect(ax + middle, ay + middle, DOT_SIZE, DOT_SIZE)
                };
                doc.addSubview(&status_dot(mtm, &state, dot_frame));
                let button = self.make_chrome_button(
                    mtm,
                    &number.map(|n| n.to_string()).unwrap_or_default(),
                    rect(ax, ay, RAIL_ACCOUNT_SIZE, RAIL_ACCOUNT_SIZE),
                    ButtonStyle::Borderless,
                    sel!(selectAccountFromSidebar:),
                    acc_idx,
                );
                button.setFont(Some(&font(TEXT_SM, Weight::Semibold)));
                button.set_title_color(if is_selected {
                    theme::TEXT_PRIMARY
                } else {
                    theme::TEXT_SECONDARY
                });
                let label = state_label(account, &health);
                button.setAccessibilityLabel(Some(&NSString::from_str(&format!(
                    "{}, {}",
                    account.account_name, group.name
                ))));
                let value = if is_selected {
                    format!("{}, selecionada", label.to_lowercase())
                } else {
                    label.to_lowercase()
                };
                button.setAccessibilitySelected(is_selected);
                if let Some(text) = &shortcut {
                    button.setAccessibilityHelp(Some(&NSString::from_str(text)));
                }
                let tip = match &shortcut {
                    Some(text) => format!("{} · {text} — {label}", account.account_name),
                    None => format!("{} — {label}", account.account_name),
                };
                // No trilho de 56 pt não cabe texto: RAM e tempo de sessão ficam na dica e no
                // valor acessível (#273 § 8.7).
                let rail_metrics = account.is_active.then(|| RowMetrics {
                    value: label.to_lowercase(),
                    tip: tip.clone(),
                    selected_suffix: if is_selected { ", selecionada" } else { "" },
                    ram: None,
                    session: None,
                });
                match &rail_metrics {
                    Some(metrics) => self.apply_row_metrics(account.id, metrics, &button),
                    None => {
                        button.setAccessibilityValueDescription(Some(&NSString::from_str(&value)));
                        button.setToolTip(Some(&NSString::from_str(&tip)));
                    }
                }
                let menu = self.account_context_menu(mtm, account, acc_idx);
                unsafe { button.setMenu(Some(&menu)) };
                doc.addSubview(&button);
                out.key_views.push(as_view(&button));
                out.records.push(SidebarRowRecord {
                    kind: "rail_account",
                    id: account.id,
                    title: format!("{} · {}", group.name, account.account_name),
                    selected: is_selected,
                    shortcut,
                    tag: number.map(|n| n.to_string()),
                    parts: vec![("select", as_view(&button))],
                    metrics: rail_metrics,
                    group_meta: None,
                });
                ay += RAIL_ACCOUNT_STEP;
            }
            y += block_h + SPACE_2;
            if index + 1 < data.groups.len() {
                let sep = make_custom_box(
                    mtm,
                    rect(
                        gx + SPACE_2,
                        y - SPACE_1 - BORDER_WIDTH / 2.0,
                        RAIL_GROUP_WIDTH - 2.0 * SPACE_2,
                        BORDER_WIDTH,
                    ),
                    &theme::BORDER.border(),
                    0.0,
                );
                doc.addSubview(&sep);
            }
        }
        doc.setFrame(rect(0.0, 0.0, width, y + SPACE_2));
        doc
    }

    /// Título, seletor de conta e estado do botão da barra lateral na barra superior.
    pub(super) fn refresh_chrome_theme(&self) {
        if let Some(sb) = self.ivars().sidebar_controls.get() {
            sb.container.setFillColor(&theme::SURFACE_SIDEBAR.color());
            sb.edge.setFillColor(&theme::BORDER.border());
            sb.link_separator.setFillColor(&theme::BORDER.border());
            for divider in &sb.horizontal_dividers {
                divider.setFillColor(&theme::BORDER.border());
            }
            sb.section_label
                .setFont(Some(&font(TEXT_XS, Weight::Semibold)));
            sb.section_label
                .setTextColor(Some(&theme::TEXT_SECONDARY.color()));
            sb.total_label
                .setFont(Some(&font_tabular(TEXT_XS, Weight::Medium)));
            sb.total_label
                .setTextColor(Some(&theme::TEXT_SECONDARY.color()));
            sb.memory_title
                .setFont(Some(&font(TEXT_XS, Weight::Regular)));
            sb.memory_title
                .setTextColor(Some(&theme::TEXT_SECONDARY.color()));
            sb.memory_value
                .setFont(Some(&font_tabular(TEXT_XS, Weight::Semibold)));
            sb.memory_value
                .setTextColor(Some(&theme::TEXT_PRIMARY.color()));
            sb.account_status_label
                .setFont(Some(&font(TEXT_XS, Weight::Regular)));
            sb.footer_title
                .setFont(Some(&font(TEXT_SM, Weight::Semibold)));
            sb.footer_title
                .setTextColor(Some(&theme::TEXT_PRIMARY.color()));
            sb.footer_detail
                .setFont(Some(&font_tabular(TEXT_XS, Weight::Regular)));
            sb.footer_detail
                .setTextColor(Some(&theme::TEXT_SECONDARY.color()));
            sb.built.set(None);
        }
        if let Some(tb) = self.ivars().top_bar_controls.get() {
            tb.bar.setFillColor(&theme::SURFACE.color());
            tb.separator.setFillColor(&theme::BORDER.border());
            tb.tools_separator.setFillColor(&theme::BORDER.border());
            tb.title_label
                .setFont(Some(&font(TEXT_LG, Weight::Semibold)));
            tb.title_label
                .setTextColor(Some(&theme::TEXT_PRIMARY.color()));
            tb.subtitle_label
                .setFont(Some(&font(TEXT_XS, Weight::Regular)));
            tb.subtitle_label
                .setTextColor(Some(&theme::TEXT_SECONDARY.color()));
            tb.account_picker.set_themed_font(TEXT_SM, Weight::Semibold);
            tb.sidebar_button.set_icon_color(theme::TEXT_SECONDARY);
            tb.refresh_group_button
                .set_icon_color(theme::TEXT_SECONDARY);
            tb.add_button.set_icon_color(theme::TEXT_PRIMARY);
            objc2_app_kit::NSView::setNeedsDisplay(&tb.mode_control, true);
        }
    }

    pub(super) fn sync_top_bar(&self) {
        let Some(tb) = self.ivars().top_bar_controls.get() else {
            return;
        };
        let state = self.sidebar_state();
        let hidden = state.mode == SidebarMode::Hidden;
        let toggle_label = if hidden {
            "Mostrar barra lateral"
        } else {
            "Ocultar barra lateral"
        };
        tb.sidebar_button
            .setAccessibilityLabel(Some(&NSString::from_str(toggle_label)));
        tb.sidebar_button
            .setToolTip(Some(&NSString::from_str(&format!("{toggle_label} (⌃⌘S)"))));

        let Some(data) = self.sidebar_data() else {
            return;
        };
        let overlay = self.ivars().overlay.get();
        let (title, subtitle) = if !self.activation_allows_games() {
            ("Vincular Mac".to_string(), "Idle Hub".to_string())
        } else {
            match overlay {
                MainOverlay::NewTab => ("Nova aba".to_string(), "Idle Hub".to_string()),
                MainOverlay::History => {
                    ("Histórico de sessões".to_string(), "Idle Hub".to_string())
                }
                MainOverlay::Catalog => ("Catálogo de jogos".to_string(), "Idle Hub".to_string()),
                MainOverlay::Login => ("Cofre de login".to_string(), "Idle Hub".to_string()),
                MainOverlay::Settings => ("Ajustes".to_string(), "Idle Hub".to_string()),
                MainOverlay::PokeAfk => (
                    "Central pokeAFK".to_string(),
                    "pokeafk.io · Somente leitura".to_string(),
                ),
                MainOverlay::None => match self.ivars().view_mode.get() {
                    ViewMode::Grid => {
                        // Os jogos dos quadros, na ordem da Grade: com até 4 sessões ela
                        // mistura jogos, e o subtítulo não pode citar só o grupo atual.
                        let ids = self.ivars().grid_slot_account_ids.borrow().clone();
                        let mut games: Vec<&str> = Vec::new();
                        for (group, _) in ids.iter().filter_map(|id| data.find_account(*id)) {
                            if !games.contains(&group.group.name.as_str()) {
                                games.push(&group.group.name);
                            }
                        }
                        let count = match ids.len() {
                            1 => "1 sessão".to_string(),
                            n => format!("{n} sessões"),
                        };
                        (format!("Grade · {count}"), games.join(" · "))
                    }
                    ViewMode::Focus => {
                        match data.selected_id.and_then(|id| data.find_account(id)) {
                            Some((group, account)) => (
                                account.account_name.clone(),
                                format!("{} · {}", group.group.name, group.group.group_key),
                            ),
                            None => ("Idle Hub".to_string(), "Nenhuma sessão ativa".to_string()),
                        }
                    }
                },
            }
        };
        tb.title_label.setStringValue(&NSString::from_str(&title));
        tb.title_label.setToolTip(Some(&NSString::from_str(&title)));
        tb.subtitle_label
            .setStringValue(&NSString::from_str(&subtitle));
        tb.subtitle_label
            .setToolTip(Some(&NSString::from_str(&subtitle)));

        // Com a barra oculta, o título vira o seletor de conta.
        let picker_ids: Vec<Uuid> = data
            .groups
            .iter()
            .flat_map(|g| {
                g.accounts
                    .iter()
                    .filter(|acc| acc.is_active)
                    .map(|acc| acc.id)
            })
            .collect();
        let show_picker = hidden
            && overlay == MainOverlay::None
            && self.activation_allows_games()
            && data.selected_id.is_some()
            && !picker_ids.is_empty();
        tb.account_picker.setHidden(!show_picker);
        tb.title_label.setHidden(show_picker);
        tb.subtitle_label.setHidden(show_picker);
        if show_picker {
            if let Some(selected_id) = data.selected_id {
                if let Some((group, account)) = data.find_account(selected_id) {
                    let health = self.ivars().recovery.borrow().health_snapshot(selected_id);
                    let mut label = format!("{} — {} ▾", account.account_name, group.group.name);
                    if let Some(text) = data.shortcut_label(selected_id) {
                        label = format!("{} · {} ▾", account.account_name, text);
                    }
                    tb.account_picker.setTitle(&NSString::from_str(&label));
                    let value = format!(
                        "{}, {}",
                        account.account_name,
                        health.display_label.to_lowercase()
                    );
                    tb.account_picker
                        .setAccessibilityValueDescription(Some(&NSString::from_str(&value)));
                }
            }
        }
        *self.ivars().picker_account_ids.borrow_mut() = picker_ids;

        // Áudio global, ações de grupo/pop-out e badge de Nova Versão.
        let settings = self.current_app_settings();
        let mute_mode = settings.audio_mute_mode;
        let (mute_sym, mute_tint) = match mute_mode {
            crate::settings::AudioMuteMode::Normal => ("speaker.wave.2", theme::TEXT_SECONDARY),
            crate::settings::AudioMuteMode::MuteGame => ("speaker.slash.fill", theme::WARNING_TEXT),
            crate::settings::AudioMuteMode::MuteAll => ("bell.slash.fill", theme::DANGER_TEXT),
        };
        tb.mute_button
            .set_symbol(mute_sym, mute_mode.display_label(), ICON_LG, unsafe {
                NSFontWeightRegular
            });
        tb.mute_button.set_icon_color(mute_tint);
        tb.mute_button.setToolTip(Some(&NSString::from_str(&format!(
            "{} — clique para alternar (Som ativo / Mute jogo / Mute tudo)",
            mute_mode.display_label()
        ))));

        let has_active_selected = data
            .selected_id
            .is_some_and(|id| self.ivars().webviews.borrow().contains_key(&id));
        let selected_popped = data
            .selected_id
            .is_some_and(|id| self.is_account_popped_out(id));
        tb.popout_button.setEnabled(has_active_selected);
        tb.popout_button.set_icon_color(if selected_popped {
            theme::ACCENT_TEXT
        } else {
            theme::TEXT_SECONDARY
        });
        tb.popout_button
            .setToolTip(Some(&NSString::from_str(if selected_popped {
                "Devolver conta atual à janela principal (⌘⇧P)"
            } else {
                "Destacar conta atual em janela separada sem recarregar (⌘⇧P)"
            })));

        tb.refresh_group_button
            .setEnabled(data.current_group.is_some());

        let has_pokeafk = has_module_accounts(&data.groups, GameModuleId::PokeAfk);
        let pokeafk_was_hidden = tb.pokeafk_button.isHidden();
        tb.pokeafk_button.setHidden(!has_pokeafk);
        tb.pokeafk_button
            .set_panel_state(self.is_pokeafk_hub_open(), 0);
        tb.monitor_button.setHidden(!has_pokeafk);
        tb.monitor_button
            .set_panel_state(self.is_hunt_monitor_open(), 0);

        let available_update = self.visible_update_info();
        let local_build = self.ivars().update_state.borrow().local_build.clone();
        let was_hidden = tb.update_button.isHidden();
        match available_update {
            Some(info) => {
                tb.update_button.setTitle(&NSString::from_str(&format!(
                    "Nova versão v{}",
                    info.version
                )));
                tb.update_button
                    .setToolTip(Some(&NSString::from_str(&format!(
                        "Nova versão v{} disponível — clique para ver notas e instalar",
                        info.version
                    ))));
                tb.update_button.setHidden(false);
            }
            None if local_build.is_some() => {
                tb.update_button.setTitle(ns_string!("Atualizar build"));
                tb.update_button.setToolTip(Some(ns_string!(
                    "Novo build local pronto em dist/Idle Hub.app — clique para instalar e reiniciar"
                )));
                tb.update_button.setHidden(false);
            }
            None => {
                tb.update_button.setHidden(true);
            }
        }
        if was_hidden != tb.update_button.isHidden()
            || pokeafk_was_hidden != tb.pokeafk_button.isHidden()
        {
            let _ = self.layout_chrome();
        }
        self.sync_vote_pill();

        self.link_key_views();
    }

    /// Atualiza a pill de voto da conta em foco. Só refaz o layout quando o texto muda.
    pub(super) fn sync_vote_pill(&self) {
        let Some(tb) = self.ivars().top_bar_controls.get() else {
            return;
        };
        let focused = {
            let guard = self.ivars().context.borrow();
            guard.as_ref().and_then(|ctx| {
                let account = ctx
                    .hub
                    .find_account(ctx.hub.selected_account_id()?)
                    .ok()??;
                let group = ctx.hub.storage().find_group(account.group_id).ok()??;
                Some((group, account))
            })
        }
        .filter(|(group, _)| {
            self.activation_allows_games()
                && self.current_app_settings().vote_reminder_enabled
                && self
                    .topidle_vote_link_for_group_key(&group.group_key, Some(&group.name))
                    .is_some()
        });
        let was_hidden = tb.vote_button.isHidden();
        let Some((group, account)) = focused else {
            if !was_hidden {
                tb.vote_button.setHidden(true);
                let _ = self.layout_chrome();
                self.link_key_views();
            }
            return;
        };

        let status = VoteStatus::at(account.last_voted_at, super::unix_now());
        let label = status.label();
        let (symbol, color, hint) = match status {
            VoteStatus::Ready => (
                "hand.thumbsup.fill",
                theme::WARNING_TEXT,
                "Voto disponível no TopIdle",
            ),
            VoteStatus::Active { .. } => (
                "clock",
                theme::SUCCESS_TEXT,
                "Contagem local de 12 h desde a última votação aberta",
            ),
        };
        let tip = format!(
            "{} · {}: {hint}. Clique para abrir o TopIdle desta conta.",
            group.name, account.account_name
        );
        let title = NSString::from_str(&label);
        let changed = was_hidden || tb.vote_button.title() != title;
        tb.vote_button.setToolTip(Some(&NSString::from_str(&tip)));
        if !changed {
            return;
        }
        tb.vote_button.setTitle(&title);
        tb.vote_button
            .set_symbol(symbol, &label, TEXT_XS, unsafe { NSFontWeightRegular });
        tb.vote_button.set_icon_color(color);
        tb.vote_button.set_title_color(color);
        tb.vote_button.setHidden(false);
        let _ = self.layout_chrome();
        if was_hidden {
            self.link_key_views();
        }
    }

    /// Liga a ordem de Tab: barra superior → lista → rodapé ou trilho → barra superior.
    pub(super) fn link_key_views(&self) {
        let Some(tb) = self.ivars().top_bar_controls.get() else {
            return;
        };
        let mut chain: Vec<Retained<NSView>> = vec![as_view(&tb.sidebar_button)];
        if !tb.account_picker.isHidden() {
            chain.push(as_view(&tb.account_picker));
        }
        if !tb.pokeafk_button.isHidden() {
            chain.push(as_view(&tb.pokeafk_button));
            chain.push(as_view(&tb.monitor_button));
        }
        if !tb.vote_button.isHidden() {
            chain.push(as_view(&tb.vote_button));
        }
        for view in [
            &*tb.mode_control as &NSView,
            &tb.mute_button,
            &tb.popout_button,
            &tb.refresh_group_button,
            &tb.catalog_button,
            &tb.history_button,
            &tb.live_button,
            &tb.settings_button,
            &tb.add_button,
        ] {
            chain.push(as_view(view));
        }
        if let Some(sb) = self.ivars().sidebar_controls.get() {
            if self.sidebar_state().mode != SidebarMode::Hidden {
                chain.extend(sb.key_views.borrow().iter().cloned());
            }
        }
        // Na Grade, o ⤢ de cada quadro, na ordem dos quadros (o quadro em si não recebe foco).
        if let Some(tiles) = self.ivars().grid_tiles.get() {
            chain.extend(
                tiles
                    .iter()
                    .map(|tile| as_view(&tile.focus_button))
                    .filter(|view| !view.isHiddenOrHasHiddenAncestor()),
            );
        }
        for pair in chain.windows(2) {
            unsafe { pair[0].setNextKeyView(Some(&pair[1])) };
        }
        if let (Some(last), Some(first)) = (chain.last(), chain.first()) {
            unsafe { last.setNextKeyView(Some(first)) };
        }
    }

    /// Nome estável do controle da barra lateral ou superior em foco, para o status.
    pub(super) fn describe_chrome_responder(
        &self,
        matches: &dyn Fn(&NSView) -> bool,
    ) -> Option<String> {
        if let Some(tb) = self.ivars().top_bar_controls.get() {
            for (name, view) in [
                ("top_bar_sidebar_button", &*tb.sidebar_button as &NSView),
                ("top_bar_account_picker", &tb.account_picker),
                ("top_bar_pokeafk_button", &tb.pokeafk_button),
                ("top_bar_monitor_button", &tb.monitor_button),
                ("top_bar_mode_control", &tb.mode_control),
                ("top_bar_update_button", &tb.update_button),
                ("top_bar_vote_button", &tb.vote_button),
                ("top_bar_mute_button", &tb.mute_button),
                ("top_bar_popout_button", &tb.popout_button),
                ("top_bar_refresh_group_button", &tb.refresh_group_button),
                ("top_bar_catalog_button", &tb.catalog_button),
                ("top_bar_history_button", &tb.history_button),
                ("top_bar_live_button", &tb.live_button),
                ("top_bar_settings_button", &tb.settings_button),
                ("top_bar_add_button", &tb.add_button),
            ] {
                if matches(view) {
                    return Some(name.to_string());
                }
            }
        }
        if let Some(sb) = self.ivars().sidebar_controls.get() {
            for (name, view) in [
                ("sidebar_login_button", &*sb.login_button as &NSView),
                ("sidebar_compact_button", &sb.compact_button),
                ("sidebar_verify_link_button", &sb.verify_link_button),
                ("sidebar_unlink_button", &sb.unlink_button),
                ("rail_add_button", &sb.rail_add_button),
                ("rail_expand_button", &sb.rail_expand_button),
            ] {
                if matches(view) {
                    return Some(name.to_string());
                }
            }
        }
        for record in self.ivars().sidebar_rows.borrow().iter() {
            for (part, view) in &record.parts {
                if matches(view) {
                    return Some(format!("{}:{}:{part}", record.kind, record.id));
                }
            }
        }
        for (slot, tile) in self.ivars().grid_tiles.get()?.iter().enumerate() {
            for part in ["focus", "select"] {
                if tile.named_part(part).is_some_and(|view| matches(&view)) {
                    return Some(format!("grid:{slot}:{part}"));
                }
            }
        }
        None
    }

    fn named_chrome_control(&self, name: &str) -> Option<Retained<NSView>> {
        if let Some(tb) = self.ivars().top_bar_controls.get() {
            let view: Option<&NSView> = match name {
                "top_bar.sidebar" => Some(&tb.sidebar_button),
                "top_bar.catalog" => Some(&tb.catalog_button),
                "top_bar.history" => Some(&tb.history_button),
                "top_bar.live" => Some(&tb.live_button),
                "top_bar.vote" => Some(&tb.vote_button),
                "top_bar.new_tab" => Some(&tb.add_button),
                _ => None,
            };
            if let Some(view) = view {
                return Some(as_view(view));
            }
        }
        if let Some(panel) = self.ivars().live_panel_controls.get() {
            let view: Option<&NSView> = match name {
                "panel.url" => Some(&panel.url_field),
                "panel.channel" => Some(&panel.channel_button),
                "panel.play" => Some(&panel.play_button),
                "panel.browser" => Some(&panel.browser_button),
                "panel.close" => Some(&panel.close_button),
                "panel.divider" => Some(&panel.divider),
                _ => None,
            };
            if let Some(view) = view {
                return Some(as_view(view));
            }
        }
        if let Some(sb) = self.ivars().sidebar_controls.get() {
            let view: Option<&NSView> = match name {
                "sidebar.compact" => Some(&sb.compact_button),
                "sidebar.login" => Some(&sb.login_button),
                "rail.add" => Some(&sb.rail_add_button),
                "rail.expand" => Some(&sb.rail_expand_button),
                _ => None,
            };
            if let Some(view) = view {
                return Some(as_view(view));
            }
        }
        // `{kind}:{uuid}:{part}`, por exemplo `group:…:select` ou `account:…:close`.
        let mut pieces = name.splitn(3, ':');
        let (kind, id, part) = (pieces.next()?, pieces.next()?, pieces.next()?);
        // `grid:{posição}:focus` ou `grid:{posição}:select`: o ⤢ e o cabeçalho do quadro.
        if kind == "grid" {
            return self.ivars().grid_tiles.get().and_then(|tiles| {
                let tile = tiles.get(id.parse::<usize>().ok()?)?;
                tile.named_part(part)
            });
        }
        let id = Uuid::parse_str(id).ok()?;
        self.ivars()
            .sidebar_rows
            .borrow()
            .iter()
            .find(|record| record.kind == kind && record.id == id)?
            .parts
            .iter()
            .find(|(name, _)| *name == part)
            .map(|(_, view)| view.clone())
    }

    /// Clica um controle visível da barra lateral ou superior pelo caminho real de alvo e ação.
    pub(super) fn click_chrome_control(&self, name: &str) -> Result<(), String> {
        let view = self
            .named_chrome_control(name)
            .ok_or_else(|| format!("controle '{name}' não encontrado"))?;
        if view.isHiddenOrHasHiddenAncestor() {
            return Err(format!("controle '{name}' está oculto"));
        }
        let button = view
            .downcast_ref::<NSButton>()
            .ok_or_else(|| format!("controle '{name}' não é um botão"))?;
        if !button.isEnabled() {
            return Err(format!("controle '{name}' está desabilitado"));
        }
        unsafe { button.performClick(None) };
        Ok(())
    }

    /// Põe o foco do teclado no controle nomeado; devolve se o AppKit o aceitou.
    pub(super) fn focus_chrome_control(&self, name: &str) -> Result<bool, String> {
        let view = self
            .named_chrome_control(name)
            .ok_or_else(|| format!("controle '{name}' não encontrado"))?;
        let window = view
            .window()
            .ok_or_else(|| format!("controle '{name}' fora da janela"))?;
        window.makeKeyWindow();
        Ok(window.makeFirstResponder(Some(&view)) && theme::is_first_responder(&view, &window))
    }

    /// Enfileira cliques reais do mouse no centro do controle, para passar pelo hit-testing e
    /// pelo rastreamento do botão como um clique do usuário. Devolve o ponto e se o hit-testing
    /// da janela chega ao controle (nada por cima dele).
    pub(super) fn post_pointer_click(&self, name: &str, click_count: u8) -> Result<Value, String> {
        let mtm = MainThreadMarker::from(self);
        let view = self
            .named_chrome_control(name)
            .ok_or_else(|| format!("controle '{name}' não encontrado"))?;
        if view.isHiddenOrHasHiddenAncestor() {
            return Err(format!("controle '{name}' está oculto"));
        }
        let window = view
            .window()
            .ok_or_else(|| format!("controle '{name}' fora da janela"))?;
        let bounds = view.bounds();
        let point = view.convertPoint_toView(bounds.mid(), None);
        let hit = window
            .contentView()
            .and_then(|content| content.hitTest(point))
            .is_some_and(|hit| hit.isDescendantOf(&view));
        if !hit {
            return Err(format!("outro view cobre o centro de '{name}'"));
        }
        window.makeKeyWindow();
        let app = NSApplication::sharedApplication(mtm);
        let timestamp = NSProcessInfo::processInfo().systemUptime();
        for count in 1..=click_count.max(1) {
            for kind in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
                let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    kind,
                    point,
                    NSEventModifierFlags::empty(),
                    timestamp,
                    window.windowNumber(),
                    None,
                    0,
                    isize::from(count),
                    if kind == NSEventType::LeftMouseDown { 1.0 } else { 0.0 },
                )
                .ok_or("falha ao construir NSEvent de mouse")?;
                app.postEvent_atStart(&event, false);
            }
        }
        Ok(json!({ "point": { "x": point.x, "y": point.y }, "click_count": click_count }))
    }

    /// Controle que mantém o foco do teclado depois de alternar o estado da barra lateral.
    pub(super) fn sidebar_toggle_control(&self, mode: SidebarMode) -> Option<Retained<NSView>> {
        let sidebar = self.ivars().sidebar_controls.get()?;
        match mode {
            SidebarMode::Expanded => Some(as_view(&sidebar.compact_button)),
            SidebarMode::Compact => Some(as_view(&sidebar.rail_expand_button)),
            SidebarMode::Hidden => self
                .ivars()
                .top_bar_controls
                .get()
                .map(|tb| as_view(&tb.sidebar_button)),
        }
    }

    pub(super) fn select_account_from_picker(&self, index: isize) {
        let id = usize::try_from(index)
            .ok()
            .and_then(|idx| self.ivars().picker_account_ids.borrow().get(idx).copied());
        if let Some(id) = id {
            let _ = self.select_or_activate_account(id);
        }
    }

    pub(super) fn sidebar_status_json(&self) -> Value {
        let state = self.sidebar_state();
        let (current_group, shortcut_ids) = {
            let guard = self.ivars().context.borrow();
            guard.as_ref().map_or((None, Vec::new()), |ctx| {
                (
                    ctx.hub.current_group_id(),
                    ctx.hub.shortcut_account_ids().unwrap_or_default(),
                )
            })
        };
        let window_rect = |view: &NSView| view.convertRect_toView(view.bounds(), None);
        let sidebar = self.ivars().sidebar_controls.get();
        let sidebar_rect = sidebar.map(|sb| window_rect(&sb.container));
        let scroll_rect = sidebar.map(|sb| window_rect(&sb.scroll_view));
        let inside = |r: NSRect, outer: Option<NSRect>| {
            outer.is_some_and(|o| {
                r.origin.x >= o.origin.x - 0.01
                    && r.origin.x + r.size.width <= o.origin.x + o.size.width + 0.01
            })
        };
        let rows: Vec<Value> = self
            .ivars()
            .sidebar_rows
            .borrow()
            .iter()
            .map(|record| {
                let mut frames = serde_json::Map::new();
                let mut all_inside = true;
                let mut visible_parts = Vec::new();
                let text_part = |name: &str| {
                    record
                        .parts
                        .iter()
                        .find(|(part, _)| *part == name)
                        .and_then(|(_, view)| view.downcast_ref::<NSTextField>())
                        .map(|label| label.stringValue().to_string())
                };
                for (part, view) in &record.parts {
                    let r = window_rect(view);
                    frames.insert((*part).to_string(), ns_rect_to_json(r));
                    if !view.isHidden() {
                        all_inside &= inside(r, sidebar_rect);
                        visible_parts.push((*part, r));
                    }
                }
                // Peças de texto e de ação nunca se sobrepõem (o nome trunca antes); a conta
                // ativa tem duas linhas, então a sobreposição conta nos dois eixos.
                let overlaps = visible_parts.iter().enumerate().any(|(i, (a, ra))| {
                    visible_parts.iter().skip(i + 1).any(|(b, rb)| {
                        let pair = [*a, *b];
                        let text_or_action = |p: &str| {
                            matches!(
                                p,
                                "name"
                                    | "tag"
                                    | "shortcut"
                                    | "close"
                                    | "add"
                                    | "counter"
                                    | "ram"
                                    | "session"
                            )
                        };
                        text_or_action(pair[0])
                            && text_or_action(pair[1])
                            && ra.origin.x < rb.origin.x + rb.size.width - 0.01
                            && rb.origin.x < ra.origin.x + ra.size.width - 0.01
                            && ra.origin.y < rb.origin.y + rb.size.height - 0.01
                            && rb.origin.y < ra.origin.y + ra.size.height - 0.01
                    })
                });
                json!({
                    "kind": record.kind,
                    "id": record.id.to_string(),
                    "title": record.title,
                    "selected": record.selected,
                    "shortcut": record.shortcut,
                    "tag": record.tag,
                    "frames": frames,
                    "accessibility_value": record
                        .parts
                        .iter()
                        .find(|(part, _)| *part == "select")
                        .and_then(|(_, view)| view.accessibilityValueDescription())
                        .map(|s| s.to_string()),
                    "tooltip": record
                        .parts
                        .iter()
                        .find(|(part, _)| *part == "select")
                        .and_then(|(_, view)| view.toolTip())
                        .map(|s| s.to_string()),
                    "ram_text": text_part("ram"),
                    "session_text": text_part("session"),
                    "inside_sidebar": all_inside,
                    "parts_overlap": overlaps,
                })
            })
            .collect();
        // Percorre os `nextKeyView` reais a partir da barra superior, pulando os controles
        // ocultos como o AppKit faz no Tab, até voltar ao início.
        let mut key_chain: Vec<String> = Vec::new();
        if let Some(tb) = self.ivars().top_bar_controls.get() {
            let start = as_view(&tb.sidebar_button);
            let mut current = Some(start.clone());
            while let Some(view) = current {
                if !view.isHiddenOrHasHiddenAncestor() {
                    let target: &NSView = &view;
                    key_chain.push(
                        self.describe_chrome_responder(&|v: &NSView| std::ptr::eq(v, target))
                            .unwrap_or_else(|| "other".to_string()),
                    );
                }
                current =
                    unsafe { view.nextKeyView() }.filter(|next| !std::ptr::eq(&**next, &*start));
                if key_chain.len() > 400 {
                    break;
                }
            }
        }
        let top_bar = self.ivars().top_bar_controls.get().map(|tb| {
            let bar = window_rect(&tb.bar);
            let mut controls = serde_json::Map::new();
            for (name, view) in [
                ("sidebar", &*tb.sidebar_button as &NSView),
                ("title", &tb.title_label),
                ("subtitle", &tb.subtitle_label),
                ("account_picker", &tb.account_picker),
                ("mode", &tb.mode_control),
                ("catalog", &tb.catalog_button),
                ("history", &tb.history_button),
                ("live", &tb.live_button),
                ("vote", &tb.vote_button),
                ("new_tab", &tb.add_button),
            ] {
                controls.insert(
                    name.to_string(),
                    json!({ "frame": ns_rect_to_json(window_rect(view)), "hidden": view.isHiddenOrHasHiddenAncestor() }),
                );
            }
            let picker_ids = self.ivars().picker_account_ids.borrow().clone();
            let selected_acc = self
                .ivars()
                .context
                .borrow()
                .as_ref()
                .and_then(|ctx| ctx.hub.selected_account_id());
            let picker_items: Vec<String> = if picker_ids.is_empty() {
                vec![tb.account_picker.title().to_string()]
            } else {
                let guard = self.ivars().context.borrow();
                picker_ids
                    .iter()
                    .filter_map(|id| {
                        guard
                            .as_ref()
                            .and_then(|ctx| ctx.hub.storage().find_account(*id).ok().flatten())
                            .map(|a| a.account_name)
                    })
                    .collect()
            };
            let picker_selected_index: isize = selected_acc
                .and_then(|sel_id| picker_ids.iter().position(|id| *id == sel_id))
                .and_then(|idx| isize::try_from(idx).ok())
                .unwrap_or(-1);
            json!({
                "frame": ns_rect_to_json(bar),
                "controls": controls,
                "title": tb.title_label.stringValue().to_string(),
                "subtitle": tb.subtitle_label.stringValue().to_string(),
                "sidebar_button_label": tb.sidebar_button.accessibilityLabel().map(|s| s.to_string()),
                "vote_label": tb.vote_button.title().to_string(),
                "picker_items": picker_items,
                "picker_selected_index": picker_selected_index,
            })
        });
        json!({
            "mode": state.mode.as_str(),
            "last_visible": state.last_visible.as_str(),
            "width": sidebar_rect.map_or(0.0, |r| if sidebar.is_some_and(|sb| sb.container.isHidden()) { 0.0 } else { r.size.width }),
            "frame": sidebar_rect.map(ns_rect_to_json),
            "list_frame": scroll_rect.map(ns_rect_to_json),
            "list_document_frame": sidebar
                .and_then(|sb| sb.scroll_view.documentView())
                .map(|doc| ns_rect_to_json(doc.frame())),
            "list_narrowed_for_scroller": sidebar.is_some_and(|sb| sb.narrowed.get()),
            "list_vertical_scroller_visible": sidebar.is_some_and(|sb| sb
                .scroll_view
                .verticalScroller()
                .is_some_and(|scroller| !scroller.isHidden())),
            "current_group_id": current_group.map(|id| id.to_string()),
            "shortcut_account_ids": shortcut_ids.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
            "rows": rows,
            "key_view_chain": key_chain,
            "footer_title": sidebar.map(|sb| sb.footer_title.stringValue().to_string()),
            "footer_detail": sidebar.map(|sb| sb.footer_detail.stringValue().to_string()),
            "footer_detail_tooltip": sidebar.and_then(|sb| sb.footer_detail.toolTip()).map(|s| s.to_string()),
            "footer_detail_truncated": sidebar.map(|sb| {
                sb.footer_detail.fittingSize().width > sb.footer_detail.frame().size.width + 0.5
            }),
            "app_memory": sidebar.map(|sb| json!({
                "text": sb.memory_value.stringValue().to_string(),
                "tooltip": sb.memory_value.toolTip().map(|s| s.to_string()),
                "accessibility_label": sb.memory_value.accessibilityLabel().map(|s| s.to_string()),
                "accessibility_help": sb.memory_value.accessibilityHelp().map(|s| s.to_string()),
                "frame": ns_rect_to_json(window_rect(&sb.memory_strip)),
                "hidden": sb.memory_strip.isHiddenOrHasHiddenAncestor(),
                "truncated": sb.memory_value.fittingSize().width > sb.memory_value.frame().size.width + 0.5,
            })),
            "top_bar": top_bar,
        })
    }
}

/// A lista rola e a barra de rolagem é a clássica, que ocupa largura.
fn needs_narrow_list(sidebar: &SidebarControls) -> bool {
    let visible_h = sidebar.scroll_view.frame().size.height;
    visible_h > 0.0
        && sidebar.content_height.get() > visible_h
        && NSScroller::preferredScrollerStyle(MainThreadMarker::from(&*sidebar.scroll_view))
            == NSScrollerStyle::Legacy
}

/// O documento da lista ocupa ao menos a área visível, para o conteúdo começar no topo.
fn fit_document(sidebar: &SidebarControls) {
    if let Some(doc) = sidebar.scroll_view.documentView() {
        let mut frame = doc.frame();
        frame.size.height = sidebar
            .content_height
            .get()
            .max(sidebar.scroll_view.frame().size.height.floor());
        doc.setFrame(frame);
    }
}

#[derive(Default)]
struct ListBuilder {
    records: Vec<SidebarRowRecord>,
    /// Largura reservada para o tempo de sessão nas linhas de conta.
    session_width: f64,
    key_views: Vec<Retained<NSView>>,
    account_ids: Vec<Uuid>,
    group_ids: Vec<Uuid>,
    plates: Vec<(Retained<NSBox>, Plate)>,
}

impl ListBuilder {
    /// Estiliza a placa da seleção e a guarda para refazer o contraste quando ele mudar.
    fn plate(&mut self, plate: &Retained<NSBox>, kind: Plate) {
        theme::style_plate(plate, kind);
        self.plates.push((plate.clone(), kind));
    }
}

/// Caixa do ✓ de seleção (o símbolo tem 8 pt).
const MARK_BOX: f64 = 10.0;

/// ✓ de seleção (8 pt, `accent-text`) no canto superior esquerdo, coordenadas da lista.
fn mark_label(mtm: MainThreadMarker, x: f64, y: f64) -> Retained<NSView> {
    let view = NSImageView::initWithFrame(NSImageView::alloc(mtm), rect(x, y, MARK_BOX, MARK_BOX));
    if let Some(image) = theme::symbol("checkmark", "", 8.0, unsafe { NSFontWeightSemibold }) {
        view.setImage(Some(&image));
    }
    view.setContentTintColor(Some(&theme::ACCENT_TEXT.color()));
    decorative(&view);
    Retained::into_super(Retained::into_super(view))
}

fn status_dot(
    mtm: MainThreadMarker,
    state: &SessionHealthState,
    frame: NSRect,
) -> Retained<NSImageView> {
    let view = NSImageView::initWithFrame(NSImageView::alloc(mtm), frame);
    if let Some(image) = theme::session_image(state, frame.size.width) {
        view.setImage(Some(&image));
    }
    decorative(&view);
    view
}

fn monogram_view(
    mtm: MainThreadMarker,
    group_view: &GameGroupView,
    frame: NSRect,
    font_size: f64,
) -> Retained<NSBox> {
    let radius = if frame.size.width > SPACE_5 {
        RADIUS_MD
    } else {
        RADIUS_SM
    };
    let color = theme::monogram_color(monogram_palette_index(&group_view.group.group_key));
    let monogram = make_custom_box(mtm, frame, &color, radius);
    monogram.setContentViewMargins(NSSize::ZERO);
    let text_h = font_size + SPACE_1;
    let font = font(font_size, Weight::Bold);
    let label = make_label_with(
        mtm,
        &monogram_text(&group_view.group.name),
        rect(
            0.0,
            (frame.size.height - text_h) / 2.0,
            frame.size.width,
            text_h,
        ),
        &font,
        &theme::ON_ACCENT.color(),
    );
    label.setAlignment(NSTextAlignment::Center);
    decorative(&label);
    monogram.addSubview(&label);
    decorative(&monogram);
    monogram
}
