use gstreamer as gst;
use luna_stream_proto::{
    AudioConfig, Codec, ContainerFormat, EncoderInfo, EncoderKind, NoiseSuppression, QualityPreset,
    SystemAudioMode, VideoRecordConfig,
};
use luna_streamd::pipeline::{AudioSourceKind, VideoSource, describe_producer, select_aac_encoder};
use luna_streamd::replay_buffer::TrackId;

fn sw_enc() -> EncoderInfo {
    EncoderInfo {
        element: "openh264enc".into(),
        codec: Codec::H264,
        kind: EncoderKind::Software,
    }
}

#[test]
fn describe_producer_builds_parsable_mp4_and_mkv_appsink_pipelines() {
    gst::init().unwrap();
    let audio = AudioConfig {
        mode: SystemAudioMode::Isolated,
        game: true,
        voice: true,
        microphone: true,
        mic_device: None,
        output_device: None,
        noise_suppression: NoiseSuppression::Off,
    };

    let (desc_mp4, tracks_mp4) = describe_producer(
        &VideoSource::Test,
        &sw_enc(),
        60,
        &VideoRecordConfig::default(),
        &audio,
        AudioSourceKind::Test,
        ContainerFormat::Mp4,
    );
    assert_eq!(tracks_mp4, vec![TrackId::Video, TrackId::AudioMix]);
    assert!(desc_mp4.contains("h264parse config-interval=-1 ! video/x-h264,stream-format=avc,alignment=au ! appsink name=vsink"));
    assert!(
        desc_mp4.contains("audio/mpeg,mpegversion=4,stream-format=raw ! appsink name=asink_mix")
    );
    assert!(!desc_mp4.contains("mp4mux"));
    // Áudio simples: todas as fontes caem direto no mixer, sem trilhas isoladas.
    assert!(
        !desc_mp4.contains("tee name="),
        "não deve haver trilhas separadas: {desc_mp4}"
    );
    // VFR: sem videorate/caps de framerate fixo — duplicar para 60fps estoura a
    // capacidade da cadeia (conversão+encode ~29ms/quadro) e faz o pipewiresrc
    // dropar quadros; a cadeia deve processar só os quadros que a fonte entrega.
    assert!(
        !desc_mp4.contains("videorate"),
        "não deve haver videorate: {desc_mp4}"
    );
    assert!(
        !desc_mp4.contains("framerate="),
        "não deve haver caps de framerate fixo: {desc_mp4}"
    );
    gst::parse::launch(&desc_mp4).expect("pipeline produtor MP4 deve compilar no GStreamer");

    let (desc_mkv, tracks_mkv) = describe_producer(
        &VideoSource::Test,
        &sw_enc(),
        30,
        &VideoRecordConfig::default(),
        &AudioConfig {
            noise_suppression: NoiseSuppression::Off,
            ..audio
        },
        AudioSourceKind::Test,
        ContainerFormat::Mkv,
    );
    assert_eq!(tracks_mkv, vec![TrackId::Video, TrackId::AudioMix]);
    assert!(desc_mkv.contains("opusparse ! audio/x-opus ! appsink name=asink_mix"));
    gst::parse::launch(&desc_mkv).expect("pipeline produtor MKV deve compilar no GStreamer");
}

#[test]
fn applies_custom_cqp_and_resolution_scale() {
    gst::init().expect("gst init");
    let enc_vaapi = EncoderInfo {
        element: "vah264enc".to_string(),
        codec: Codec::H264,
        kind: EncoderKind::Hardware,
    };
    let no_audio = AudioConfig {
        game: false,
        voice: false,
        microphone: false,
        ..Default::default()
    };

    let video_cfg = VideoRecordConfig {
        width: Some(1920),
        height: Some(1080),
        quality: QualityPreset::Ultra,
        bitrate_kbps: None,
    };
    let (desc, _) = describe_producer(
        &VideoSource::Test,
        &enc_vaapi,
        60,
        &video_cfg,
        &no_audio,
        AudioSourceKind::Test,
        ContainerFormat::Mp4,
    );
    assert!(desc.contains("rate-control=cqp qpi=18"));
    assert!(desc.contains("width=1920,height=1080"));

    // Bitrate explícito
    let video_cfg_bitrate = VideoRecordConfig {
        width: None,
        height: None,
        quality: QualityPreset::High,
        bitrate_kbps: Some(12000),
    };
    let (desc_bitrate, _) = describe_producer(
        &VideoSource::Test,
        &enc_vaapi,
        60,
        &video_cfg_bitrate,
        &no_audio,
        AudioSourceKind::Test,
        ContainerFormat::Mp4,
    );
    assert!(desc_bitrate.contains("bitrate=12000"));

    let aac = select_aac_encoder();
    assert!(aac == "fdkaacenc" || aac == "avenc_aac");
}

// Em DesktopLoopback não existe router/null-sink luna_voice (só o modo Isolated
// cria): a fonte de voz apontaria para um sink inexistente e derrubaria o
// pipeline. O áudio do desktop (incluindo chamadas) já entra pelo loopback.
#[test]
fn desktop_loopback_drops_voice_track() {
    gst::init().unwrap();
    let enc = EncoderInfo {
        element: "openh264enc".into(),
        codec: Codec::H264,
        kind: EncoderKind::Software,
    };
    let audio = AudioConfig {
        mode: SystemAudioMode::DesktopLoopback,
        game: true,
        voice: true,
        microphone: false,
        mic_device: None,
        output_device: Some("alsa_output.usb-HyperX".to_string()),
        noise_suppression: NoiseSuppression::Off,
    };

    let (desc, tracks) = describe_producer(
        &VideoSource::Test,
        &enc,
        30,
        &VideoRecordConfig::default(),
        &audio,
        AudioSourceKind::PipeWire,
        ContainerFormat::Mp4,
    );

    assert_eq!(
        tracks,
        vec![TrackId::Video, TrackId::AudioMix],
        "loopback usa o mix único: {tracks:?}"
    );
    assert!(
        !desc.contains("luna_voice.monitor"),
        "pipeline não deve referenciar sink inexistente: {desc}"
    );
    assert!(
        desc.contains(r#"device="alsa_output.usb-HyperX.monitor""#),
        "game continua no loopback do sink escolhido: {desc}"
    );
}
