//! Design system da janela principal: tokens no estilo Tailwind traduzidos para AppKit.
//!
//! Três camadas, como num `tailwind.config` + variáveis CSS de tema:
//! 1. **Paleta**: escalas 50…950 (`ZINC` neutra, `BLUE` de acento e `GREEN`/`AMBER`/`RED`
//!    de estado), com os valores da paleta padrão do Tailwind CSS v3 (licença MIT).
//! 2. **Papéis semânticos**: `Color` com uma cor para Aqua e outra para Dark Aqua, escolhidas
//!    na paleta (`BACKGROUND`, `SURFACE`, `BORDER`, `TEXT_*`, `ACCENT*`, `SUCCESS`…).
//!    Os componentes usam só os papéis, nunca a paleta nem cores soltas.
//! 3. **Escalas**: espaçamento em múltiplos de 4 pt, raios, tipografia, bordas e sombra.
//!
//! O contraste aumentado do macOS dobra a opacidade das bordas (`Color::border`) e contorna
//! as placas selecionadas (`apply_plate_contrast`). A referência completa, com as tabelas
//! por grupo, fica em `docs/design/2026-12-16-design-system/README.md`.

use std::cell::Cell;
use std::ptr::NonNull;

use crate::model::SessionHealthState;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBezierPath,
    NSButton, NSButtonType, NSCellImagePosition, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSFocusRingType, NSFont,
    NSFontAttributeName, NSFontWeight, NSFontWeightBold, NSFontWeightMedium, NSFontWeightRegular,
    NSFontWeightSemibold, NSForegroundColorAttributeName, NSGraphicsContext, NSImage,
    NSImageSymbolConfiguration, NSSegmentStyle, NSSegmentSwitchTracking, NSSegmentedCell,
    NSSegmentedControl, NSShadow, NSStringDrawing, NSTrackingArea, NSTrackingAreaOptions, NSView,
    NSWorkspace,
};
use objc2_app_kit::{NSBox, NSTextField, NSTextFieldBezelStyle, NSWindow};
use objc2_foundation::{
    ns_string, MainThreadMarker, NSArray, NSDictionary, NSInsetRect, NSPoint, NSPointInRect,
    NSRect, NSSize, NSString,
};
use objc2_web_kit::WKWebView;

// ---------------------------------------------------------------------------
// 1. Paleta

/// Uma escala de 11 passos (50, 100, 200 … 900, 950) em sRGB `0xRRGGBB`.
#[derive(Clone, Copy)]
struct Scale([u32; 11]);

impl Scale {
    /// Passo da escala; um passo inexistente não compila (a avaliação é em `const`).
    const fn at(self, step: u16) -> u32 {
        let index = match step {
            50 => 0,
            100 => 1,
            200 => 2,
            300 => 3,
            400 => 4,
            500 => 5,
            600 => 6,
            700 => 7,
            800 => 8,
            900 => 9,
            950 => 10,
            _ => panic!("passo fora da escala 50…950"),
        };
        self.0[index]
    }
}

const WHITE: u32 = 0xffffff;
const ZINC: Scale = Scale([
    0xfafafa, 0xf4f4f5, 0xe4e4e7, 0xd4d4d8, 0xa1a1aa, 0x71717a, 0x52525b, 0x3f3f46, 0x27272a,
    0x18181b, 0x09090b,
]);
const BLUE: Scale = Scale([
    0xeff6ff, 0xdbeafe, 0xbfdbfe, 0x93c5fd, 0x60a5fa, 0x3b82f6, 0x2563eb, 0x1d4ed8, 0x1e40af,
    0x1e3a8a, 0x172554,
]);
const GREEN: Scale = Scale([
    0xf0fdf4, 0xdcfce7, 0xbbf7d0, 0x86efac, 0x4ade80, 0x22c55e, 0x16a34a, 0x15803d, 0x166534,
    0x14532d, 0x052e16,
]);
const AMBER: Scale = Scale([
    0xfffbeb, 0xfef3c7, 0xfde68a, 0xfcd34d, 0xfbbf24, 0xf59e0b, 0xd97706, 0xb45309, 0x92400e,
    0x78350f, 0x451a03,
]);
const RED: Scale = Scale([
    0xfef2f2, 0xfee2e2, 0xfecaca, 0xfca5a5, 0xf87171, 0xef4444, 0xdc2626, 0xb91c1c, 0x991b1b,
    0x7f1d1d, 0x450a0a,
]);

