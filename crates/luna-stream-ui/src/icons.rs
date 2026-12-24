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
    (
        "triangle-alert",
        include_str!("../assets/lucide/triangle-alert.svg"),
    ),
    ("video", include_str!("../assets/lucide/video.svg")),
    ("circle", include_str!("../assets/lucide/circle.svg")),
    ("eye", include_str!("../assets/lucide/eye.svg")),
    (
        "chevron-left",
        include_str!("../assets/lucide/chevron-left.svg"),
    ),
    (
        "chevron-right",
        include_str!("../assets/lucide/chevron-right.svg"),
    ),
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
        // `icons/{nome}@{#hex}` tinge; `@{#hex}!{largura}` fixa o traço;
        // sem sufixo vem cru (ex.: fade com cor própria).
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Todo SVG embutido precisa ser utilizável: o bug do fade (2026-12-21)
    /// veio de um `url(...)` corrompido que o renderizador pintava de preto.
    #[test]
    fn embedded_svgs_are_well_formed() {
        for (name, svg) in ICONS {
            assert!(svg.starts_with("<svg"), "{name}: sem raiz <svg>");
            assert!(svg.trim_end().ends_with("</svg>"), "{name}: sem fechamento");
            assert!(svg.contains("viewBox="), "{name}: sem viewBox");
            for reference in svg.match_indices("url(#") {
                let rest = &svg[reference.0 + 5..];
                let end = rest
                    .find(')')
                    .unwrap_or_else(|| panic!("{name}: url(# sem )"));
                let id = &rest[..end];
                assert!(
                    svg.contains(&format!("id=\"{id}\"")),
                    "{name}: referência {id} sem id correspondente"
                );
            }
        }
    }

    #[test]
    fn stroke_suffix_replaces_default_width() {
        let bytes = LucideAssets
            .load("icons/gear@#FF0000!2.25")
            .unwrap()
            .expect("ícone ausente");
        let svg = String::from_utf8(bytes.into()).unwrap();
        assert!(svg.contains("stroke-width=\"2.25\""));
    }

    #[test]
    fn tint_replaces_current_color() {
        let bytes = LucideAssets
            .load("icons/gear@#FF0000")
            .unwrap()
            .expect("ícone ausente");
        let svg = String::from_utf8(bytes.into()).unwrap();
        assert!(svg.contains("#FF0000"));
        assert!(!svg.contains("currentColor"));
    }

    /// O fade precisa casar com a cor do card; fora isso aparece borda escura.
    #[test]
    fn fade_matches_card_surface() {
        let bytes = LucideAssets
            .load("icons/fade-right")
            .unwrap()
            .expect("fade ausente");
        let svg = String::from_utf8(bytes.into()).unwrap();
        assert!(svg.contains(&hex(crate::theme::SURFACE)));
    }
}
