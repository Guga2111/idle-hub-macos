//! Quadros da Grade (#276, especificação #273 § 4, § 6 e § 10).
//!
//! Cada posição da Grade tem uma moldura fixa, criada uma vez: o anel de seleção por fora do
//! quadro, o quadro com contorno e o cabeçalho. A `WKWebView` da conta fica por cima do quadro,
//! no mesmo `game_container` do Foco. Trocar de modo, de barra lateral ou de tamanho só move
//! frames, então as sessões continuam nas mesmas instâncias.
//!
//! O cabeçalho identifica a conta, o jogo (monograma e nome) e a seleção (anel, véu, ✓ e nome
//! em semibold). O rótulo ⌘N é o mesmo da barra lateral: só aparece nas contas do grupo atual,
//! então uma conta de outro jogo na Grade nunca mostra um atalho que leva a outra sessão.
//!
//! A leitura de RAM da conta (#279) fica junto ao ⤢ nos quadros com 300 pt ou mais, e sempre no
//! valor acessível e na dica do cabeçalho. A amostra atualiza o texto no lugar; só refaz o
//! layout quando a largura do rótulo muda.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{sel, DefinedClass, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityGroupRole, NSApplication, NSBox, NSColor, NSFont,
    NSFontWeightBold, NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold, NSImageView,
    NSTextAlignment, NSTextField, NSView,
};
use objc2_foundation::{ns_string, MainThreadMarker, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::CACornerMask;
use serde_json::{json, Value};

use super::sidebar::session_tag;
use super::theme::{self, ButtonStyle};
use super::{make_custom_box, make_label, ns_rect_to_json, to_ns_rect, AppDelegate};
use crate::layout::{
    compute_tile_header_layout, grid_selection_ring_frame, monogram_palette_index, monogram_text,
    GridTileGeometry, TileHeaderContent, TileHeaderLayout, TILE_LABEL_HEIGHT,
    TILE_RAM_MIN_TILE_WIDTH,
};
use crate::memory::{self, TabMemory};
use crate::model::AccountProfile;
use crate::recovery::SessionHealthSnapshot;

const TAG_FONT_SIZE: f64 = 10.5;
const MONOGRAM_FONT_SIZE: f64 = 9.0;
const RING_RADIUS: f64 = theme::GRID_TILE_RADIUS + theme::FOCUS_WIDTH;

pub(super) struct GridTileControls {
    /// Anel de 2 pt em `accent` por fora do quadro selecionado.
    ring: Retained<NSBox>,
    /// Quadro com contorno; o fundo é o do cabeçalho, e a WebView cobre o resto.
    pub(super) container: Retained<NSBox>,
    header: Retained<NSView>,
    pub(super) divider: Retained<NSBox>,
    status: Retained<NSImageView>,
    mark: Retained<NSImageView>,
    keycap: Retained<NSBox>,
    keycap_label: Retained<NSTextField>,
    monogram: Retained<NSBox>,
    monogram_label: Retained<NSTextField>,
    name: Retained<NSTextField>,
    game: Retained<NSTextField>,
    tag: Retained<NSBox>,
    tag_label: Retained<NSTextField>,
    /// Leitura de RAM, alinhada à direita junto ao ⤢.
    ram: Retained<NSTextField>,
    memory_text: RefCell<Option<TileMemoryText>>,
    /// Alvo de seleção: o cabeçalho à esquerda do ⤢. Duplo clique foca.
    select_button: Retained<theme::Button>,
    /// ⤢: foca o quadro pelo ponteiro e pelo teclado (está na ordem de Tab).
    pub(super) focus_button: Retained<theme::Button>,
}

/// Conta do quadro e textos acessíveis sem a RAM, que muda a cada amostra.
struct TileMemoryText {
    account_id: uuid::Uuid,
    select_value: String,
    tip: String,
    /// Estado da conta; ", selecionado" fica no fim, depois da RAM.
    container_value: String,
    selected: bool,
}

/// O que o cabeçalho de um quadro mostra.
pub(super) struct TileInfo<'a> {
    pub(super) slot_index: usize,
    pub(super) account: &'a AccountProfile,
    pub(super) game_name: &'a str,
    pub(super) group_key: &'a str,
    pub(super) selected: bool,
    /// `⌘N` quando a conta é do grupo atual; `None` nas contas de outro jogo.
    pub(super) shortcut: Option<String>,
    pub(super) health: &'a SessionHealthSnapshot,
}