/// `over` a `alpha` sobre `base`, já composto (para fundos que não podem ser translúcidos).
const fn mix(base: u32, over: u32, alpha: f64) -> u32 {
    let mut out = 0;
    let mut shift = 0;
    while shift <= 16 {
        let b = ((base >> shift) & 0xff) as f64;
        let o = ((over >> shift) & 0xff) as f64;
        let c = b + (o - b) * alpha + 0.5;
        out |= (c as u32) << shift;
        shift += 8;
    }
    out
}

// ---------------------------------------------------------------------------
// 2. Papéis semânticos (claro, escuro)

#[derive(Clone, Copy)]
pub(super) struct Color {
    light: (u32, f64),
    dark: (u32, f64),
}

/// Papel opaco: o mesmo papel com um passo da paleta em cada aparência.
const fn solid(light: u32, dark: u32) -> Color {
    Color {
        light: (light, 1.0),
        dark: (dark, 1.0),
    }
}

/// Papel translúcido, como `bg-zinc-950/5` no Tailwind: acompanha o fundo por baixo.
const fn tint(light: (u32, f64), dark: (u32, f64)) -> Color {
    Color { light, dark }
}

// Superfícies
/// Fundo da janela e da Grade (atrás dos quadros).
pub(super) const BACKGROUND: Color = solid(ZINC.at(100), ZINC.at(950));
/// Barra superior, cabeçalho dos quadros e controles com contorno.
pub(super) const SURFACE: Color = solid(WHITE, ZINC.at(900));
/// Fundo da barra lateral.
pub(super) const SURFACE_SIDEBAR: Color = solid(ZINC.at(50), ZINC.at(900));
/// Placa elevada: conta selecionada e segmento ativo.
pub(super) const SURFACE_RAISED: Color = solid(WHITE, ZINC.at(800));
/// Cabeçalho do quadro selecionado: `surface` + `accent` a 8%/12%, já composto, para o véu
/// não vazar pelos cantos arredondados.
pub(super) const SURFACE_SELECTED: Color = solid(
    mix(WHITE, BLUE.at(600), 0.08),
    mix(ZINC.at(900), BLUE.at(500), 0.12),
);

// Bordas (1 pt; o contraste aumentado dobra a opacidade)
/// Divisórias, contorno dos quadros e das placas.
pub(super) const BORDER: Color = tint((ZINC.at(950), 0.10), (WHITE, 0.10));
/// Contorno de controles (botão com borda, segmento ativo, campo de texto).
pub(super) const BORDER_STRONG: Color = tint((ZINC.at(950), 0.15), (WHITE, 0.15));

// Estados interativos (véus sobre qualquer superfície)
const HOVER: Color = tint((ZINC.at(950), 0.05), (WHITE, 0.06));
const PRESSED: Color = tint((ZINC.at(950), 0.10), (WHITE, 0.12));
/// Grupo atual na barra lateral.
pub(super) const SELECTED: Color = tint((ZINC.at(950), 0.05), (WHITE, 0.06));
/// Preenchimento discreto: tecla ⌘N e trilho do controle Foco/Grade.
pub(super) const MUTED: Color = tint((ZINC.at(950), 0.06), (WHITE, 0.08));

// Texto e ícones
pub(super) const TEXT_PRIMARY: Color = solid(ZINC.at(900), ZINC.at(50));
pub(super) const TEXT_SECONDARY: Color = solid(ZINC.at(600), ZINC.at(400));
/// Só ícones e indicadores (≥ 3:1), nunca texto.
pub(super) const TEXT_TERTIARY: Color = solid(ZINC.at(500), ZINC.at(500));
const TEXT_DISABLED: Color = tint((ZINC.at(950), 0.25), (WHITE, 0.25));

// Acento
/// Anel de foco, anel do quadro selecionado.
pub(super) const ACCENT: Color = solid(BLUE.at(600), BLUE.at(500));
/// Texto e ✓ de seleção sobre superfícies e sobre `accent-soft`.
pub(super) const ACCENT_TEXT: Color = solid(BLUE.at(700), BLUE.at(400));
/// Fundo do botão primário.
const ACCENT_FILL: Color = solid(BLUE.at(600), BLUE.at(600));
/// Fundo do botão destrutivo (texto `on-accent`).
const DANGER_FILL: Color = solid(RED.at(600), RED.at(600));
/// Tecla ⌘N da seleção.
pub(super) const ACCENT_SOFT: Color = tint((BLUE.at(600), 0.10), (BLUE.at(500), 0.15));
pub(super) const ON_ACCENT: Color = solid(WHITE, WHITE);

