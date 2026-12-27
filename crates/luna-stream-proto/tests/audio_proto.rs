use luna_stream_proto::{RecordStartParams, SystemAudioMode};

#[test]
fn audio_config_defaults() {
    let raw = r#"{"output":"/x.mkv"}"#;
    let params: RecordStartParams = serde_json::from_str(raw).expect("deserialize params");
    assert_eq!(params.audio.mode, SystemAudioMode::Isolated);
    assert!(params.audio.game);
    assert!(params.audio.voice);
    assert!(params.audio.microphone);
    assert_eq!(params.audio.mic_device, None);
    assert_eq!(params.audio.output_device, None);
}

#[test]
fn audio_config_custom() {
    let raw = r#"{
        "output": "/x.mkv",
        "audio": {
            "mode": "desktop_loopback",
            "game": true,
            "voice": false,
            "microphone": true,
            "mic_device": "Fifine Mic",
            "output_device": "alsa_output.usb-HyperX"
        }
    }"#;
    let params: RecordStartParams = serde_json::from_str(raw).expect("deserialize custom params");
    assert_eq!(params.audio.mode, SystemAudioMode::DesktopLoopback);
    assert!(params.audio.game);
    assert!(!params.audio.voice);
    assert!(params.audio.microphone);
    assert_eq!(params.audio.mic_device.as_deref(), Some("Fifine Mic"));
    assert_eq!(
        params.audio.output_device.as_deref(),
        Some("alsa_output.usb-HyperX")
    );
}
