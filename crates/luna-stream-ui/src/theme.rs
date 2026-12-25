use gpui::prelude::*;
use gpui::{Div, FontWeight, Hsla, Img, SharedString, div, img, px};

// gpui 0.3 não tem construtor const de cor; helper mantém a paleta legível e fmt-estável.
const fn hsla(h: f32, s: f32, l: f32) -> Hsla {
    Hsla { h, s, l, a: 1.0 }
}

// Paleta portada de ui/theme.slint (hex → HSLA).
pub const BACKGROUND: Hsla = hsla(0.0, 0.0, 0x14 as f32 / 255.0);
pub const SURFACE: Hsla = hsla(0.0, 0.0, 0x1F as f32 / 255.0);
pub const SURFACE_ELEVATED: Hsla = hsla(0.0, 0.0, 0x28 as f32 / 255.0);
pub const SURFACE_HOVER: Hsla = hsla(0.0, 0.0, 0x30 as f32 / 255.0);
pub const BORDER: Hsla = hsla(0.0, 0.0, 0x2C as f32 / 255.0);
pub const BORDER_ACTIVE: Hsla = hsla(0.0, 0.0, 0x3E as f32 / 255.0);
pub const ACCENT: Hsla = hsla(0.5954861, 0.8888889, 0.7882353); // #99C2F9
pub const ACCENT_HOVER: Hsla = hsla(0.5920398, 0.9178082, 0.8568627); // #B9D7FC
pub const ACCENT_MUTED: Hsla = hsla(0.5915033, 0.4678899, 0.2137255); // #1D3450
pub const TEXT_PRIMARY: Hsla = hsla(0.0, 0.0, 0xFF as f32 / 255.0);
pub const TEXT_SECONDARY: Hsla = hsla(0.0, 0.0, 0x9E as f32 / 255.0);
// #8A é o piso que passa WCAG AA (4,5:1) sobre SURFACE em texto pequeno.
pub const TEXT_MUTED: Hsla = hsla(0.0, 0.0, 0x8A as f32 / 255.0);
pub const ON_ACCENT: Hsla = BACKGROUND;
// Vermelho dessaturado só para erro e ação destrutiva; azul segue como acento positivo.
pub const DANGER: Hsla = hsla(0.0, 0.5948, 0.7); // #E08585
pub const DANGER_MUTED: Hsla = hsla(0.0128, 0.2709, 0.1882); // #3D2523
pub const DANGER_MUTED_HOVER: Hsla = hsla(0.0128, 0.2709, 0.2471); // #50312E

pub fn luna_card(child: impl IntoElement) -> Div {
    div()
        .bg(SURFACE)
        .border_1()
        .border_color(BORDER)
        .rounded(px(6.))
        .child(child)
}

pub fn pill_badge(text: impl Into<SharedString>) -> Div {
    div()
        .h(px(20.))
        .px(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .bg(SURFACE_ELEVATED)
        .border_1()
        .border_color(BORDER)
        .rounded(px(4.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(TEXT_SECONDARY)
        .child(text.into())
}

pub fn flat_button(text: impl Into<SharedString>) -> Div {
    div()
        .h(px(36.))
        .px(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .bg(SURFACE)
        .border_1()
        .border_color(BORDER)
        .rounded(px(6.))
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(TEXT_PRIMARY)
        .hover(|s| s.bg(SURFACE_HOVER))
        .cursor_pointer()
        .child(text.into())
}

pub fn icon_button(icon_name: &'static str, icon_color: Hsla) -> Div {
    div()
        .size(px(40.))
        .flex()
        .items_center()
        .justify_center()
        .bg(SURFACE)
        .border_1()
        .border_color(BORDER)
        .rounded(px(6.))
        .hover(|s| s.bg(SURFACE_HOVER))
        .cursor_pointer()
        .child(lucide(icon_name, icon_color, 18.))
}

/// Ícone Lucide real (SVG embutido em `icons::LucideAssets`, tint pelo `color`).
/// O traço é compensado para 1,5 px em qualquer tamanho; sem isso o stroke 2
/// do SVG de 24 px afina nos ícones pequenos e engrossa nos grandes.
pub fn lucide(name: &'static str, color: Hsla, size: f32) -> Img {
    let stroke = 36.0 / size;
    img(format!(
        "icons/{name}@{}!{stroke:.2}",
        crate::icons::hex(color)
    ))
    .w(px(size))
    .h(px(size))
}

/// Mesmas regras de `pill_badge`; só o ícone diferencia os dois chips.
pub fn hotkey_chip(icon_name: &'static str, text: impl Into<SharedString>) -> Div {
    div()
        .h(px(20.))
        .px(px(8.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(5.))
        .bg(SURFACE_ELEVATED)
        .border_1()
        .border_color(BORDER)
        .rounded(px(4.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(TEXT_SECONDARY)
        .child(lucide(icon_name, TEXT_SECONDARY, 16.))
        .child(text.into())
}

pub fn flat_filter_chip(text: impl Into<SharedString>, active: bool, disabled: bool) -> Div {
    let chip = div()
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .border_1()
        .text_size(px(11.))
        .bg(if disabled {
            SURFACE
        } else if active {
            ACCENT_MUTED
        } else {
            SURFACE
        })
        .border_color(if disabled {
            BORDER
        } else if active {
            ACCENT
        } else {
            BORDER
        })
        .text_color(if disabled {
            TEXT_MUTED
        } else if active {
            ACCENT_HOVER
        } else {
            TEXT_SECONDARY
        })
        .font_weight(if active {
            FontWeight::BOLD
        } else {
            FontWeight::MEDIUM
        });
    // Chip desabilitado não pode sugerir clique.
    let chip = if disabled {
        chip
    } else {
        chip.hover(|s| s.bg(SURFACE_HOVER)).cursor_pointer()
    };
    chip.child(text.into())
}

/// Botão flat com ícone Lucide + texto (ex.: "Filtros" com sliders).
pub fn flat_button_icon(
    icon_name: &'static str,
    icon_color: Hsla,
    text: impl Into<SharedString>,
) -> Div {
    div()
        .h(px(36.))
        .px(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .bg(SURFACE)
        .border_1()
        .border_color(BORDER)
        .rounded(px(6.))
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(TEXT_PRIMARY)
        .hover(|s| s.bg(SURFACE_HOVER))
        .cursor_pointer()
        .child(lucide(icon_name, icon_color, 16.))
        .child(text.into())
}
