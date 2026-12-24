use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::mpsc;

use luna_stream_proto::{HOTKEY_SAVE_CLIP, HOTKEY_TOGGLE_CAPTURE, HOTKEY_TOGGLE_RECORD};
use luna_stream_ui::gallery::{GalleryFilter, MediaKind};
use luna_stream_ui::overlay::{OverlayEvent, OverlayKind};
use luna_stream_ui::supervisor::{
    SupervisorCallbacks, SupervisorConfig, UiCommand, UiSnapshot, format_rpc_error_pt_br,
    run_supervisor,
};

#[tokio::test]
async fn supervisor_lifecycle_ipc_and_gallery_v2() {
    tokio::time::timeout(Duration::from_secs(12), async {
        let tmp = tempfile::tempdir().unwrap();
        let sock_path = tmp.path().join("daemon.sock");
        let cfg_path = tmp.path().join("ui.json");
        let recordings_dir = tmp.path().join("Luna");
        let clips_dir = recordings_dir.join("Clips");
        let cache_dir = tmp.path().join("cache");

        std::fs::create_dir_all(&clips_dir).unwrap();
        std::fs::create_dir_all(&cache_dir).unwrap();

        let listener = UnixListener::bind(&sock_path).unwrap();

        // Servidor Unix socket simulando respostas v2 do daemon
        let server_task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let (reader, mut writer) = stream.into_split();
                    let mut reader = BufReader::new(reader);
                    let mut line = String::new();

                    while let Ok(n) = reader.read_line(&mut line).await {
                        if n == 0 {
                            break;
                        }
                        let req: serde_json::Value = serde_json::from_str(&line).unwrap();
                        let id = req.get("id").cloned().unwrap_or(serde_json::json!(1));
                        let method = req["method"].as_str().unwrap_or("");

                        let resp = match method {
                            "daemon.ping" => {
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": { "version": "0.6.0", "protocol": 1 }
                                })
                            }
                            "encoder.list" => {
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "encoders": [{ "element": "vah264enc", "codec": "h264", "kind": "hardware" }],
                                        "selected": "vah264enc"
                                    }
                                })
                            }
                            "system.capabilities" => {
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "total_ram_mb": 16384,
                                        "max_buffer_ram_mb": 8192,
                                        "encoder_kind": "hardware",
                                        "min_bitrate_kbps": 1000,
                                        "max_bitrate_kbps": 150000,
                                        "min_fps": 15,
                                        "max_fps": 240,
                                        "max_replay_secs": 1800
                                    }
                                })
                            }
                            "audio.devices" => {
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "inputs": [{ "id": "alsa_input.usb-Fifine", "label": "Fifine Mic" }],
                                        "outputs": [{ "id": "alsa_output.usb-HyperX", "label": "HyperX Cloud" }]
                                    }
                                })
                            }
                            "hotkeys.configure" => {
                                // Simula portal lento: o supervisor não pode travar esperando.
                                tokio::time::sleep(Duration::from_millis(200)).await;
                                let p = &req["params"];
                                let bindings = p["bindings"]
                                    .as_array()
                                    .cloned()
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|b| serde_json::json!({
                                        "id": b["id"],
                                        "trigger": b["trigger"],
                                        "bound": true
                                    }))
                                    .collect::<Vec<_>>();
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": { "bindings": bindings }
                                })
                            }
                            "replay.start" => {
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "hotkey_trigger": "ALT+F5"
                                    }
                                })
                            }
                            "replay.status" => {
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "active": true,
                                        "buffered_ms": 15000,
                                        "ram_bytes": 100 * 1024 * 1024,
                                        "duration_secs": 30,
                                        "max_ram_mb": 512,
                                        "encoder": "vah264enc",
                                        "hotkey_bound": true,
                                        "last_error": null
                                    }
                                })
                            }
                            "record.status" => {
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "recording": false,
                                        "duration_ms": 0,
                                        "bytes_written": 0
                                    }
                                })
                            }
                            "media.inspect" => {
                                let out = req["params"]["thumb_output"].as_str().unwrap_or("");
                                if !out.is_empty() {
                                    let p = std::path::Path::new(out);
                                    if let Some(parent) = p.parent() {
                                        let _ = std::fs::create_dir_all(parent);
                                    }
                                    let _ = std::fs::write(p, b"mock-png");
                                }
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "duration_ms": 25000,
                                        "thumb_written": true
                                    }
                                })
                            }
                            "replay.save" => {
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "path": "/tmp/Luna/Clips/Clip_2026-11-08_14-30-00_Valorant.mp4"
                                    }
                                })
                            }
                            _ => {
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "error": { "code": -32601, "message": "Method not found" }
                                })
                            }
                        };

                        let mut bytes = serde_json::to_vec(&resp).unwrap();
                        bytes.push(b'\n');
                        let _ = writer.write_all(&bytes).await;
                        line.clear();
                    }
                });
            }
        });

        // Cria previamente um arquivo de clipe
        let test_clip = clips_dir.join("Clip_2026-11-08_14-30-00_Valorant.mp4");
        std::fs::write(&test_clip, vec![0u8; 10000]).unwrap();

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let last_snapshot = Arc::new(Mutex::new(UiSnapshot::default()));
        let snap_ref = last_snapshot.clone();

        let quit_called = Arc::new(AtomicBool::new(false));
        let quit_ref = quit_called.clone();

        let overlay_events: Arc<Mutex<Vec<OverlayKind>>> = Arc::new(Mutex::new(Vec::new()));
        let overlay_ref = overlay_events.clone();

        let callbacks = SupervisorCallbacks {
            on_snapshot: Box::new(move |snap| {
                let mut guard = snap_ref.lock().unwrap();
                *guard = snap;
            }),
            on_show_window: Box::new(|| {}),
            on_quit: Box::new(move || {
                quit_ref.store(true, Ordering::SeqCst);
            }),
            on_overlay: Box::new(move |event| {
                overlay_ref.lock().unwrap().push(event.kind);
            }),
        };

        let cfg = SupervisorConfig {
            socket_path: sock_path,
            config_path: cfg_path,
            clips_dir: clips_dir.clone(),
            daemon_bin_override: None,
            auto_spawn: false,
        };

        let sup_task = tokio::spawn(run_supervisor(cfg, cmd_rx, None, callbacks));

        // Aguarda conexão e consulta inicial de capabilities, devices e media.inspect
        tokio::time::sleep(Duration::from_millis(800)).await;

        {
            let snap = last_snapshot.lock().unwrap().clone();
            assert!(snap.daemon_connected);
            assert_eq!(snap.caps.max_bitrate_kbps, 150000);
            assert_eq!(snap.audio_inputs.len(), 1);
            assert_eq!(snap.audio_outputs.len(), 1);
            assert_eq!(snap.audio_inputs[0].label, "Fifine Mic");

            // Verifica galeria
            assert_eq!(snap.gallery_items.len(), 1);
            assert_eq!(snap.gallery_items[0].title, "Valorant");
            assert_eq!(snap.gallery_items[0].duration_ms, 25000);
            assert_eq!(snap.gallery_items[0].kind, MediaKind::Clip);
            assert!(snap.gallery_items[0].probed);
            assert_eq!(snap.recent_items.len(), 1);
        }

        // Teste de rejeição de atalho duplicado
        cmd_tx
            .send(UiCommand::CaptureHotkey {
                bind_id: HOTKEY_TOGGLE_RECORD.into(),
                trigger: "ALT+F5".into(), // mesmo do clipe (save_clip) -> conflito!
            })
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;

        {
            let snap = last_snapshot.lock().unwrap().clone();
            assert!(
                snap.error_banner.contains("já está em uso"),
                "deve alertar sobre atalho em uso: {}",
                snap.error_banner
            );
            assert_eq!(snap.hotkey_conflict_bind_id, HOTKEY_SAVE_CLIP);
        }

        // Teste de captura válida de atalho e garantia de preservação no UpdatePreferences
        cmd_tx
            .send(UiCommand::CaptureHotkey {
                bind_id: HOTKEY_TOGGLE_RECORD.into(),
                trigger: "CTRL+F12".into(),
            })
            .unwrap();
        // Pref aparece antes do hotkeys.configure (200ms no mock) terminar.
        tokio::time::sleep(Duration::from_millis(50)).await;
        {
            let snap = last_snapshot.lock().unwrap().clone();
            assert_eq!(snap.prefs.record_hotkey, "CTRL+F12");
            assert!(snap.hotkey_conflict_bind_id.is_empty());
        }
        tokio::time::sleep(Duration::from_millis(300)).await;

        // Captura da bind de toggle de captura (replay) atualiza a pref correta
        cmd_tx
            .send(UiCommand::CaptureHotkey {
                bind_id: HOTKEY_TOGGLE_CAPTURE.into(),
                trigger: "CTRL+F7".into(),
            })
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;

        {
            let snap = last_snapshot.lock().unwrap().clone();
            assert_eq!(snap.prefs.capture_hotkey, "CTRL+F7");
        }

        // Durante replay ativo, UpdatePreferences bloqueia se houver qualquer mudança
        // que exija restart (bitrate, fps, resolution, etc.). Testa que configurações
        // que NÃO exigem restart são aplicadas, e binds customizados são preservados.
        let mut prefs_update = last_snapshot.lock().unwrap().prefs.clone();
        prefs_update.record_hotkey = "ALT+F9".into(); // simula default do read_preferences_from_window
        // overlay_enabled NÃO exige restart → deve ser aplicado mesmo durante replay
        prefs_update.overlay_enabled = false;
        // clear_after_save também não exige restart
        prefs_update.clear_after_save = true;
        cmd_tx
            .send(UiCommand::UpdatePreferences(prefs_update))
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;

        {
            let snap = last_snapshot.lock().unwrap().clone();
            // configurações sem restart devem ter sido aplicadas
            assert!(!snap.prefs.overlay_enabled, "overlay_enabled deve mudar durante replay ativo");
            assert!(snap.prefs.clear_after_save, "clear_after_save deve mudar durante replay ativo");
            // bind customizado deve ser preservado
            assert_eq!(
                snap.prefs.record_hotkey, "CTRL+F12",
                "UpdatePreferences deve preservar binds customizados"
            );
        }

        // Bitrate durante replay ativo é recusado: a sessão vigente não pode mudar.
        let before_bitrate = last_snapshot.lock().unwrap().prefs.bitrate_kbps;
        let mut prefs_update2 = last_snapshot.lock().unwrap().prefs.clone();
        prefs_update2.bitrate_kbps = 28000;
        prefs_update2.record_hotkey = "ALT+F9".into();
        cmd_tx
            .send(UiCommand::UpdatePreferences(prefs_update2))
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;

        {
            let snap = last_snapshot.lock().unwrap().clone();
            assert_eq!(
                snap.prefs.bitrate_kbps, before_bitrate,
                "bitrate_kbps não deve mudar durante replay ativo"
            );
            assert_eq!(
                snap.error_banner,
                "Pare a gravação ou o replay antes de alterar estas configurações."
            );
            assert_eq!(
                snap.prefs.record_hotkey, "CTRL+F12",
                "rejeição não deve sobrescrever binds customizados"
            );
        }

        // Teste de exclusão em duas etapas
        // 1. Request
        cmd_tx
            .send(UiCommand::RequestDeleteMedia(test_clip.clone()))
            .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;

        {
            let snap = last_snapshot.lock().unwrap().clone();
            assert_eq!(snap.confirming_delete_path, test_clip.to_string_lossy());
            assert!(test_clip.exists(), "arquivo ainda deve existir no 1º passo");
        }

        // 2. Confirm
        cmd_tx
            .send(UiCommand::ConfirmDeleteMedia(test_clip.clone()))
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;

        {
            let snap = last_snapshot.lock().unwrap().clone();
            assert!(snap.confirming_delete_path.is_empty());
            assert!(!test_clip.exists(), "arquivo deve ter sido apagado após confirmação");
            assert_eq!(snap.gallery_items.len(), 0);
        }

        // Cooldown de 1s só vale para o refresh de ClipSaved; outros eventos do
        // daemon (ex.: RecordStarted) não podem ser engolidos dentro da janela.
        cmd_tx
            .send(UiCommand::OverlayEvent(OverlayEvent {
                kind: OverlayKind::ClipSaved,
                title: "Clipe salvo".into(),
                subtitle: "Clip_01.mp4".into(),
            }))
            .unwrap();
        cmd_tx
            .send(UiCommand::OverlayEvent(OverlayEvent {
                kind: OverlayKind::RecordStarted,
                title: "Gravação iniciada".into(),
                subtitle: "Capturando vídeo e áudio".into(),
            }))
            .unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        {
            let events = overlay_events.lock().unwrap().clone();
            assert!(
                events.contains(&OverlayKind::RecordStarted),
                "RecordStarted dentro de 1s de ClipSaved não pode ser descartado: {events:?}"
            );
        }

        // Encerramento
        cmd_tx.send(UiCommand::Quit).unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(quit_called.load(Ordering::SeqCst));

        server_task.abort();
        sup_task.abort();
    })
    .await
    .unwrap();
}

