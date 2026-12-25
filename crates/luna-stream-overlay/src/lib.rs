//! Tipos e renderizador da HUD overlay in-game.
//!
//! Produz frames ARGB8888 rasterizados via tiny-skia e ab_glyph com suporte a fontes
//! do sistema (fontdb), sem depender do toolkit de janelas principal.

use std::sync::OnceLock;
use std::time::Duration;

/// Tipo de evento notificado pela overlay HUD.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OverlayKind {
    /// Início do buffer de repetição instantânea.
    ReplayStarted,
    /// Interrupção do buffer de repetição instantânea.
    ReplayStopped,
    /// Salvamento com sucesso de um clipe.
    ClipSaved,
    /// Início de gravação contínua.
    RecordStarted,
    /// Término de gravação contínua.
    RecordStopped,
}

/// Dados do evento de notificação apresentado na HUD overlay.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OverlayEvent {
    pub kind: OverlayKind,
    pub title: String,
    pub subtitle: String,
}

/// Tempo que o cartão permanece visível após a animação de entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlaySpeed {
    Fast,
    #[default]
    Normal,
    Slow,
}

/// Preset de tamanho para título e subtítulo da HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayTextSize {
    Small,
    #[default]
    Normal,
    Large,
}

impl OverlayTextSize {
    /// Retorna `(título, subtítulo)` em pixels.
    pub fn font_sizes(&self) -> (f32, f32) {
        match self {
            Self::Small => (12.0, 10.0),
            Self::Normal => (15.0, 12.0),
            Self::Large => (18.0, 14.0),
        }
    }
}

/// Estilo da animação de entrada e saída da HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayAnimationStyle {
    #[default]
    Slide,
    Fade,
}

/// Aparência configurável da HUD, persistida nas preferências da UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct OverlayAppearance {
    pub speed: OverlaySpeed,
    pub text_size: OverlayTextSize,
    pub animation_enabled: bool,
    pub animation_style: OverlayAnimationStyle,
}

impl Default for OverlayAppearance {
    fn default() -> Self {
        Self {
            speed: OverlaySpeed::default(),
            text_size: OverlayTextSize::default(),
            animation_enabled: true,
            animation_style: OverlayAnimationStyle::default(),
        }
    }
}

impl OverlayAppearance {
    /// Tempo que o cartão fica visível após a entrada.
    pub fn visible_duration(&self) -> Duration {
        match self.speed {
            OverlaySpeed::Fast => Duration::from_millis(1500),
            OverlaySpeed::Normal => Duration::from_millis(2500),
            OverlaySpeed::Slow => Duration::from_millis(4000),
        }
    }
}

/// Envelope enviado à HUD externa: evento + aparência escolhida.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct OverlayRequest {
    pub event: OverlayEvent,
    pub appearance: OverlayAppearance,
}

struct FontCache {
    bold: Option<ab_glyph::FontArc>,
    regular: Option<ab_glyph::FontArc>,
}

static FONTS: OnceLock<FontCache> = OnceLock::new();

fn get_fonts() -> &'static FontCache {
    FONTS.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();

        let query_bold = fontdb::Query {
            families: &[
                fontdb::Family::SansSerif,
                fontdb::Family::Name("Inter"),
                fontdb::Family::Name("Cantarell"),
                fontdb::Family::Name("DejaVu Sans"),
                fontdb::Family::Name("Liberation Sans"),
                fontdb::Family::Name("Adwaita Sans"),
                fontdb::Family::Name("Ubuntu"),
                fontdb::Family::Name("Roboto"),
                fontdb::Family::Name("Arial"),
            ],
            weight: fontdb::Weight::BOLD,
            ..Default::default()
        };

        let query_regular = fontdb::Query {
            families: &[
                fontdb::Family::SansSerif,
                fontdb::Family::Name("Inter"),
                fontdb::Family::Name("Cantarell"),
                fontdb::Family::Name("DejaVu Sans"),
                fontdb::Family::Name("Liberation Sans"),
                fontdb::Family::Name("Adwaita Sans"),
                fontdb::Family::Name("Ubuntu"),
                fontdb::Family::Name("Roboto"),
                fontdb::Family::Name("Arial"),
            ],
            weight: fontdb::Weight::NORMAL,
            ..Default::default()
        };

        let load_font = |query: &fontdb::Query| -> Option<ab_glyph::FontArc> {
            let id = db
                .query(query)
                .or_else(|| db.faces().next().map(|f| f.id))?;
            db.with_face_data(id, |data, face_index| {
                ab_glyph::FontVec::try_from_vec_and_index(data.to_vec(), face_index)
                    .ok()
                    .map(ab_glyph::FontArc::from)
            })
            .flatten()
        };

        let bold = load_font(&query_bold);
        let regular = load_font(&query_regular).or_else(|| bold.clone());
        let bold = bold.or_else(|| regular.clone());

        FontCache { bold, regular }
    })
}

/// Altura da caixa de uma linha de texto (ascent - descent; descent é negativo).
fn line_height<F: ab_glyph::Font>(font: &F, size: f32) -> f32 {
    use ab_glyph::ScaleFont;
    let scaled = font.as_scaled(size);
    scaled.ascent() - scaled.descent()
}

