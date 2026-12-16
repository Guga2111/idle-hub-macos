//! Paleta sRGB e métricas dos controles da janela principal da especificação #273.

use std::cell::Cell;
use std::ptr::NonNull;

use crate::model::SessionHealthState;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadOnly};
use objc2_app_kit::NSWindow;
use objc2_app_kit::{
    NSAccessibility, NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBezierPath,
    NSButton, NSButtonType, NSCellImagePosition, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSFocusRingType, NSFont,
    NSFontAttributeName, NSFontWeight, NSFontWeightBold, NSFontWeightMedium, NSFontWeightRegular,
    NSFontWeightSemibold, NSForegroundColorAttributeName, NSImage, NSImageSymbolConfiguration,
    NSSegmentStyle, NSSegmentSwitchTracking, NSSegmentedCell, NSSegmentedControl, NSStringDrawing,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSWorkspace,
};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSArray, NSDictionary, NSInsetRect, NSPoint, NSPointInRect,
    NSRect, NSSize, NSString,
};
use objc2_web_kit::WKWebView;

pub(super) const MIN_WINDOW_WIDTH: f64 = 860.0;
pub(super) const MIN_WINDOW_HEIGHT: f64 = 540.0;
pub(super) const CONTROL_HEIGHT: f64 = 28.0;
pub(super) const DIVIDER_WIDTH: f64 = 0.5;
pub(super) const CONTROL_RADIUS: f64 = 7.0;
pub(super) const ROW_RADIUS: f64 = 6.0;
pub(super) const GRID_PADDING: f64 = 8.0;
pub(super) const GRID_GAP: f64 = 8.0;
pub(super) const GRID_TILE_HEADER_HEIGHT: f64 = 28.0;
pub(super) const GRID_TILE_BORDER_INSET: f64 = 1.0;
pub(super) const GRID_TILE_RADIUS: f64 = 10.0;
pub(super) const FOCUS_WIDTH: f64 = 2.0;
pub(super) const NAME_SIZE: f64 = 13.0;
pub(super) const SMALL_TEXT_SIZE: f64 = 11.0;
pub(super) const CONTROL_TEXT_SIZE: f64 = 12.0;
pub(super) const TOOLBAR_ICON_SIZE: f64 = 16.0;
const SEGMENT_COMPACT_THRESHOLD: f64 = 720.0;
const SEGMENT_RADIUS: f64 = 6.0;
const SEGMENT_TRACK_RADIUS: f64 = 8.0;
const SEGMENT_PADDING: f64 = 2.0;
const SEGMENT_GAP: f64 = 2.0;
const MARK_SIZE: f64 = 8.0;

#[derive(Clone, Copy)]
pub(super) struct Color {
    light: (u32, f64),
    dark: (u32, f64),
}

const fn opaque(light: u32, dark: u32) -> Color {
    translucent((light, 1.0), (dark, 1.0))
}

const fn translucent(light: (u32, f64), dark: (u32, f64)) -> Color {
    Color { light, dark }
}