#[test]
fn format_rpc_error_pt_br_messages() {
    use luna_streamctl::client::ClientError;

    assert_eq!(
        format_rpc_error_pt_br(&ClientError::Rpc(1005, "permission".into())),
        "Compartilhamento de tela cancelado."
    );
    assert_eq!(
        format_rpc_error_pt_br(&ClientError::Rpc(1006, "no enc".into())),
        "Nenhum codificador H.264 compatível foi encontrado no GStreamer."
    );
    assert_eq!(
        format_rpc_error_pt_br(&ClientError::NotRunning),
        "Motor luna-streamd não encontrado. Verifique a instalação."
    );
}

#[tokio::test]
async fn test_supervisor_syncs_filter_date() {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::sync::mpsc;

    let tmp = tempfile::tempdir().unwrap();
    let sock_path = tmp.path().join("daemon.sock");
    let cfg_path = tmp.path().join("ui.json");
    let recordings_dir = tmp.path().join("Luna");
    let clips_dir = recordings_dir.join("Clips");
    let cache_dir = tmp.path().join("cache");

    std::fs::create_dir_all(&clips_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let listener = UnixListener::bind(&sock_path).unwrap();

    let server_task = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (reader, mut writer) = stream.into_split();
                let mut reader = BufReader::new(reader);
                let mut line = String::new();

                while let Ok(n) = reader.read_line(&mut line).await {
                    if n == 0 {
                        break;
                    }
                    let req: serde_json::Value = serde_json::from_str(&line).unwrap();
                    let id = req.get("id").cloned().unwrap_or(serde_json::json!(1));
                    let method = req["method"].as_str().unwrap_or("");

                    let resp = match method {
                        "daemon.ping" => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "result": { "version": "0.6.0", "protocol": 1 }
                        }),
                        "encoder.list" => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "result": { "encoders": [{ "element": "vah264enc", "codec": "h264", "kind": "hardware" }], "selected": "vah264enc" }
                        }),
                        "system.capabilities" => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "result": { "total_ram_mb": 16384, "max_buffer_ram_mb": 8192, "encoder_kind": "hardware", "min_bitrate_kbps": 1000, "max_bitrate_kbps": 150000, "min_fps": 15, "max_fps": 240, "max_replay_secs": 1800 }
                        }),
                        "audio.devices" => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "result": { "inputs": [{ "id": "alsa_input.usb-Fifine", "label": "Fifine Mic" }], "outputs": [{ "id": "alsa_output.usb-HyperX", "label": "HyperX Cloud" }] }
                        }),
                        "hotkeys.configure" => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "result": { "bindings": [
                                { "id": "toggle_capture", "trigger": "ALT+F7", "bound": true },
                                { "id": "save_clip", "trigger": "ALT+F8", "bound": true },
                                { "id": "toggle_record", "trigger": "ALT+F9", "bound": true },
                                { "id": "toggle_window", "trigger": "ALT+F12", "bound": true }
                            ] }
                        }),
                        "replay.status" => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "result": { "active": false, "buffered_ms": 0, "ram_bytes": 0, "duration_secs": 30, "max_ram_mb": 512, "encoder": "vah264enc", "hotkey_bound": true, "last_error": null }
                        }),
                        "record.status" => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "result": { "recording": false, "duration_ms": 0, "bytes_written": 0 }
                        }),
                        "media.inspect" => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "result": { "duration_ms": 25000, "thumb_written": true }
                        }),
                        _ => serde_json::json!({
                            "jsonrpc": "2.0", "id": id,
                            "error": { "code": -32601, "message": "Method not found" }
                        }),
                    };
                    let mut bytes = serde_json::to_vec(&resp).unwrap();
                    bytes.push(b'\n');
                    let _ = writer.write_all(&bytes).await;
                    line.clear();
                }
            });
        }
    });

    // Create test clips with different dates
    let clip_nov8 = clips_dir.join("Clip_2026-11-08_10-00-00_Test.mp4");
    let clip_nov9 = clips_dir.join("Clip_2026-11-09_10-00-00_Test.mp4");
    let clip_oct15 = clips_dir.join("Clip_2026-10-15_10-00-00_Test.mp4");
    std::fs::write(&clip_nov8, vec![0u8; 10000]).unwrap();
    std::fs::write(&clip_nov9, vec![0u8; 10000]).unwrap();
    std::fs::write(&clip_oct15, vec![0u8; 10000]).unwrap();

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let last_snapshot = Arc::new(Mutex::new(UiSnapshot::default()));
    let snap_ref = last_snapshot.clone();

    let quit_called = Arc::new(AtomicBool::new(false));
    let quit_ref = quit_called.clone();

    let callbacks = SupervisorCallbacks {
        on_snapshot: Box::new(move |snap| {
            let mut guard = snap_ref.lock().unwrap();
            *guard = snap;
        }),
        on_show_window: Box::new(|| {}),
        on_quit: Box::new(move || {
            quit_ref.store(true, Ordering::SeqCst);
        }),
        on_overlay: Box::new(move |_event| {}),
    };

    let cfg = SupervisorConfig {
        socket_path: sock_path,
        config_path: cfg_path,
        clips_dir: clips_dir.clone(),
        daemon_bin_override: None,
        auto_spawn: false,
    };

    let sup_task = tokio::spawn(run_supervisor(cfg, cmd_rx, None, callbacks));

    tokio::time::sleep(Duration::from_millis(800)).await;

    // Initial snapshot should have empty filter dates
    {
        let snap = last_snapshot.lock().unwrap().clone();
        assert!(snap.daemon_connected);
        assert_eq!(snap.filter_date.as_str(), "");
        assert_eq!(snap.filter_end_date.as_str(), "");
        assert_eq!(snap.gallery_items.len(), 3);
    }

    // Send UpdateGalleryFilter with a single-day filter
    cmd_tx
        .send(UiCommand::UpdateGalleryFilter(GalleryFilter {
            kind: None,
            format: None,
            year: None,
            month: None,
            day: None,
            date: Some("2026-11-08".to_string()),
            end_date: None,
        }))
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;

    // Snapshot should now have filter_date = "2026-11-08"
    {
        let snap = last_snapshot.lock().unwrap().clone();
        assert_eq!(snap.filter_date.as_str(), "2026-11-08");
        assert_eq!(snap.filter_end_date.as_str(), "");
        // Gallery items should be filtered (only Nov 8)
        assert_eq!(snap.gallery_items.len(), 1);
        assert_eq!(snap.gallery_items[0].day, 8);
        assert_eq!(snap.gallery_items[0].month, 11);
    }

    // Range filter spanning Oct 15 to Nov 9 includes all three clips
    cmd_tx
        .send(UiCommand::UpdateGalleryFilter(GalleryFilter {
            kind: None,
            format: None,
            year: None,
            month: None,
            day: None,
            date: Some("2026-10-15".to_string()),
            end_date: Some("2026-11-09".to_string()),
        }))
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;

    {
        let snap = last_snapshot.lock().unwrap().clone();
        assert_eq!(snap.filter_date.as_str(), "2026-10-15");
        assert_eq!(snap.filter_end_date.as_str(), "2026-11-09");
        assert_eq!(snap.gallery_items.len(), 3);
    }

    // Clear filter (empty date)
    cmd_tx
        .send(UiCommand::UpdateGalleryFilter(GalleryFilter {
            kind: None,
            format: None,
            year: None,
            month: None,
            day: None,
            date: None,
            end_date: None,
        }))
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;

    {
        let snap = last_snapshot.lock().unwrap().clone();
        assert_eq!(snap.filter_date.as_str(), "");
        assert_eq!(snap.filter_end_date.as_str(), "");
        // All items should be visible again
        assert_eq!(snap.gallery_items.len(), 3);
    }

    cmd_tx.send(UiCommand::Quit).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(quit_called.load(Ordering::SeqCst));

    server_task.abort();
    sup_task.abort();
}