// Estado da sessão
pub(super) const SUCCESS: Color = solid(GREEN.at(700), GREEN.at(500));
pub(super) const WARNING: Color = solid(AMBER.at(700), AMBER.at(400));
pub(super) const DANGER: Color = solid(RED.at(600), RED.at(400));
pub(super) const WARNING_TEXT: Color = solid(AMBER.at(800), AMBER.at(300));
pub(super) const DANGER_TEXT: Color = solid(RED.at(700), RED.at(300));
pub(super) const WARNING_SOFT: Color = tint((AMBER.at(500), 0.15), (AMBER.at(400), 0.15));
pub(super) const DANGER_SOFT: Color = tint((RED.at(500), 0.12), (RED.at(400), 0.15));
pub(super) const SUCCESS_TEXT: Color = solid(GREEN.at(800), GREEN.at(400));
pub(super) const SUCCESS_SOFT: Color = tint((GREEN.at(500), 0.12), (GREEN.at(400), 0.15));
/// Texto sobre `danger` (contador de atenção).
const ON_DANGER: Color = solid(WHITE, ZINC.at(950));

/// Fundo dos monogramas dos jogos (texto sempre branco): passos 600/700 de oito matizes do
/// Tailwind (blue, violet, pink, green, red, slate, teal, amber), na ordem de `tokens.json`.
pub(super) const MONOGRAM_PALETTE: [u32; 8] = [
    0x1d4ed8, 0x6d28d9, 0xbe185d, 0x15803d, 0xb91c1c, 0x475569, 0x0f766e, 0xb45309,
];

// ---------------------------------------------------------------------------
// 3. Escalas

/// Espaçamento e tamanhos em múltiplos de 4 pt (`p-1` … `p-8` do Tailwind).
pub(super) const SPACE_1: f64 = 4.0;
pub(super) const SPACE_2: f64 = 8.0;
pub(super) const SPACE_3: f64 = 12.0;
pub(super) const SPACE_4: f64 = 16.0;
pub(super) const SPACE_5: f64 = 20.0;
pub(super) const SPACE_6: f64 = 24.0;
pub(super) const SPACE_8: f64 = 32.0;

/// Raios (`rounded-sm` … `rounded-xl`); `rounded-full` é `radius_full(altura)`.
pub(super) const RADIUS_SM: f64 = 4.0;
pub(super) const RADIUS_MD: f64 = 6.0;
pub(super) const RADIUS_LG: f64 = 8.0;
pub(super) const RADIUS_XL: f64 = 12.0;

pub(super) const fn radius_full(height: f64) -> f64 {
    height / 2.0
}

/// Tipografia: tamanhos em pt da fonte do sistema (SF Pro), com peso por `Weight`.
/// `xs` legendas, contadores e RAM; `sm` controles e nome no quadro; `base` nomes na lista;
/// `lg` título da barra superior. `2xs` só em etiquetas e monogramas.
pub(super) const TEXT_2XS: f64 = 10.0;
pub(super) const TEXT_XS: f64 = 11.0;
pub(super) const TEXT_SM: f64 = 12.0;
pub(super) const TEXT_BASE: f64 = 13.0;
pub(super) const TEXT_LG: f64 = 15.0;
/// Título das telas (Catálogo, Histórico, Nova aba, cofre, vínculo).
pub(super) const TEXT_XL: f64 = 18.0;

/// Ícones SF Symbols.
pub(super) const ICON_XS: f64 = 10.0;
pub(super) const ICON_SM: f64 = 12.0;
pub(super) const ICON_MD: f64 = 14.0;
pub(super) const ICON_LG: f64 = 16.0;

#[derive(Clone, Copy)]
pub(super) enum Weight {
    Regular,
    Medium,
    Semibold,
    Bold,
}

impl Weight {
    fn value(self) -> NSFontWeight {
        unsafe {
            match self {
                Weight::Regular => NSFontWeightRegular,
                Weight::Medium => NSFontWeightMedium,
                Weight::Semibold => NSFontWeightSemibold,
                Weight::Bold => NSFontWeightBold,
            }
        }
    }
}

pub(super) fn font(size: f64, weight: Weight) -> Retained<NSFont> {
    NSFont::systemFontOfSize_weight(size, weight.value())
}

/// Algarismos de largura fixa (`tabular-nums`): contadores, RAM e ⌘N.
pub(super) fn font_tabular(size: f64, weight: Weight) -> Retained<NSFont> {
    NSFont::monospacedDigitSystemFontOfSize_weight(size, weight.value())
}