fn font(size: f64, weight: objc2_app_kit::NSFontWeight) -> Retained<NSFont> {
    NSFont::systemFontOfSize_weight(size, weight)
}

/// Nome de uma linha que trunca com reticências (#273 § 8.6).
fn single_line(label: &NSTextField) {
    label.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
    label.setUsesSingleLineMode(true);
    label.setAllowsDefaultTighteningForTruncation(false);
}

fn decorative_label(
    mtm: MainThreadMarker,
    font: &NSFont,
    color: theme::Color,
) -> Retained<NSTextField> {
    let label = make_label(mtm, "", NSRect::ZERO, font, &color.color());
    label.setAccessibilityElement(false);
    label
}

fn place(view: &NSView, rect: Option<crate::layout::RectF>) {
    match rect {
        Some(rect) => {
            view.setFrame(to_ns_rect(rect));
            view.setHidden(false);
        }
        None => view.setHidden(true),
    }
}

impl AppDelegate {
    pub(super) fn build_grid_tile_controls(
        &self,
        mtm: MainThreadMarker,
        slot_index: usize,
        parent: &NSView,
    ) -> GridTileControls {
        let ring = make_custom_box(mtm, NSRect::ZERO, &NSColor::clearColor(), RING_RADIUS);
        ring.setBorderWidth(theme::FOCUS_WIDTH);
        ring.setBorderColor(&theme::ACCENT.color());
        ring.setAccessibilityElement(false);
        ring.setHidden(true);
        parent.addSubview(&ring);

        let container = make_custom_box(
            mtm,
            NSRect::ZERO,
            &theme::TILE_HEADER.color(),
            theme::GRID_TILE_RADIUS,
        );
        container.setContentViewMargins(NSSize::ZERO);
        container.setBorderWidth(theme::GRID_TILE_BORDER_INSET);
        container.setBorderColor(&theme::TILE_BORDER.border());
        container.setAccessibilityElement(true);
        container.setAccessibilityRole(Some(unsafe { NSAccessibilityGroupRole }));
        container.setHidden(true);
        parent.addSubview(&container);

        // O cabeçalho é irmão do quadro, alinhado à faixa acima da WebView.
        let header = NSView::initWithFrame(NSView::alloc(mtm), NSRect::ZERO);
        header.setHidden(true);
        parent.addSubview(&header);

        let divider = make_custom_box(mtm, NSRect::ZERO, &theme::SEPARATOR.border(), 0.0);
        divider.setAccessibilityElement(false);
        header.addSubview(&divider);

        let status = NSImageView::initWithFrame(NSImageView::alloc(mtm), NSRect::ZERO);
        status.setAccessibilityElement(false);
        header.addSubview(&status);

        let mark = NSImageView::initWithFrame(NSImageView::alloc(mtm), NSRect::ZERO);
        if let Some(image) = theme::symbol("checkmark", "", 8.0, unsafe { NSFontWeightSemibold }) {
            mark.setImage(Some(&image));
        }
        mark.setContentTintColor(Some(&theme::ACCENT_TEXT.color()));
        mark.setAccessibilityElement(false);
        header.addSubview(&mark);

        let keycap = make_custom_box(mtm, NSRect::ZERO, &theme::KEYCAP_FILL.color(), 4.0);
        keycap.setContentViewMargins(NSSize::ZERO);
        keycap.setAccessibilityElement(false);
        let keycap_label = decorative_label(
            mtm,
            &*unsafe {
                NSFont::monospacedDigitSystemFontOfSize_weight(
                    theme::SMALL_TEXT_SIZE,
                    NSFontWeightMedium,
                )
            },
            theme::KEYCAP_TEXT,
        );
        keycap_label.setAlignment(NSTextAlignment::Center);
        header.addSubview(&keycap);
        header.addSubview(&keycap_label);

        let monogram = make_custom_box(mtm, NSRect::ZERO, &NSColor::clearColor(), 5.0);
        monogram.setContentViewMargins(NSSize::ZERO);
        monogram.setAccessibilityElement(false);
        let monogram_label = decorative_label(
            mtm,
            &font(MONOGRAM_FONT_SIZE, unsafe { NSFontWeightBold }),
            theme::ON_ACCENT,
        );
        monogram_label.setAlignment(NSTextAlignment::Center);
        header.addSubview(&monogram);
        header.addSubview(&monogram_label);

        let name = decorative_label(
            mtm,
            &font(theme::CONTROL_TEXT_SIZE, unsafe { NSFontWeightMedium }),
            theme::TEXT,
        );
        single_line(&name);
        header.addSubview(&name);
        let game = decorative_label(
            mtm,
            &font(theme::SMALL_TEXT_SIZE, unsafe { NSFontWeightRegular }),
            theme::TEXT_SECONDARY,
        );
        single_line(&game);
        header.addSubview(&game);

        let tag = make_custom_box(mtm, NSRect::ZERO, &theme::TAG_WARN.color(), 4.0);
        tag.setAccessibilityElement(false);
        let tag_label = decorative_label(
            mtm,
            &font(TAG_FONT_SIZE, unsafe { NSFontWeightSemibold }),
            theme::STATUS_WARN_TEXT,
        );
        tag_label.setAlignment(NSTextAlignment::Center);
        header.addSubview(&tag);
        header.addSubview(&tag_label);

        let ram = decorative_label(
            mtm,
            &*unsafe {
                NSFont::monospacedDigitSystemFontOfSize_weight(
                    theme::SMALL_TEXT_SIZE,
                    NSFontWeightRegular,
                )
            },
            theme::TEXT_SECONDARY,
        );
        ram.setAlignment(NSTextAlignment::Right);
        single_line(&ram);
        header.addSubview(&ram);

        // Por cima dos rótulos: o clique em qualquer parte do cabeçalho seleciona.
        let select_button = self.make_chrome_button(
            mtm,
            "",
            NSRect::ZERO,
            ButtonStyle::Borderless,
            sel!(selectGridTile:),
            slot_index as isize,
        );
        // O quadro não recebe foco: o teclado vai para o jogo ou para o ⤢ (#273 § 6).
        select_button.setRefusesFirstResponder(true);
        header.addSubview(&select_button);

        let focus_button = self.make_chrome_button(
            mtm,
            "",
            NSRect::ZERO,
            ButtonStyle::Borderless,
            sel!(focusGridTile:),
            slot_index as isize,
        );
        focus_button.set_symbol(
            "arrow.up.left.and.arrow.down.right",
            "Focar conta",
            13.0,
            unsafe { NSFontWeightRegular },
        );
        focus_button.setContentTintColor(Some(&theme::TEXT_SECONDARY.color()));
        focus_button
            .setAccessibilityHelp(Some(ns_string!("Duplo clique no cabeçalho faz o mesmo")));
        header.addSubview(&focus_button);

        GridTileControls {
            ring,
            container,
            header,
            divider,
            status,
            mark,
            keycap,
            keycap_label,
            monogram,
            monogram_label,
            name,
            game,
            tag,
            tag_label,
            ram,
            memory_text: RefCell::new(None),
            select_button,
            focus_button,
        }
    }