/// Ease-out cúbico: o movimento arranca rápido e desacelera até assentar.
fn ease_out_cubic(p: f32) -> f32 {
    let q = 1.0 - p;
    1.0 - q * q * q
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let mut pb = tiny_skia::PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn blend_pixel(
    pixmap: &mut tiny_skia::Pixmap,
    x: u32,
    y: u32,
    color: tiny_skia::Color,
    coverage: f32,
) {
    if coverage <= 0.0 {
        return;
    }
    let idx = ((y * pixmap.width() + x) * 4) as usize;
    let data = pixmap.data_mut();

    let cov = (coverage.clamp(0.0, 1.0) * 255.0).round() as u32;
    if cov == 0 {
        return;
    }

    let sa = ((color.alpha() * 255.0).round() as u32 * cov) / 255;
    if sa == 0 {
        return;
    }

    let sr = ((color.red() * 255.0).round() as u32 * sa + 127) / 255;
    let sg = ((color.green() * 255.0).round() as u32 * sa + 127) / 255;
    let sb = ((color.blue() * 255.0).round() as u32 * sa + 127) / 255;

    let dst_r = data[idx] as u32;
    let dst_g = data[idx + 1] as u32;
    let dst_b = data[idx + 2] as u32;
    let dst_a = data[idx + 3] as u32;

    let inv_sa = 255 - sa;
    let out_r = sr + (dst_r * inv_sa + 127) / 255;
    let out_g = sg + (dst_g * inv_sa + 127) / 255;
    let out_b = sb + (dst_b * inv_sa + 127) / 255;
    let out_a = sa + (dst_a * inv_sa + 127) / 255;

    data[idx] = out_r.min(255) as u8;
    data[idx + 1] = out_g.min(255) as u8;
    data[idx + 2] = out_b.min(255) as u8;
    data[idx + 3] = out_a.min(255) as u8;
}

fn draw_text<F: ab_glyph::Font>(
    pixmap: &mut tiny_skia::Pixmap,
    font: &F,
    text: &str,
    scale_px: f32,
    start_x: f32,
    start_y: f32,
    color: tiny_skia::Color,
) {
    use ab_glyph::ScaleFont;
    let scaled_font = font.as_scaled(scale_px);
    let mut caret = ab_glyph::point(start_x, start_y + scaled_font.ascent());
    let mut last_glyph_id = None;

    for ch in text.chars() {
        let glyph_id = scaled_font.glyph_id(ch);
        if let Some(prev) = last_glyph_id {
            caret.x += scaled_font.kern(prev, glyph_id);
        }
        last_glyph_id = Some(glyph_id);

        let mut glyph = scaled_font.scaled_glyph(ch);
        glyph.position = caret;

        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0
                    && (px as u32) < pixmap.width()
                    && py >= 0
                    && (py as u32) < pixmap.height()
                {
                    blend_pixel(pixmap, px as u32, py as u32, color, coverage);
                }
            });
        }

        caret.x += scaled_font.h_advance(glyph_id);
    }
}

const OVERLAY_WIDTH: u32 = 280;
const OVERLAY_HEIGHT: u32 = 56;

