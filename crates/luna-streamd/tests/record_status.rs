use gstreamer as gst;
use luna_stream_proto::{
    AudioConfig, ContainerFormat, ErrorCode, NoiseSuppression, QualityPreset, RecordStartParams,
    RecordStartResult, RecordStatusResult, RecordStopResult, ReplaySaveParams, ReplayStartParams,
    SourceKind, SystemAudioMode, VideoRecordConfig, methods,
};
use luna_streamd::handlers::{Daemon, Handler};
use luna_streamd::session::SessionManager;
use luna_streamd::token_store::TokenStore;
use std::sync::Arc;
use std::time::Duration;
use tempfile::tempdir;

#[tokio::test]
async fn test_record_status_lifecycle() {
    gst::init().expect("gst init");
    let dir = tempdir().unwrap();
    let out = dir.path().join("status_test.mp4");

    let daemon = Daemon::new();

    // 1. Status inicial deve ser idle (não gravando)
    let idle_val = daemon
        .handle(methods::RECORD_STATUS, serde_json::Value::Null)
        .await
        .expect("handle status idle");
    let idle_status: RecordStatusResult = serde_json::from_value(idle_val).expect("parse status");
    assert!(!idle_status.recording);
    assert_eq!(idle_status.duration_ms, 0);
    assert_eq!(idle_status.bytes_written, 0);
    assert_eq!(idle_status.path, None);
    assert_eq!(idle_status.format, None);

    // 2. Inicia gravação com source de teste
    let params = RecordStartParams {
        output: Some(out.clone()),
        output_dir: None,
        game_name: None,
        format: ContainerFormat::Mp4,
        source: SourceKind::Test,
        fps: 30,
        video: VideoRecordConfig {
            width: None,
            height: None,
            quality: QualityPreset::High,
            bitrate_kbps: None,
        },
        audio: AudioConfig {
            mode: SystemAudioMode::Isolated,
            game: true,
            voice: false,
            microphone: false,
            mic_device: None,
            output_device: None,
            separate_tracks: true,
            noise_suppression: NoiseSuppression::Off,
        },
    };

    let start_val = daemon
        .handle(
            methods::RECORD_START,
            serde_json::to_value(&params).unwrap(),
        )
        .await
        .expect("handle start");
    let start_res: RecordStartResult =
        serde_json::from_value(start_val).expect("parse start result");
    assert_eq!(start_res.path, out);
    assert_eq!(start_res.format, ContainerFormat::Mp4);

    // Aguarda 1.2 segundos para progresso de gravação e escrita de blocos
    tokio::time::sleep(Duration::from_millis(1200)).await;

    // 3. Status durante gravação ativa
    let active_val = daemon
        .handle(methods::RECORD_STATUS, serde_json::Value::Null)
        .await
        .expect("handle status active");
    let active_status: RecordStatusResult =
        serde_json::from_value(active_val).expect("parse active status");
    assert!(active_status.recording);
    assert!(
        active_status.duration_ms >= 800,
        "duração deve ser >= 800ms, obtido: {}",
        active_status.duration_ms
    );
    assert!(
        active_status.bytes_written > 0,
        "bytes_written deve ser > 0 durante gravação ativa"
    );
    assert_eq!(active_status.path, Some(out.clone()));
    assert_eq!(active_status.format, Some(ContainerFormat::Mp4));

    // 4. Finaliza a gravação e valida bytes_written final
    let stop_val = daemon
        .handle(methods::RECORD_STOP, serde_json::Value::Null)
        .await
        .expect("handle stop");
    let stop_res: RecordStopResult = serde_json::from_value(stop_val).expect("parse stop result");
    assert_eq!(stop_res.path, out);
    assert!(stop_res.duration_ms >= 1000);
    assert!(stop_res.bytes_written >= active_status.bytes_written);

    // 5. Após stop, status volta a ser idle
    let post_stop_val = daemon
        .handle(methods::RECORD_STATUS, serde_json::Value::Null)
        .await
        .expect("handle post-stop status");
    let post_stop_status: RecordStatusResult =
        serde_json::from_value(post_stop_val).expect("parse post-stop status");
    assert!(!post_stop_status.recording);
}