    /// Posiciona a moldura de um quadro e preenche o cabeçalho. Não toca na WebView.
    pub(super) fn layout_grid_tile(
        &self,
        tile: &GridTileControls,
        geom: &GridTileGeometry,
        info: &TileInfo<'_>,
        visible: bool,
    ) {
        let tile_frame = geom.tile_frame;
        let web = geom.webview_frame;
        let inset = theme::GRID_TILE_BORDER_INSET;

        tile.container.setFrame(to_ns_rect(tile_frame));
        tile.container.setBorderColor(&theme::TILE_BORDER.border());
        tile.container.setFillColor(
            &if info.selected {
                theme::TILE_HEADER_SELECTED
            } else {
                theme::TILE_HEADER
            }
            .color(),
        );
        tile.ring.setFrame(to_ns_rect(grid_selection_ring_frame(
            tile_frame,
            theme::FOCUS_WIDTH,
        )));
        tile.ring.setBorderColor(&theme::ACCENT.color());

        // Faixa entre o contorno superior e o topo da WebView: nada fica por baixo do jogo.
        let header_frame = NSRect::new(
            NSPoint::new(tile_frame.x + inset, web.top()),
            NSSize::new(
                tile_frame.width - 2.0 * inset,
                (tile_frame.top() - inset - web.top()).max(0.0),
            ),
        );
        tile.header.setFrame(header_frame);
        let (width, height) = (header_frame.size.width, header_frame.size.height);
        tile.divider.setFrame(NSRect::new(
            NSPoint::ZERO,
            NSSize::new(width, theme::DIVIDER_WIDTH),
        ));
        tile.divider.setFillColor(&theme::SEPARATOR.border());

        let account_name = info.account.account_name.as_str();
        let name_font = font(
            theme::CONTROL_TEXT_SIZE,
            if info.selected {
                unsafe { NSFontWeightSemibold }
            } else {
                unsafe { NSFontWeightMedium }
            },
        );
        tile.name.setFont(Some(&name_font));
        tile.name.setStringValue(&NSString::from_str(account_name));
        tile.game
            .setStringValue(&NSString::from_str(info.game_name));
        let tag = session_tag(info.account, info.health);
        if let Some((text, bad)) = &tag {
            let bad = *bad;
            tile.tag_label.setStringValue(&NSString::from_str(text));
            tile.tag_label.setTextColor(Some(
                &if bad {
                    theme::STATUS_BAD_TEXT
                } else {
                    theme::STATUS_WARN_TEXT
                }
                .color(),
            ));
            tile.tag
                .setFillColor(&if bad { theme::TAG_BAD } else { theme::TAG_WARN }.color());
        }

        let reading = self.tab_memory(info.account.id);
        tile.ram
            .setStringValue(&NSString::from_str(&memory::tile_label(reading.as_ref())));

        let layout: TileHeaderLayout = compute_tile_header_layout(
            width,
            height,
            TileHeaderContent {
                has_shortcut: info.shortcut.is_some(),
                tag_width: tag
                    .as_ref()
                    .map(|_| tile.tag_label.fittingSize().width.ceil() + 10.0),
                ram_width: (tile_frame.width >= TILE_RAM_MIN_TILE_WIDTH)
                    .then(|| tile.ram.fittingSize().width.ceil()),
                name_width: tile.name.fittingSize().width.ceil(),
                game_width: tile.game.fittingSize().width.ceil(),
            },
        );

        if let Some(image) = theme::session_image(&info.health.state, layout.status.width) {
            tile.status.setImage(Some(&image));
        }
        place(&tile.status, Some(layout.status));
        place(&tile.mark, info.selected.then_some(layout.mark));

        place(&tile.keycap, layout.shortcut);
        place(&tile.keycap_label, layout.shortcut.map(label_rect));
        tile.keycap_label.setStringValue(&NSString::from_str(
            info.shortcut.as_deref().unwrap_or_default(),
        ));
        tile.keycap.setFillColor(
            &if info.selected {
                theme::ACCENT_SOFT
            } else {
                theme::KEYCAP_FILL
            }
            .color(),
        );
        tile.keycap_label.setTextColor(Some(
            &if info.selected {
                theme::ACCENT_TEXT
            } else {
                theme::KEYCAP_TEXT
            }
            .color(),
        ));

        place(&tile.monogram, layout.monogram);
        place(&tile.monogram_label, layout.monogram.map(label_rect));
        tile.monogram
            .setFillColor(&theme::monogram_color(monogram_palette_index(
                info.group_key,
            )));
        tile.monogram_label
            .setStringValue(&NSString::from_str(&monogram_text(info.game_name)));

        place(&tile.name, layout.name);
        place(&tile.game, layout.game);
        place(&tile.tag, layout.tag);
        place(&tile.tag_label, layout.tag.map(label_rect));
        place(&tile.ram, layout.ram.map(label_rect));
        place(&tile.select_button, Some(layout.select_target));
        place(&tile.focus_button, Some(layout.focus_target));

        // Nome completo na dica e nos rótulos acessíveis (#273 § 8.6 e § 10).
        let state_text = info.health.display_label.to_lowercase();
        let mut tip = format!(
            "{account_name} — {} · {}",
            info.game_name, info.health.display_label
        );
        if let Some(text) = &info.shortcut {
            tip.push_str(&format!(" · {text}"));
        }
        tip.push_str(". Duplo clique para focar");
        tile.select_button
            .setAccessibilityLabel(Some(&NSString::from_str(&format!(
                "{account_name}, {}",
                info.game_name
            ))));
        let value = match &info.shortcut {
            Some(text) => format!("{state_text}, atalho {text}"),
            None => state_text.clone(),
        };
        tile.select_button.setAccessibilitySelected(info.selected);

        let focus_label = format!("Focar {account_name}");
        tile.focus_button
            .setAccessibilityLabel(Some(&NSString::from_str(&focus_label)));
        tile.focus_button
            .setToolTip(Some(&NSString::from_str(&format!(
                "{focus_label} ({})",
                info.game_name
            ))));

        tile.container
            .setAccessibilityLabel(Some(&NSString::from_str(&format!(
                "Quadro {}: {account_name}",
                info.slot_index + 1
            ))));
        tile.container.setAccessibilitySelected(info.selected);
        *tile.memory_text.borrow_mut() = Some(TileMemoryText {
            account_id: info.account.id,
            select_value: value,
            tip,
            container_value: state_text,
            selected: info.selected,
        });
        tile.apply_memory(reading.as_ref());

        tile.container.setHidden(!visible);
        tile.header.setHidden(!visible);
        tile.ring.setHidden(!(visible && info.selected));
    }