pub(super) const WINDOW: Color = opaque(0xf6f6f7, 0x1c1c1f);
pub(super) const SIDEBAR: Color = opaque(0xececee, 0x232327);
pub(super) const TOOLBAR: Color = opaque(0xf8f8f9, 0x26262a);
pub(super) const PLATE: Color = opaque(0xffffff, 0x36363c);
pub(super) const CONTROL: Color = opaque(0xffffff, 0x3a3a40);
pub(super) const TILE_HEADER: Color = opaque(0xf1f1f3, 0x232327);
pub(super) const GAME_PLACEHOLDER: Color = opaque(0xe3e4e8, 0x141416);
pub(super) const SEPARATOR: Color = translucent((0x000000, 0.10), (0xffffff, 0.09));
pub(super) const SIDEBAR_EDGE: Color = translucent((0x000000, 0.09), (0x000000, 0.60));
const CONTROL_BORDER: Color = translucent((0x000000, 0.14), (0xffffff, 0.10));
pub(super) const TILE_BORDER: Color = translucent((0x000000, 0.12), (0xffffff, 0.10));
const HOVER: Color = translucent((0x000000, 0.05), (0xffffff, 0.06));
const PRESSED: Color = translucent((0x000000, 0.10), (0xffffff, 0.12));
pub(super) const GROUP_SELECTED: Color = translucent((0x000000, 0.045), (0xffffff, 0.05));
const SEG_TRACK: Color = translucent((0x000000, 0.06), (0xffffff, 0.07));
pub(super) const TEXT: Color = opaque(0x1d1d1f, 0xececee);
pub(super) const TEXT_SECONDARY: Color = opaque(0x535358, 0xbbbbc1);
pub(super) const KEYCAP_TEXT: Color = opaque(0x4f4f54, 0xc4c4ca);
pub(super) const ICON_TERTIARY: Color = opaque(0x6a6a70, 0x96969e);
const TEXT_DISABLED: Color = translucent((0x000000, 0.25), (0xffffff, 0.25));
pub(super) const ACCENT: Color = opaque(0x0a6cff, 0x3b8cff);
pub(super) const ACCENT_TEXT: Color = opaque(0x004cbd, 0x98c4ff);
const ACCENT_FILL: Color = opaque(ACCENT.light.0, 0x1f6fe5);
pub(super) const ON_ACCENT: Color = opaque(0xffffff, 0xffffff);
pub(super) const STATUS_OK: Color = opaque(0x187e35, 0x30d158);
pub(super) const STATUS_WARN: Color = opaque(0x996500, 0xffb340);
pub(super) const STATUS_BAD: Color = opaque(0xd12e24, 0xff5a4f);
pub(super) const STATUS_WARN_TEXT: Color = opaque(0x714700, 0xffc35c);
pub(super) const STATUS_BAD_TEXT: Color = opaque(0x981e17, 0xff9d94);
const BADGE_TEXT: Color = opaque(0xffffff, 0x1d1d1f);
pub(super) const KEYCAP_FILL: Color = translucent((0x000000, 0.06), (0xffffff, 0.08));
pub(super) const ACCENT_SOFT: Color = translucent((ACCENT.light.0, 0.12), (ACCENT.dark.0, 0.18));
pub(super) const TAG_WARN: Color =
    translucent((STATUS_WARN.light.0, 0.14), (STATUS_WARN.dark.0, 0.14));
pub(super) const TAG_BAD: Color =
    translucent((STATUS_BAD.light.0, 0.14), (STATUS_BAD.dark.0, 0.14));
/// Fundo dos monogramas (texto sempre branco), na ordem de `tokens.json`.
pub(super) const MONOGRAM_PALETTE: [u32; 8] = [
    0x2f63c8, 0x7650c0, 0xb5336a, 0x2f7a34, 0xbf3a2f, 0x5a6476, 0x1d7a6e, 0xa65f14,
];

pub(super) fn monogram_color(index: usize) -> Retained<NSColor> {
    let rgb = MONOGRAM_PALETTE[index % MONOGRAM_PALETTE.len()];
    opaque(rgb, rgb).color()
}

pub(super) fn increased_contrast() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast()
}

fn srgb((rgb, alpha): (u32, f64)) -> Retained<NSColor> {
    let channel = |shift| f64::from((rgb >> shift) & 0xffu32) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(channel(16), channel(8), channel(0), alpha)
}

impl Color {
    pub(super) fn with_alpha(self, light: f64, dark: f64) -> Self {
        translucent((self.light.0, light), (self.dark.0, dark))
    }

    pub(super) fn border(self) -> Retained<NSColor> {
        if increased_contrast() {
            self.with_alpha((self.light.1 * 2.0).min(1.0), (self.dark.1 * 2.0).min(1.0))
                .color()
        } else {
            self.color()
        }
    }

    pub(super) fn color(self) -> Retained<NSColor> {
        let light = srgb(self.light);
        let dark = srgb(self.dark);
        let names =
            unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
        let provider = RcBlock::new(move |appearance: NonNull<NSAppearance>| {
            let best_match =
                unsafe { appearance.as_ref() }.bestMatchFromAppearancesWithNames(&names);
            let resolved = if best_match.as_deref() == Some(unsafe { NSAppearanceNameDarkAqua }) {
                &dark
            } else {
                &light
            };
            NonNull::from(&**resolved)
        });
        // As duas cores ficam retidas pelo bloco, que o NSColor copia.
        unsafe { NSColor::colorWithName_dynamicProvider(None, &provider) }
    }
}