/// Escala tipográfica das telas: cada papel é um tamanho e um peso da escala acima.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Type {
    /// Título da tela ou do cartão: `xl` bold.
    Title,
    /// Título do painel lateral e nome do jogo no catálogo: `lg` semibold.
    Heading,
    /// Título de seção (Histórico): `base` semibold.
    Section,
    /// Rótulo de campo, título de linha e estado: `sm` medium.
    Label,
    /// Texto corrido, avisos e estados vazios: `sm` regular.
    Body,
    /// Legendas, detalhes e dicas: `xs` regular.
    Caption,
    /// Etiqueta de evento: `xs` semibold.
    CaptionStrong,
    /// Hora dos eventos: `xs` medium com algarismos de largura fixa.
    Tabular,
    /// Senha revelada: `base` medium monoespaçada.
    Mono,
}

impl Type {
    pub(super) fn font(self) -> Retained<NSFont> {
        match self {
            Type::Title => font(TEXT_XL, Weight::Bold),
            Type::Heading => font(TEXT_LG, Weight::Semibold),
            Type::Section => font(TEXT_BASE, Weight::Semibold),
            Type::Label => font(TEXT_SM, Weight::Medium),
            Type::Body => font(TEXT_SM, Weight::Regular),
            Type::Caption => font(TEXT_XS, Weight::Regular),
            Type::CaptionStrong => font(TEXT_XS, Weight::Semibold),
            Type::Tabular => font_tabular(TEXT_XS, Weight::Medium),
            Type::Mono => {
                NSFont::monospacedSystemFontOfSize_weight(TEXT_BASE, Weight::Medium.value())
            }
        }
    }

    /// Altura de uma linha do papel (para posicionar rótulos sem cortar descendentes).
    pub(super) const fn line_height(self) -> f64 {
        match self {
            Type::Title => SPACE_6,
            Type::Heading | Type::Mono => SPACE_5,
            Type::Section
            | Type::Label
            | Type::Body
            | Type::Caption
            | Type::CaptionStrong
            | Type::Tabular => SPACE_4,
        }
    }
}

/// Tom de avisos, faixas e estados (`bg-*-500/15`, borda e texto do mesmo matiz).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Tone {
    Neutral,
    Info,
    Success,
    Warning,
    Danger,
}

impl Tone {
    /// Fundo do aviso: véu do tom sobre a superfície.
    pub(super) fn fill(self) -> Color {
        match self {
            Tone::Neutral => MUTED,
            Tone::Info => ACCENT_SOFT,
            Tone::Success => SUCCESS_SOFT,
            Tone::Warning => WARNING_SOFT,
            Tone::Danger => DANGER_SOFT,
        }
    }

    /// Contorno do aviso (1 pt): o indicador do tom, ou `border` no neutro.
    pub(super) fn border(self) -> Color {
        match self {
            Tone::Neutral => BORDER,
            Tone::Info => ACCENT,
            Tone::Success => SUCCESS,
            Tone::Warning => WARNING,
            Tone::Danger => DANGER,
        }
    }

    /// Texto sobre o aviso, ou texto de estado solto (≥ 4,5:1 nos dois temas).
    pub(super) fn text(self) -> Color {
        match self {
            Tone::Neutral => TEXT_SECONDARY,
            Tone::Info => TEXT_PRIMARY,
            Tone::Success => SUCCESS_TEXT,
            Tone::Warning => WARNING_TEXT,
            Tone::Danger => DANGER_TEXT,
        }
    }
}

/// Cartão (`bg-white border rounded-xl` / `rounded-lg`): telas sobrepostas, fichas do catálogo
/// e linhas do Histórico. Refeito quando o contraste aumentado muda.
pub(super) fn style_card(card: &NSBox, radius: f64) {
    card.setFillColor(&SURFACE.color());
    card.setBorderWidth(BORDER_WIDTH);
    card.setBorderColor(&BORDER.border());
    card.setCornerRadius(radius);
}

/// Aviso com o tom dado: fundo e contorno no `box`, texto no rótulo.
pub(super) fn style_notice(notice: &NSBox, label: &NSTextField, tone: Tone) {
    notice.setFillColor(&tone.fill().color());
    notice.setBorderWidth(BORDER_WIDTH);
    notice.setBorderColor(&tone.border().with_alpha(0.45, 0.45).border());
    notice.setCornerRadius(RADIUS_LG);
    label.setTextColor(Some(&tone.text().color()));
}

/// Campo de texto (`h-7 rounded-md border`): fonte `base`, texto primário e o contorno
/// arredondado do sistema, que já desenha o anel de foco.
pub(super) fn style_text_field(field: &NSTextField) {
    field.setEditable(true);
    field.setSelectable(true);
    field.setBezeled(true);
    field.setBezelStyle(NSTextFieldBezelStyle::RoundedBezel);
    field.setDrawsBackground(true);
    field.setBackgroundColor(Some(&SURFACE.color()));
    field.setTextColor(Some(&TEXT_PRIMARY.color()));
    field.setFont(Some(&font(TEXT_BASE, Weight::Regular)));
}