    /// Ação do cabeçalho: um clique seleciona, o duplo clique foca (#273 § 10).
    pub(super) fn grid_header_clicked(&self, slot_index: usize) {
        let mtm = MainThreadMarker::from(self);
        let double_click = NSApplication::sharedApplication(mtm)
            .currentEvent()
            .is_some_and(|event| {
                matches!(
                    event.r#type(),
                    objc2_app_kit::NSEventType::LeftMouseUp
                        | objc2_app_kit::NSEventType::LeftMouseDown
                ) && event.clickCount() >= 2
            });
        let _ = self.select_grid_tile(slot_index, double_click);
    }
}

/// Arredonda os cantos inferiores do jogo na Grade para acompanhar o quadro; em Foco, o jogo
/// ocupa a área sem moldura. Só muda a camada da WebView, que continua a mesma instância.
pub(super) fn round_game_corners(webview: &NSView, in_tile: bool) {
    let Some(layer) = webview.layer() else {
        return;
    };
    let radius = theme::GRID_TILE_RADIUS - theme::GRID_TILE_BORDER_INSET;
    // Os cantos de baixo, na orientação em que a camada é desenhada.
    let bottom = if layer.contentsAreFlipped() {
        CACornerMask::LayerMinXMaxYCorner | CACornerMask::LayerMaxXMaxYCorner
    } else {
        CACornerMask::LayerMinXMinYCorner | CACornerMask::LayerMaxXMinYCorner
    };
    layer.setCornerRadius(if in_tile { radius } else { 0.0 });
    layer.setMaskedCorners(bottom);
    layer.setMasksToBounds(in_tile);
}

