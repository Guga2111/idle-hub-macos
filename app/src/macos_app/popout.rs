//! Janelas pop-out por conta (`⧉`): destaca a `WKWebView` existente de uma conta
//! para uma `NSWindow` secundária sem recarregar a sessão, e devolve à grade/foco
//! ao fechar a janela ou clicar em "Devolver à grade".

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSBackingStoreType, NSBox, NSFontWeightRegular, NSFontWeightSemibold,
    NSImageView, NSLineBreakMode, NSTextAlignment, NSTextField, NSView, NSWindow, NSWindowDelegate,
    NSWindowStyleMask,
};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect,
    NSSize, NSString,
};
use uuid::Uuid;

use super::grid;
use super::theme::{
    self, font, font_tabular, ButtonStyle, Weight, BORDER_WIDTH, CONTROL_HEIGHT, ICON_MD, ICON_SM,
    SPACE_1, SPACE_2, SPACE_3, TEXT_SM, TEXT_XS,
};
use super::{make_custom_box, make_label_with, AppDelegate, GameKeyAbsorbingView, HubWindow};
use crate::config::WindowState;

const POPOUT_BAR_HEIGHT: f64 = 38.0;
const POPOUT_DEFAULT_WIDTH: f64 = 960.0;
const POPOUT_DEFAULT_HEIGHT: f64 = 680.0;
const POPOUT_MIN_WIDTH: f64 = 420.0;
const POPOUT_MIN_HEIGHT: f64 = 320.0;

pub(super) struct PopoutWindowDelegateIvars {
    owner: Weak<AppDelegate>,
    account_id: Uuid,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = PopoutWindowDelegateIvars]
    pub(super) struct PopoutWindowDelegate;

    unsafe impl NSObjectProtocol for PopoutWindowDelegate {}

    unsafe impl NSWindowDelegate for PopoutWindowDelegate {
        #[unsafe(method(windowShouldClose:))]
        fn window_should_close(&self, _sender: &NSWindow) -> bool {
            if let Some(owner) = self.ivars().owner.load() {
                owner.reattach_popout_account(self.ivars().account_id);
            }
            false
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _notification: &NSNotification) {
            if let Some(owner) = self.ivars().owner.load() {
                owner.layout_popout_window(self.ivars().account_id);
            }
        }
    }
);

impl PopoutWindowDelegate {
    fn new(mtm: MainThreadMarker, owner: &AppDelegate, account_id: Uuid) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PopoutWindowDelegateIvars {
            owner: Weak::new(owner),
            account_id,
        });
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) struct PopoutWindowEntry {
    pub(super) window: Retained<NSWindow>,
    pub(super) _delegate: Retained<PopoutWindowDelegate>,
    pub(super) top_bar: Retained<NSBox>,
    pub(super) separator: Retained<NSBox>,
    pub(super) status_dot: Retained<NSImageView>,
    pub(super) title_label: Retained<NSTextField>,
    pub(super) zoom_out_button: Retained<theme::Button>,
    pub(super) zoom_label: Retained<NSTextField>,
    pub(super) zoom_in_button: Retained<theme::Button>,
    pub(super) mute_button: Retained<theme::Button>,
    pub(super) reload_button: Retained<theme::Button>,
    pub(super) return_button: Retained<theme::Button>,
    pub(super) webview_host: Retained<NSView>,
}

impl AppDelegate {
    pub(super) fn is_account_popped_out(&self, account_id: Uuid) -> bool {
        self.ivars()
            .popout_windows
            .borrow()
            .contains_key(&account_id)
    }

    pub(super) fn popout_account_ids(&self) -> Vec<Uuid> {
        let mut ids: Vec<Uuid> = self
            .ivars()
            .popout_windows
            .borrow()
            .keys()
            .copied()
            .collect();
        ids.sort();
        ids
    }