pub(super) fn symbol(
    name: &str,
    label: &str,
    size: f64,
    weight: NSFontWeight,
) -> Option<Retained<NSImage>> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&NSString::from_str(label)),
    )?;
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(size, weight);
    image.imageWithSymbolConfiguration(&config)
}

fn draw_symbol(image: &NSImage, color: Color, x: f64, mid_y: f64) {
    let config =
        NSImageSymbolConfiguration::configurationWithPaletteColors(&NSArray::from_slice(&[
            &*color.color(),
        ]));
    let config = image
        .symbolConfiguration()
        .configurationByApplyingConfiguration(&config);
    if let Some(image) = image.imageWithSymbolConfiguration(&config) {
        let size = image.size();
        image.drawInRect(NSRect::new(
            NSPoint::new(x, mid_y - size.height / 2.0),
            size,
        ));
    }
}

fn draw_mark(x: f64, mid_y: f64) {
    if let Some(mark) = symbol("checkmark", "", MARK_SIZE, unsafe { NSFontWeightSemibold }) {
        draw_symbol(&mark, ACCENT_TEXT, x, mid_y);
    }
}

fn draw_pill(rect: NSRect, radius: f64, color: &NSColor) {
    let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius);
    color.setFill();
    path.fill();
}

fn draw_border(rect: NSRect, radius: f64, width: f64, color: &NSColor) {
    let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
        NSInsetRect(rect, width / 2.0, width / 2.0),
        radius - width / 2.0,
        radius - width / 2.0,
    );
    path.setLineWidth(width);
    color.setStroke();
    path.stroke();
}

pub(super) fn is_first_responder(view: &NSView, window: &NSWindow) -> bool {
    window
        .firstResponder()
        .is_some_and(|responder| std::ptr::eq(&*responder as &AnyObject, view as &AnyObject))
}

fn draw_focus(view: &NSView, radius: f64) {
    if let Some(window) = view.window() {
        if window.isKeyWindow() && is_first_responder(view, &window) {
            draw_border(view.bounds(), radius, FOCUS_WIDTH, &ACCENT.color());
        }
    }
}

fn add_tracking(view: &NSView, movements: bool) {
    let mut options = NSTrackingAreaOptions::MouseEnteredAndExited
        | NSTrackingAreaOptions::ActiveInKeyWindow
        | NSTrackingAreaOptions::InVisibleRect;
    if movements {
        options |= NSTrackingAreaOptions::MouseMoved;
    }
    let tracking = unsafe {
        NSTrackingArea::initWithRect_options_owner_userInfo(
            NSTrackingArea::alloc(),
            view.bounds(),
            options,
            Some(view),
            None,
        )
    };
    view.addTrackingArea(&tracking);
}

fn hovered_point(view: &NSView) -> Option<NSPoint> {
    let window = view.window().filter(|window| window.isKeyWindow())?;
    let point = view.convertPoint_fromView(window.mouseLocationOutsideOfEventStream(), None);
    NSPointInRect(point, view.visibleRect()).then_some(point)
}

struct Text {
    label: Retained<NSString>,
    attributes: Retained<NSDictionary<NSString, AnyObject>>,
    size: NSSize,
}

impl Text {
    fn new(label: Retained<NSString>, font: &NSFont, color: Color) -> Self {
        let attributes = unsafe {
            NSDictionary::from_slices(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[font as &AnyObject, &*color.color()],
            )
        };
        let size = unsafe { label.sizeWithAttributes(Some(&attributes)) };
        Self {
            label,
            attributes,
            size,
        }
    }

