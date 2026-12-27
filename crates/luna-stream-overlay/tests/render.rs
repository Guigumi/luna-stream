use luna_stream_overlay::{
    OverlayAnimationStyle, OverlayAppearance, OverlayEvent, OverlayKind, OverlayRequest,
    OverlaySpeed, OverlayTextSize, render_overlay_frame,
};
use std::time::Duration;

fn pixel_argb(buf: &[u8], x: u32, y: u32) -> (u8, u8, u8, u8) {
    let idx = ((y * 280 + x) * 4) as usize;
    (buf[idx + 2], buf[idx + 1], buf[idx], buf[idx + 3])
}

fn sample_event() -> OverlayEvent {
    OverlayEvent {
        kind: OverlayKind::ClipSaved,
        title: "Clipe salvo".to_string(),
        subtitle: "2026-11-08_20-00.mp4".to_string(),
    }
}

#[test]
fn test_render_overlay_frame_dimensions_and_semantic_colors() {
    let appearance = OverlayAppearance::default();

    // 1. ClipSaved deve ter barra semântica #99C2F9
    let clip_buf = render_overlay_frame(&sample_event(), &appearance, 1.0);
    assert_eq!(clip_buf.len(), 280 * 56 * 4);

    // Canto externo (0, 0) deve ser transparente (canto arredondado do cartão)
    assert_eq!(
        clip_buf[3], 0,
        "Canto (0,0) deve ter alpha 0 (transparente)"
    );

    // No centro da barra lateral esquerda (x=1, y=28), devemos encontrar o azul #99C2F9
    assert_eq!(pixel_argb(&clip_buf, 1, 28), (0x99, 0xC2, 0xF9, 0xFF));

    // No meio do fundo sem texto (x=260, y=28), deve conter o fundo escuro #141414
    assert_eq!(pixel_argb(&clip_buf, 260, 28), (0x14, 0x14, 0x14, 0xFF));

    // 2. ReplayStarted deve ter barra semântica #B9D7FC
    let rep_event = OverlayEvent {
        kind: OverlayKind::ReplayStarted,
        title: "Replay ativado".to_string(),
        subtitle: "Buffer de 30s ativo".to_string(),
    };
    let rep_buf = render_overlay_frame(&rep_event, &appearance, 1.0);
    assert_eq!(pixel_argb(&rep_buf, 1, 28), (0xB9, 0xD7, 0xFC, 0xFF));

    // 3. ReplayStopped deve ter barra semântica #54759E
    let stop_event = OverlayEvent {
        kind: OverlayKind::ReplayStopped,
        title: "Replay parado".to_string(),
        subtitle: "Buffer liberado".to_string(),
    };
    let stop_buf = render_overlay_frame(&stop_event, &appearance, 1.0);
    assert_eq!(pixel_argb(&stop_buf, 1, 28), (0x54, 0x75, 0x9E, 0xFF));
}

#[test]
fn render_overlay_frame_draws_text_only_without_icon() {
    // Sem título nem subtítulo, o interior deve ser só fundo: nenhum ícone é desenhado.
    let event = OverlayEvent {
        kind: OverlayKind::ClipSaved,
        title: String::new(),
        subtitle: String::new(),
    };
    let buf = render_overlay_frame(&event, &OverlayAppearance::default(), 1.0);
    assert_eq!(buf.len(), 280 * 56 * 4);
    assert_eq!(pixel_argb(&buf, 28, 28), (0x14, 0x14, 0x14, 0xFF));
    assert_eq!(pixel_argb(&buf, 40, 20), (0x14, 0x14, 0x14, 0xFF));
}

#[test]
fn render_overlay_frame_font_size_presets_change_output() {
    let event = sample_event();
    let render = |text_size| {
        render_overlay_frame(
            &event,
            &OverlayAppearance {
                text_size,
                ..Default::default()
            },
            1.0,
        )
    };

    let small = render(OverlayTextSize::Small);
    let normal = render(OverlayTextSize::Normal);
    let large = render(OverlayTextSize::Large);

    assert_eq!(small.len(), 280 * 56 * 4);
    assert_eq!(normal.len(), 280 * 56 * 4);
    assert_eq!(large.len(), 280 * 56 * 4);
    assert_ne!(small, normal, "o preset pequeno deve alterar a tipografia");
    assert_ne!(normal, large, "o preset grande deve alterar a tipografia");
}

#[test]
fn render_overlay_frame_clips_long_strings_to_frame() {
    let event = OverlayEvent {
        kind: OverlayKind::RecordStarted,
        title: "Gravando uma captura extremamente longa que nao cabe no cartao".to_string(),
        subtitle: "C:\\caminho\\muito\\longo\\para\\um\\arquivo\\de\\gravacao.mkv".to_string(),
    };
    let buf = render_overlay_frame(
        &event,
        &OverlayAppearance {
            text_size: OverlayTextSize::Large,
            ..Default::default()
        },
        1.0,
    );
    assert_eq!(buf.len(), 280 * 56 * 4);
    assert_eq!(buf[3], 0, "canto continua transparente com texto longo");
}