fn draw_card(event: &OverlayEvent, appearance: &OverlayAppearance) -> Option<tiny_skia::Pixmap> {
    let mut pixmap = tiny_skia::Pixmap::new(OVERLAY_WIDTH, OVERLAY_HEIGHT)?;

    let card_path = rounded_rect(0.5, 0.5, 279.0, 55.0, 6.0).unwrap_or_else(|| {
        let r = tiny_skia::Rect::from_xywh(0.5, 0.5, 279.0, 55.0).unwrap();
        tiny_skia::PathBuilder::from_rect(r)
    });

    let mut bg_paint = tiny_skia::Paint::default();
    bg_paint.set_color_rgba8(0x14, 0x14, 0x14, 0xFF);
    bg_paint.anti_alias = true;
    pixmap.fill_path(
        &card_path,
        &bg_paint,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::identity(),
        None,
    );

    let mut border_paint = tiny_skia::Paint::default();
    border_paint.set_color_rgba8(0x2C, 0x2C, 0x2C, 0xFF);
    border_paint.anti_alias = true;
    let stroke = tiny_skia::Stroke {
        width: 1.0,
        ..Default::default()
    };
    pixmap.stroke_path(
        &card_path,
        &border_paint,
        &stroke,
        tiny_skia::Transform::identity(),
        None,
    );

    // Faixa semântica clipada ao formato arredondado do cartão.
    if let Some(mut mask) = tiny_skia::Mask::new(OVERLAY_WIDTH, OVERLAY_HEIGHT) {
        mask.fill_path(
            &card_path,
            tiny_skia::FillRule::Winding,
            true,
            tiny_skia::Transform::identity(),
        );

        let accent_color = match event.kind {
            OverlayKind::ClipSaved | OverlayKind::RecordStopped => {
                tiny_skia::Color::from_rgba8(0x99, 0xC2, 0xF9, 0xFF)
            }
            OverlayKind::ReplayStarted | OverlayKind::RecordStarted => {
                tiny_skia::Color::from_rgba8(0xB9, 0xD7, 0xFC, 0xFF)
            }
            OverlayKind::ReplayStopped => tiny_skia::Color::from_rgba8(0x54, 0x75, 0x9E, 0xFF),
        };

        let mut bar_paint = tiny_skia::Paint::default();
        bar_paint.set_color(accent_color);
        bar_paint.anti_alias = true;

        if let Some(bar_rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, 3.0, OVERLAY_HEIGHT as f32) {
            pixmap.fill_rect(
                bar_rect,
                &bar_paint,
                tiny_skia::Transform::identity(),
                Some(&mask),
            );
        }
    }

    let fonts = get_fonts();
    let (title_size, subtitle_size) = appearance.text_size.font_sizes();
    // Bloco título+subtítulo centralizado verticalmente no cartão.
    let gap = 4.0;
    let title_h = fonts
        .bold
        .as_ref()
        .map_or(0.0, |f| line_height(f, title_size));
    let sub_h = fonts
        .regular
        .as_ref()
        .map_or(0.0, |f| line_height(f, subtitle_size));
    let block_h = title_h
        + sub_h
        + if title_h > 0.0 && sub_h > 0.0 {
            gap
        } else {
            0.0
        };
    let top = ((OVERLAY_HEIGHT as f32 - block_h) / 2.0).max(0.0);
    if let Some(bold_font) = &fonts.bold {
        draw_text(
            &mut pixmap,
            bold_font,
            &event.title,
            title_size,
            16.0,
            top,
            tiny_skia::Color::from_rgba8(0xFF, 0xFF, 0xFF, 0xFF),
        );
    }
    if let Some(regular_font) = &fonts.regular {
        draw_text(
            &mut pixmap,
            regular_font,
            &event.subtitle,
            subtitle_size,
            16.0,
            top + title_h + gap,
            tiny_skia::Color::from_rgba8(0x9E, 0x9E, 0x9E, 0xFF),
        );
    }

    Some(pixmap)
}

// tiny-skia entrega RGBA pré-multiplicado; wl_shm Argb8888 espera [B, G, R, A].
fn rgba_to_argb(data: &[u8]) -> Vec<u8> {
    let mut argb = Vec::with_capacity(data.len());
    for chunk in data.as_chunks::<4>().0 {
        argb.extend_from_slice(&[chunk[2], chunk[1], chunk[0], chunk[3]]);
    }
    argb
}

fn slide_frame(pixmap: &tiny_skia::Pixmap, progress: f32) -> Vec<u8> {
    let row_bytes = OVERLAY_WIDTH as usize * 4;
    let shift = ((1.0 - progress) * OVERLAY_WIDTH as f32).round() as usize;
    if shift * 4 >= row_bytes {
        return vec![0u8; row_bytes * OVERLAY_HEIGHT as usize];
    }

    let mut out = vec![0u8; row_bytes * OVERLAY_HEIGHT as usize];
    let visible = row_bytes - shift * 4;
    let src = pixmap.data();
    for y in 0..OVERLAY_HEIGHT as usize {
        let src_start = y * row_bytes;
        let dst_start = src_start + shift * 4;
        out[dst_start..dst_start + visible].copy_from_slice(&src[src_start..src_start + visible]);
    }
    rgba_to_argb(&out)
}

fn fade_frame(pixmap: &tiny_skia::Pixmap, progress: f32) -> Vec<u8> {
    let faded: Vec<u8> = pixmap
        .data()
        .iter()
        .map(|&b| (b as f32 * progress).round() as u8)
        .collect();
    rgba_to_argb(&faded)
}

/// Aquece o cache de fontes; chamável em thread separada antes do primeiro quadro.
pub fn preload_fonts() {
    get_fonts();
}

/// Renderiza um quadro gráfico da overlay no formato 280x56 px ARGB8888.
///
/// `animation_progress` vai de 0 (invisível) a 1 (cartão estático) e passa por
/// ease-out cúbico. Quando a animação está desligada, o quadro é sempre o cartão
/// estático.
///
/// Retorna buffer cru `Vec<u8>` de 62.720 bytes em formato ARGB8888 (ordem `[B, G, R, A]` em little-endian).
pub fn render_overlay_frame(
    event: &OverlayEvent,
    appearance: &OverlayAppearance,
    animation_progress: f32,
) -> Vec<u8> {
    let progress = animation_progress.clamp(0.0, 1.0);
    let Some(pixmap) = draw_card(event, appearance) else {
        return vec![0u8; (OVERLAY_WIDTH * OVERLAY_HEIGHT * 4) as usize];
    };

    if !appearance.animation_enabled || progress >= 1.0 {
        return rgba_to_argb(pixmap.data());
    }

    let eased = ease_out_cubic(progress);
    match appearance.animation_style {
        OverlayAnimationStyle::Slide => slide_frame(&pixmap, eased),
        OverlayAnimationStyle::Fade => fade_frame(&pixmap, eased),
    }
}