    fn draw(&self, x: f64, mid_y: f64) {
        let point = NSPoint::new(x, mid_y - self.size.height / 2.0);
        unsafe {
            self.label
                .drawAtPoint_withAttributes(point, Some(&self.attributes))
        };
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ButtonStyle {
    Borderless,
    Toggle,
    Bordered,
    Primary,
}

pub(super) struct ButtonIvars {
    style: ButtonStyle,
    attention: Cell<usize>,
}

define_class!(
    #[unsafe(super = NSButton)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ButtonIvars]
    pub(super) struct Button;

    impl Button {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            let rect = self.bounds();
            let style = self.ivars().style;
            let selected = style == ButtonStyle::Toggle && self.state() == NSControlStateValueOn;
            let pressed = self.isEnabled() && self.cell().is_some_and(|cell| cell.isHighlighted());
            if style == ButtonStyle::Primary {
                draw_pill(rect, CONTROL_RADIUS, &ACCENT_FILL.color());
            } else if style == ButtonStyle::Bordered {
                draw_pill(rect, CONTROL_RADIUS, &CONTROL.color());
                draw_border(rect, CONTROL_RADIUS, DIVIDER_WIDTH, &CONTROL_BORDER.border());
            }
            if selected || pressed {
                draw_pill(rect, CONTROL_RADIUS, &PRESSED.color());
            } else if self.isEnabled()
                && matches!(style, ButtonStyle::Toggle | ButtonStyle::Borderless)
                && NSEvent::pressedMouseButtons() == 0
                && hovered_point(self).is_some()
            {
                draw_pill(rect, CONTROL_RADIUS, &HOVER.color());
            }
            unsafe { let _: () = msg_send![super(self), drawRect: dirty]; }
            if selected {
                draw_mark(rect.origin.x + 6.0, rect.mid().y);
            }
            let attention = self.ivars().attention.get();
            if attention > 0 {
                let font = unsafe { NSFont::monospacedDigitSystemFontOfSize_weight(9.5, NSFontWeightBold) };
                let text = Text::new(NSString::from_str(&attention.to_string()), &font, BADGE_TEXT);
                let width = (text.size.width + 8.0).max(16.0);
                let badge = NSRect::new(NSPoint::new(rect.max().x - width - 5.0, rect.mid().y - 8.0), NSSize::new(width, 16.0));
                draw_pill(badge, 8.0, &STATUS_BAD.color());
                text.draw(badge.mid().x - text.size.width / 2.0, badge.mid().y);
            }
            draw_focus(self, CONTROL_RADIUS);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            NSView::setNeedsDisplay(self, true);
            unsafe { msg_send![super(self), becomeFirstResponder] }
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            NSView::setNeedsDisplay(self, true);
            unsafe { msg_send![super(self), resignFirstResponder] }
        }
    }
);

impl Button {
    pub(super) fn new(mtm: MainThreadMarker, frame: NSRect, style: ButtonStyle) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ButtonIvars {
            style,
            attention: Cell::new(0),
        });
        let button: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        button.setBordered(false);
        button.setImageHugsTitle(true);
        button.setFocusRingType(NSFocusRingType::None);
        if style == ButtonStyle::Toggle {
            button.setButtonType(NSButtonType::PushOnPushOff);
        }
        add_tracking(&button, false);
        button
    }

    pub(super) fn set_symbol(&self, name: &str, label: &str, size: f64, weight: NSFontWeight) {
        if let Some(image) = symbol(name, label, size, weight) {
            self.setImage(Some(&image));
            self.setImagePosition(if self.title().length() == 0 {
                NSCellImagePosition::ImageOnly
            } else {
                NSCellImagePosition::ImageLeft
            });
        }
        self.setAccessibilityLabel(Some(&NSString::from_str(label)));
    }

    pub(super) fn set_panel_state(&self, open: bool, attention: usize) {
        self.ivars().attention.set(attention);
        self.setState(if open {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        let description = match (open, attention) {
            (false, 0) => None,
            (true, 0) => Some("aberto".to_string()),
            (false, n) => Some(format!("{n} sessões pedindo atenção")),
            (true, n) => Some(format!("aberto, {n} sessões pedindo atenção")),
        };
        let description = description.map(|text| NSString::from_str(&text));
        self.setAccessibilityValueDescription(description.as_deref());
        self.setContentTintColor(Some(&if open { TEXT } else { TEXT_SECONDARY }.color()));
        NSView::setNeedsDisplay(self, true);
    }

    pub(super) fn set_title_color(&self, color: Color) {
        title_color(self, color);
    }
}

pub(super) fn title_color(button: &NSButton, color: Color) {
    if let Some(font) = button.font() {
        let text = Text::new(button.title(), &font, color);
        let title = unsafe {
            objc2_foundation::NSAttributedString::initWithString_attributes(
                objc2_foundation::NSAttributedString::alloc(),
                &text.label,
                Some(&text.attributes),
            )
        };
        button.setAttributedTitle(&title);
    }
}

/// Indicador de estado da sessão (#273 § 7): a forma muda junto com a cor.
pub(super) fn session_image(state: &SessionHealthState, size: f64) -> Option<Retained<NSImage>> {
    let (name, color) = match state {
        SessionHealthState::Active => ("circle.fill", STATUS_OK),
        SessionHealthState::Connecting => ("diamond.fill", ICON_TERTIARY),
        SessionHealthState::Reconnecting { .. } => ("circle.inset.filled", STATUS_WARN),
        SessionHealthState::AttentionRequired { .. } => ("triangle.fill", STATUS_BAD),
        SessionHealthState::Closed => ("circle", ICON_TERTIARY),
    };
    let image = symbol(name, "", size, unsafe { NSFontWeightRegular })?;
    let config =
        NSImageSymbolConfiguration::configurationWithPaletteColors(&NSArray::from_slice(&[
            &*color.color(),
        ]));
    let config = image
        .symbolConfiguration()
        .configurationByApplyingConfiguration(&config);
    Some(image.imageWithSymbolConfiguration(&config).unwrap_or(image))
}

pub(super) fn set_session_symbol(button: &NSButton, state: &SessionHealthState) {
    if let Some(image) = session_image(state, MARK_SIZE) {
        button.setImage(Some(&image));
        button.setImagePosition(NSCellImagePosition::ImageLeft);
    }
}

pub(super) fn invalidate_controls(view: &NSView) {
    if view.downcast_ref::<WKWebView>().is_some() {
        return;
    }
    if view.downcast_ref::<Button>().is_some() || view.downcast_ref::<ModeControl>().is_some() {
        view.setNeedsDisplay(true);
    }
    for subview in view.subviews().to_vec() {
        invalidate_controls(&subview);
    }
}

pub(super) struct ModeIvars {
    compact: Cell<bool>,
    tracking_click: Cell<bool>,
}

define_class!(
    #[unsafe(super = NSSegmentedControl)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ModeIvars]
    pub(super) struct ModeControl;

    impl ModeControl {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let track = self.bounds();
            draw_pill(track, SEGMENT_TRACK_RADIUS, &SEG_TRACK.color());
            let segment_w = (track.size.width - 2.0 * SEGMENT_PADDING - SEGMENT_GAP) / 2.0;
            let hovered = hovered_point(self);
            let pressed = self.ivars().tracking_click.get();
            let font = unsafe { NSFont::systemFontOfSize_weight(CONTROL_TEXT_SIZE, NSFontWeightMedium) };
            for index in 0..2 {
                let rect = NSRect::new(
                    NSPoint::new(track.origin.x + SEGMENT_PADDING + index as f64 * (segment_w + SEGMENT_GAP), track.origin.y + SEGMENT_PADDING),
                    NSSize::new(segment_w, track.size.height - 2.0 * SEGMENT_PADDING),
                );
                let enabled = self.isEnabled() && self.isEnabledForSegment(index);
                let selected = self.isSelectedForSegment(index);
                if selected {
                    draw_pill(rect, SEGMENT_RADIUS, &CONTROL.color());
                    draw_border(rect, SEGMENT_RADIUS, DIVIDER_WIDTH, &CONTROL_BORDER.border());
                }
                if enabled && hovered.is_some_and(|point| NSPointInRect(point, rect)) {
                    if pressed {
                        draw_pill(rect, SEGMENT_RADIUS, &PRESSED.color());
                    } else if !selected && NSEvent::pressedMouseButtons() == 0 {
                        draw_pill(rect, SEGMENT_RADIUS, &HOVER.color());
                    }
                }
                let color = if !enabled { TEXT_DISABLED } else if selected { TEXT } else { TEXT_SECONDARY };
                let Some(icon) = self.imageForSegment(index) else { continue; };
                let text = (!self.ivars().compact.get())
                    .then(|| self.labelForSegment(index))
                    .flatten()
                    .map(|label| Text::new(label, &font, color));
                let icon_w = icon.size().width;
                let text_w = text.as_ref().map_or(0.0, |text| text.size.width + 4.0);
                let mark_slot = MARK_SIZE + 4.0;
                let x = rect.mid().x - (mark_slot + icon_w + text_w) / 2.0;
                if selected {
                    draw_mark(x, rect.mid().y);
                }
                draw_symbol(&icon, color, x + mark_slot, rect.mid().y);
                if let Some(text) = text {
                    text.draw(x + mark_slot + icon_w + 4.0, rect.mid().y);
                }
            }
            draw_focus(self, SEGMENT_TRACK_RADIUS);
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let modifiers = event.modifierFlags();
            if self.isEnabled()
                && !modifiers.intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Control | NSEventModifierFlags::Shift)
            {
                let label = event.charactersIgnoringModifiers();
                let index = match label.as_ref().map(ToString::to_string).as_deref() {
                    Some("\u{f702}") => Some(0), // NSLeftArrowFunctionKey
                    Some("\u{f703}") => Some(1), // NSRightArrowFunctionKey
                    _ => None,
                };
                if let Some(index) = index {
                    if self.isEnabledForSegment(index) && self.selectedSegment() != index {
                        self.setSelectedSegment(index);
                        unsafe { self.sendAction_to(self.action(), self.target().as_deref()); }
                    }
                    return;
                }
            }
            unsafe { let _: () = msg_send![super(self), keyDown: event]; }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.ivars().tracking_click.set(true);
            NSView::setNeedsDisplay(self, true);
            self.displayIfNeeded();
            unsafe { let _: () = msg_send![super(self), mouseDown: event]; }
            self.ivars().tracking_click.set(false);
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, _event: &NSEvent) {
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            NSView::setNeedsDisplay(self, true);
            unsafe { msg_send![super(self), becomeFirstResponder] }
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            NSView::setNeedsDisplay(self, true);
            unsafe { msg_send![super(self), resignFirstResponder] }
        }
    }
);