    /// Destaca a `WKWebView` existente de uma conta em sua própria `NSWindow` sem recarregar.
    pub(super) fn pop_out_account(&self, account_id: Uuid) -> Result<(), String> {
        if !self.activation_allows_games() {
            return Err("ative o vínculo do Mac antes de destacar sessões".to_string());
        }

        // Se já está em pop-out, apenas traz a janela para frente.
        if let Some(existing) = self.ivars().popout_windows.borrow().get(&account_id) {
            if self.no_activate_for_testing() {
                existing.window.orderFront(None);
            } else {
                existing.window.makeKeyAndOrderFront(None);
            }
            return Ok(());
        }

        let mtm = MainThreadMarker::from(self);
        let webview = self
            .ivars()
            .webviews
            .borrow()
            .get(&account_id)
            .map(|entry| entry.webview.clone())
            .ok_or_else(|| {
                "a conta precisa estar com uma sessão ativa para destacar".to_string()
            })?;

        let existing_count = self.ivars().popout_windows.borrow().len() as f64;
        let offset = existing_count * 28.0;
        let initial_rect = NSRect::new(
            NSPoint::new(180.0 + offset, 140.0 + offset),
            NSSize::new(POPOUT_DEFAULT_WIDTH, POPOUT_DEFAULT_HEIGHT),
        );
        let style_mask = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;

        let window = HubWindow::create(
            mtm,
            initial_rect,
            style_mask,
            NSBackingStoreType::Buffered,
            false,
        );
        unsafe {
            window.setReleasedWhenClosed(false);
        }
        window.setMinSize(NSSize::new(POPOUT_MIN_WIDTH, POPOUT_MIN_HEIGHT));
        window.setBackgroundColor(Some(&theme::BACKGROUND.color()));

        let delegate = PopoutWindowDelegate::new(mtm, self, account_id);
        window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

        let root_view = window
            .contentView()
            .ok_or_else(|| "janela pop-out sem contentView".to_string())?;
        let bounds = root_view.bounds();

        let top_bar = make_custom_box(mtm, NSRect::ZERO, &theme::SURFACE.color(), 0.0);
        top_bar.setContentViewMargins(NSSize::ZERO);
        let separator = make_custom_box(mtm, NSRect::ZERO, &theme::BORDER.border(), 0.0);
        top_bar.addSubview(&separator);

        let status_dot = NSImageView::initWithFrame(NSImageView::alloc(mtm), NSRect::ZERO);
        status_dot.setAccessibilityElement(false);
        top_bar.addSubview(&status_dot);

        let title_label = make_label_with(
            mtm,
            "Idle Hub",
            NSRect::ZERO,
            &font(TEXT_SM, Weight::Semibold),
            &theme::TEXT_PRIMARY.color(),
        );
        title_label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        title_label.setUsesSingleLineMode(true);
        top_bar.addSubview(&title_label);

        let tag_idx = {
            let mut ids = self.ivars().popout_action_account_ids.borrow_mut();
            if let Some(pos) = ids.iter().position(|id| *id == account_id) {
                pos as isize
            } else {
                ids.push(account_id);
                (ids.len() - 1) as isize
            }
        };

        let zoom_out_button = self.make_chrome_button(
            mtm,
            "",
            NSRect::ZERO,
            ButtonStyle::Borderless,
            sel!(popoutZoomOut:),
            tag_idx,
        );
        zoom_out_button.set_symbol("minus", "Diminuir zoom", ICON_SM, unsafe {
            NSFontWeightSemibold
        });
        zoom_out_button.set_icon_color(theme::TEXT_SECONDARY);
        zoom_out_button.setToolTip(Some(ns_string!("Diminuir zoom (⌘-)")));
        top_bar.addSubview(&zoom_out_button);

        let zoom_label = make_label_with(
            mtm,
            "100%",
            NSRect::ZERO,
            &font_tabular(TEXT_XS, Weight::Medium),
            &theme::TEXT_SECONDARY.color(),
        );
        zoom_label.setAlignment(NSTextAlignment::Center);
        top_bar.addSubview(&zoom_label);

        let zoom_in_button = self.make_chrome_button(
            mtm,
            "",
            NSRect::ZERO,
            ButtonStyle::Borderless,
            sel!(popoutZoomIn:),
            tag_idx,
        );
        zoom_in_button.set_symbol("plus", "Aumentar zoom", ICON_SM, unsafe {
            NSFontWeightSemibold
        });
        zoom_in_button.set_icon_color(theme::TEXT_SECONDARY);
        zoom_in_button.setToolTip(Some(ns_string!("Aumentar zoom (⌘+)")));
        top_bar.addSubview(&zoom_in_button);

        let mute_button = self.make_chrome_button(
            mtm,
            "",
            NSRect::ZERO,
            ButtonStyle::Borderless,
            sel!(popoutToggleMute:),
            tag_idx,
        );
        mute_button.set_symbol("speaker.wave.2", "Silenciar conta", ICON_MD, unsafe {
            NSFontWeightRegular
        });
        mute_button.set_icon_color(theme::TEXT_SECONDARY);
        top_bar.addSubview(&mute_button);

        let reload_button = self.make_chrome_button(
            mtm,
            "",
            NSRect::ZERO,
            ButtonStyle::Borderless,
            sel!(popoutReloadAccount:),
            tag_idx,
        );
        reload_button.set_symbol("arrow.clockwise", "Recarregar conta", ICON_MD, unsafe {
            NSFontWeightRegular
        });
        reload_button.set_icon_color(theme::TEXT_SECONDARY);
        reload_button.setToolTip(Some(ns_string!("Recarregar esta sessão")));
        top_bar.addSubview(&reload_button);

        let return_button = self.make_button(
            mtm,
            "Devolver à grade",
            NSRect::ZERO,
            ButtonStyle::Bordered,
            sel!(popoutReturnToGrid:),
            tag_idx,
        );
        return_button.setToolTip(Some(ns_string!(
            "Devolver esta conta à janela principal sem recarregar"
        )));
        top_bar.addSubview(&return_button);

        let webview_host = GameKeyAbsorbingView::new_with_frame(
            mtm,
            NSRect::new(
                NSPoint::ZERO,
                NSSize::new(
                    bounds.size.width,
                    (bounds.size.height - POPOUT_BAR_HEIGHT).max(1.0),
                ),
            ),
        );
        root_view.addSubview(&webview_host);
        root_view.addSubview(&top_bar);

        // Move a mesma WKWebView sem destruir nem recarregar.
        webview.removeFromSuperview();
        grid::round_game_corners(&webview, false);
        webview.setFrame(webview_host.bounds());
        webview.setHidden(false);
        webview_host.addSubview(&webview);

        let entry = PopoutWindowEntry {
            window: window.clone(),
            _delegate: delegate,
            top_bar,
            separator,
            status_dot,
            title_label,
            zoom_out_button,
            zoom_label,
            zoom_in_button,
            mute_button,
            reload_button,
            return_button,
            webview_host,
        };
        self.ivars()
            .popout_windows
            .borrow_mut()
            .insert(account_id, entry);

        self.layout_popout_window(account_id);
        self.sync_popout_window_header(account_id);

        if self.ivars().window_state.get() == WindowState::Visible {
            if self.no_activate_for_testing() {
                window.orderFront(None);
            } else {
                window.makeKeyAndOrderFront(None);
            }
        } else {
            webview.setHidden(true);
            window.orderOut(None);
        }

        self.reconcile_input_sync();
        self.relayout_views();
        self.rebuild_sidebar();
        self.sync_top_bar();
        Ok(())
    }

