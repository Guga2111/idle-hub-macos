//! Divisória arrastável entre a área dos jogos e o painel lateral (lives e TopIdle).
//!
//! A largura escolhida fica no `app_state` (via `HubManager::set_live_panel_width`) e vale
//! entre aberturas e reinícios. Redimensionar só muda frames: nenhuma `WKWebView`, de jogo ou
//! do painel, é recarregada ou recriada.
//!
//! Acessibilidade: papel `AXSplitter` com valor (a largura em pontos) e as ações
//! `AXIncrement`/`AXDecrement`; com o foco, as setas ajustam a largura (Option dá o passo
//! largo) e o Esc fecha o painel, como no restante do painel.

use std::cell::Cell;

use objc2::rc::{Retained, Weak};
use objc2::{define_class, msg_send, sel, AllocAnyThread, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityOrientation, NSAccessibilitySplitterRole, NSApplication,
    NSCursor, NSEvent, NSEventModifierFlags, NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_foundation::{ns_string, MainThreadMarker, NSPoint, NSRect, NSSize, NSString};
use serde_json::{json, Value};

use super::theme;
use super::AppDelegate;
use crate::layout::{
    live_panel_max_width, live_panel_width, LIVE_PANEL_LARGE_STEP, LIVE_PANEL_MIN_WIDTH,
    LIVE_PANEL_STEP,
};

/// Largura da zona de arraste; a linha visível tem `BORDER_WIDTH` e fica no meio.
pub(super) const DIVIDER_HIT_WIDTH: f64 = theme::SPACE_2 + theme::BORDER_WIDTH;

/// Cursor de ↔. `columnResizeCursorInDirections:` só existe a partir do macOS 15, e o app
/// ainda roda no 14.
#[allow(deprecated)]
fn resize_cursor() -> Retained<NSCursor> {
    NSCursor::resizeLeftRightCursor()
}

pub(super) struct DividerIvars {
    owner: Weak<AppDelegate>,
    /// Distância do ponteiro até a linha no início do arraste; `None` fora do arraste.
    grab_offset: Cell<Option<f64>>,
    hovered: Cell<bool>,
}

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = DividerIvars]
    pub(super) struct PanelDivider;

    impl PanelDivider {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            let emphasized = self.ivars().hovered.get()
                || self.ivars().grab_offset.get().is_some()
                || self.window().is_some_and(|window| {
                    window.isKeyWindow() && theme::is_first_responder(self, &window)
                });
            let (width, color) = if emphasized {
                (theme::FOCUS_WIDTH, theme::ACCENT.color())
            } else {
                (theme::BORDER_WIDTH, theme::BORDER.border())
            };
            color.setFill();
            objc2_app_kit::NSRectFill(NSRect::new(
                NSPoint::new(self.line_x() + (theme::BORDER_WIDTH - width) / 2.0, bounds.origin.y),
                NSSize::new(width, bounds.size.height),
            ));
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            NSView::setNeedsDisplay(self, true);
            true
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            NSView::setNeedsDisplay(self, true);
            true
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            self.addCursorRect_cursor(self.bounds(), &resize_cursor());
        }

        // A WebView embaixo também acompanha o ponteiro: o cursor é reafirmado aqui.
        #[unsafe(method(cursorUpdate:))]
        fn cursor_update(&self, _event: &NSEvent) {
            resize_cursor().set();
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.ivars().hovered.set(true);
            resize_cursor().set();
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.ivars().hovered.set(false);
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            self.ivars().grab_offset.set(Some(point.x - self.line_x()));
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if let Some(width) = self.width_for_pointer(event) {
                if let Some(owner) = self.ivars().owner.load() {
                    owner.resize_live_panel(width, false);
                }
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let width = self.width_for_pointer(event);
            self.ivars().grab_offset.set(None);
            if let (Some(width), Some(owner)) = (width, self.ivars().owner.load()) {
                owner.resize_live_panel(width, true);
            }
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let modifiers = event.modifierFlags();
            let plain = !modifiers.intersects(
                NSEventModifierFlags::Command
                    | NSEventModifierFlags::Control
                    | NSEventModifierFlags::Shift,
            );
            let step = if modifiers.contains(NSEventModifierFlags::Option) {
                LIVE_PANEL_LARGE_STEP
            } else {
                LIVE_PANEL_STEP
            };
            let key = event.charactersIgnoringModifiers().map(|key| key.to_string());
            let delta = match key.as_deref() {
                // A divisória fica à esquerda do painel: ← alarga, → estreita.
                Some("\u{f702}") if plain => Some(step),
                Some("\u{f703}") if plain => Some(-step),
                _ => None,
            };
            if let Some(delta) = delta {
                self.step(delta);
            } else if event.keyCode() == 53 && plain && !modifiers.contains(NSEventModifierFlags::Option) {
                let mtm = MainThreadMarker::from(self);
                unsafe {
                    NSApplication::sharedApplication(mtm).sendAction_to_from(
                        sel!(closeWebPanel:),
                        None,
                        Some(self),
                    )
                };
            } else {
                unsafe { msg_send![super(self), keyDown: event] }
            }
        }

        #[unsafe(method(accessibilityPerformIncrement))]
        fn accessibility_perform_increment(&self) -> bool {
            self.step(LIVE_PANEL_STEP)
        }

        #[unsafe(method(accessibilityPerformDecrement))]
        fn accessibility_perform_decrement(&self) -> bool {
            self.step(-LIVE_PANEL_STEP)
        }
    }
);