/// Texto centralizado verticalmente dentro de uma caixa (⌘N, monograma, etiqueta).
fn label_rect(rect: crate::layout::RectF) -> crate::layout::RectF {
    crate::layout::RectF::new(
        rect.x,
        rect.y + ((rect.height - TILE_LABEL_HEIGHT) / 2.0).floor(),
        rect.width,
        TILE_LABEL_HEIGHT,
    )
}

impl AppDelegate {
    /// Atualiza a RAM dos quadros à vista; refaz o layout só se a largura do rótulo mudar.
    pub(super) fn refresh_grid_memory(&self) {
        let Some(tiles) = self.ivars().grid_tiles.get() else {
            return;
        };
        let mut needs_layout = false;
        for tile in tiles.iter().filter(|tile| !tile.container.isHidden()) {
            let Some(account_id) = tile.memory_text.borrow().as_ref().map(|t| t.account_id) else {
                continue;
            };
            needs_layout |= !tile.apply_memory(self.tab_memory(account_id).as_ref());
        }
        if needs_layout {
            self.relayout_views();
        }
    }
}

impl GridTileControls {
    /// Põe a leitura no rótulo, no valor acessível e na dica. Devolve `false` quando o texto
    /// novo não cabe na largura reservada no último layout.
    fn apply_memory(&self, reading: Option<&TabMemory>) -> bool {
        let guard = self.memory_text.borrow();
        let Some(text) = guard.as_ref() else {
            return true;
        };
        let label = memory::tile_label(reading);
        // Dígitos tabulares: mesmo número de caracteres, mesma largura.
        let same_width =
            label.chars().count() == self.ram.stringValue().to_string().chars().count();
        if same_width {
            self.ram.setStringValue(&NSString::from_str(&label));
        }
        let spoken = memory::spoken(reading);
        self.select_button
            .setAccessibilityValueDescription(Some(&NSString::from_str(&format!(
                "{}, {spoken}",
                text.select_value
            ))));
        self.select_button
            .setToolTip(Some(&NSString::from_str(&format!(
                "{}\n{}",
                text.tip,
                memory::detail(reading)
            ))));
        self.container
            .setAccessibilityValueDescription(Some(&NSString::from_str(&format!(
                "{}, {spoken}{}",
                text.container_value,
                if text.selected { ", selecionado" } else { "" }
            ))));
        same_width
    }