    /// Reacopla a `WKWebView` da conta de volta ao `game_container` sem recarregar.
    pub(super) fn reattach_popout_account(&self, account_id: Uuid) {
        let Some(entry) = self.ivars().popout_windows.borrow_mut().remove(&account_id) else {
            return;
        };

        if let (Some(container), Some(wv_entry)) = (
            self.ivars().game_container.get(),
            self.ivars().webviews.borrow().get(&account_id),
        ) {
            wv_entry.webview.removeFromSuperview();
            wv_entry.webview.setFrame(container.bounds());
            container.addSubview(&wv_entry.webview);
        }

        entry.window.setDelegate(None);
        entry.window.orderOut(None);

        if !self.ivars().is_terminating.get() {
            self.reconcile_input_sync();
            self.relayout_views();
            self.rebuild_sidebar();
            self.sync_top_bar();
        }
    }

    /// Devolve todas as janelas pop-out (usado no encerramento do app ou ao desvincular).
    pub(super) fn reattach_all_popout_windows(&self) {
        let ids = self.popout_account_ids();
        for id in ids {
            self.reattach_popout_account(id);
        }
    }

    /// Oculta ou restaura janelas pop-out acompanhando a janela principal na barra de menus.
    pub(super) fn sync_popout_windows_visibility(&self, window_state: WindowState) {
        let windows = self.ivars().popout_windows.borrow();
        let webviews = self.ivars().webviews.borrow();
        for (account_id, entry) in windows.iter() {
            match window_state {
                WindowState::Visible => {
                    if let Some(wv) = webviews.get(account_id) {
                        wv.webview.setHidden(false);
                    }
                    entry.window.orderFront(None);
                }
                WindowState::Minimized | WindowState::Hidden => {
                    if let Some(wv) = webviews.get(account_id) {
                        wv.webview.setHidden(true);
                    }
                    entry.window.orderOut(None);
                }
            }
        }
    }