/// Bordas e anel de foco (`border`, `ring-2`).
pub(super) const BORDER_WIDTH: f64 = 1.0;
pub(super) const FOCUS_WIDTH: f64 = 2.0;

/// Sombra sutil das placas elevadas (`shadow-sm`): 1 pt para baixo, desfoque de 2 pt.
const SHADOW_SM: Color = tint((ZINC.at(950), 0.08), (0x000000, 0.40));
const SHADOW_SM_BLUR: f64 = 2.0;

fn shadow_sm() -> Retained<NSShadow> {
    let shadow = NSShadow::new();
    // O deslocamento fica no sistema base (não invertido): y negativo é para baixo.
    shadow.setShadowOffset(NSSize::new(0.0, -1.0));
    shadow.setShadowBlurRadius(SHADOW_SM_BLUR);
    shadow.setShadowColor(Some(&SHADOW_SM.color()));
    shadow
}

/// Placa de seleção da barra lateral.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Plate {
    /// Grupo atual: véu `selected`; contorno só com contraste aumentado.
    Overlay,
    /// Conta selecionada: `surface-raised` com borda e `shadow-sm`.
    Raised,
}

/// Borda, sombra e contraste aumentado de uma placa; refeito quando a acessibilidade muda.
pub(super) fn style_plate(plate: &NSBox, kind: Plate) {
    let increased = increased_contrast();
    let bordered = increased || kind == Plate::Raised;
    plate.setBorderWidth(if bordered { BORDER_WIDTH } else { 0.0 });
    if bordered {
        plate.setBorderColor(&if increased { TEXT_TERTIARY } else { BORDER }.color());
    }
    if kind == Plate::Raised {
        plate.setWantsLayer(true);
        plate.setShadow(Some(&shadow_sm()));
    }
}

// ---------------------------------------------------------------------------
// Métricas da janela e dos componentes, compostas a partir das escalas.

pub(super) const MIN_WINDOW_WIDTH: f64 = 860.0;
pub(super) const MIN_WINDOW_HEIGHT: f64 = 540.0;
/// Altura de controles e alvos (`h-7`).
pub(super) const CONTROL_HEIGHT: f64 = 7.0 * SPACE_1;
pub(super) const GRID_PADDING: f64 = SPACE_2;
pub(super) const GRID_GAP: f64 = SPACE_2;
pub(super) const GRID_TILE_HEADER_HEIGHT: f64 = CONTROL_HEIGHT;
pub(super) const GRID_TILE_BORDER_INSET: f64 = BORDER_WIDTH;
pub(super) const GRID_TILE_RADIUS: f64 = RADIUS_LG;
const SEGMENT_COMPACT_THRESHOLD: f64 = 720.0;
const SEGMENT_PADDING: f64 = 2.0;
const SEGMENT_GAP: f64 = 2.0;
const MARK_SIZE: f64 = 8.0;
const BADGE_HEIGHT: f64 = SPACE_4;

pub(super) fn monogram_color(index: usize) -> Retained<NSColor> {
    let rgb = MONOGRAM_PALETTE[index % MONOGRAM_PALETTE.len()];
    solid(rgb, rgb).color()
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
        tint((self.light.0, light), (self.dark.0, dark))
    }

    /// Para bordas e divisórias: com contraste aumentado, a opacidade dobra.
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

/// Placa elevada (`bg-white shadow-sm border`): fundo `surface-raised`, sombra e contorno.
fn draw_raised(rect: NSRect, radius: f64) {
    NSGraphicsContext::saveGraphicsState_class();
    shadow_sm().set();
    draw_pill(rect, radius, &SURFACE_RAISED.color());
    NSGraphicsContext::restoreGraphicsState_class();
    draw_border(rect, radius, BORDER_WIDTH, &BORDER_STRONG.border());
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
    // Sem `clipsToBounds` (padrão desde o macOS 14), `visibleRect` passa dos limites da vista:
    // sem o teste de `bounds`, todo botão da janela pintava `hover` ao mesmo tempo.
    (NSPointInRect(point, view.bounds()) && NSPointInRect(point, view.visibleRect()))
        .then_some(point)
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
    /// Botão de ícone ou texto sem fundo (barra lateral, barra superior).
    Borderless,
    /// Alternável (painéis abertos na barra superior).
    Toggle,
    /// Secundário: placa `surface-raised` com contorno e `shadow-sm`.
    Bordered,
    /// Ação principal: `accent-fill` com texto `on-accent`.
    Primary,
    /// Ação destrutiva: `danger-fill` com texto `on-accent`.
    Destructive,
}