#[test]
fn render_overlay_frame_animation_progress_slide_and_fade() {
    let event = sample_event();
    let render = |style, enabled, progress| {
        render_overlay_frame(
            &event,
            &OverlayAppearance {
                animation_enabled: enabled,
                animation_style: style,
                ..Default::default()
            },
            progress,
        )
    };

    let static_frame = render(OverlayAnimationStyle::Slide, false, 0.0);
    assert_eq!(
        render(OverlayAnimationStyle::Slide, true, 1.0),
        static_frame
    );
    assert_eq!(render(OverlayAnimationStyle::Fade, true, 1.0), static_frame);
    assert_eq!(
        render(OverlayAnimationStyle::Slide, true, 2.0),
        static_frame
    );

    let slide_zero = render(OverlayAnimationStyle::Slide, true, 0.0);
    assert!(slide_zero.iter().all(|&b| b == 0));
    assert_eq!(render(OverlayAnimationStyle::Slide, true, -1.0), slide_zero);

    let fade_zero = render(OverlayAnimationStyle::Fade, true, 0.0);
    assert!(fade_zero.iter().all(|&b| b == 0));

    let slide_half = render(OverlayAnimationStyle::Slide, true, 0.5);
    assert_eq!(pixel_argb(&slide_half, 1, 28).3, 0);
    assert_ne!(pixel_argb(&slide_half, 200, 28).3, 0);

    let fade_half = render(OverlayAnimationStyle::Fade, true, 0.5);
    let (_, _, _, alpha) = pixel_argb(&fade_half, 1, 28);
    assert!(alpha > 0 && alpha < 255, "fade parcial ajusta o alpha");
}

#[test]
fn slide_uses_ease_out_revealing_more_than_linear_at_half() {
    let buf = render_overlay_frame(
        &sample_event(),
        &OverlayAppearance {
            animation_style: OverlayAnimationStyle::Slide,
            ..Default::default()
        },
        0.5,
    );
    // Ease-out cúbico: 50% do tempo já revela ~87% do cartão; linear revelaria 50%.
    assert_ne!(
        pixel_argb(&buf, 50, 28).3,
        0,
        "ease-out deve revelar a faixa lateral em 50% do tempo"
    );
}

#[test]
fn fade_uses_ease_out_reaching_high_alpha_at_half() {
    let buf = render_overlay_frame(
        &sample_event(),
        &OverlayAppearance {
            animation_style: OverlayAnimationStyle::Fade,
            ..Default::default()
        },
        0.5,
    );
    let alpha = pixel_argb(&buf, 1, 28).3;
    assert!(
        alpha > 200,
        "ease-out deve levar o alpha perto de total em 50% do tempo (linear daria ~128)"
    );
}

#[test]
fn card_corner_radius_is_six_px() {
    let buf = render_overlay_frame(&sample_event(), &OverlayAppearance::default(), 1.0);
    // Com raio 6 o ponto (1,1) fica fora do arco do canto; com raio 2 a borda o cobre.
    assert_eq!(pixel_argb(&buf, 1, 1).3, 0, "canto deve usar raio de 6 px");
}

#[test]
fn test_overlay_event_serialization() {
    let event = OverlayEvent {
        kind: OverlayKind::RecordStopped,
        title: "Gravação encerrada".to_string(),
        subtitle: "Vídeo salvo na galeria".to_string(),
    };
    let json = serde_json::to_string(&event).expect("serialização falhou");
    let parsed: OverlayEvent = serde_json::from_str(&json).expect("desserialização falhou");
    assert_eq!(event, parsed);
}

#[test]
fn overlay_appearance_defaults_and_presets() {
    let default = OverlayAppearance::default();
    assert_eq!(default.speed, OverlaySpeed::Normal);
    assert_eq!(default.text_size, OverlayTextSize::Normal);
    assert!(default.animation_enabled);
    assert_eq!(default.animation_style, OverlayAnimationStyle::Slide);

    assert_eq!(
        OverlayAppearance {
            speed: OverlaySpeed::Fast,
            ..Default::default()
        }
        .visible_duration(),
        Duration::from_millis(1500)
    );
    assert_eq!(default.visible_duration(), Duration::from_millis(2500));
    assert_eq!(
        OverlayAppearance {
            speed: OverlaySpeed::Slow,
            ..Default::default()
        }
        .visible_duration(),
        Duration::from_millis(4000)
    );

    assert_eq!(OverlayTextSize::Small.font_sizes(), (12.0, 10.0));
    assert_eq!(OverlayTextSize::Normal.font_sizes(), (15.0, 12.0));
    assert_eq!(OverlayTextSize::Large.font_sizes(), (18.0, 14.0));
}

#[test]
fn overlay_request_serialization_roundtrip() {
    let request = OverlayRequest {
        event: sample_event(),
        appearance: OverlayAppearance {
            speed: OverlaySpeed::Slow,
            text_size: OverlayTextSize::Large,
            animation_enabled: true,
            animation_style: OverlayAnimationStyle::Fade,
        },
    };

    let json = serde_json::to_string(&request).expect("serialização falhou");
    let parsed: OverlayRequest = serde_json::from_str(&json).expect("desserialização falhou");
    assert_eq!(request, parsed);
}
