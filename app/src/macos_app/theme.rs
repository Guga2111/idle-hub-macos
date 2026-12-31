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
use std::sync::atomic::{AtomicU8, Ordering};

use crate::model::SessionHealthState;
use crate::settings::DesignTheme;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AllocAnyThread, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBezierPath,
    NSButton, NSButtonType, NSCellImagePosition, NSColor, NSCompositingOperation,
    NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventModifierFlags, NSFocusRingType,
    NSFont, NSFontAttributeName, NSFontWeight, NSFontWeightBold, NSFontWeightMedium,
    NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName, NSGraphicsContext,
    NSImage, NSImageSymbolConfiguration, NSSegmentStyle, NSSegmentSwitchTracking, NSSegmentedCell,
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
// 0. Tema ativo de design (Linear Craft / Supabase Emerald / Claude Warm)

static ACTIVE_DESIGN_THEME: AtomicU8 = AtomicU8::new(0);

pub(super) fn active_design_theme() -> DesignTheme {
    DesignTheme::from_index(ACTIVE_DESIGN_THEME.load(Ordering::Relaxed) as usize)
}

pub(super) fn set_active_design_theme(theme: DesignTheme) {
    ACTIVE_DESIGN_THEME.store(theme.index() as u8, Ordering::Relaxed);
}

/// Amostras de cor `(canvas, surface, accent)` para os cartões de prévia em Ajustes.
#[allow(dead_code)]
pub(super) fn preview_swatches(theme: DesignTheme, dark: bool) -> (u32, u32, u32) {
    let p = preview_palette(theme, dark);
    (p.bg, p.raised, p.accent)
}

/// Paleta completa de prévia em miniatura para um tema na aparência atual.
#[derive(Clone, Copy)]
pub(super) struct ThemePreviewPalette {
    pub(super) bg: u32,
    pub(super) sidebar: u32,
    pub(super) surface: u32,
    pub(super) raised: u32,
    pub(super) border: (u32, f64),
    pub(super) accent: u32,
    pub(super) text_primary: u32,
    pub(super) text_secondary: u32,
}

pub(super) fn preview_palette(theme: DesignTheme, dark: bool) -> ThemePreviewPalette {
    let i = theme.index();
    let pick = |c: Color| if dark { c.dark[i] } else { c.light[i] };
    ThemePreviewPalette {
        bg: pick(BACKGROUND).0,
        sidebar: pick(SURFACE_SIDEBAR).0,
        surface: pick(SURFACE).0,
        raised: pick(SURFACE_RAISED).0,
        border: pick(BORDER_STRONG),
        accent: pick(ACCENT_FILL).0,
        text_primary: pick(TEXT_PRIMARY).0,
        text_secondary: pick(TEXT_SECONDARY).0,
    }
}

pub(super) fn swatch_color(rgb: u32) -> Retained<NSColor> {
    srgb((rgb, 1.0))
}

pub(super) fn swatch_color_alpha((rgb, alpha): (u32, f64)) -> Retained<NSColor> {
    srgb((rgb, alpha))
}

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
#[allow(dead_code)]
const ZINC: Scale = Scale([
    0xfafafa, 0xf4f4f5, 0xe4e4e7, 0xd4d4d8, 0xa1a1aa, 0x71717a, 0x52525b, 0x3f3f46, 0x27272a,
    0x18181b, 0x09090b,
]);

// Tema 0: Obsidiana (neutro escuro + cobalto técnico, sem fundo azulado)
const LINEAR_NEUTRAL: Scale = Scale([
    0xf8f9fa, 0xf1f2f4, 0xe4e6ea, 0xcfd3db, 0xa2a7b2, 0x717682, 0x4d525c, 0x353942, 0x1c1e24,
    0x121317, 0x0a0b0e,
]);
const LINEAR_INDIGO: Scale = Scale([
    0xeff6ff, 0xdbeafe, 0xbfdbfe, 0x93c5fd, 0x6ea8fe, 0x3b82f6, 0x2563eb, 0x1d4ed8, 0x1e40af,
    0x1e3a8a, 0x172554,
]);

// Tema 1: Supabase Emerald (ref. Supabase · shadcn.io/design)
const CARBON: Scale = Scale([
    0xf7f9f8, 0xeff2f1, 0xe2e7e5, 0xcad2cf, 0xa3a8a6, 0x717674, 0x4b524f, 0x343937, 0x222222,
    0x171717, 0x0f0f0f,
]);
const EMERALD: Scale = Scale([
    0xecfdf5, 0xd1fae5, 0xa7f3d0, 0x6ee7b7, 0x4ee09e, 0x34c785, 0x0e7c4d, 0x0a663f, 0x085233,
    0x064028, 0x032618,
]);

// Tema 2: Âmbar (Carvão quente + Cobre)
const WARM_STONE: Scale = Scale([
    0xfaf8f3, 0xf3efe6, 0xe8e2d5, 0xd4cbb9, 0xb5ada1, 0x7d756b, 0x575047, 0x3e3932, 0x2b2723,
    0x1f1c19, 0x151311,
]);
const TERRACOTTA: Scale = Scale([
    0xfef5f2, 0xfde7df, 0xfbd0c2, 0xf7b29c, 0xf09d7f, 0xd97757, 0xb04e2f, 0x963e22, 0x7c331c,
    0x632917, 0x3d170c,
]);

// Tema 3: GBA Clássico (Cartucho cinza-índigo no claro + Gabinete azul-marinho no escuro)
const GBA_SLATE: Scale = Scale([
    0xf6f7fb, 0xf0f1f6, 0xe3e5ef, 0xcbd0e2, 0xa6aec9, 0x5c637e, 0x495069, 0x333a54, 0x20253a,
    0x161928, 0x0e101a,
]);
const GBA_INDIGO: Scale = Scale([
    0xeef2ff, 0xe0e7ff, 0xc7d2fe, 0xa5b4fc, 0x8da0ff, 0x5c6ef8, 0x3b4cca, 0x2c3ab0, 0x243091,
    0x1d2675, 0x13194d,
]);

// Tema 4: Pokébola Arcade (Prata limpa no claro + Gabinete grafite puro + Vermelho Pokébola)
const POKERED_SLATE: Scale = Scale([
    0xf9f8f9, 0xf3f2f3, 0xe6e5e8, 0xd1d0d6, 0xabaab5, 0x676770, 0x505058, 0x373740, 0x222229,
    0x16161b, 0x0d0d10,
]);
const POKERED: Scale = Scale([
    0xfff1f2, 0xffe4e6, 0xfecdd3, 0xfda4af, 0xff7b89, 0xf43f5e, 0xc81e2b, 0xa81622, 0x8c131d,
    0x731018, 0x47090e,
]);