impl ButtonStyle {
    /// Cor do título de texto de cada variante.
    fn title_color(self) -> Color {
        match self {
            ButtonStyle::Primary | ButtonStyle::Destructive => ON_ACCENT,
            ButtonStyle::Bordered => TEXT_PRIMARY,
            ButtonStyle::Borderless | ButtonStyle::Toggle => TEXT_SECONDARY,
        }
    }
}

/// Opacidade de controles desabilitados (`disabled:opacity-50`).
const DISABLED_OPACITY: f64 = 0.5;

pub(super) struct ButtonIvars {
    style: Cell<ButtonStyle>,
    attention: Cell<usize>,
    /// Cor do título, reaplicada quando o título muda.
    title_color: Cell<Option<Color>>,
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
            let style = self.ivars().style.get();
            let selected = style == ButtonStyle::Toggle && self.state() == NSControlStateValueOn;
            let pressed = self.isEnabled() && self.cell().is_some_and(|cell| cell.isHighlighted());
            if style == ButtonStyle::Primary {
                draw_pill(rect, RADIUS_MD, &ACCENT_FILL.color());
            } else if style == ButtonStyle::Destructive {
                draw_pill(rect, RADIUS_MD, &DANGER_FILL.color());
            } else if style == ButtonStyle::Bordered {
                // A sombra fica dentro dos limites: a placa encolhe 1 pt embaixo.
                let mut plate = rect;
                plate.size.height -= BORDER_WIDTH;
                if self.isFlipped() {
                    draw_raised(plate, RADIUS_MD);
                } else {
                    plate.origin.y += BORDER_WIDTH;
                    draw_raised(plate, RADIUS_MD);
                }
            }
            if selected || pressed {
                draw_pill(rect, RADIUS_MD, &PRESSED.color());
            } else if self.isEnabled()
                && matches!(style, ButtonStyle::Toggle | ButtonStyle::Borderless)
                && NSEvent::pressedMouseButtons() == 0
                && hovered_point(self).is_some()
            {
                draw_pill(rect, RADIUS_MD, &HOVER.color());
            }
            unsafe { let _: () = msg_send![super(self), drawRect: dirty]; }
            if selected {
                draw_mark(rect.origin.x + 6.0, rect.mid().y);
            }
            let attention = self.ivars().attention.get();
            if attention > 0 {
                let font = font_tabular(TEXT_2XS, Weight::Bold);
                let text = Text::new(NSString::from_str(&attention.to_string()), &font, ON_DANGER);
                let width = (text.size.width + SPACE_2).max(BADGE_HEIGHT);
                let badge = NSRect::new(
                    NSPoint::new(rect.max().x - width - SPACE_1, rect.mid().y - BADGE_HEIGHT / 2.0),
                    NSSize::new(width, BADGE_HEIGHT),
                );
                draw_pill(badge, radius_full(BADGE_HEIGHT), &DANGER.color());
                text.draw(badge.mid().x - text.size.width / 2.0, badge.mid().y);
            }
            draw_focus(self, RADIUS_MD);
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

        // Um título novo chega sem atributos: a cor da variante volta a ser aplicada.
        #[unsafe(method(setTitle:))]
        fn set_title(&self, title: &NSString) {
            unsafe { let _: () = msg_send![super(self), setTitle: title]; }
            if let Some(color) = self.ivars().title_color.get() {
                title_color(self, color);
            }
        }

        #[unsafe(method(setEnabled:))]
        fn set_enabled(&self, enabled: bool) {
            unsafe { let _: () = msg_send![super(self), setEnabled: enabled]; }
            // Só os botões de texto apagam inteiros; os de ícone já esmaecem a imagem.
            if self.ivars().title_color.get().is_some() {
                self.setAlphaValue(if enabled { 1.0 } else { DISABLED_OPACITY });
            }
        }
    }
);

impl Button {
    pub(super) fn new(mtm: MainThreadMarker, frame: NSRect, style: ButtonStyle) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ButtonIvars {
            style: Cell::new(style),
            attention: Cell::new(0),
            title_color: Cell::new(None),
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
        self.setContentTintColor(Some(
            &if open { TEXT_PRIMARY } else { TEXT_SECONDARY }.color(),
        ));
        NSView::setNeedsDisplay(self, true);
    }