impl PanelDivider {
    pub(super) fn new(mtm: MainThreadMarker, owner: &AppDelegate) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DividerIvars {
            owner: Weak::from(owner),
            grab_offset: Cell::new(None),
            hovered: Cell::new(false),
        });
        let view: Retained<Self> = unsafe {
            msg_send![super(this), initWithFrame: NSRect::new(NSPoint::ZERO, NSSize::new(DIVIDER_HIT_WIDTH, 0.0))]
        };
        view.setAccessibilityElement(true);
        view.setAccessibilityRole(Some(unsafe { NSAccessibilitySplitterRole }));
        view.setAccessibilityOrientation(NSAccessibilityOrientation::Vertical);
        view.setAccessibilityLabel(Some(ns_string!("Largura do painel lateral")));
        view.setAccessibilityHelp(Some(ns_string!(
            "Arraste, ou use as setas para a esquerda e para a direita, para alargar ou estreitar o painel; com Option, em passos maiores"
        )));
        view.setToolTip(Some(ns_string!(
            "Arraste para mudar a largura do painel (com o foco aqui: ← alarga, → estreita)"
        )));
        let tracking = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                NSTrackingAreaOptions::MouseEnteredAndExited
                    | NSTrackingAreaOptions::CursorUpdate
                    | NSTrackingAreaOptions::ActiveInKeyWindow
                    | NSTrackingAreaOptions::InVisibleRect,
                Some(&view),
                None,
            )
        };
        view.addTrackingArea(&tracking);
        view
    }

    /// Posiciona a zona de arraste centrada na linha entre o jogo (à esquerda de `line_x`) e o
    /// painel, e publica a largura atual para o VoiceOver.
    pub(super) fn place(&self, line_x: f64, height: f64, panel_width: f64) {
        self.setFrame(NSRect::new(
            NSPoint::new(
                line_x - (DIVIDER_HIT_WIDTH - theme::BORDER_WIDTH) / 2.0,
                0.0,
            ),
            NSSize::new(DIVIDER_HIT_WIDTH, height),
        ));
        let value = NSString::from_str(&format!("{panel_width:.0} pontos"));
        unsafe { self.setAccessibilityValue(Some(&value)) };
        if let Some(window) = self.window() {
            window.invalidateCursorRectsForView(self);
        }
        NSView::setNeedsDisplay(self, true);
    }

    /// Começo da linha visível dentro da vista.
    fn line_x(&self) -> f64 {
        (self.bounds().size.width - theme::BORDER_WIDTH) / 2.0
    }

    /// Largura pedida pelo ponteiro: o painel vai da linha até a borda direita da janela.
    fn width_for_pointer(&self, event: &NSEvent) -> Option<f64> {
        let grab = self.ivars().grab_offset.get()?;
        let root = unsafe { self.superview() }?;
        let point = root.convertPoint_fromView(event.locationInWindow(), None);
        Some(root.bounds().size.width - (point.x - grab) - theme::BORDER_WIDTH)
    }

    fn step(&self, delta: f64) -> bool {
        let Some(owner) = self.ivars().owner.load() else {
            return false;
        };
        let current = owner.live_panel_current_width();
        owner.resize_live_panel(current + delta, true);
        true
    }
}

