//! Tela dedicada de Ajustes (`⌘,` -> `MainOverlay::Settings`) e painel nativo de
//! Nova Versão (notas de lançamento, progresso de download e abertura do `.dmg`).

use objc2::rc::Retained;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSBox, NSScrollView, NSTextAlignment, NSTextField, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{ns_string, MainThreadMarker, NSPoint, NSRect, NSSize, NSString};
use uuid::Uuid;

use super::theme::{
    self, font, font_tabular, ButtonStyle, Tone, Type, Weight, CONTROL_HEIGHT, RADIUS_LG,
    RADIUS_XL, SPACE_1, SPACE_2, SPACE_3, SPACE_4, SPACE_6, TEXT_BASE, TEXT_XS,
};
use super::{
    make_custom_box, make_label_with, make_wrapping_label_with, AppDelegate, FlippedView,
    MainOverlay,
};
use crate::settings::{
    clamp_disconnect_reopen_secs, clamp_freeze_timeout_secs, AppSettings, AudioMuteMode,
    DesignTheme, MAX_DISCONNECT_REOPEN_SECS, MAX_FREEZE_TIMEOUT_SECS, MIN_DISCONNECT_REOPEN_SECS,
    MIN_FREEZE_TIMEOUT_SECS,
};
use crate::updater::{LocalBuildInfo, UpdateInfo, CURRENT_APP_VERSION};

const UPDATE_WINDOW_WIDTH: f64 = 520.0;
const UPDATE_WINDOW_HEIGHT: f64 = 420.0;

/// Estado atual da verificação/download de atualizações na UI.
#[derive(Debug, Clone, Default)]
pub(super) struct UpdateUiState {
    pub(super) checking: bool,
    pub(super) downloading: bool,
    pub(super) downloaded_bytes: u64,
    pub(super) total_bytes: Option<u64>,
    pub(super) available: Option<UpdateInfo>,
    pub(super) local_build: Option<LocalBuildInfo>,
    pub(super) status_message: Option<String>,
    pub(super) last_error: Option<String>,
}

/// Descritor de status para a seção extensível "Módulos de Jogo" em Ajustes.
/// Usado pelas Fases 2 (trava de segurança do Sincronizar), 3 (ponte/diagnóstico pokeAFK)
/// e 4 (saúde do motor de cálculo).
#[derive(Debug, Clone)]
pub(super) struct GameModuleSettingsEntry {
    pub(super) title: String,
    pub(super) status: String,
    pub(super) description: String,
}

pub(super) struct SettingsControls {
    pub(super) overlay: Retained<NSView>,
    pub(super) header_bar: Retained<NSBox>,
    pub(super) summary_label: Retained<NSTextField>,
    pub(super) close_button: Retained<theme::Button>,
    pub(super) scroll_view: Retained<NSScrollView>,
    // Campos mantidos para leitura ao salvar tempos na seção de recuperação.
    pub(super) freeze_timeout_field: std::cell::RefCell<Option<Retained<NSTextField>>>,
    pub(super) disconnect_reopen_field: std::cell::RefCell<Option<Retained<NSTextField>>>,
    pub(super) feedback_text: std::cell::RefCell<Option<(String, bool)>>,
}

pub(super) struct UpdateSheetControls {
    pub(super) window: Retained<NSWindow>,
    pub(super) title_label: Retained<NSTextField>,
    pub(super) subtitle_label: Retained<NSTextField>,
    pub(super) notes_scroll: Retained<NSScrollView>,
    pub(super) status_box: Retained<NSBox>,
    pub(super) status_label: Retained<NSTextField>,
    pub(super) download_button: Retained<theme::Button>,
    pub(super) dismiss_button: Retained<theme::Button>,
}

fn make_checkbox(
    mtm: MainThreadMarker,
    title: &str,
    frame: NSRect,
    checked: bool,
    target: &AppDelegate,
    action: objc2::runtime::Sel,
) -> Retained<theme::ToggleSwitch> {
    let btn = theme::ToggleSwitch::new(mtm, title, frame, checked);
    unsafe {
        btn.setTarget(Some(target));
        btn.setAction(Some(action));
    }
    btn
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w.max(0.0), h.max(0.0)))
}