    /// Botão de texto das telas: título `sm` medium na cor da variante, altura `h-7`.
    pub(super) fn text(
        mtm: MainThreadMarker,
        title: &str,
        frame: NSRect,
        style: ButtonStyle,
    ) -> Retained<Self> {
        let button = Self::new(mtm, frame, style);
        button.setFont(Some(&font(TEXT_SM, Weight::Medium)));
        button.set_title_color(style.title_color());
        button.setTitle(&NSString::from_str(title));
        button
    }

    /// Troca a variante (ex.: **Abrir no navegador** vira primário quando a página falha).
    pub(super) fn set_style(&self, style: ButtonStyle) {
        if self.ivars().style.replace(style) != style {
            self.set_title_color(style.title_color());
            NSView::setNeedsDisplay(self, true);
        }
    }

    /// Largura do botão de texto: título + `px-3` de cada lado, arredondada a 4 pt.
    pub(super) fn fitting_width(&self) -> f64 {
        let font = self.font().unwrap_or_else(|| font(TEXT_SM, Weight::Medium));
        let title = Text::new(self.title(), &font, TEXT_PRIMARY);
        ((title.size.width + 2.0 * SPACE_3) / SPACE_1).ceil() * SPACE_1
    }

    pub(super) fn set_title_color(&self, color: Color) {
        self.ivars().title_color.set(Some(color));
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
        SessionHealthState::Active => ("circle.fill", SUCCESS),
        SessionHealthState::Connecting => ("diamond.fill", TEXT_TERTIARY),
        SessionHealthState::Reconnecting { .. } => ("circle.inset.filled", WARNING),
        SessionHealthState::AttentionRequired { .. } => ("triangle.fill", DANGER),
        SessionHealthState::Closed => ("circle", TEXT_TERTIARY),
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
            draw_pill(track, RADIUS_LG, &MUTED.color());
            let segment_w = (track.size.width - 2.0 * SEGMENT_PADDING - SEGMENT_GAP) / 2.0;
            let hovered = hovered_point(self);
            let pressed = self.ivars().tracking_click.get();
            let font = font(TEXT_SM, Weight::Medium);
            for index in 0..2 {
                let rect = NSRect::new(
                    NSPoint::new(track.origin.x + SEGMENT_PADDING + index as f64 * (segment_w + SEGMENT_GAP), track.origin.y + SEGMENT_PADDING),
                    NSSize::new(segment_w, track.size.height - 2.0 * SEGMENT_PADDING),
                );
                let enabled = self.isEnabled() && self.isEnabledForSegment(index);
                let selected = self.isSelectedForSegment(index);
                if selected {
                    draw_raised(rect, RADIUS_MD);
                }
                if enabled && hovered.is_some_and(|point| NSPointInRect(point, rect)) {
                    if pressed {
                        draw_pill(rect, RADIUS_MD, &PRESSED.color());
                    } else if !selected && NSEvent::pressedMouseButtons() == 0 {
                        draw_pill(rect, RADIUS_MD, &HOVER.color());
                    }
                }
                let color = if !enabled { TEXT_DISABLED } else if selected { TEXT_PRIMARY } else { TEXT_SECONDARY };
                let Some(icon) = self.imageForSegment(index) else { continue; };
                let text = (!self.ivars().compact.get())
                    .then(|| self.labelForSegment(index))
                    .flatten()
                    .map(|label| Text::new(label, &font, color));
                let icon_w = icon.size().width;
                let text_w = text.as_ref().map_or(0.0, |text| text.size.width + SPACE_1);
                let mark_slot = MARK_SIZE + SPACE_1;
                let x = rect.mid().x - (mark_slot + icon_w + text_w) / 2.0;
                if selected {
                    draw_mark(x, rect.mid().y);
                }
                draw_symbol(&icon, color, x + mark_slot, rect.mid().y);
                if let Some(text) = text {
                    text.draw(x + mark_slot + icon_w + SPACE_1, rect.mid().y);
                }
            }
            draw_focus(self, RADIUS_LG);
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
                symbol(name, label, ICON_MD, unsafe { NSFontWeightRegular }).as_deref(),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Composição sRGB de `(rgb, alfa)` sobre um fundo opaco, como o AppKit desenha.
    fn over((rgb, alpha): (u32, f64), base: [f64; 3]) -> [f64; 3] {
        let channel = |shift: u32| f64::from((rgb >> shift) & 0xff) / 255.0;
        let top = [channel(16), channel(8), channel(0)];
        [0, 1, 2].map(|i| base[i] + (top[i] - base[i]) * alpha)
    }

    fn luminance(rgb: [f64; 3]) -> f64 {
        let lin = |c: f64| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2])
    }

    fn ratio(a: [f64; 3], b: [f64; 3]) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    /// Resolve uma pilha de camadas (a primeira opaca) numa aparência.
    fn stack(layers: &[Color], dark: bool) -> [f64; 3] {
        layers.iter().fold([0.0; 3], |base, color| {
            over(if dark { color.dark } else { color.light }, base)
        })
    }

    /// WCAG 2.x: texto ≥ 4,5:1; ícones e indicadores ≥ 3:1 (#273 § 3), claro e escuro.
    #[test]
    fn roles_meet_wcag_contrast_in_both_appearances() {
        let surfaces: [&[Color]; 6] = [
            &[BACKGROUND],
            &[SURFACE],
            &[SURFACE_SIDEBAR],
            &[SURFACE_SIDEBAR, SELECTED],
            &[SURFACE_RAISED],
            &[SURFACE_SELECTED],
        ];
        let mut pairs: Vec<(&str, Color, Vec<Color>, f64)> = Vec::new();
        for surface in surfaces {
            for (name, fg) in [
                ("text-primary", TEXT_PRIMARY),
                ("text-secondary", TEXT_SECONDARY),
            ] {
                pairs.push((name, fg, surface.to_vec(), 4.5));
            }
            for (name, fg) in [
                ("text-tertiary", TEXT_TERTIARY),
                ("accent", ACCENT),
                ("success", SUCCESS),
                ("warning", WARNING),
                ("danger", DANGER),
            ] {
                pairs.push((name, fg, surface.to_vec(), 3.0));
            }
            pairs.push(("accent-text", ACCENT_TEXT, surface.to_vec(), 4.5));
        }
        // Peças compostas: ⌘N, etiquetas de estado, botões e o contador de atenção.
        for base in [SURFACE, SURFACE_SIDEBAR, SURFACE_RAISED, SURFACE_SELECTED] {
            pairs.push(("⌘N", TEXT_SECONDARY, vec![base, MUTED], 4.5));
            pairs.push(("⌘N selecionado", ACCENT_TEXT, vec![base, ACCENT_SOFT], 4.5));
            pairs.push((
                "etiqueta aviso",
                WARNING_TEXT,
                vec![base, WARNING_SOFT],
                4.5,
            ));
            pairs.push(("etiqueta erro", DANGER_TEXT, vec![base, DANGER_SOFT], 4.5));
        }
        pairs.push(("botão primário", ON_ACCENT, vec![ACCENT_FILL], 4.5));
        pairs.push(("botão destrutivo", ON_ACCENT, vec![DANGER_FILL], 4.5));
        // Avisos das telas: texto do tom sobre o véu do tom, em cartões e no fundo.
        for base in [BACKGROUND, SURFACE] {
            for tone in [
                Tone::Neutral,
                Tone::Info,
                Tone::Success,
                Tone::Warning,
                Tone::Danger,
            ] {
                pairs.push(("aviso", tone.text(), vec![base, tone.fill()], 4.5));
                pairs.push(("texto de estado", tone.text(), vec![base], 4.5));
            }
        }
        pairs.push(("contador de atenção", ON_DANGER, vec![DANGER], 4.5));

        let mut failures = Vec::new();
        for dark in [false, true] {
            for (name, fg, bg, min) in &pairs {
                let back = stack(bg, dark);
                let value = ratio(over(if dark { fg.dark } else { fg.light }, back), back);
                if value < *min {
                    failures.push(format!(
                        "{name} {} sobre {:?}: {value:.2} < {min}",
                        if dark { "escuro" } else { "claro" },
                        back.map(|c| (c * 255.0).round() as u8),
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn monograms_keep_white_text_readable() {
        for rgb in MONOGRAM_PALETTE {
            let back = over((rgb, 1.0), [0.0; 3]);
            assert!(ratio([1.0; 3], back) >= 4.5, "{rgb:06x}");
        }
    }

    #[test]
    fn spacing_scale_is_multiple_of_four() {
        for value in [
            SPACE_1,
            SPACE_2,
            SPACE_3,
            SPACE_4,
            SPACE_5,
            SPACE_6,
            SPACE_8,
            CONTROL_HEIGHT,
            RADIUS_SM,
            RADIUS_LG,
            RADIUS_XL,
        ] {
            assert_eq!(value % 4.0, 0.0, "{value}");
        }
        assert_eq!(mix(WHITE, 0x000000, 0.5), 0x808080);
        assert_eq!(ZINC.at(950), 0x09090b);
    }
}