    pub(super) fn layout_popout_window(&self, account_id: Uuid) {
        let windows = self.ivars().popout_windows.borrow();
        let Some(entry) = windows.get(&account_id) else {
            return;
        };
        let Some(root) = entry.window.contentView() else {
            return;
        };
        let bounds = root.bounds();
        let w = bounds.size.width.max(POPOUT_MIN_WIDTH);
        let h = bounds.size.height.max(POPOUT_MIN_HEIGHT);
        let body_h = (h - POPOUT_BAR_HEIGHT).max(1.0);

        entry
            .webview_host
            .setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(w, body_h)));
        entry.top_bar.setFrame(NSRect::new(
            NSPoint::new(0.0, body_h),
            NSSize::new(w, POPOUT_BAR_HEIGHT),
        ));
        entry
            .separator
            .setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(w, BORDER_WIDTH)));
        entry.separator.setFillColor(&theme::BORDER.border());

        let cy = ((POPOUT_BAR_HEIGHT - CONTROL_HEIGHT) / 2.0).floor();
        let mut right = w - SPACE_3;

        let return_w = 122.0;
        right -= return_w;
        entry.return_button.setFrame(NSRect::new(
            NSPoint::new(right, cy),
            NSSize::new(return_w, CONTROL_HEIGHT),
        ));
        right -= SPACE_2;

        let btn_w = CONTROL_HEIGHT;
        right -= btn_w;
        entry.reload_button.setFrame(NSRect::new(
            NSPoint::new(right, cy),
            NSSize::new(btn_w, CONTROL_HEIGHT),
        ));
        right -= SPACE_1;

        right -= btn_w;
        entry.mute_button.setFrame(NSRect::new(
            NSPoint::new(right, cy),
            NSSize::new(btn_w, CONTROL_HEIGHT),
        ));
        right -= SPACE_2;

        let zoom_btn_w = 24.0;
        let zoom_lbl_w = 40.0;
        right -= zoom_btn_w;
        entry.zoom_in_button.setFrame(NSRect::new(
            NSPoint::new(right, cy),
            NSSize::new(zoom_btn_w, CONTROL_HEIGHT),
        ));
        right -= zoom_lbl_w;
        entry.zoom_label.setFrame(NSRect::new(
            NSPoint::new(right, ((POPOUT_BAR_HEIGHT - 16.0) / 2.0).floor()),
            NSSize::new(zoom_lbl_w, 16.0),
        ));
        right -= zoom_btn_w;
        entry.zoom_out_button.setFrame(NSRect::new(
            NSPoint::new(right, cy),
            NSSize::new(zoom_btn_w, CONTROL_HEIGHT),
        ));
        right -= SPACE_2;

        let dot_size = 8.0;
        entry.status_dot.setFrame(NSRect::new(
            NSPoint::new(SPACE_3, ((POPOUT_BAR_HEIGHT - dot_size) / 2.0).floor()),
            NSSize::new(dot_size, dot_size),
        ));
        let title_x = SPACE_3 + dot_size + SPACE_2;
        entry.title_label.setFrame(NSRect::new(
            NSPoint::new(title_x, ((POPOUT_BAR_HEIGHT - 18.0) / 2.0).floor()),
            NSSize::new((right - title_x).max(40.0), 18.0),
        ));

        if let Some(wv) = self.ivars().webviews.borrow().get(&account_id) {
            wv.webview.setFrame(entry.webview_host.bounds());
        }
    }

    pub(super) fn sync_popout_window_header(&self, account_id: Uuid) {
        let windows = self.ivars().popout_windows.borrow();
        let Some(entry) = windows.get(&account_id) else {
            return;
        };

        let (title, window_title, zoom_pct, account_muted, global_muted) = {
            let guard = self.ivars().context.borrow();
            match guard.as_ref() {
                Some(ctx) => {
                    let acc = ctx.hub.find_account(account_id).ok().flatten();
                    let game = ctx
                        .hub
                        .group_name_for_account(account_id)
                        .unwrap_or_else(|_| "Jogo".to_string());
                    let global_muted = ctx.hub.settings().audio_mute_mode.mutes_games();
                    match acc {
                        Some(acc) => (
                            format!("{} · {}", acc.account_name, game),
                            format!("Idle Hub — {} · {}", game, acc.account_name),
                            acc.zoom_percent,
                            acc.is_muted,
                            global_muted,
                        ),
                        None => (
                            "Conta".to_string(),
                            "Idle Hub".to_string(),
                            100,
                            false,
                            global_muted,
                        ),
                    }
                }
                None => (
                    "Conta".to_string(),
                    "Idle Hub".to_string(),
                    100,
                    false,
                    false,
                ),
            }
        };

        let health = self.ivars().recovery.borrow().health_snapshot(account_id);
        if let Some(img) = theme::session_image(&health.state, 8.0) {
            entry.status_dot.setImage(Some(&img));
        }
        entry
            .title_label
            .setStringValue(&NSString::from_str(&title));
        entry.window.setTitle(&NSString::from_str(&window_title));
        entry
            .zoom_label
            .setStringValue(&NSString::from_str(&format!("{zoom_pct}%")));

        let effectively_muted = account_muted || global_muted;
        let mute_symbol = if effectively_muted {
            "speaker.slash.fill"
        } else {
            "speaker.wave.2"
        };
        let mute_tip = if account_muted {
            "Ativar som desta conta"
        } else if global_muted {
            "Silenciado pelo modo global de áudio (clique para alternar mute individual)"
        } else {
            "Silenciar esta conta"
        };
        entry
            .mute_button
            .set_symbol(mute_symbol, mute_tip, ICON_MD, unsafe {
                if effectively_muted {
                    NSFontWeightSemibold
                } else {
                    NSFontWeightRegular
                }
            });
        entry
            .window
            .setBackgroundColor(Some(&theme::BACKGROUND.color()));
        entry.top_bar.setFillColor(&theme::SURFACE.color());
        entry.separator.setFillColor(&theme::BORDER.border());
        entry
            .title_label
            .setFont(Some(&font(TEXT_SM, Weight::Semibold)));
        entry
            .title_label
            .setTextColor(Some(&theme::TEXT_PRIMARY.color()));
        entry
            .zoom_label
            .setFont(Some(&font_tabular(TEXT_XS, Weight::Medium)));
        entry
            .zoom_label
            .setTextColor(Some(&theme::TEXT_SECONDARY.color()));
        entry.reload_button.set_icon_color(theme::TEXT_SECONDARY);
        entry.mute_button.set_icon_color(if effectively_muted {
            theme::WARNING_TEXT
        } else {
            theme::TEXT_SECONDARY
        });
        entry
            .mute_button
            .setToolTip(Some(&NSString::from_str(mute_tip)));
        if let Some(root) = entry.window.contentView() {
            theme::invalidate_subtree(&root);
        }
    }

    pub(super) fn sync_all_popout_headers(&self) {
        let ids = self.popout_account_ids();
        for id in ids {
            self.sync_popout_window_header(id);
        }
    }
}