    /// Controle do quadro pelo nome usado no socket de controle e na ordem de Tab.
    pub(super) fn named_part(&self, part: &str) -> Option<Retained<NSView>> {
        let view: &NSView = match part {
            "focus" => &self.focus_button,
            "select" => &self.select_button,
            _ => return None,
        };
        Some(view.retain())
    }

    pub(super) fn hide(&self) {
        self.ring.setHidden(true);
        self.container.setHidden(true);
        self.header.setHidden(true);
    }

    /// Frames reais das peças do cabeçalho e do quadro, para o status de controle.
    pub(super) fn status_json(&self) -> Value {
        let part = |view: &NSView| (!view.isHidden()).then(|| ns_rect_to_json(view.frame()));
        let text =
            |label: &NSTextField| (!label.isHidden()).then(|| label.stringValue().to_string());
        json!({
            "ring_visible": !self.ring.isHidden(),
            "ring_frame": ns_rect_to_json(self.ring.frame()),
            "header_frame": ns_rect_to_json(self.header.frame()),
            "header_parts": {
                "status": part(&self.status),
                "mark": part(&self.mark),
                "shortcut": part(&self.keycap),
                "monogram": part(&self.monogram),
                "name": part(&self.name),
                "game": part(&self.game),
                "tag": part(&self.tag),
                "ram": part(&self.ram),
                "focus": part(&self.focus_button),
                "select": part(&self.select_button),
            },
            "shortcut_label": text(&self.keycap_label),
            "name_text": text(&self.name),
            "game_text": text(&self.game),
            "monogram_text": text(&self.monogram_label),
            "tag_text": text(&self.tag_label),
            "ram_text": text(&self.ram),
            "select_accessibility_value": self.select_button.accessibilityValueDescription().map(|s| s.to_string()),
            "select_tooltip": self.select_button.toolTip().map(|s| s.to_string()),
            "accessibility_label": self.container.accessibilityLabel().map(|s| s.to_string()),
            "accessibility_value": self.container.accessibilityValueDescription().map(|s| s.to_string()),
            "focus_accessibility_label": self.focus_button.accessibilityLabel().map(|s| s.to_string()),
        })
    }
}