impl ModeControl {
    pub(super) fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ModeIvars {
            compact: Cell::new(false),
            tracking_click: Cell::new(false),
        });
        let control: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        control.setFocusRingType(NSFocusRingType::None);
        control.setSegmentStyle(NSSegmentStyle::Rounded);
        control.setTrackingMode(NSSegmentSwitchTracking::SelectOne);
        control.setSegmentCount(2);
        let label = ns_string!("Modo de exibição");
        let help = ns_string!("Foco, Comando Opção 1. Grade, Comando Opção 2.");
        control.setAccessibilityLabel(Some(label));
        control.setAccessibilityHelp(Some(help));
        // O AppKit expõe a célula como o grupo dos dois botões de opção.
        if let Some(cell) = control
            .cell()
            .and_then(|cell| cell.downcast::<NSSegmentedCell>().ok())
        {
            cell.setAccessibilityLabel(Some(label));
            cell.setAccessibilityHelp(Some(help));
        }
        for (index, label, name, shortcut) in [
            (0, "Foco", "rectangle", "Visão em foco (⌘⌥1)"),
            (1, "Grade", "square.grid.2x2", "Visão em grade (⌘⌥2)"),
        ] {
            control.setWidth_forSegment(
                (frame.size.width - 2.0 * SEGMENT_PADDING - SEGMENT_GAP) / 2.0,
                index,
            );
            control.setLabel_forSegment(&NSString::from_str(label), index);
            control.setImage_forSegment(
                symbol(name, label, 14.0, unsafe { NSFontWeightRegular }).as_deref(),
                index,
            );
            control.setToolTip_forSegment(Some(&NSString::from_str(shortcut)), index);
        }
        add_tracking(&control, true);
        control
    }

    pub(super) fn update_selection(&self, index: isize) {
        self.setSelectedSegment(index);
        if let Some(cell) = self
            .cell()
            .and_then(|cell| cell.downcast::<NSSegmentedCell>().ok())
        {
            cell.setAccessibilityValueDescription(self.labelForSegment(index).as_deref());
        }
        NSView::setNeedsDisplay(self, true);
    }

    /// Escolhe rótulos ou só ícones pela largura disponível e devolve a largura do controle.
    pub(super) fn update_available_width(&self, width: f64) -> f64 {
        let compact = width < SEGMENT_COMPACT_THRESHOLD;
        if self.ivars().compact.replace(compact) != compact {
            NSView::setNeedsDisplay(self, true);
        }
        let total = if compact { 92.0 } else { 180.0 };
        let segment_w = (total - 2.0 * SEGMENT_PADDING - SEGMENT_GAP) / 2.0;
        for index in 0..2 {
            self.setWidth_forSegment(segment_w, index);
        }
        total
    }
}