// Rede de segurança para starts concorrentes: exatamente uma sessão, erro
// limpo no perdedor (nunca Internal/PipelineFailed), nenhum deadlock e
// gravação saudável depois. Com source Test o start é síncrono (sem ponto de
// yield), então o perdedor pode cair no caminho compartilhado (AlreadyRecording)
// ou no guard de "starting" — ambos limpos. O guard específico do portal (que
// cede por segundos em produção) é verificado por revisão: o ambiente de teste
// não tem como reproduzir o yield do diálogo.
#[tokio::test]
async fn concurrent_record_start_yields_exactly_one_session() {
    gst::init().expect("gst init");
    let dir = tempdir().unwrap();
    let token_store = Arc::new(TokenStore::new(dir.path().join("tokens")));
    let mgr = SessionManager::new();

    let mk = |name: &str| RecordStartParams {
        output: Some(dir.path().join(format!("{name}.mp4"))),
        source: SourceKind::Test,
        ..Default::default()
    };

    let (m1, m2) = (mgr.clone(), mgr.clone());
    let (t1, t2) = (token_store.clone(), token_store.clone());
    let (p1, p2) = (mk("rec_a"), mk("rec_b"));

    let (r1, r2) = tokio::time::timeout(Duration::from_secs(30), async move {
        tokio::join!(m1.record_start(p1, &t1), m2.record_start(p2, &t2))
    })
    .await
    .expect("starts concorrentes não podem deadlockar");

    let results = [r1, r2];
    let oks = results.iter().filter(|r| r.is_ok()).count();
    assert_eq!(oks, 1, "exatamente um start concorrente deve vencer");

    let err = results
        .iter()
        .find_map(|r| r.as_ref().err())
        .expect("um start deve falhar");
    let clean = err.code == ErrorCode::AlreadyRecording as i32
        || (err.code == ErrorCode::InvalidParams as i32
            && err.message.to_lowercase().contains("iniciando"));
    assert!(
        clean,
        "o perdedor deve receber erro limpo (AlreadyRecording ou starting), obtido: {} — {}",
        err.code, err.message
    );

    let status = tokio::time::timeout(Duration::from_secs(2), mgr.record_status())
        .await
        .expect("status não pode bloquear após os starts");
    assert!(status.recording, "a sessão vencedora deve estar gravando");

    let stop = mgr.record_stop().await.expect("stop final");
    assert!(stop.bytes_written > 0, "gravação vencedora deve ter dados");
}

// Pause/resume de gravação refletido no status (cobertura de sessão; o
// caminho do muxer já é testado em tests/muxer.rs).
#[tokio::test]
async fn record_toggle_pause_reflects_in_status() {
    gst::init().expect("gst init");
    let dir = tempdir().unwrap();
    let token_store = Arc::new(TokenStore::new(dir.path().join("tokens")));
    let mgr = SessionManager::new();

    mgr.record_start(
        RecordStartParams {
            output: Some(dir.path().join("pause_test.mp4")),
            source: SourceKind::Test,
            format: ContainerFormat::Mp4,
            ..Default::default()
        },
        &token_store,
    )
    .await
    .expect("start");

    assert!(mgr.record_toggle_pause().await.expect("pause"));
    assert!(
        mgr.record_status().await.paused,
        "status deve reportar paused"
    );

    assert!(!mgr.record_toggle_pause().await.expect("resume"));
    assert!(!mgr.record_status().await.paused);

    mgr.record_stop().await.expect("stop");
}

