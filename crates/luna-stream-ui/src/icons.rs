//! Ícones Lucide: AssetSource em memória (include_str!) com tint em runtime —
//! o resvg do gpui 0.3 não resolve `currentColor`, então o tint entra como
//! substituição textual no byte do SVG (caminho `icons/{nome}@{#rrggbb}`).

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, Result, SharedString};

const ICONS: &[(&str, &str)] = &[
    ("play", include_str!("../assets/lucide/play.svg")),
    ("pause", include_str!("../assets/lucide/pause.svg")),
    ("square", include_str!("../assets/lucide/square.svg")),
    ("save", include_str!("../assets/lucide/save.svg")),
    ("image-off", include_str!("../assets/lucide/image-off.svg")),
    (
        "sliders-horizontal",
        include_str!("../assets/lucide/sliders-horizontal.svg"),
    ),
    (
        "rotate-ccw-clock",
        include_str!("../assets/lucide/rotate-ccw-clock.svg"),
    ),
    (
        "scan-square",
        include_str!("../assets/lucide/scan-square.svg"),
    ),
    ("house", include_str!("../assets/lucide/house.svg")),
    ("images", include_str!("../assets/lucide/images.svg")),
    (
        "chevron-down",
        include_str!("../assets/lucide/chevron-down.svg"),
    ),
    (
        "chevron-up",
        include_str!("../assets/lucide/chevron-up.svg"),
    ),
    ("gear", include_str!("../assets/lucide/gear.svg")),
    ("close", include_str!("../assets/lucide/close.svg")),
    ("video", include_str!("../assets/lucide/video.svg")),
    ("circle", include_str!("../assets/lucide/circle.svg")),
    ("eye", include_str!("../assets/lucide/eye.svg")),
    (
        "fade-right",
        include_str!("../assets/lucide/fade-right.svg"),
    ),
];

pub struct LucideAssets;

impl AssetSource for LucideAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let Some(rest) = path.strip_prefix("icons/") else {
            return Ok(None);
        };
        // `icons/{nome}@{#hex}` tinge; `icons/{nome}` vem cru (ex.: fade com cor
        // própria); `@{#hex}!{largura}` ainda afina o traço para ícones pequenos.
        let (name, color) = match rest.rsplit_once('@') {
            Some((name, color)) => (name, Some(color)),
            None => (rest, None),
        };
        let (color, stroke_width) = match color.and_then(|c| c.split_once('!')) {
            Some((color, width)) => (Some(color), Some(width)),
            None => (color, None),
        };
        let Some((_, svg)) = ICONS.iter().find(|(icon, _)| *icon == name) else {
            return Ok(None);
        };
        let mut bytes = match color {
            Some(color) => svg.replace("currentColor", color),
            None => svg.to_string(),
        };
        if let Some(width) = stroke_width {
            bytes = bytes.replace("stroke-width=\"2\"", &format!("stroke-width=\"{width}\""));
        }
        Ok(Some(Cow::Owned(bytes.into_bytes())))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// Hsla → "#rrggbb" (ícone é sólido; o alfa não participa do tint).
pub fn hex(color: Hsla) -> String {
    let rgba = color.to_rgb();
    format!(
        "#{:02X}{:02X}{:02X}",
        (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}