impl AppDelegate {
    /// Largura preferida do painel: a do arraste em curso ou a guardada.
    pub(super) fn live_panel_preferred_width(&self) -> f64 {
        self.ivars().live_panel_drag_width.get().unwrap_or_else(|| {
            self.ivars()
                .context
                .borrow()
                .as_ref()
                .map_or(crate::layout::LIVE_PANEL_DEFAULT_WIDTH, |ctx| {
                    ctx.hub.live_panel_width()
                })
        })
    }

    /// Largura disponível para jogo + painel (à direita da barra lateral, menos a linha).
    pub(super) fn live_panel_available_width(&self) -> Option<f64> {
        self.content_area()
            .map(|(_, available, _)| available - theme::BORDER_WIDTH)
    }

    /// Largura que o painel ocupa agora (0 se não couber ou estiver fechado).
    pub(super) fn live_panel_current_width(&self) -> f64 {
        if !self.ivars().showing_live_panel.get() {
            return 0.0;
        }
        self.live_panel_available_width().map_or(0.0, |available| {
            live_panel_width(available, self.live_panel_preferred_width())
        })
    }

    /// Aplica a largura pedida pela divisória (arraste, teclado, VoiceOver ou socket de
    /// controle), limitada a [`LIVE_PANEL_MIN_WIDTH`, máximo da área]. Só muda frames: as
    /// sessões de jogo e a página do painel continuam as mesmas. Com `commit`, guarda a
    /// largura no `app_state` e encerra o arraste.
    pub(super) fn resize_live_panel(&self, requested: f64, commit: bool) -> f64 {
        let max = self
            .live_panel_available_width()
            .map_or(LIVE_PANEL_MIN_WIDTH, live_panel_max_width);
        let width = requested.min(max).max(LIVE_PANEL_MIN_WIDTH).round();
        if commit {
            self.ivars().live_panel_drag_width.set(None);
            if let Some(ctx) = self.ivars().context.borrow_mut().as_mut() {
                if let Err(err) = ctx.hub.set_live_panel_width(width) {
                    eprintln!("[idle-hub] não foi possível guardar a largura do painel: {err}");
                }
            }
        } else {
            self.ivars().live_panel_drag_width.set(Some(width));
        }
        self.relayout_views();
        self.live_panel_current_width()
    }

    pub(super) fn live_panel_width_json(&self) -> Value {
        let available = self.live_panel_available_width().unwrap_or(0.0);
        let divider = self.ivars().live_panel_controls.get().map(|live| {
            let divider = &live.divider;
            json!({
                "frame": super::ns_rect_to_json(divider.frame()),
                "hidden": divider.isHidden(),
                "ax_role": divider.accessibilityRole().map(|role| role.to_string()),
                "ax_label": divider.accessibilityLabel().map(|label| label.to_string()),
                "ax_value": divider
                    .accessibilityValue()
                    .and_then(|value| value.downcast::<NSString>().ok())
                    .map(|value| value.to_string()),
            })
        });
        json!({
            "width": self.live_panel_current_width(),
            "preferred_width": self.live_panel_preferred_width(),
            "min_width": LIVE_PANEL_MIN_WIDTH,
            "max_width": live_panel_max_width(available),
            "available_width": available,
            "divider": divider,
        })
    }
}