// Tema 5: Fliperama Neon (Branco técnico no claro + Gabinete escuro + Ciano elétrico)
const CYBER_SLATE: Scale = Scale([
    0xf6f9fc, 0xeef3f7, 0xdfe8f0, 0xc4d3e0, 0x9fb3c8, 0x5c6d82, 0x455468, 0x2f3c4f, 0x1c2333,
    0x121722, 0x0a0d14,
]);
const CYBER_CYAN: Scale = Scale([
    0xf0f9ff, 0xe0f2fe, 0xbae6fd, 0x7dd3fc, 0x56ccf2, 0x0ea5e9, 0x0369a1, 0x075985, 0x0c4a6e,
    0x0a3954, 0x062436,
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
const CYAN: Scale = Scale([
    0xecfeff, 0xcffafe, 0xa5f3fc, 0x67e8f9, 0x22d3ee, 0x06b6d4, 0x0891b2, 0x0e7490, 0x155e75,
    0x164e63, 0x083344,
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
// 2. Papéis semânticos (claro, escuro) para os 6 temas
// [Obsidiana, Esmeralda, Âmbar, GBA Clássico, Pokébola Arcade, Fliperama Neon]

const THEME_COUNT: usize = 6;

#[derive(Clone, Copy)]
pub(super) struct Color {
    light: [(u32, f64); THEME_COUNT],
    dark: [(u32, f64); THEME_COUNT],
}

/// Papel opaco igual nos 6 temas (ex.: semânticas de estado).
const fn solid(light: u32, dark: u32) -> Color {
    Color {
        light: [(light, 1.0); THEME_COUNT],
        dark: [(dark, 1.0); THEME_COUNT],
    }
}

/// Papel translúcido igual nos 6 temas.
const fn tint(light: (u32, f64), dark: (u32, f64)) -> Color {
    Color {
        light: [light; THEME_COUNT],
        dark: [dark; THEME_COUNT],
    }
}

/// Papel opaco específico por tema `[Obsidiana, Esmeralda, Âmbar, GBA, Pokébola, Neon]`.
const fn themed_solid(light: [u32; THEME_COUNT], dark: [u32; THEME_COUNT]) -> Color {
    Color {
        light: [
            (light[0], 1.0),
            (light[1], 1.0),
            (light[2], 1.0),
            (light[3], 1.0),
            (light[4], 1.0),
            (light[5], 1.0),
        ],
        dark: [
            (dark[0], 1.0),
            (dark[1], 1.0),
            (dark[2], 1.0),
            (dark[3], 1.0),
            (dark[4], 1.0),
            (dark[5], 1.0),
        ],
    }
}

/// Papel translúcido específico por tema `[Obsidiana, Esmeralda, Âmbar, GBA, Pokébola, Neon]`.
const fn themed_tint(light: [(u32, f64); THEME_COUNT], dark: [(u32, f64); THEME_COUNT]) -> Color {
    Color { light, dark }
}

// Superfícies
/// Fundo da janela e da Grade (atrás dos quadros).
pub(super) const BACKGROUND: Color = themed_solid(
    [
        LINEAR_NEUTRAL.at(100),
        CARBON.at(100),
        WARM_STONE.at(100),
        GBA_SLATE.at(100),
        POKERED_SLATE.at(100),
        CYBER_SLATE.at(100),
    ],
    [
        LINEAR_NEUTRAL.at(950),
        CARBON.at(950),
        WARM_STONE.at(950),
        GBA_SLATE.at(950),
        POKERED_SLATE.at(950),
        CYBER_SLATE.at(950),
    ],
);
/// Barra superior, cabeçalho dos quadros e controles com contorno.
pub(super) const SURFACE: Color = themed_solid(
    [WHITE, WHITE, 0xfcfbf7, WHITE, WHITE, WHITE],
    [
        LINEAR_NEUTRAL.at(900),
        CARBON.at(900),
        WARM_STONE.at(900),
        GBA_SLATE.at(900),
        POKERED_SLATE.at(900),
        CYBER_SLATE.at(900),
    ],
);
/// Fundo da barra lateral.
pub(super) const SURFACE_SIDEBAR: Color = themed_solid(
    [
        LINEAR_NEUTRAL.at(50),
        CARBON.at(50),
        WARM_STONE.at(50),
        GBA_SLATE.at(50),
        POKERED_SLATE.at(50),
        CYBER_SLATE.at(50),
    ],
    [
        LINEAR_NEUTRAL.at(900),
        CARBON.at(900),
        WARM_STONE.at(900),
        GBA_SLATE.at(900),
        POKERED_SLATE.at(900),
        CYBER_SLATE.at(900),
    ],
);
/// Placa elevada: conta selecionada e segmento ativo.
pub(super) const SURFACE_RAISED: Color = themed_solid(
    [WHITE, WHITE, 0xfcfbf7, WHITE, WHITE, WHITE],
    [
        LINEAR_NEUTRAL.at(800),
        CARBON.at(800),
        WARM_STONE.at(800),
        GBA_SLATE.at(800),
        POKERED_SLATE.at(800),
        CYBER_SLATE.at(800),
    ],
);
/// Cabeçalho do quadro selecionado: `surface` + `accent`, já composto.
pub(super) const SURFACE_SELECTED: Color = themed_solid(
    [
        mix(WHITE, LINEAR_INDIGO.at(600), 0.08),
        mix(WHITE, EMERALD.at(600), 0.08),
        mix(0xfcfbf7, TERRACOTTA.at(600), 0.08),
        mix(WHITE, GBA_INDIGO.at(600), 0.08),
        mix(WHITE, POKERED.at(600), 0.07),
        mix(WHITE, CYBER_CYAN.at(600), 0.08),
    ],
    [
        mix(LINEAR_NEUTRAL.at(900), LINEAR_INDIGO.at(500), 0.14),
        mix(CARBON.at(900), EMERALD.at(500), 0.12),
        mix(WARM_STONE.at(900), TERRACOTTA.at(500), 0.14),
        mix(GBA_SLATE.at(900), GBA_INDIGO.at(500), 0.15),
        mix(POKERED_SLATE.at(900), POKERED.at(500), 0.14),
        mix(CYBER_SLATE.at(900), CYBER_CYAN.at(500), 0.14),
    ],
);

// Bordas (1 pt; o contraste aumentado dobra a opacidade)
/// Divisórias, contorno dos quadros e das placas.
pub(super) const BORDER: Color = themed_tint(
    [
        (LINEAR_NEUTRAL.at(950), 0.10),
        (CARBON.at(950), 0.10),
        (WARM_STONE.at(950), 0.11),
        (GBA_SLATE.at(950), 0.16),
        (POKERED_SLATE.at(950), 0.15),
        (CYBER_SLATE.at(950), 0.16),
    ],
    [
        (0xc8d0ff, 0.11),
        (WHITE, 0.11),
        (0xf5e9da, 0.11),
        (0x8da0ff, 0.22),
        (0xf4f4f6, 0.18),
        (0x56ccf2, 0.22),
    ],
);
/// Contorno de controles (botão com borda, segmento ativo, campo de texto).
pub(super) const BORDER_STRONG: Color = themed_tint(
    [
        (LINEAR_NEUTRAL.at(950), 0.16),
        (CARBON.at(950), 0.16),
        (WARM_STONE.at(950), 0.17),
        (GBA_SLATE.at(950), 0.28),
        (POKERED_SLATE.at(950), 0.26),
        (CYBER_SLATE.at(950), 0.28),
    ],
    [
        (0xc8d0ff, 0.18),
        (WHITE, 0.17),
        (0xf5e9da, 0.18),
        (0x8da0ff, 0.36),
        (0xff7b89, 0.34),
        (0x56ccf2, 0.36),
    ],
);

// Estados interativos (véus sobre qualquer superfície)
const HOVER: Color = themed_tint(
    [
        (LINEAR_NEUTRAL.at(950), 0.05),
        (CARBON.at(950), 0.05),
        (WARM_STONE.at(950), 0.05),
        (GBA_INDIGO.at(700), 0.06),
        (POKERED.at(700), 0.06),
        (CYBER_CYAN.at(700), 0.06),
    ],
    [
        (0xdbe2ff, 0.07),
        (WHITE, 0.06),
        (0xf5e9da, 0.07),
        (0x8da0ff, 0.09),
        (0xff7b89, 0.09),
        (0x56ccf2, 0.09),
    ],
);
const PRESSED: Color = themed_tint(
    [
        (LINEAR_NEUTRAL.at(950), 0.10),
        (CARBON.at(950), 0.10),
        (WARM_STONE.at(950), 0.10),
        (GBA_INDIGO.at(700), 0.12),
        (POKERED.at(700), 0.12),
        (CYBER_CYAN.at(700), 0.12),
    ],
    [
        (0xdbe2ff, 0.13),
        (WHITE, 0.12),
        (0xf5e9da, 0.13),
        (0x8da0ff, 0.16),
        (0xff7b89, 0.16),
        (0x56ccf2, 0.16),
    ],
);
/// Grupo atual na barra lateral.
pub(super) const SELECTED: Color = themed_tint(
    [
        (LINEAR_INDIGO.at(600), 0.07),
        (EMERALD.at(600), 0.08),
        (TERRACOTTA.at(600), 0.08),
        (GBA_INDIGO.at(600), 0.09),
        (POKERED.at(600), 0.09),
        (CYBER_CYAN.at(600), 0.09),
    ],
    [
        (LINEAR_INDIGO.at(500), 0.12),
        (EMERALD.at(500), 0.12),
        (TERRACOTTA.at(500), 0.13),
        (GBA_INDIGO.at(500), 0.15),
        (POKERED.at(500), 0.15),
        (CYBER_CYAN.at(500), 0.15),
    ],
);
/// Preenchimento discreto: tecla ⌘N e trilho do controle Foco/Grade.
pub(super) const MUTED: Color = themed_tint(
    [
        (LINEAR_NEUTRAL.at(950), 0.06),
        (CARBON.at(950), 0.06),
        (WARM_STONE.at(950), 0.06),
        (GBA_SLATE.at(950), 0.07),
        (POKERED_SLATE.at(950), 0.07),
        (CYBER_SLATE.at(950), 0.07),
    ],
    [
        (0xc8d0ff, 0.08),
        (WHITE, 0.08),
        (0xf5e9da, 0.08),
        (0x8da0ff, 0.10),
        (0xf4f4f6, 0.09),
        (0x56ccf2, 0.10),
    ],
);

// Texto e ícones
pub(super) const TEXT_PRIMARY: Color = themed_solid(
    [
        LINEAR_NEUTRAL.at(900),
        CARBON.at(900),
        WARM_STONE.at(900),
        GBA_SLATE.at(900),
        POKERED_SLATE.at(900),
        CYBER_SLATE.at(900),
    ],
    [
        LINEAR_NEUTRAL.at(50),
        CARBON.at(50),
        WARM_STONE.at(50),
        GBA_SLATE.at(50),
        POKERED_SLATE.at(50),
        CYBER_SLATE.at(50),
    ],
);
pub(super) const TEXT_SECONDARY: Color = themed_solid(
    [
        LINEAR_NEUTRAL.at(600),
        CARBON.at(600),
        WARM_STONE.at(600),
        GBA_SLATE.at(600),
        POKERED_SLATE.at(600),
        CYBER_SLATE.at(600),
    ],
    [
        LINEAR_NEUTRAL.at(400),
        CARBON.at(400),
        WARM_STONE.at(400),
        GBA_SLATE.at(400),
        POKERED_SLATE.at(400),
        CYBER_SLATE.at(400),
    ],
);
/// Só ícones e indicadores (≥ 3:1), nunca texto.
pub(super) const TEXT_TERTIARY: Color = themed_solid(
    [
        LINEAR_NEUTRAL.at(500),
        CARBON.at(500),
        WARM_STONE.at(500),
        GBA_SLATE.at(500),
        POKERED_SLATE.at(500),
        CYBER_SLATE.at(500),
    ],
    [
        LINEAR_NEUTRAL.at(500),
        CARBON.at(500),
        WARM_STONE.at(500),
        0x7b84a3,
        0x80808c,
        0x768ba3,
    ],
);
const TEXT_DISABLED: Color = themed_tint(
    [
        (LINEAR_NEUTRAL.at(950), 0.25),
        (CARBON.at(950), 0.25),
        (WARM_STONE.at(950), 0.25),
        (GBA_SLATE.at(950), 0.28),
        (POKERED_SLATE.at(950), 0.28),
        (CYBER_SLATE.at(950), 0.28),
    ],
    [(WHITE, 0.25); THEME_COUNT],
);

// Acento
/// Anel de foco, anel do quadro selecionado.
pub(super) const ACCENT: Color = themed_solid(
    [
        LINEAR_INDIGO.at(600),
        EMERALD.at(600),
        TERRACOTTA.at(600),
        GBA_INDIGO.at(600),
        POKERED.at(600),
        CYBER_CYAN.at(600),
    ],
    [
        LINEAR_INDIGO.at(500),
        EMERALD.at(500),
        TERRACOTTA.at(500),
        GBA_INDIGO.at(500),
        POKERED.at(500),
        CYBER_CYAN.at(500),
    ],
);
/// Texto e ✓ de seleção sobre superfícies e sobre `accent-soft`.
pub(super) const ACCENT_TEXT: Color = themed_solid(
    [
        LINEAR_INDIGO.at(700),
        EMERALD.at(700),
        TERRACOTTA.at(700),
        GBA_INDIGO.at(700),
        POKERED.at(700),
        CYBER_CYAN.at(700),
    ],
    [
        LINEAR_INDIGO.at(400),
        EMERALD.at(400),
        TERRACOTTA.at(400),
        GBA_INDIGO.at(400),
        POKERED.at(400),
        CYBER_CYAN.at(400),
    ],
);
/// Fundo do botão primário (sempre contraste ≥ 4,5:1 com `ON_ACCENT` branco).
const ACCENT_FILL: Color = themed_solid(
    [
        LINEAR_INDIGO.at(600),
        EMERALD.at(600),
        TERRACOTTA.at(600),
        GBA_INDIGO.at(600),
        POKERED.at(600),
        CYBER_CYAN.at(600),
    ],
    [
        LINEAR_INDIGO.at(600),
        EMERALD.at(600),
        TERRACOTTA.at(600),
        GBA_INDIGO.at(600),
        POKERED.at(600),
        CYBER_CYAN.at(600),
    ],
);
/// Fundo do botão destrutivo (texto `on-accent`).
const DANGER_FILL: Color = solid(RED.at(600), RED.at(600));
/// Tecla ⌘N da seleção.
pub(super) const ACCENT_SOFT: Color = themed_tint(
    [
        (LINEAR_INDIGO.at(600), 0.10),
        (EMERALD.at(600), 0.11),
        (TERRACOTTA.at(600), 0.11),
        (GBA_INDIGO.at(600), 0.11),
        (POKERED.at(600), 0.11),
        (CYBER_CYAN.at(600), 0.11),
    ],
    [
        (LINEAR_INDIGO.at(500), 0.17),
        (EMERALD.at(500), 0.16),
        (TERRACOTTA.at(500), 0.18),
        (GBA_INDIGO.at(500), 0.18),
        (POKERED.at(500), 0.18),
        (CYBER_CYAN.at(500), 0.18),
    ],
);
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

// Sincronização de controles (Líder em âmbar/dourado e Seguidoras em ciano/teal)
pub(super) const SYNC_LEADER_BORDER: Color = solid(AMBER.at(500), AMBER.at(400));
pub(super) const SYNC_LEADER_SOFT: Color = tint((AMBER.at(500), 0.18), (AMBER.at(400), 0.20));
pub(super) const SYNC_LEADER_TEXT: Color = solid(AMBER.at(800), AMBER.at(200));
pub(super) const SYNC_LEADER_SURFACE: Color = themed_solid(
    [
        mix(WHITE, AMBER.at(500), 0.10),
        mix(WHITE, AMBER.at(500), 0.10),
        mix(0xfcfbf7, AMBER.at(500), 0.10),
        mix(WHITE, AMBER.at(500), 0.10),
        mix(WHITE, AMBER.at(500), 0.10),
        mix(WHITE, AMBER.at(500), 0.10),
    ],
    [
        mix(LINEAR_NEUTRAL.at(900), AMBER.at(400), 0.14),
        mix(CARBON.at(900), AMBER.at(400), 0.14),
        mix(WARM_STONE.at(900), AMBER.at(400), 0.14),
        mix(GBA_SLATE.at(900), AMBER.at(400), 0.14),
        mix(POKERED_SLATE.at(900), AMBER.at(400), 0.14),
        mix(CYBER_SLATE.at(900), AMBER.at(400), 0.14),
    ],
);
pub(super) const SYNC_FOLLOWER_BORDER: Color = solid(CYAN.at(600), CYAN.at(400));
pub(super) const SYNC_FOLLOWER_SOFT: Color = tint((CYAN.at(500), 0.16), (CYAN.at(400), 0.18));
pub(super) const SYNC_FOLLOWER_TEXT: Color = solid(CYAN.at(800), CYAN.at(200));
pub(super) const SYNC_FOLLOWER_SURFACE: Color = themed_solid(
    [
        mix(WHITE, CYAN.at(500), 0.08),
        mix(WHITE, CYAN.at(500), 0.08),
        mix(0xfcfbf7, CYAN.at(500), 0.08),
        mix(WHITE, CYAN.at(500), 0.08),
        mix(WHITE, CYAN.at(500), 0.08),
        mix(WHITE, CYAN.at(500), 0.08),
    ],
    [
        mix(LINEAR_NEUTRAL.at(900), CYAN.at(400), 0.12),
        mix(CARBON.at(900), CYAN.at(400), 0.12),
        mix(WARM_STONE.at(900), CYAN.at(400), 0.12),
        mix(GBA_SLATE.at(900), CYAN.at(400), 0.12),
        mix(POKERED_SLATE.at(900), CYAN.at(400), 0.12),
        mix(CYBER_SLATE.at(900), CYAN.at(400), 0.12),
    ],
);
/// Texto sobre `danger` (contador de atenção).
pub(super) const ON_DANGER: Color = themed_solid(
    [WHITE; THEME_COUNT],
    [
        LINEAR_NEUTRAL.at(950),
        CARBON.at(950),
        WARM_STONE.at(950),
        GBA_SLATE.at(950),
        POKERED_SLATE.at(950),
        CYBER_SLATE.at(950),
    ],
);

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
    if active_design_theme().is_arcade() {
        NSFont::monospacedSystemFontOfSize_weight(size, weight.value())
    } else {
        NSFont::systemFontOfSize_weight(size, weight.value())
    }
}

/// Algarismos de largura fixa (`tabular-nums`): contadores, RAM e ⌘N.
pub(super) fn font_tabular(size: f64, weight: Weight) -> Retained<NSFont> {
    if active_design_theme().is_arcade() {
        NSFont::monospacedSystemFontOfSize_weight(size, weight.value())
    } else {
        NSFont::monospacedDigitSystemFontOfSize_weight(size, weight.value())
    }
}

/// Raio adaptado ao tema ativo: cantos retos pixelados (`2–3 pt`) nos temas Arcade.
pub(super) fn radius(base: f64) -> f64 {
    if active_design_theme().is_arcade() {
        if base >= RADIUS_XL {
            3.0
        } else if base > 0.0 {
            2.0
        } else {
            0.0
        }
    } else {
        base
    }
}

/// Largura de borda adaptada ao tema ativo (`2 pt` nos temas Arcade, `1 pt` nos modernos).
pub(super) fn border_width() -> f64 {
    if active_design_theme().is_arcade() {
        2.0
    } else {
        BORDER_WIDTH
    }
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
/// e linhas do Histórico. Refeito quando o tema ou contraste aumentado muda.
pub(super) fn style_card(card: &NSBox, base_radius: f64) {
    let arcade = active_design_theme().is_arcade();
    card.setFillColor(&SURFACE.color());
    card.setBorderWidth(if arcade { 2.0 } else { BORDER_WIDTH });
    let border_color = if arcade {
        BORDER_STRONG.border()
    } else {
        BORDER.border()
    };
    card.setBorderColor(&border_color);
    card.setCornerRadius(radius(base_radius));
    if arcade {
        card.setWantsLayer(true);
        card.setShadow(Some(&pixel_shadow(2.5)));
    } else {
        card.setShadow(None);
    }
}

/// Tecla de atalho estilo Raycast (`⌘1`–`⌘4`): superfície discreta com hairline tátil.
pub(super) fn style_keycap(keycap: &NSBox, selected: bool) {
    let arcade = active_design_theme().is_arcade();
    keycap.setCornerRadius(radius(RADIUS_SM));
    keycap.setFillColor(&if selected { ACCENT_SOFT } else { MUTED }.color());
    keycap.setBorderWidth(if arcade { 1.5 } else { BORDER_WIDTH });
    let stroke = if selected {
        ACCENT.with_alpha(0.45, 0.50).border()
    } else {
        BORDER_STRONG.with_alpha(0.14, 0.16).border()
    };
    keycap.setBorderColor(&stroke);
}

/// Aviso com o tom dado: fundo e contorno no `box`, texto no rótulo.
pub(super) fn style_notice(notice: &NSBox, label: &NSTextField, tone: Tone) {
    notice.setFillColor(&tone.fill().color());
    notice.setBorderWidth(border_width());
    notice.setBorderColor(&tone.border().with_alpha(0.48, 0.48).border());
    notice.setCornerRadius(radius(RADIUS_LG));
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
    field.setBackgroundColor(Some(&SURFACE_RAISED.color()));
    field.setTextColor(Some(&TEXT_PRIMARY.color()));
    field.setFont(Some(&font(TEXT_BASE, Weight::Regular)));
}

/// Bordas e anel de foco (`border`, `ring-2`).
pub(super) const BORDER_WIDTH: f64 = 1.0;
pub(super) const FOCUS_WIDTH: f64 = 2.0;

/// Sombra sutil das placas elevadas (`shadow-sm`): 1 pt para baixo, desfoque de 2 pt.
const SHADOW_SM: Color = tint((ZINC.at(950), 0.08), (0x000000, 0.40));
const SHADOW_SM_BLUR: f64 = 2.0;
const PIXEL_SHADOW: Color = tint((0x000000, 0.30), (0x000000, 0.78));

fn pixel_shadow(offset: f64) -> Retained<NSShadow> {
    let shadow = NSShadow::new();
    shadow.setShadowOffset(NSSize::new(offset, -offset));
    shadow.setShadowBlurRadius(0.0);
    shadow.setShadowColor(Some(&PIXEL_SHADOW.color()));
    shadow
}

fn shadow_sm() -> Retained<NSShadow> {
    if active_design_theme().is_arcade() {
        return pixel_shadow(2.0);
    }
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

/// Borda, sombra e contraste aumentado de uma placa; refeito quando o tema ou acessibilidade muda.
pub(super) fn style_plate(plate: &NSBox, kind: Plate) {
    let arcade = active_design_theme().is_arcade();
    let increased = increased_contrast();
    let bordered = increased || arcade || kind == Plate::Raised;
    plate.setCornerRadius(radius(RADIUS_MD));
    plate.setBorderWidth(if bordered { border_width() } else { 0.0 });
    if bordered {
        let color = if increased {
            TEXT_TERTIARY.color()
        } else if arcade {
            BORDER_STRONG.border()
        } else {
            BORDER.border()
        };
        plate.setBorderColor(&color);
    }
    if kind == Plate::Raised {
        plate.setWantsLayer(true);
        plate.setShadow(Some(&shadow_sm()));
    } else {
        plate.setShadow(None);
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
        Self {
            light: self.light.map(|(rgb, _)| (rgb, light)),
            dark: self.dark.map(|(rgb, _)| (rgb, dark)),
        }
    }

    /// Para bordas e divisórias: com contraste aumentado, a opacidade dobra.
    pub(super) fn border(self) -> Retained<NSColor> {
        if increased_contrast() {
            Self {
                light: self.light.map(|(rgb, a)| (rgb, (a * 2.0).min(1.0))),
                dark: self.dark.map(|(rgb, a)| (rgb, (a * 2.0).min(1.0))),
            }
            .color()
        } else {
            self.color()
        }
    }

    pub(super) fn color(self) -> Retained<NSColor> {
        let lights = self.light.map(srgb);
        let darks = self.dark.map(srgb);
        let names =
            unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
        let provider = RcBlock::new(move |appearance: NonNull<NSAppearance>| {
            let best_match =
                unsafe { appearance.as_ref() }.bestMatchFromAppearancesWithNames(&names);
            let idx = active_design_theme().index();
            let resolved = if best_match.as_deref() == Some(unsafe { NSAppearanceNameDarkAqua }) {
                &darks[idx]
            } else {
                &lights[idx]
            };
            NonNull::from(&**resolved)
        });
        // As cores dos temas ficam retidas pelo bloco, que o NSColor copia.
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

/// Desenha um SF Symbol centralizado diretamente no retângulo do botão sem depender do
/// recorte interno do `NSButtonCell` sem borda (que cortava topo/base de símbolos altos
/// como `macwindow.on.rectangle`, `books.vertical`, `gearshape` e `arrow.triangle.2.circlepath`).
fn draw_tinted_symbol(image: &NSImage, tint: &NSColor, container: NSRect, alpha: f64) {
    let config =
        NSImageSymbolConfiguration::configurationWithPaletteColors(&NSArray::from_slice(&[tint]));
    let config = image
        .symbolConfiguration()
        .configurationByApplyingConfiguration(&config);
    let rendered = image.imageWithSymbolConfiguration(&config);
    let img: &NSImage = rendered.as_deref().unwrap_or(image);
    let size = img.size();
    if size.width <= 0.0 || size.height <= 0.0 {
        return;
    }
    let inset = if container.size.width >= 24.0 && container.size.height >= 24.0 {
        6.0
    } else {
        2.0
    };
    let max_w = (container.size.width - inset).max(1.0);
    let max_h = (container.size.height - inset).max(1.0);
    let scale = (max_w / size.width).min(max_h / size.height).min(1.0);
    let draw_w = size.width * scale;
    let draw_h = size.height * scale;
    let x = (container.mid().x - draw_w / 2.0).round();
    let y = (container.mid().y - draw_h / 2.0).round();
    unsafe {
        img.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
            NSRect::new(NSPoint::new(x, y), NSSize::new(draw_w, draw_h)),
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            alpha,
            true,
            None,
        );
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
fn draw_raised(rect: NSRect, base_radius: f64) {
    let r = radius(base_radius);
    let bw = border_width();
    NSGraphicsContext::saveGraphicsState_class();
    shadow_sm().set();
    draw_pill(rect, r, &SURFACE_RAISED.color());
    NSGraphicsContext::restoreGraphicsState_class();
    draw_border(rect, r, bw, &BORDER_STRONG.border());
}

fn draw_border(rect: NSRect, radius: f64, width: f64, color: &NSColor) {
    let r = (radius - width / 2.0).max(0.0);
    let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
        NSInsetRect(rect, width / 2.0, width / 2.0),
        r,
        r,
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
    /// Cor do título, reaplicada quando o título ou o tema muda.
    title_color: Cell<Option<Color>>,
    /// Papel semântico do ícone (recalculado ao vivo a cada drawRect, evitando cache de tema).
    icon_color: Cell<Option<Color>>,
    /// Especificação da fonte para alternar SF Pro <-> SF Mono ao trocar de tema.
    font_spec: Cell<Option<(f64, Weight)>>,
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
            let arcade = active_design_theme().is_arcade();
            let r = radius(RADIUS_MD);
            let bw = border_width();
            let selected = style == ButtonStyle::Toggle && self.state() == NSControlStateValueOn;
            let pressed = self.isEnabled() && self.cell().is_some_and(|cell| cell.isHighlighted());
            let mut content_rect = rect;
            let hovered = self.isEnabled()
                && NSEvent::pressedMouseButtons() == 0
                && hovered_point(self).is_some();
            if style == ButtonStyle::Primary {
                let mut plate = rect;
                if arcade && !pressed {
                    plate.size.width = (plate.size.width - 2.0).max(1.0);
                    plate.size.height = (plate.size.height - 2.0).max(1.0);
                    if !self.isFlipped() {
                        plate.origin.y += 2.0;
                    }
                    NSGraphicsContext::saveGraphicsState_class();
                    pixel_shadow(2.0).set();
                    draw_pill(plate, r, &ACCENT_FILL.color());
                    NSGraphicsContext::restoreGraphicsState_class();
                    draw_border(plate, r, bw, &ACCENT_TEXT.color());
                    content_rect = plate;
                } else {
                    draw_pill(plate, r, &ACCENT_FILL.color());
                    if hovered && !pressed {
                        draw_pill(plate, r, &srgb((WHITE, 0.08)));
                    } else if pressed {
                        draw_pill(plate, r, &srgb((0x000000, 0.14)));
                    }
                    if arcade {
                        draw_border(plate, r, bw, &ACCENT_TEXT.color());
                    }
                }
            } else if style == ButtonStyle::Destructive {
                draw_pill(rect, r, &DANGER_FILL.color());
                if hovered && !pressed {
                    draw_pill(rect, r, &srgb((WHITE, 0.08)));
                } else if pressed {
                    draw_pill(rect, r, &srgb((0x000000, 0.14)));
                }
                if arcade {
                    draw_border(rect, r, bw, &DANGER_TEXT.color());
                }
            } else if style == ButtonStyle::Bordered {
                // A sombra fica dentro dos limites: a placa encolhe embaixo (e à direita no Arcade).
                let mut plate = rect;
                let shrink = if arcade { 2.0 } else { BORDER_WIDTH };
                plate.size.height = (plate.size.height - shrink).max(1.0);
                if arcade {
                    plate.size.width = (plate.size.width - shrink).max(1.0);
                }
                if !self.isFlipped() {
                    plate.origin.y += shrink;
                }
                draw_raised(plate, RADIUS_MD);
                if hovered && !pressed {
                    draw_pill(plate, r, &HOVER.color());
                }
                content_rect = plate;
            }
            let icon_only =
                self.imagePosition() == NSCellImagePosition::ImageOnly && self.image().is_some();
            if selected {
                draw_pill(rect, r, &ACCENT_SOFT.color());
                draw_border(
                    rect,
                    r,
                    bw,
                    &ACCENT.with_alpha(0.55, 0.58).border(),
                );
            } else if pressed && !matches!(style, ButtonStyle::Primary | ButtonStyle::Destructive) {
                draw_pill(rect, r, &PRESSED.color());
            } else if hovered
                && matches!(style, ButtonStyle::Toggle | ButtonStyle::Borderless)
            {
                draw_pill(rect, r, &HOVER.color());
            }
            if icon_only {
                if let Some(image) = self.image() {
                    let tint = if selected {
                        ACCENT_TEXT.color()
                    } else if let Some(role) = self.ivars().icon_color.get() {
                        role.color()
                    } else {
                        self.contentTintColor()
                            .unwrap_or_else(|| TEXT_SECONDARY.color())
                    };
                    let alpha = if self.isEnabled() {
                        1.0
                    } else {
                        DISABLED_OPACITY
                    };
                    draw_tinted_symbol(&image, &tint, content_rect, alpha);
                }
            } else {
                unsafe { let _: () = msg_send![super(self), drawRect: dirty]; }
                if selected && !arcade && increased_contrast() {
                    draw_mark(rect.origin.x + 5.0, rect.mid().y);
                }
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
                let badge_r = if arcade { 2.0 } else { radius_full(BADGE_HEIGHT) };
                draw_pill(badge, badge_r, &DANGER.color());
                text.draw(badge.mid().x - text.size.width / 2.0, badge.mid().y);
            }
            draw_focus(self, r);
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
            NSView::setNeedsDisplay(self, true);
        }
    }
);

impl Button {
    pub(super) fn new(mtm: MainThreadMarker, frame: NSRect, style: ButtonStyle) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ButtonIvars {
            style: Cell::new(style),
            attention: Cell::new(0),
            title_color: Cell::new(None),
            icon_color: Cell::new(None),
            font_spec: Cell::new(None),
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
            NSView::setNeedsDisplay(self, true);
        }
        self.setAccessibilityLabel(Some(&NSString::from_str(label)));
    }

    pub(super) fn set_icon_color(&self, color: Color) {
        self.ivars().icon_color.set(Some(color));
        self.setContentTintColor(Some(&color.color()));
        NSView::setNeedsDisplay(self, true);
    }

    pub(super) fn set_themed_font(&self, size: f64, weight: Weight) {
        self.ivars().font_spec.set(Some((size, weight)));
        self.setFont(Some(&font(size, weight)));
        if let Some(color) = self.ivars().title_color.get() {
            title_color(self, color);
        }
        NSView::setNeedsDisplay(self, true);
    }

    pub(super) fn refresh_theme(&self) {
        if let Some((size, weight)) = self.ivars().font_spec.get() {
            self.setFont(Some(&font(size, weight)));
        }
        if let Some(color) = self.ivars().title_color.get() {
            title_color(self, color);
        }
        if let Some(color) = self.ivars().icon_color.get() {
            self.setContentTintColor(Some(&color.color()));
        }
        NSView::setNeedsDisplay(self, true);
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
        self.set_icon_color(if open { TEXT_PRIMARY } else { TEXT_SECONDARY });
        if self.title().length() > 0 {
            self.set_title_color(if open { ACCENT_TEXT } else { TEXT_SECONDARY });
        }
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
        button.set_themed_font(TEXT_SM, Weight::Medium);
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

/// Checkbox/interruptor customizado e temático (zero azul Aqua da Apple).
/// Adapta automaticamente cor do acento, cantos, bordas e fonte aos 6 temas.
pub(super) struct ToggleSwitchIvars {}

define_class!(
    #[unsafe(super = NSButton)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ToggleSwitchIvars]
    pub(super) struct ToggleSwitch;

    impl ToggleSwitch {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            let checked = self.state() == NSControlStateValueOn;
            let arcade = active_design_theme().is_arcade();
            let hovered = self.isEnabled() && hovered_point(self).is_some();
            let box_size = 18.0;
            let box_y = ((bounds.size.height - box_size) / 2.0).round();
            let box_rect = NSRect::new(NSPoint::new(1.0, box_y), NSSize::new(box_size, box_size));
            let box_r = if arcade { 2.0 } else { 5.0 };
            let bw = border_width();

            if checked {
                if arcade {
                    NSGraphicsContext::saveGraphicsState_class();
                    pixel_shadow(1.5).set();
                    draw_pill(box_rect, box_r, &ACCENT_FILL.color());
                    NSGraphicsContext::restoreGraphicsState_class();
                    draw_border(box_rect, box_r, bw, &ACCENT_TEXT.color());
                } else {
                    draw_pill(box_rect, box_r, &ACCENT_FILL.color());
                }
                if let Some(mark) =
                    symbol("checkmark", "", 11.0, unsafe { NSFontWeightBold })
                {
                    draw_tinted_symbol(&mark, &ON_ACCENT.color(), box_rect, 1.0);
                }
            } else {
                draw_pill(box_rect, box_r, &SURFACE_RAISED.color());
                if hovered {
                    draw_pill(box_rect, box_r, &HOVER.color());
                }
                let stroke = if hovered {
                    ACCENT.color()
                } else {
                    BORDER_STRONG.border()
                };
                draw_border(box_rect, box_r, bw, &stroke);
            }

            let label_font = font(TEXT_SM, Weight::Medium);
            let text = Text::new(
                self.title(),
                &label_font,
                if self.isEnabled() {
                    TEXT_PRIMARY
                } else {
                    TEXT_DISABLED
                },
            );
            text.draw(box_rect.max().x + SPACE_2, bounds.mid().y);
            draw_focus(self, box_r);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            NSView::setNeedsDisplay(self, true);
        }
    }
);

impl ToggleSwitch {
    pub(super) fn new(
        mtm: MainThreadMarker,
        title: &str,
        frame: NSRect,
        checked: bool,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ToggleSwitchIvars {});
        let btn: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        btn.setButtonType(NSButtonType::Switch);
        btn.setBordered(false);
        btn.setFocusRingType(NSFocusRingType::None);
        btn.setTitle(&NSString::from_str(title));
        btn.setState(if checked {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        add_tracking(&btn, false);
        btn
    }
}

/// Botão tracejado estilo shadcn/21st.dev ("+ Nova conta") no rodapé de cada card de jogo.
pub(super) struct DashedAddButtonIvars {}

define_class!(
    #[unsafe(super = NSButton)]
    #[thread_kind = MainThreadOnly]
    #[ivars = DashedAddButtonIvars]
    pub(super) struct DashedAddButton;

    impl DashedAddButton {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            let arcade = active_design_theme().is_arcade();
            let hovered = self.isEnabled() && hovered_point(self).is_some();
            let pressed = self.isEnabled() && self.cell().is_some_and(|c| c.isHighlighted());
            let r = radius(RADIUS_MD);
            let bw = if arcade { 1.5 } else { BORDER_WIDTH };

            if pressed {
                draw_pill(bounds, r, &PRESSED.color());
            } else if hovered {
                draw_pill(bounds, r, &HOVER.color());
            }

            let inset = NSInsetRect(bounds, bw / 2.0 + 0.5, bw / 2.0 + 0.5);
            let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                inset,
                (r - bw / 2.0).max(0.0),
                (r - bw / 2.0).max(0.0),
            );
            path.setLineWidth(bw);
            let pattern: [f64; 2] = if arcade { [4.0, 2.0] } else { [4.0, 3.0] };
            unsafe {
                path.setLineDash_count_phase(pattern.as_ptr(), 2, 0.0);
            }
            let stroke = if hovered {
                ACCENT.color()
            } else {
                BORDER_STRONG.border()
            };
            stroke.setStroke();
            path.stroke();

            // Mini caixa do ícone "+" à esquerda
            let icon_box_size = 18.0;
            let icon_box = NSRect::new(
                NSPoint::new(
                    bounds.origin.x + SPACE_2,
                    ((bounds.size.height - icon_box_size) / 2.0).round(),
                ),
                NSSize::new(icon_box_size, icon_box_size),
            );
            let icon_r = if arcade { 2.0 } else { 4.0 };
            draw_pill(icon_box, icon_r, &MUTED.color());
            let icon_tint = if hovered {
                ACCENT_TEXT.color()
            } else {
                TEXT_SECONDARY.color()
            };
            if let Some(plus) = symbol("plus", "", 10.0, unsafe { NSFontWeightSemibold }) {
                draw_tinted_symbol(&plus, &icon_tint, icon_box, 1.0);
            }

            let label_font = font(TEXT_XS, Weight::Medium);
            let text = Text::new(
                self.title(),
                &label_font,
                if hovered {
                    TEXT_PRIMARY
                } else {
                    TEXT_SECONDARY
                },
            );
            text.draw(icon_box.max().x + SPACE_2, bounds.mid().y);
            draw_focus(self, r);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            NSView::setNeedsDisplay(self, true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            NSView::setNeedsDisplay(self, true);
        }
    }
);

impl DashedAddButton {
    pub(super) fn new(mtm: MainThreadMarker, title: &str, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DashedAddButtonIvars {});
        let btn: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        btn.setBordered(false);
        btn.setFocusRingType(NSFocusRingType::None);
        btn.setTitle(&NSString::from_str(title));
        add_tracking(&btn, false);
        btn
    }
}

/// Força redesenho e re-aplicação de tema em todas as views nativas (exceto WKWebView).
pub(super) fn invalidate_subtree(view: &NSView) {
    if view.downcast_ref::<WKWebView>().is_some() {
        return;
    }
    if let Some(button) = view.downcast_ref::<Button>() {
        button.refresh_theme();
    } else {
        view.setNeedsDisplay(true);
    }
    for subview in view.subviews().to_vec() {
        invalidate_subtree(&subview);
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
            let arcade = active_design_theme().is_arcade();
            let track_r = radius(RADIUS_LG);
            let seg_r = radius(RADIUS_MD);
            draw_pill(track, track_r, &MUTED.color());
            draw_border(track, track_r, BORDER_WIDTH, &BORDER.border());
            let segment_w = (track.size.width - 2.0 * SEGMENT_PADDING - SEGMENT_GAP) / 2.0;
            let hovered = hovered_point(self);
            let pressed = self.ivars().tracking_click.get();
            for index in 0..2 {
                let rect = NSRect::new(
                    NSPoint::new(track.origin.x + SEGMENT_PADDING + index as f64 * (segment_w + SEGMENT_GAP), track.origin.y + SEGMENT_PADDING),
                    NSSize::new(segment_w, track.size.height - 2.0 * SEGMENT_PADDING),
                );
                let enabled = self.isEnabled() && self.isEnabledForSegment(index);
                let selected = self.isSelectedForSegment(index);
                if selected {
                    draw_raised(rect, RADIUS_MD);
                    if arcade || increased_contrast() {
                        draw_border(rect, seg_r, border_width(), &ACCENT.color());
                    }
                }
                if enabled && hovered.is_some_and(|point| NSPointInRect(point, rect)) {
                    if pressed {
                        draw_pill(rect, seg_r, &PRESSED.color());
                    } else if !selected && NSEvent::pressedMouseButtons() == 0 {
                        draw_pill(rect, seg_r, &HOVER.color());
                    }
                }
                let text_color = if !enabled {
                    TEXT_DISABLED
                } else if selected {
                    TEXT_PRIMARY
                } else {
                    TEXT_SECONDARY
                };
                let icon_color = if !enabled {
                    TEXT_DISABLED
                } else if selected {
                    ACCENT_TEXT
                } else {
                    TEXT_SECONDARY
                };
                let seg_font = font(
                    TEXT_SM,
                    if selected {
                        Weight::Semibold
                    } else {
                        Weight::Medium
                    },
                );
                let Some(icon) = self.imageForSegment(index) else { continue; };
                let text = (!self.ivars().compact.get())
                    .then(|| self.labelForSegment(index))
                    .flatten()
                    .map(|label| Text::new(label, &seg_font, text_color));
                let icon_w = icon.size().width;
                let text_w = text.as_ref().map_or(0.0, |text| text.size.width + SPACE_1 + 1.0);
                let x = rect.mid().x - (icon_w + text_w) / 2.0;
                draw_symbol(&icon, icon_color, x, rect.mid().y);
                if let Some(text) = text {
                    text.draw(x + icon_w + SPACE_1 + 1.0, rect.mid().y);
                }
            }
            draw_focus(self, track_r);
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

    /// Resolve uma pilha de camadas (a primeira opaca) numa aparência e tema de design.
    fn stack(layers: &[Color], theme_idx: usize, dark: bool) -> [f64; 3] {
        layers.iter().fold([0.0; 3], |base, color| {
            over(
                if dark {
                    color.dark[theme_idx]
                } else {
                    color.light[theme_idx]
                },
                base,
            )
        })
    }

    /// WCAG 2.x: texto ≥ 4,5:1; ícones e indicadores ≥ 3:1 (#273 § 3), nos 3 temas (claro e escuro).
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
        for design_theme in DesignTheme::ALL {
            let idx = design_theme.index();
            for dark in [false, true] {
                for (name, fg, bg, min) in &pairs {
                    let back = stack(bg, idx, dark);
                    let fg_pair = if dark { fg.dark[idx] } else { fg.light[idx] };
                    let value = ratio(over(fg_pair, back), back);
                    if value < *min {
                        failures.push(format!(
                            "[{}] {name} {} sobre {:?}: {value:.2} < {min}",
                            design_theme.as_str(),
                            if dark { "escuro" } else { "claro" },
                            back.map(|c| (c * 255.0).round() as u8),
                        ));
                    }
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