impl AppDelegate {
    pub(super) fn build_settings_panel(
        &self,
        mtm: MainThreadMarker,
        bounds: NSRect,
    ) -> SettingsControls {
        let overlay = NSView::initWithFrame(NSView::alloc(mtm), bounds);
        overlay.setWantsLayer(true);
        let close_button = self.make_button(
            mtm,
            "Voltar ao jogo",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(closeSettingsPanel:),
            -1,
        );
        let (header_bar, summary_label) = self.build_screen_header(
            mtm,
            bounds.size.width.max(400.0),
            "Ajustes",
            &[&close_button],
        );
        summary_label.setStringValue(ns_string!(
            "Tema visual, recuperação automática, áudio, notificações, sessões e atualizações."
        ));
        overlay.addSubview(&header_bar);

        let scroll_view = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), bounds);
        scroll_view.setHasVerticalScroller(true);
        scroll_view.setAutohidesScrollers(true);
        scroll_view.setDrawsBackground(true);
        scroll_view.setBackgroundColor(&theme::BACKGROUND.color());
        overlay.addSubview(&scroll_view);

        SettingsControls {
            overlay,
            header_bar,
            summary_label,
            close_button,
            scroll_view,
            freeze_timeout_field: std::cell::RefCell::new(None),
            disconnect_reopen_field: std::cell::RefCell::new(None),
            feedback_text: std::cell::RefCell::new(None),
        }
    }

    pub(super) fn layout_settings_panel(&self, bounds: NSRect) {
        let Some(ctrl) = self.ivars().settings_controls.get() else {
            return;
        };
        ctrl.overlay.setFrame(bounds);
        let w = bounds.size.width.max(400.0);
        let h = bounds.size.height.max(300.0);
        let header_h = super::SCREEN_HEADER_HEIGHT;
        ctrl.header_bar.setFrame(NSRect::new(
            NSPoint::new(0.0, h - header_h),
            NSSize::new(w, header_h),
        ));
        let btn_w = 116.0;
        ctrl.close_button.setFrame(NSRect::new(
            NSPoint::new(
                w - SPACE_4 - btn_w,
                ((header_h - CONTROL_HEIGHT) / 2.0).floor(),
            ),
            NSSize::new(btn_w, CONTROL_HEIGHT),
        ));
        ctrl.summary_label.setFrame(NSRect::new(
            NSPoint::new(SPACE_4, SPACE_3),
            NSSize::new((w - 2.0 * SPACE_4 - btn_w - SPACE_3).max(160.0), SPACE_4),
        ));
        ctrl.scroll_view.setFrame(NSRect::new(
            NSPoint::ZERO,
            NSSize::new(w, (h - header_h).max(120.0)),
        ));
    }

    pub(super) fn open_settings_panel(&self) {
        if !self.activation_allows_games() {
            self.relayout_views();
            return;
        }
        self.ivars().overlay.set(MainOverlay::Settings);
        self.sync_view_mode_controls();
        self.rebuild_sidebar();
        self.relayout_views();
        self.rebuild_settings_panel();
        self.update_window_title();
        self.focus_active_surface();
    }

    pub(super) fn close_settings_panel(&self) {
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.leave_info_panel();
        }
    }

    pub(super) fn toggle_settings_panel(&self) {
        if self.ivars().overlay.get() == MainOverlay::Settings {
            self.close_settings_panel();
        } else {
            self.open_settings_panel();
        }
    }

    /// Hook extensível para a seção "Módulos de Jogo" em Ajustes.
    /// As Fases 2, 3 e 4 alimentam entradas dinâmicas aqui sem reescrever o painel.
    pub(super) fn game_module_settings_entries(&self) -> Vec<GameModuleSettingsEntry> {
        let sync_entry = {
            let sync = self.ivars().input_sync.borrow();
            let status = if sync.is_active() {
                let followers = sync.follower_ids.len();
                let plural = if followers == 1 {
                    "seguidora"
                } else {
                    "seguidoras"
                };
                format!("Ativa · 1 líder + {followers} {plural}")
            } else {
                "Inativa (⌘⇧S na grade)".to_string()
            };
            let terms = sync.safety_blocked_terms.join(", ");
            let last_block = sync
                .last_blocked_reason
                .as_deref()
                .map(|r| format!(" Último bloqueio: {r}."))
                .unwrap_or_default();
            let description = format!(
                "Eventos espelhados: {} · Bloqueios de segurança: {}.{last_block} Palavras bloqueadas: {terms}.",
                sync.synced_events_count, sync.blocked_events_count
            );
            GameModuleSettingsEntry {
                title: "Sincronização de controles (⇆ Sincronizar)".to_string(),
                status,
                description,
            }
        };

        let mut entries = vec![sync_entry, self.pokeafk_settings_entry()];
        entries.extend(
            self.ivars()
                .extra_game_module_entries
                .borrow()
                .iter()
                .cloned(),
        );
        entries
    }

    pub(super) fn rebuild_settings_panel(&self) {
        let mtm = MainThreadMarker::from(self);
        let Some(ctrl) = self.ivars().settings_controls.get() else {
            return;
        };

        let (settings, groups) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => (
                    ctx.hub.settings().clone(),
                    ctx.hub.sidebar_groups().unwrap_or_default(),
                ),
                None => (AppSettings::default(), Vec::new()),
            }
        };
        let update_state = self.ivars().update_state.borrow().clone();

        let view_w = ctrl.scroll_view.bounds().size.width.max(560.0);
        let pad = SPACE_4;
        let card_w = (view_w - 2.0 * pad).clamp(460.0, 860.0);
        let card_x = ((view_w - card_w) / 2.0).max(pad).floor();
        let inner_w = card_w - 2.0 * SPACE_4;

        let doc = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, view_w, 900.0));
        let mut y = SPACE_4;

        // Feedback opcional no topo (ex.: "Tempos salvos" ou erro de validação)
        if let Some((msg, is_err)) = ctrl.feedback_text.borrow().clone() {
            let notice_h = 36.0;
            let notice = make_custom_box(
                mtm,
                rect(card_x, y, card_w, notice_h),
                &theme::SURFACE.color(),
                RADIUS_LG,
            );
            let label = make_label_with(
                mtm,
                &msg,
                rect(SPACE_3, 10.0, card_w - 2.0 * SPACE_3, SPACE_4),
                &Type::Body.font(),
                &theme::TEXT_PRIMARY.color(),
            );
            theme::style_notice(
                &notice,
                &label,
                if is_err { Tone::Danger } else { Tone::Success },
            );
            notice.addSubview(&label);
            doc.addSubview(&notice);
            y += notice_h + SPACE_3;
        }

        // 0. Aparência e Tema de Design (grade 2×3: 3 modernos + 3 temas pixel/arcade)
        let tile_gap = SPACE_2;
        let tile_h = 156.0;
        let theme_rows = DesignTheme::ALL.len().div_ceil(2) as f64;
        let theme_card_h = SPACE_4
            + Type::Section.line_height()
            + SPACE_1
            + SPACE_4
            + SPACE_3
            + theme_rows * tile_h
            + (theme_rows - 1.0).max(0.0) * tile_gap
            + SPACE_4;
        let theme_card = make_custom_box(
            mtm,
            rect(card_x, y, card_w, theme_card_h),
            &theme::SURFACE.color(),
            RADIUS_XL,
        );
        theme::style_card(&theme_card, RADIUS_XL);
        let theme_content = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, card_w, theme_card_h));
        let mut ty = SPACE_4;
        theme_content.addSubview(&make_label_with(
            mtm,
            "Aparência e Tema de Design",
            rect(SPACE_4, ty, inner_w, Type::Section.line_height()),
            &Type::Section.font(),
            &theme::TEXT_PRIMARY.color(),
        ));
        ty += Type::Section.line_height() + SPACE_1;
        theme_content.addSubview(&make_label_with(
            mtm,
            "Escolha o visual do Idle Hub (3 temas modernos e 3 temas pixelados Arcade). A troca é imediata.",
            rect(SPACE_4, ty, inner_w, SPACE_4),
            &Type::Caption.font(),
            &theme::TEXT_SECONDARY.color(),
        ));
        ty += SPACE_4 + SPACE_3;

        let is_dark = self.is_dark_appearance();
        let tile_w = ((inner_w - tile_gap) / 2.0).floor();

        for (idx, candidate) in DesignTheme::ALL.iter().enumerate() {
            let is_active = settings.design_theme == *candidate;
            let col = (idx % 2) as f64;
            let row = (idx / 2) as f64;
            let tx = SPACE_4 + col * (tile_w + tile_gap);
            let card_ty = ty + row * (tile_h + tile_gap);
            let tile_fill = if is_active {
                theme::SURFACE_SELECTED.color()
            } else {
                theme::SURFACE_RAISED.color()
            };
            let tile_border = if is_active {
                theme::ACCENT.color()
            } else {
                theme::BORDER_STRONG.border()
            };
            let tile = make_custom_box(
                mtm,
                rect(tx, card_ty, tile_w, tile_h),
                &tile_fill,
                RADIUS_LG,
            );
            tile.setBorderWidth(if is_active {
                2.0
            } else {
                theme::border_width()
            });
            tile.setBorderColor(&tile_border);

            let tile_inner = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, tile_w, tile_h));
            let pal = theme::preview_palette(*candidate, is_dark);
            let cand_arcade = candidate.is_arcade();
            let mock_w = tile_w - 2.0 * SPACE_3;
            let mock_h = 54.0;
            let mock_r = if cand_arcade { 2.0 } else { 6.0 };
            let mock_bw = if cand_arcade {
                1.5
            } else {
                theme::BORDER_WIDTH
            };
            let mock_border = theme::swatch_color_alpha(pal.border);

            // Miniatura fiel da janela do tema (barra lateral + barra superior + cartão + acento)
            let mock = make_custom_box(
                mtm,
                rect(SPACE_3, SPACE_3, mock_w, mock_h),
                &theme::swatch_color(pal.bg),
                mock_r,
            );
            mock.setBorderWidth(mock_bw);
            mock.setBorderColor(&mock_border);

            let mock_inner = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, mock_w, mock_h));
            let mini_sb_w = (mock_w * 0.30).clamp(52.0, 88.0).floor();
            let mini_sb = make_custom_box(
                mtm,
                rect(0.0, 0.0, mini_sb_w, mock_h),
                &theme::swatch_color(pal.sidebar),
                0.0,
            );
            mock_inner.addSubview(&mini_sb);
            let mini_sb_div =
                make_custom_box(mtm, rect(mini_sb_w, 0.0, 1.0, mock_h), &mock_border, 0.0);
            mock_inner.addSubview(&mini_sb_div);

            // Dois itens na mini barra lateral (1º selecionado com acento, 2º neutro)
            let sb_item_w = (mini_sb_w - 12.0).max(20.0);
            let sb_item1 = make_custom_box(
                mtm,
                rect(6.0, 8.0, sb_item_w, 12.0),
                &theme::swatch_color(pal.raised),
                if cand_arcade { 1.5 } else { 3.0 },
            );
            sb_item1.setBorderWidth(1.0);
            sb_item1.setBorderColor(&theme::swatch_color(pal.accent));
            mock_inner.addSubview(&sb_item1);

            let sb_dot1 = make_custom_box(
                mtm,
                rect(9.0, 11.0, 6.0, 6.0),
                &theme::swatch_color(pal.accent),
                if cand_arcade { 1.0 } else { 3.0 },
            );
            mock_inner.addSubview(&sb_dot1);

            let sb_item2 = make_custom_box(
                mtm,
                rect(6.0, 24.0, sb_item_w * 0.82, 8.0),
                &theme::swatch_color_alpha((pal.text_secondary, 0.28)),
                if cand_arcade { 1.0 } else { 2.5 },
            );
            mock_inner.addSubview(&sb_item2);

            let sb_item3 = make_custom_box(
                mtm,
                rect(6.0, 36.0, sb_item_w * 0.65, 8.0),
                &theme::swatch_color_alpha((pal.text_secondary, 0.18)),
                if cand_arcade { 1.0 } else { 2.5 },
            );
            mock_inner.addSubview(&sb_item3);

            // Mini barra superior na área principal
            let main_x = mini_sb_w + 1.0;
            let main_w = (mock_w - main_x).max(40.0);
            let mini_top = make_custom_box(
                mtm,
                rect(main_x, 0.0, main_w, 13.0),
                &theme::swatch_color(pal.surface),
                0.0,
            );
            mock_inner.addSubview(&mini_top);
            let mini_top_div =
                make_custom_box(mtm, rect(main_x, 13.0, main_w, 1.0), &mock_border, 0.0);
            mock_inner.addSubview(&mini_top_div);
            let mini_title_bar = make_custom_box(
                mtm,
                rect(main_x + 7.0, 4.5, (main_w * 0.34).max(24.0), 4.0),
                &theme::swatch_color_alpha((pal.text_primary, 0.55)),
                if cand_arcade { 1.0 } else { 2.0 },
            );
            mock_inner.addSubview(&mini_title_bar);
            let mini_pill = make_custom_box(
                mtm,
                rect(mock_w - 28.0, 3.5, 22.0, 6.0),
                &theme::swatch_color(pal.accent),
                if cand_arcade { 1.0 } else { 3.0 },
            );
            mock_inner.addSubview(&mini_pill);

            // Mini card interno no canvas
            let mini_card = make_custom_box(
                mtm,
                rect(main_x + 7.0, 20.0, (main_w - 14.0).max(24.0), 27.0),
                &theme::swatch_color(pal.surface),
                if cand_arcade { 1.5 } else { 4.0 },
            );
            mini_card.setBorderWidth(1.0);
            mini_card.setBorderColor(&mock_border);
            mock_inner.addSubview(&mini_card);
            let mini_line1 = make_custom_box(
                mtm,
                rect(main_x + 13.0, 26.0, (main_w * 0.45).max(24.0), 4.5),
                &theme::swatch_color_alpha((pal.text_primary, 0.65)),
                if cand_arcade { 1.0 } else { 2.0 },
            );
            mock_inner.addSubview(&mini_line1);
            let mini_line2 = make_custom_box(
                mtm,
                rect(main_x + 13.0, 34.0, (main_w * 0.30).max(18.0), 3.5),
                &theme::swatch_color_alpha((pal.text_secondary, 0.45)),
                if cand_arcade { 1.0 } else { 1.5 },
            );
            mock_inner.addSubview(&mini_line2);
            let mini_cta = make_custom_box(
                mtm,
                rect(mock_w - 34.0, 32.0, 21.0, 8.0),
                &theme::swatch_color(pal.accent),
                if cand_arcade { 1.0 } else { 3.0 },
            );
            mock_inner.addSubview(&mini_cta);

            mock.addSubview(&mock_inner);
            tile_inner.addSubview(&mock);

            let meta_y = SPACE_3 + mock_h + SPACE_2;
            let ref_lbl = make_label_with(
                mtm,
                candidate.reference_tag(),
                rect(
                    SPACE_3 + mock_w * 0.52,
                    meta_y,
                    (mock_w * 0.48).max(40.0),
                    SPACE_4,
                ),
                &font(TEXT_XS, Weight::Medium),
                &theme::TEXT_SECONDARY.color(),
            );
            ref_lbl.setAlignment(NSTextAlignment::Right);
            tile_inner.addSubview(&ref_lbl);

            tile_inner.addSubview(&make_label_with(
                mtm,
                candidate.title(),
                rect(SPACE_3, meta_y, (mock_w * 0.56).max(60.0), SPACE_4),
                &Type::Label.font(),
                &theme::TEXT_PRIMARY.color(),
            ));

            tile_inner.addSubview(&make_wrapping_label_with(
                mtm,
                candidate.subtitle(),
                rect(SPACE_3, meta_y + SPACE_4 + 3.0, mock_w, 28.0),
                &Type::Caption.font(),
                &theme::TEXT_SECONDARY.color(),
            ));

            let btn = self.make_button(
                mtm,
                if is_active {
                    "Tema ativo"
                } else {
                    "Aplicar tema"
                },
                rect(
                    SPACE_3,
                    tile_h - CONTROL_HEIGHT - SPACE_2,
                    mock_w,
                    CONTROL_HEIGHT,
                ),
                if is_active {
                    ButtonStyle::Primary
                } else {
                    ButtonStyle::Bordered
                },
                sel!(selectDesignThemeFromSettings:),
                idx as isize,
            );
            tile_inner.addSubview(&btn);

            tile.addSubview(&tile_inner);
            theme_content.addSubview(&tile);
        }

        theme_card.addSubview(&theme_content);
        doc.addSubview(&theme_card);
        y += theme_card_h + SPACE_3;

        // 1. Recuperação automática
        let rec_card_h = 222.0;
        let rec_card = make_custom_box(
            mtm,
            rect(card_x, y, card_w, rec_card_h),
            &theme::SURFACE.color(),
            RADIUS_XL,
        );
        theme::style_card(&rec_card, RADIUS_XL);
        let rec_content = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, card_w, rec_card_h));
        let mut ry = SPACE_4;
        rec_content.addSubview(&make_label_with(
            mtm,
            "Recuperação automática",
            rect(SPACE_4, ry, inner_w, Type::Section.line_height()),
            &Type::Section.font(),
            &theme::TEXT_PRIMARY.color(),
        ));
        ry += Type::Section.line_height() + SPACE_2;

        let auto_reopen = make_checkbox(
            mtm,
            "Reabrir sessões automaticamente em congelamento ou queda prolongada",
            rect(SPACE_4, ry, inner_w, 22.0),
            settings.auto_reopen_enabled,
            self,
            sel!(toggleAutoReopenSetting:),
        );
        rec_content.addSubview(&auto_reopen);
        ry += 28.0;

        let freeze_lbl = make_label_with(
            mtm,
            &format!(
                "Detecção de congelamento ({MIN_FREEZE_TIMEOUT_SECS}–{MAX_FREEZE_TIMEOUT_SECS} s):"
            ),
            rect(SPACE_4, ry + 5.0, 260.0, SPACE_4),
            &Type::Body.font(),
            &theme::TEXT_SECONDARY.color(),
        );
        rec_content.addSubview(&freeze_lbl);
        let freeze_field = NSTextField::initWithFrame(
            NSTextField::alloc(mtm),
            rect(SPACE_4 + 268.0, ry, 74.0, CONTROL_HEIGHT),
        );
        theme::style_text_field(&freeze_field);
        freeze_field.setStringValue(&NSString::from_str(
            &settings.freeze_timeout_secs.to_string(),
        ));
        rec_content.addSubview(&freeze_field);
        *ctrl.freeze_timeout_field.borrow_mut() = Some(freeze_field);
        ry += CONTROL_HEIGHT + SPACE_2;

        let disc_lbl = make_label_with(
            mtm,
            &format!(
                "Reabrir após queda prolongada ({MIN_DISCONNECT_REOPEN_SECS}–{MAX_DISCONNECT_REOPEN_SECS} s):"
            ),
            rect(SPACE_4, ry + 5.0, 260.0, SPACE_4),
            &Type::Body.font(),
            &theme::TEXT_SECONDARY.color(),
        );
        rec_content.addSubview(&disc_lbl);
        let disc_field = NSTextField::initWithFrame(
            NSTextField::alloc(mtm),
            rect(SPACE_4 + 268.0, ry, 74.0, CONTROL_HEIGHT),
        );
        theme::style_text_field(&disc_field);
        disc_field.setStringValue(&NSString::from_str(
            &settings.disconnect_reopen_secs.to_string(),
        ));
        rec_content.addSubview(&disc_field);
        *ctrl.disconnect_reopen_field.borrow_mut() = Some(disc_field);
        ry += CONTROL_HEIGHT + SPACE_2;

        let save_timeouts_btn = self.make_button(
            mtm,
            "Salvar tempos",
            rect(SPACE_4, ry, 124.0, CONTROL_HEIGHT),
            ButtonStyle::Bordered,
            sel!(saveRecoveryTimeoutsSetting:),
            -1,
        );
        rec_content.addSubview(&save_timeouts_btn);
        ry += CONTROL_HEIGHT + SPACE_2;

        rec_content.addSubview(&make_label_with(
            mtm,
            "O heartbeat verifica abas ativas a cada 15 s; páginas congeladas são recarregadas automaticamente.",
            rect(SPACE_4, ry, inner_w, SPACE_4),
            &Type::Caption.font(),
            &theme::TEXT_SECONDARY.color(),
        ));

        rec_card.addSubview(&rec_content);
        doc.addSubview(&rec_card);
        y += rec_card_h + SPACE_3;

        // 2. Inicialização, Memória (RAM) e Votação
        let start_card_h = 228.0;
        let start_card = make_custom_box(
            mtm,
            rect(card_x, y, card_w, start_card_h),
            &theme::SURFACE.color(),
            RADIUS_XL,
        );
        theme::style_card(&start_card, RADIUS_XL);
        let start_content = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, card_w, start_card_h));
        let mut sy = SPACE_4;
        start_content.addSubview(&make_label_with(
            mtm,
            "Inicialização, Memória (RAM) e Votação",
            rect(SPACE_4, sy, inner_w, Type::Section.line_height()),
            &Type::Section.font(),
            &theme::TEXT_PRIMARY.color(),
        ));
        sy += Type::Section.line_height() + SPACE_2;
        start_content.addSubview(&make_checkbox(
            mtm,
            "Abrir contas ativas automaticamente ao iniciar o Idle Hub",
            rect(SPACE_4, sy, inner_w, 22.0),
            settings.open_accounts_on_startup,
            self,
            sel!(toggleOpenAccountsOnStartupSetting:),
        ));
        sy += 26.0;
        start_content.addSubview(&make_checkbox(
            mtm,
            "Lembrar de votar no TopIdle: barra lateral, topo da janela e notificação",
            rect(SPACE_4, sy, inner_w, 22.0),
            settings.vote_reminder_enabled,
            self,
            sel!(toggleVoteReminderSetting:),
        ));
        sy += 30.0;

        // Limite de alerta de RAM (512 / 750 / 1024 / 1536 MiB)
        start_content.addSubview(&make_label_with(
            mtm,
            "Alerta de RAM alta:",
            rect(SPACE_4, sy + 5.0, 148.0, SPACE_4),
            &Type::Body.font(),
            &theme::TEXT_SECONDARY.color(),
        ));
        let mut rx = SPACE_4 + 154.0;
        for (mb, label) in [
            (512isize, "512 MiB"),
            (750, "750 MiB"),
            (1024, "1 GiB"),
            (1536, "1,5 GiB"),
        ] {
            let active = i64::from(settings.ram_alert_threshold_mb) == mb as i64;
            let btn = self.make_button(
                mtm,
                label,
                rect(rx, sy, 74.0, CONTROL_HEIGHT),
                if active {
                    ButtonStyle::Primary
                } else {
                    ButtonStyle::Bordered
                },
                sel!(selectRamThresholdFromSettings:),
                mb,
            );
            start_content.addSubview(&btn);
            rx += 74.0 + SPACE_1;
        }
        sy += CONTROL_HEIGHT + SPACE_2;

        // Auto-otimização preventiva de RAM (Desligada / 4h / 6h / 12h) + botão Otimizar agora
        start_content.addSubview(&make_label_with(
            mtm,
            "Auto-otimizar RAM:",
            rect(SPACE_4, sy + 5.0, 148.0, SPACE_4),
            &Type::Body.font(),
            &theme::TEXT_SECONDARY.color(),
        ));
        let mut ax = SPACE_4 + 154.0;
        for (hours, label) in [(0isize, "Desligada"), (4, "4h"), (6, "6h"), (12, "12h")] {
            let active = usize::from(settings.auto_optimize_ram_hours) == hours as usize;
            let bw = if hours == 0 { 82.0 } else { 48.0 };
            let btn = self.make_button(
                mtm,
                label,
                rect(ax, sy, bw, CONTROL_HEIGHT),
                if active {
                    ButtonStyle::Primary
                } else {
                    ButtonStyle::Bordered
                },
                sel!(selectAutoOptimizeHoursFromSettings:),
                hours,
            );
            start_content.addSubview(&btn);
            ax += bw + SPACE_1;
        }
        sy += CONTROL_HEIGHT + SPACE_2;

        let opt_now_btn = self.make_button(
            mtm,
            "Otimizar RAM agora",
            rect(SPACE_4, sy, 168.0, CONTROL_HEIGHT),
            ButtonStyle::Bordered,
            sel!(optimizeMemoryNow:),
            -1,
        );
        opt_now_btn.set_symbol("bolt.fill", "Otimizar RAM agora", 11.0, unsafe {
            objc2_app_kit::NSFontWeightSemibold
        });
        opt_now_btn.set_icon_color(theme::ACCENT_TEXT);
        start_content.addSubview(&opt_now_btn);
        start_card.addSubview(&start_content);
        doc.addSubview(&start_card);
        y += start_card_h + SPACE_3;

        // 3. Áudio e Notificações
        let audio_card_h = 160.0;
        let audio_card = make_custom_box(
            mtm,
            rect(card_x, y, card_w, audio_card_h),
            &theme::SURFACE.color(),
            RADIUS_XL,
        );
        theme::style_card(&audio_card, RADIUS_XL);
        let audio_content = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, card_w, audio_card_h));
        let mut ay = SPACE_4;
        audio_content.addSubview(&make_label_with(
            mtm,
            "Áudio e Notificações",
            rect(SPACE_4, ay, inner_w, Type::Section.line_height()),
            &Type::Section.font(),
            &theme::TEXT_PRIMARY.color(),
        ));
        ay += Type::Section.line_height() + SPACE_2;

        audio_content.addSubview(&make_label_with(
            mtm,
            "Modo de áudio global:",
            rect(SPACE_4, ay + 5.0, 154.0, SPACE_4),
            &Type::Body.font(),
            &theme::TEXT_SECONDARY.color(),
        ));
        let modes = [
            (0isize, AudioMuteMode::Normal, "Som ativo"),
            (1isize, AudioMuteMode::MuteGame, "Mute jogo"),
            (2isize, AudioMuteMode::MuteAll, "Mute tudo"),
        ];
        let mut mx = SPACE_4 + 160.0;
        let mode_gap = SPACE_2;
        let mode_btn_w = ((inner_w - 160.0 - 2.0 * mode_gap) / 3.0).clamp(84.0, 128.0);
        for (tag, mode, label) in modes {
            let active = settings.audio_mute_mode == mode;
            let btn = self.make_button(
                mtm,
                label,
                rect(mx, ay, mode_btn_w, CONTROL_HEIGHT),
                if active {
                    ButtonStyle::Primary
                } else {
                    ButtonStyle::Bordered
                },
                sel!(selectAudioMuteModeFromSettings:),
                tag,
            );
            btn.setToolTip(Some(&NSString::from_str(mode.display_label())));
            audio_content.addSubview(&btn);
            mx += mode_btn_w + mode_gap;
        }
        ay += CONTROL_HEIGHT + SPACE_3;

        audio_content.addSubview(&make_checkbox(
            mtm,
            "Notificações e alertas do Idle Hub ativados",
            rect(SPACE_4, ay, inner_w, 22.0),
            settings.alerts_enabled,
            self,
            sel!(toggleAlertsEnabledSetting:),
        ));
        ay += 26.0;
        audio_content.addSubview(&make_checkbox(
            mtm,
            "Reproduzir som nos alertas (Glass para Shiny, Ping para Radar, Pop padrão)",
            rect(SPACE_4, ay, inner_w, 22.0),
            settings.alert_sound_enabled,
            self,
            sel!(toggleAlertSoundEnabledSetting:),
        ));
        audio_card.addSubview(&audio_content);
        doc.addSubview(&audio_card);
        y += audio_card_h + SPACE_3;

        // 4. Sessões ("Sair da conta")
        let mut logout_ids: Vec<Uuid> = Vec::new();
        let account_rows: Vec<(String, crate::model::AccountProfile)> = groups
            .iter()
            .flat_map(|g| {
                g.accounts
                    .iter()
                    .map(move |acc| (g.group.name.clone(), acc.clone()))
            })
            .collect();
        let rows_h = if account_rows.is_empty() {
            28.0
        } else {
            account_rows.len() as f64 * 36.0
        };
        let sess_card_h =
            SPACE_4 + Type::Section.line_height() + SPACE_1 + SPACE_4 + SPACE_2 + rows_h + SPACE_4;
        let sess_card = make_custom_box(
            mtm,
            rect(card_x, y, card_w, sess_card_h),
            &theme::SURFACE.color(),
            RADIUS_XL,
        );
        theme::style_card(&sess_card, RADIUS_XL);
        let sess_content = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, card_w, sess_card_h));
        let mut sy = SPACE_4;
        sess_content.addSubview(&make_label_with(
            mtm,
            "Sessões e Dados de Login",
            rect(SPACE_4, sy, inner_w, Type::Section.line_height()),
            &Type::Section.font(),
            &theme::TEXT_PRIMARY.color(),
        ));
        sy += Type::Section.line_height() + SPACE_1;
        sess_content.addSubview(&make_label_with(
            mtm,
            "“Sair da conta” limpa cookies, armazenamento local e cache do perfil sem remover a conta nem o histórico.",
            rect(SPACE_4, sy, inner_w, SPACE_4),
            &Type::Caption.font(),
            &theme::TEXT_SECONDARY.color(),
        ));
        sy += SPACE_4 + SPACE_2;

        if account_rows.is_empty() {
            sess_content.addSubview(&make_label_with(
                mtm,
                "Nenhuma conta salva ainda.",
                rect(SPACE_4, sy, inner_w, SPACE_4),
                &Type::Body.font(),
                &theme::TEXT_SECONDARY.color(),
            ));
        } else {
            for (game_name, acc) in &account_rows {
                let tag_idx = logout_ids.len() as isize;
                logout_ids.push(acc.id);
                let muted_suffix = if acc.is_muted { " · Silenciada" } else { "" };
                let row_text = format!(
                    "{} — {} · Zoom {}%{muted_suffix}",
                    acc.account_name, game_name, acc.zoom_percent
                );
                let btn_w = 114.0;
                sess_content.addSubview(&make_label_with(
                    mtm,
                    &row_text,
                    rect(
                        SPACE_4,
                        sy + 6.0,
                        (inner_w - btn_w - SPACE_2).max(120.0),
                        SPACE_4,
                    ),
                    &Type::Body.font(),
                    &theme::TEXT_PRIMARY.color(),
                ));
                let logout_btn = self.make_button(
                    mtm,
                    "Sair da conta",
                    rect(card_w - SPACE_4 - btn_w, sy, btn_w, CONTROL_HEIGHT),
                    ButtonStyle::Bordered,
                    sel!(clearAccountLoginFromSettings:),
                    tag_idx,
                );
                sess_content.addSubview(&logout_btn);
                sy += 36.0;
            }
        }
        *self.ivars().settings_logout_account_ids.borrow_mut() = logout_ids;
        sess_card.addSubview(&sess_content);
        doc.addSubview(&sess_card);
        y += sess_card_h + SPACE_3;

        // 5. Atualizações
        let has_local_build = update_state.local_build.is_some();
        let upd_card_h = if has_local_build { 146.0 } else { 122.0 };
        let upd_card = make_custom_box(
            mtm,
            rect(card_x, y, card_w, upd_card_h),
            &theme::SURFACE.color(),
            RADIUS_XL,
        );
        theme::style_card(&upd_card, RADIUS_XL);
        let upd_content = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, card_w, upd_card_h));
        let mut uy = SPACE_4;
        upd_content.addSubview(&make_label_with(
            mtm,
            "Atualizações",
            rect(SPACE_4, uy, inner_w, Type::Section.line_height()),
            &Type::Section.font(),
            &theme::TEXT_PRIMARY.color(),
        ));
        uy += Type::Section.line_height() + SPACE_2;

        let upd_status = if update_state.checking {
            "Verificando se há uma nova versão no GitHub Releases…".to_string()
        } else if let Some(ref info) = update_state.available {
            format!(
                "Versão instalada: v{CURRENT_APP_VERSION} · Nova versão v{} disponível!",
                info.version
            )
        } else if let Some(ref err) = update_state.last_error {
            format!("Versão instalada: v{CURRENT_APP_VERSION} · {err}")
        } else if let Some(ref msg) = update_state.status_message {
            format!("Versão instalada: v{CURRENT_APP_VERSION} · {msg}")
        } else {
            format!("Versão instalada: v{CURRENT_APP_VERSION} · Verificação automática ativa.")
        };
        upd_content.addSubview(&make_label_with(
            mtm,
            &upd_status,
            rect(SPACE_4, uy, inner_w, SPACE_4),
            &Type::Body.font(),
            &theme::TEXT_SECONDARY.color(),
        ));
        uy += SPACE_4 + SPACE_2;

        if let Some(ref local) = update_state.local_build {
            let short_sha = &local.binary_sha256[..local.binary_sha256.len().min(10)];
            upd_content.addSubview(&make_label_with(
                mtm,
                &format!(
                    "Build local mais novo pronto ({short_sha}…) em {}",
                    local.app_bundle_path.display()
                ),
                rect(SPACE_4, uy, inner_w, SPACE_4),
                &Type::Caption.font(),
                &theme::ACCENT_TEXT.color(),
            ));
            uy += SPACE_4 + SPACE_2;
        } else {
            uy += SPACE_1;
        }

        let check_btn = self.make_button(
            mtm,
            if update_state.checking {
                "Verificando…"
            } else {
                "Verificar agora"
            },
            rect(SPACE_4, uy, 132.0, CONTROL_HEIGHT),
            ButtonStyle::Bordered,
            sel!(checkUpdatesNow:),
            -1,
        );
        check_btn.setEnabled(!update_state.checking);
        upd_content.addSubview(&check_btn);

        let mut next_btn_x = SPACE_4 + 144.0;
        if update_state.available.is_some() {
            let open_upd_btn = self.make_button(
                mtm,
                "Ver nova versão",
                rect(next_btn_x, uy, 140.0, CONTROL_HEIGHT),
                ButtonStyle::Primary,
                sel!(openUpdateDialog:),
                -1,
            );
            upd_content.addSubview(&open_upd_btn);
            next_btn_x += 152.0;
        }
        if has_local_build {
            let local_upd_btn = self.make_button(
                mtm,
                "Atualizar build local",
                rect(next_btn_x, uy, 168.0, CONTROL_HEIGHT),
                ButtonStyle::Primary,
                sel!(installLocalBuildNow:),
                -1,
            );
            upd_content.addSubview(&local_upd_btn);
        }
        upd_card.addSubview(&upd_content);
        doc.addSubview(&upd_card);
        y += upd_card_h + SPACE_3;

        // 6. Módulos de Jogo (hook pronto para Fases 2, 3 e 4)
        let module_entries = self.game_module_settings_entries();
        let mod_rows_h = module_entries.len() as f64 * 88.0;
        let mod_card_h = SPACE_4 + Type::Section.line_height() + SPACE_2 + mod_rows_h + SPACE_3;
        let mod_card = make_custom_box(
            mtm,
            rect(card_x, y, card_w, mod_card_h),
            &theme::SURFACE.color(),
            RADIUS_XL,
        );
        theme::style_card(&mod_card, RADIUS_XL);
        let mod_content = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, card_w, mod_card_h));
        let mut my = SPACE_4;
        mod_content.addSubview(&make_label_with(
            mtm,
            "Módulos de Jogo",
            rect(SPACE_4, my, inner_w, Type::Section.line_height()),
            &Type::Section.font(),
            &theme::TEXT_PRIMARY.color(),
        ));
        my += Type::Section.line_height() + SPACE_2;

        for entry in &module_entries {
            let status_w = 190.0;
            mod_content.addSubview(&make_label_with(
                mtm,
                &entry.title,
                rect(
                    SPACE_4,
                    my,
                    (inner_w - status_w - SPACE_2).max(140.0),
                    SPACE_4,
                ),
                &Type::Label.font(),
                &theme::TEXT_PRIMARY.color(),
            ));
            let st_lbl = make_label_with(
                mtm,
                &entry.status,
                rect(card_w - SPACE_4 - status_w, my, status_w, SPACE_4),
                &font_tabular(TEXT_XS, Weight::Medium),
                &theme::ACCENT_TEXT.color(),
            );
            st_lbl.setAlignment(NSTextAlignment::Right);
            mod_content.addSubview(&st_lbl);
            my += SPACE_4 + 2.0;

            mod_content.addSubview(&make_wrapping_label_with(
                mtm,
                &entry.description,
                rect(SPACE_4, my, inner_w, 60.0),
                &Type::Caption.font(),
                &theme::TEXT_SECONDARY.color(),
            ));
            my += 70.0;
        }
        mod_card.addSubview(&mod_content);
        doc.addSubview(&mod_card);
        y += mod_card_h + SPACE_6;

        doc.setFrame(rect(
            0.0,
            0.0,
            view_w,
            y.max(ctrl.scroll_view.bounds().size.height),
        ));
        ctrl.scroll_view.setDocumentView(Some(&doc));
    }

    pub(super) fn save_recovery_timeouts_from_settings(&self) {
        let Some(ctrl) = self.ivars().settings_controls.get() else {
            return;
        };
        let freeze_raw = ctrl
            .freeze_timeout_field
            .borrow()
            .as_ref()
            .map(|f| f.stringValue().to_string())
            .unwrap_or_default();
        let disc_raw = ctrl
            .disconnect_reopen_field
            .borrow()
            .as_ref()
            .map(|f| f.stringValue().to_string())
            .unwrap_or_default();

        let Ok(freeze_val) = freeze_raw.trim().parse::<u64>() else {
            *ctrl.feedback_text.borrow_mut() = Some((
                "Informe um número inteiro válido de segundos para congelamento.".to_string(),
                true,
            ));
            self.rebuild_settings_panel();
            return;
        };
        let Ok(disc_val) = disc_raw.trim().parse::<u64>() else {
            *ctrl.feedback_text.borrow_mut() = Some((
                "Informe um número inteiro válido de segundos para queda prolongada.".to_string(),
                true,
            ));
            self.rebuild_settings_panel();
            return;
        };

        let freeze_clamped = clamp_freeze_timeout_secs(freeze_val);
        let disc_clamped = clamp_disconnect_reopen_secs(disc_val);
        self.mutate_settings(|s| {
            s.freeze_timeout_secs = freeze_clamped;
            s.disconnect_reopen_secs = disc_clamped;
        });
        *ctrl.feedback_text.borrow_mut() = Some((
            format!(
                "Tempos salvos: congelamento em {freeze_clamped}s e queda prolongada em {disc_clamped}s."
            ),
            false,
        ));
        self.rebuild_settings_panel();
    }

    // -----------------------------------------------------------------------
    // Janela/Sheet nativo de Nova Versão

    pub(super) fn open_update_sheet(&self) {
        let mtm = MainThreadMarker::from(self);
        let sheet = self.ivars().update_sheet.get_or_init(|| {
            let rect_win = NSRect::new(
                NSPoint::new(260.0, 220.0),
                NSSize::new(UPDATE_WINDOW_WIDTH, UPDATE_WINDOW_HEIGHT),
            );
            let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable;
            let window = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    NSWindow::alloc(mtm),
                    rect_win,
                    style,
                    NSBackingStoreType::Buffered,
                    false,
                )
            };
            unsafe {
                window.setReleasedWhenClosed(false);
            }
            window.setTitle(ns_string!("Atualização do Idle Hub"));
            window.setBackgroundColor(Some(&theme::BACKGROUND.color()));

            let root = window.contentView().expect("Update window sem contentView");
            let w = UPDATE_WINDOW_WIDTH;
            let h = UPDATE_WINDOW_HEIGHT;
            let pad = SPACE_4;

            let title_label = make_label_with(
                mtm,
                "Nova versão disponível",
                NSRect::new(
                    NSPoint::new(pad, h - 42.0),
                    NSSize::new(w - 2.0 * pad, 24.0),
                ),
                &Type::Title.font(),
                &theme::TEXT_PRIMARY.color(),
            );
            root.addSubview(&title_label);

            let subtitle_label = make_label_with(
                mtm,
                &format!("Versão atual: v{CURRENT_APP_VERSION}"),
                NSRect::new(
                    NSPoint::new(pad, h - 64.0),
                    NSSize::new(w - 2.0 * pad, 18.0),
                ),
                &Type::Body.font(),
                &theme::TEXT_SECONDARY.color(),
            );
            root.addSubview(&subtitle_label);

            let notes_scroll = NSScrollView::initWithFrame(
                NSScrollView::alloc(mtm),
                NSRect::new(
                    NSPoint::new(pad, 108.0),
                    NSSize::new(w - 2.0 * pad, h - 184.0),
                ),
            );
            notes_scroll.setHasVerticalScroller(true);
            notes_scroll.setAutohidesScrollers(true);
            notes_scroll.setDrawsBackground(true);
            notes_scroll.setBackgroundColor(&theme::SURFACE.color());
            root.addSubview(&notes_scroll);

            let status_box = make_custom_box(
                mtm,
                NSRect::new(NSPoint::new(pad, 56.0), NSSize::new(w - 2.0 * pad, 40.0)),
                &theme::SURFACE.color(),
                RADIUS_LG,
            );
            let status_label = make_wrapping_label_with(
                mtm,
                "",
                NSRect::new(
                    NSPoint::new(SPACE_3, 6.0),
                    NSSize::new(w - 2.0 * pad - 2.0 * SPACE_3, 28.0),
                ),
                &Type::Caption.font(),
                &theme::TEXT_PRIMARY.color(),
            );
            status_box.addSubview(&status_label);
            status_box.setHidden(true);
            root.addSubview(&status_box);

            let download_button = self.make_button(
                mtm,
                "Baixar e abrir .dmg",
                NSRect::new(
                    NSPoint::new(w - pad - 156.0, SPACE_4),
                    NSSize::new(156.0, CONTROL_HEIGHT),
                ),
                ButtonStyle::Primary,
                sel!(startUpdateDownload:),
                -1,
            );
            root.addSubview(&download_button);

            let dismiss_button = self.make_button(
                mtm,
                "Ignorar esta versão",
                NSRect::new(
                    NSPoint::new(pad, SPACE_4),
                    NSSize::new(146.0, CONTROL_HEIGHT),
                ),
                ButtonStyle::Bordered,
                sel!(dismissAvailableUpdate:),
                -1,
            );
            root.addSubview(&dismiss_button);

            let close_button = self.make_button(
                mtm,
                "Fechar",
                NSRect::new(
                    NSPoint::new(w - pad - 156.0 - SPACE_2 - 84.0, SPACE_4),
                    NSSize::new(84.0, CONTROL_HEIGHT),
                ),
                ButtonStyle::Bordered,
                sel!(closeUpdateDialog:),
                -1,
            );
            root.addSubview(&close_button);

            UpdateSheetControls {
                window,
                title_label,
                subtitle_label,
                notes_scroll,
                status_box,
                status_label,
                download_button,
                dismiss_button,
            }
        });

        self.sync_update_sheet();
        if self.no_activate_for_testing() {
            sheet.window.orderFront(None);
        } else {
            sheet.window.makeKeyAndOrderFront(None);
        }
    }

    pub(super) fn sync_update_sheet(&self) {
        let Some(sheet) = self.ivars().update_sheet.get() else {
            return;
        };
        let mtm = MainThreadMarker::from(self);
        let st = self.ivars().update_state.borrow().clone();

        if let Some(ref info) = st.available {
            sheet
                .title_label
                .setStringValue(&NSString::from_str(&format!(
                    "Nova versão v{} disponível",
                    info.version
                )));
            sheet
                .subtitle_label
                .setStringValue(&NSString::from_str(&format!(
                    "Instalada: v{CURRENT_APP_VERSION} · Tag: {}",
                    info.tag_name
                )));

            let notes_text = if info.release_notes.is_empty() {
                "Nenhuma nota de lançamento informada neste release.".to_string()
            } else {
                info.release_notes.clone()
            };
            let w = sheet.notes_scroll.bounds().size.width.max(360.0) - 24.0;
            let notes_label = make_wrapping_label_with(
                mtm,
                &notes_text,
                rect(SPACE_3, SPACE_3, w, 400.0),
                &font(TEXT_BASE, Weight::Regular),
                &theme::TEXT_PRIMARY.color(),
            );
            let fit_h = notes_label.fittingSize().height.ceil().max(180.0);
            let doc = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, w + 24.0, fit_h + 24.0));
            notes_label.setFrame(rect(SPACE_3, SPACE_3, w, fit_h + 8.0));
            doc.addSubview(&notes_label);
            sheet.notes_scroll.setDocumentView(Some(&doc));

            let has_dmg = info.dmg_asset.is_some() && info.sha256_asset.is_some();
            sheet
                .download_button
                .setTitle(&NSString::from_str(if st.downloading {
                    "Baixando…"
                } else if has_dmg {
                    "Instalar e reiniciar"
                } else {
                    "Abrir no GitHub"
                }));
            sheet.download_button.setEnabled(!st.downloading);
            sheet.dismiss_button.setHidden(false);
            sheet.dismiss_button.setEnabled(!st.downloading);
        } else if let Some(ref local) = st.local_build {
            let short_sha = &local.binary_sha256[..local.binary_sha256.len().min(12)];
            sheet
                .title_label
                .setStringValue(ns_string!("Novo build local disponível"));
            sheet
                .subtitle_label
                .setStringValue(&NSString::from_str(&format!(
                    "Instalada: v{CURRENT_APP_VERSION} · SHA-256: {short_sha}…"
                )));
            let notes_text = format!(
                "Um build compilado mais recente foi detectado automaticamente em:\n{}\n\n\
                 Clique em “Instalar e reiniciar” para substituir o Idle Hub.app atual sem precisar abrir o .dmg.\n\
                 Todas as suas contas, logins, sessões e dados da Central pokeAFK permanecem intactos.",
                local.app_bundle_path.display()
            );
            let w = sheet.notes_scroll.bounds().size.width.max(360.0) - 24.0;
            let notes_label = make_wrapping_label_with(
                mtm,
                &notes_text,
                rect(SPACE_3, SPACE_3, w, 400.0),
                &font(TEXT_BASE, Weight::Regular),
                &theme::TEXT_PRIMARY.color(),
            );
            let fit_h = notes_label.fittingSize().height.ceil().max(180.0);
            let doc = FlippedView::new_with_frame(mtm, rect(0.0, 0.0, w + 24.0, fit_h + 24.0));
            notes_label.setFrame(rect(SPACE_3, SPACE_3, w, fit_h + 8.0));
            doc.addSubview(&notes_label);
            sheet.notes_scroll.setDocumentView(Some(&doc));

            sheet
                .download_button
                .setTitle(ns_string!("Instalar e reiniciar"));
            sheet.download_button.setEnabled(true);
            sheet.dismiss_button.setHidden(true);
        }

        if st.downloading {
            let pct = match st.total_bytes {
                Some(total) if total > 0 => {
                    let mb_done = st.downloaded_bytes as f64 / (1024.0 * 1024.0);
                    let mb_total = total as f64 / (1024.0 * 1024.0);
                    format!("Baixando e verificando SHA-256… ({mb_done:.1} / {mb_total:.1} MB)")
                }
                _ => "Baixando e verificando SHA-256 em ~/Library/Caches/IdleHub/updates/…"
                    .to_string(),
            };
            theme::style_notice(&sheet.status_box, &sheet.status_label, Tone::Info);
            sheet.status_label.setStringValue(&NSString::from_str(&pct));
            sheet.status_box.setHidden(false);
        } else if let Some(ref err) = st.last_error {
            theme::style_notice(&sheet.status_box, &sheet.status_label, Tone::Danger);
            sheet.status_label.setStringValue(&NSString::from_str(err));
            sheet.status_box.setHidden(false);
        } else if let Some(ref msg) = st.status_message {
            theme::style_notice(&sheet.status_box, &sheet.status_label, Tone::Success);
            sheet.status_label.setStringValue(&NSString::from_str(msg));
            sheet.status_box.setHidden(false);
        } else {
            sheet.status_box.setHidden(true);
        }
    }

    pub(super) fn close_update_sheet(&self) {
        if let Some(sheet) = self.ivars().update_sheet.get() {
            sheet.window.orderOut(None);
        }
    }
}