// Códigos de erro das transições inválidas no nível de produção (SessionManager),
// não mais só no Recorder morto.
#[tokio::test]
async fn session_error_codes_for_invalid_transitions() {
    gst::init().expect("gst init");
    let dir = tempdir().unwrap();
    let token_store = Arc::new(TokenStore::new(dir.path().join("tokens")));
    let mgr = SessionManager::new();

    // Nada ativo: stops e saves devem falhar com os códigos certos.
    assert_eq!(
        mgr.record_stop().await.unwrap_err().code,
        ErrorCode::NotRecording as i32
    );
    assert_eq!(
        mgr.replay_stop().await.unwrap_err().code,
        ErrorCode::NotReplaying as i32
    );
    assert_eq!(
        mgr.replay_save(ReplaySaveParams::default())
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotReplaying as i32
    );

    // Gravação ativa: segundo record_start deve esbarrar em AlreadyRecording.
    mgr.record_start(
        RecordStartParams {
            output: Some(dir.path().join("a.mp4")),
            source: SourceKind::Test,
            format: ContainerFormat::Mp4,
            ..Default::default()
        },
        &token_store,
    )
    .await
    .expect("start");
    assert_eq!(
        mgr.record_start(
            RecordStartParams {
                output: Some(dir.path().join("b.mp4")),
                source: SourceKind::Test,
                format: ContainerFormat::Mp4,
                ..Default::default()
            },
            &token_store,
        )
        .await
        .unwrap_err()
        .code,
        ErrorCode::AlreadyRecording as i32
    );

    // Replay ativo na mesma sessão: segundo replay_start deve esbarrar em AlreadyReplaying.
    let replay_params = || ReplayStartParams {
        source: SourceKind::Test,
        format: ContainerFormat::Mp4,
        ..Default::default()
    };
    mgr.replay_start(replay_params(), &token_store)
        .await
        .expect("replay start");
    assert_eq!(
        mgr.replay_start(replay_params(), &token_store)
            .await
            .unwrap_err()
            .code,
        ErrorCode::AlreadyReplaying as i32
    );

    mgr.replay_stop().await.expect("replay stop");
    mgr.record_stop().await.expect("record stop");
}

// Sessão compartilhada tem codec de áudio fixo pela criação (mkv→Opus,
// mp4→AAC): pedir outro formato em record_start (sessão sem muxer) ou em
// replay_save deve falhar com erro limpo em vez de muxar packets com o
// parser errado. O formato em replay_start do caminho compartilhado não
// cria arquivo (o rb é agnóstico de formato), então não há o que validar lá.
#[tokio::test]
async fn shared_session_rejects_format_mismatch() {
    gst::init().expect("gst init");
    let dir = tempdir().unwrap();
    let token_store = Arc::new(TokenStore::new(dir.path().join("tokens")));
    let mgr = SessionManager::new();

    // Sessão mkv via replay (sem muxer de gravação ativo). SourceKind::Test:
    // o default é Screen, que exigiria portal (indisponível em CI headless).
    mgr.replay_start(
        ReplayStartParams {
            source: SourceKind::Test,
            format: ContainerFormat::Mkv,
            ..Default::default()
        },
        &token_store,
    )
    .await
    .expect("replay mkv");

    // record_start pedindo mp4 na sessão mkv: erro limpo, sem muxer novo.
    let err = mgr
        .record_start(
            RecordStartParams {
                output: Some(dir.path().join("segundo.mp4")),
                source: SourceKind::Test,
                format: ContainerFormat::Mp4,
                ..Default::default()
            },
            &token_store,
        )
        .await
        .expect_err("record_start com formato diferente deve falhar");
    assert_eq!(err.code, ErrorCode::InvalidParams as i32);
    assert!(
        !mgr.record_status().await.recording,
        "nenhum muxer deve ter sido adicionado após o erro"
    );

    // Formato igual continua funcionando (controle positivo).
    mgr.record_start(
        RecordStartParams {
            output: Some(dir.path().join("sess.mkv")),
            source: SourceKind::Test,
            format: ContainerFormat::Mkv,
            ..Default::default()
        },
        &token_store,
    )
    .await
    .expect("record_start mkv na sessão mkv");
    mgr.record_stop().await.expect("record stop");

    // replay_save pedindo mp4 na sessão mkv: erro limpo.
    let err = mgr
        .replay_save(ReplaySaveParams {
            format: ContainerFormat::Mp4,
            ..Default::default()
        })
        .await
        .expect_err("replay_save com formato diferente deve falhar");
    assert_eq!(err.code, ErrorCode::InvalidParams as i32);

    mgr.replay_stop().await.expect("replay stop");
}
