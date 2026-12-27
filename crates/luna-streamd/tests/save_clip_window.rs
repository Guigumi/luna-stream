use luna_stream_proto::{
    AudioConfig, ContainerFormat, HOTKEY_SAVE_CLIP, HotkeyBinding, HotkeysConfigureParams,
    RecordStartParams, ReplayStartParams, SourceKind,
};
use luna_streamd::hotkey::HotkeyAction;
use luna_streamd::session::SessionManager;
use luna_streamd::token_store::TokenStore;
use std::sync::Arc;
use std::time::Duration;
use tempfile::tempdir;

// O hotkey SaveClip salva a janela `clip_duration_secs` (não o buffer inteiro):
// com ~4s de buffer, janela de 1s e GOP de 1s (fps 30), o clipe fica na ordem
// de ~1s — bem abaixo dos ~4s do buffer completo.
//
// Vive em binário próprio de propósito: combos paralelos de pipelines
// GStreamer + chamadas de portal no mesmo processo mostraram-se frágeis em
// máquinas carregadas (falha silenciosa do replay_save ou stall), e o cenário
// de produção tem um único SessionManager — isolar evita flakiness artificial.
#[tokio::test]
async fn save_clip_hotkey_uses_clip_duration_window() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("warn")
        .with_test_writer()
        .try_init();
    gstreamer::init().expect("gst init");
    let dir = tempdir().unwrap();
    let clip_dir = dir.path().join("clips");
    std::fs::create_dir_all(&clip_dir).unwrap();
    let token_store = Arc::new(TokenStore::new(dir.path().join("tokens")));
    let mgr = SessionManager::new();

    // Pipeline leve e GOP curto (fps 30 → keyframe a cada 1s): primeira quadra
    // chega rápido e a janela de 1s fica bem distante do buffer completo.
    mgr.replay_start(
        ReplayStartParams {
            source: SourceKind::Test,
            format: ContainerFormat::Mp4,
            fps: 30,
            audio: AudioConfig {
                game: false,
                voice: false,
                microphone: false,
                ..Default::default()
            },
            ..Default::default()
        },
        &token_store,
    )
    .await
    .expect("replay start");

    // clip_duration_secs=1 chega pela configure (é de onde o hotkey lê).
    mgr.configure_hotkeys(
        HotkeysConfigureParams {
            bindings: vec![HotkeyBinding {
                id: HOTKEY_SAVE_CLIP.into(),
                trigger: "Alt+F8".into(),
            }],
            record_defaults: RecordStartParams {
                output_dir: Some(clip_dir.clone()),
                format: ContainerFormat::Mp4,
                ..Default::default()
            },
            replay_defaults: ReplayStartParams::default(),
            clip_duration_secs: 1,
        },
        token_store.clone(),
    )
    .await;

    tokio::time::sleep(Duration::from_millis(4000)).await;

    mgr.trigger_hotkey_action(HotkeyAction::SaveClip, &token_store)
        .await;

    let clips: Vec<_> = std::fs::read_dir(&clip_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("Clip_"))
        })
        .collect();
    assert_eq!(
        clips.len(),
        1,
        "hotkey SaveClip deve salvar um clipe: {clips:?}"
    );

    let discoverer = gstreamer_pbutils::Discoverer::new(gstreamer::ClockTime::from_seconds(5))
        .expect("discoverer");
    let uri = format!("file://{}", clips[0].to_str().unwrap());
    let info = discoverer.discover_uri(&uri).expect("discover clip");
    let duration_ms = info.duration().map(|d| d.mseconds()).unwrap_or(0);
    assert!(
        (500..=2500).contains(&duration_ms),
        "clipe deve usar a janela de ~1s (um GOP a 30fps), não o buffer de ~4s; obtido: {duration_ms}ms"
    );

    mgr.replay_stop().await.expect("replay stop");
}
