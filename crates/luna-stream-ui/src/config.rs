//! Preferências persistentes do aplicativo com escrita atômica e sanitização.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use luna_stream_overlay::OverlayAppearance;
use luna_stream_proto::{
    AudioConfig, ContainerFormat, HOTKEY_SAVE_CLIP, HOTKEY_TOGGLE_CAPTURE,
    HOTKEY_TOGGLE_PAUSE_RECORD, HOTKEY_TOGGLE_RECORD, HOTKEY_TOGGLE_WINDOW, HotkeyBinding,
    HotkeysConfigureParams, NoiseSuppression, QualityPreset, RecordStartParams, ReplaySaveParams,
    ReplayStartParams, SourceKind, SystemAudioMode, SystemCapabilitiesResult, VideoRecordConfig,
    default_clip_duration_secs,
};
use serde::{Deserialize, Serialize};

use crate::keybind::{
    DEFAULT_CAPTURE_HOTKEY, DEFAULT_PAUSE_HOTKEY, DEFAULT_RECORD_HOTKEY, DEFAULT_REPLAY_HOTKEY,
    DEFAULT_WINDOW_HOTKEY, default_hotkey_for_id, same_hotkey, validate_hotkey,
};

pub const AUDIO_DEVICE_DEFAULT: &str = "default";
pub const AUDIO_DEVICE_OFF: &str = "off";

/// Ordem fixa das binds exibidas nas configurações e enviadas ao daemon.
pub const HOTKEY_IDS: [&str; 5] = [
    HOTKEY_TOGGLE_CAPTURE,
    HOTKEY_SAVE_CLIP,
    HOTKEY_TOGGLE_RECORD,
    HOTKEY_TOGGLE_PAUSE_RECORD,
    HOTKEY_TOGGLE_WINDOW,
];

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResolutionPreset {
    #[default]
    Native,
    P1440,
    P1080,
    P720,
}

impl ResolutionPreset {
    pub fn dimensions(&self) -> (Option<u32>, Option<u32>) {
        match self {
            Self::Native => (None, None),
            Self::P1440 => (Some(2560), Some(1440)),
            Self::P1080 => (Some(1920), Some(1080)),
            Self::P720 => (Some(1280), Some(720)),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Native => "Nativa",
            Self::P1440 => "1440p (2560x1440)",
            Self::P1080 => "1080p (1920x1080)",
            Self::P720 => "720p (1280x720)",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioCaptureProfile {
    GameOnly,
    #[default]
    SystemAndMic,
}

impl AudioCaptureProfile {
    pub fn label(&self) -> &'static str {
        match self {
            Self::GameOnly => "Somente jogo",
            Self::SystemAndMic => "Áudio do sistema",
        }
    }
}

fn default_duration() -> u32 {
    30
}

fn default_ram_mb() -> u32 {
    512
}

fn default_bitrate_kbps() -> u32 {
    15_000
}

fn default_fps() -> u32 {
    60
}

fn default_true() -> bool {
    true
}

fn default_audio_device() -> String {
    AUDIO_DEVICE_DEFAULT.to_string()
}

fn default_replay_hotkey() -> String {
    DEFAULT_REPLAY_HOTKEY.to_string()
}

fn default_record_hotkey() -> String {
    DEFAULT_RECORD_HOTKEY.to_string()
}

fn default_capture_hotkey() -> String {
    DEFAULT_CAPTURE_HOTKEY.to_string()
}

fn default_pause_hotkey() -> String {
    DEFAULT_PAUSE_HOTKEY.to_string()
}

fn default_window_hotkey() -> String {
    DEFAULT_WINDOW_HOTKEY.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UiPreferences {
    #[serde(default = "default_duration")]
    pub replay_duration_secs: u32,
    #[serde(default = "default_bitrate_kbps")]
    pub bitrate_kbps: u32,
    #[serde(default = "default_fps")]
    pub fps: u32,
    #[serde(default)]
    pub resolution: ResolutionPreset,
    #[serde(default)]
    pub format: ContainerFormat,
    #[serde(default)]
    pub audio_profile: AudioCaptureProfile,
    #[serde(default)]
    pub noise_suppression: NoiseSuppression,
    #[serde(default = "default_audio_device")]
    pub output_device: String,
    #[serde(default = "default_audio_device")]
    pub mic_device: String,
    #[serde(default = "default_replay_hotkey")]
    pub replay_hotkey: String,
    #[serde(default = "default_record_hotkey")]
    pub record_hotkey: String,
    #[serde(default = "default_capture_hotkey")]
    pub capture_hotkey: String,
    #[serde(default = "default_pause_hotkey")]
    pub pause_hotkey: String,
    #[serde(default = "default_window_hotkey")]
    pub window_hotkey: String,
    #[serde(default = "default_clip_duration_secs")]
    pub clip_duration_secs: u32,
    #[serde(default)]
    pub clear_after_save: bool,
    #[serde(default)]
    pub start_minimized: bool,
    #[serde(default = "default_true")]
    pub overlay_enabled: bool,
    #[serde(default)]
    pub overlay_appearance: OverlayAppearance,

    // Campos legados da era Slint: mantidos só para carregar configs antigas
    #[serde(default = "default_ram_mb", skip_serializing)]
    pub replay_max_ram_mb: u32,
    #[serde(default, skip_serializing)]
    pub quality: QualityPreset,
    #[serde(default = "default_true", skip_serializing)]
    pub audio_game: bool,
    #[serde(default = "default_true", skip_serializing)]
    pub audio_voice: bool,
    #[serde(default = "default_true", skip_serializing)]
    pub audio_mic: bool,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            replay_duration_secs: 30,
            bitrate_kbps: 15_000,
            fps: 60,
            resolution: ResolutionPreset::Native,
            format: ContainerFormat::Mp4,
            audio_profile: AudioCaptureProfile::SystemAndMic,
            noise_suppression: NoiseSuppression::Off,
            output_device: default_audio_device(),
            mic_device: default_audio_device(),
            replay_hotkey: default_replay_hotkey(),
            record_hotkey: default_record_hotkey(),
            capture_hotkey: default_capture_hotkey(),
            pause_hotkey: default_pause_hotkey(),
            window_hotkey: default_window_hotkey(),
            clip_duration_secs: default_clip_duration_secs(),
            clear_after_save: false,
            start_minimized: false,
            overlay_enabled: true,
            overlay_appearance: OverlayAppearance::default(),
            replay_max_ram_mb: 512,
            quality: QualityPreset::High,
            audio_game: true,
            audio_voice: true,
            audio_mic: true,
        }
    }
}

/// `(min, max)` normalizado: `clamp` panica quando min > max.
fn ordered_bounds(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

/// Calcula o limite máximo de segundos de replay com base na cota de RAM e no bitrate atual em Kbps.
pub fn max_replay_secs_for(max_buffer_ram_mb: u32, bitrate_kbps: u32, hard_cap_secs: u32) -> u32 {
    ((max_buffer_ram_mb as u64 * 8_192) / (bitrate_kbps.max(1_000) as u64))
        // hard_cap vem do daemon via socket e pode ser < 5; u32::clamp panica se min > max
        .clamp(5, (hard_cap_secs as u64).max(5)) as u32
}

impl UiPreferences {
    /// Estimativa de consumo de RAM em megabytes para o buffer com 25% de margem.
    pub fn estimated_buffer_ram_mb(&self) -> u32 {
        (((self.replay_duration_secs as u64 * self.bitrate_kbps as u64) / 8_192) * 125 / 100)
            .max(64) as u32
    }

    /// Sanitiza valores contra as capacidades reais do hardware reportadas pelo daemon.
    pub fn sanitize_with_caps(mut self, caps: &SystemCapabilitiesResult) -> Self {
        // Limites vêm do daemon e podem chegar invertidos; `clamp` panica com min > max.
        let (min_bitrate, max_bitrate) =
            ordered_bounds(caps.min_bitrate_kbps, caps.max_bitrate_kbps);
        let (min_fps, max_fps) = ordered_bounds(caps.min_fps, caps.max_fps);
        self.bitrate_kbps = self.bitrate_kbps.clamp(min_bitrate, max_bitrate);
        self.fps = self.fps.clamp(min_fps, max_fps);
        let max_secs = max_replay_secs_for(
            caps.max_buffer_ram_mb,
            self.bitrate_kbps,
            caps.max_replay_secs,
        );
        self.replay_duration_secs = self.replay_duration_secs.clamp(5, max_secs);
        self.replay_max_ram_mb = self.estimated_buffer_ram_mb();
        self.sanitize_hotkeys();
        self
    }

    /// Garante que valores carregados do disco ou editados estejam estritamente dentro
    /// dos limites suportados pelo protocolo e motor quando nenhuma capacidade dinâmica foi obtida.
    pub fn sanitize(mut self) -> Self {
        self.bitrate_kbps = self.bitrate_kbps.clamp(1_000, 150_000);
        self.fps = self.fps.clamp(15, 240);
        let max_secs = max_replay_secs_for(4_096, self.bitrate_kbps, 1_800);
        self.replay_duration_secs = self.replay_duration_secs.clamp(5, max_secs);
        self.replay_max_ram_mb = self.estimated_buffer_ram_mb();
        self.sanitize_hotkeys();
        self
    }

    pub fn hotkey_for_id(&self, id: &str) -> Option<&str> {
        match id {
            HOTKEY_SAVE_CLIP => Some(&self.replay_hotkey),
            HOTKEY_TOGGLE_RECORD => Some(&self.record_hotkey),
            HOTKEY_TOGGLE_CAPTURE => Some(&self.capture_hotkey),
            HOTKEY_TOGGLE_PAUSE_RECORD => Some(&self.pause_hotkey),
            HOTKEY_TOGGLE_WINDOW => Some(&self.window_hotkey),
            _ => None,
        }
    }

    pub fn set_hotkey_for_id(&mut self, id: &str, trigger: String) -> bool {
        match id {
            HOTKEY_SAVE_CLIP => self.replay_hotkey = trigger,
            HOTKEY_TOGGLE_RECORD => self.record_hotkey = trigger,
            HOTKEY_TOGGLE_CAPTURE => self.capture_hotkey = trigger,
            HOTKEY_TOGGLE_PAUSE_RECORD => self.pause_hotkey = trigger,
            HOTKEY_TOGGLE_WINDOW => self.window_hotkey = trigger,
            _ => return false,
        }
        true
    }

    pub fn other_hotkeys(&self, id: &str) -> Vec<&str> {
        HOTKEY_IDS
            .iter()
            .filter(|other| **other != id)
            .filter_map(|other| self.hotkey_for_id(other))
            .collect()
    }

    /// Id da outra bind que já usa este atalho, para destacar a linha em conflito.
    pub fn hotkey_conflict_owner(&self, id: &str, candidate: &str) -> Option<&'static str> {
        HOTKEY_IDS.iter().copied().find(|other| {
            *other != id
                && self
                    .hotkey_for_id(other)
                    .is_some_and(|h| same_hotkey(h, candidate))
        })
    }

    pub fn reset_hotkeys_to_default(&mut self) {
        self.replay_hotkey = default_replay_hotkey();
        self.record_hotkey = default_record_hotkey();
        self.capture_hotkey = default_capture_hotkey();
        self.pause_hotkey = default_pause_hotkey();
        self.window_hotkey = default_window_hotkey();
    }

    fn sanitize_hotkeys(&mut self) {
        for id in HOTKEY_IDS {
            if self.hotkey_for_id(id).is_some_and(|t| t.trim().is_empty())
                && let Some(default) = default_hotkey_for_id(id)
            {
                self.set_hotkey_for_id(id, default.to_string());
            }
        }
        self.clip_duration_secs = self.clip_duration_secs.clamp(5, 1800);
        let collision = HOTKEY_IDS.iter().any(|id| {
            let trigger = self.hotkey_for_id(id).unwrap_or_default();
            validate_hotkey(trigger, &self.other_hotkeys(id)).is_err()
        });
        if collision {
            self.reset_hotkeys_to_default();
        }
    }

    /// Caminho padrão para o arquivo de configurações (`$XDG_CONFIG_HOME/luna-stream/ui.json`).
    pub fn default_path() -> PathBuf {
        luna_stream_proto::paths::default_config_dir().join("ui.json")
    }

    /// Carrega as preferências de um caminho. Em caso de ausência, erro de I/O ou JSON inválido,
    /// registra aviso e retorna `UiPreferences::default()`.
    pub fn load_from(path: &Path) -> Self {
        if !path.exists() {
            return Self::default();
        }

        match fs::read_to_string(path) {
            Ok(content) => match serde_json::from_str::<Self>(&content) {
                Ok(prefs) => prefs.sanitize(),
                Err(e) => {
                    tracing::warn!(
                        "JSON de preferências inválido em {}: {e}. Restaurando padrões.",
                        path.display()
                    );
                    Self::default()
                }
            },
            Err(e) => {
                tracing::warn!(
                    "Falha ao ler arquivo de preferências em {}: {e}. Restaurando padrões.",
                    path.display()
                );
                Self::default()
            }
        }
    }

    /// Salva as preferências atomicamente (`<path>.tmp` com modo 0600 seguido de renomeação).
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        let sanitized = self.clone().sanitize();
        let json = serde_json::to_string_pretty(&sanitized)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
            #[cfg(unix)]
            {
                let mut parent_perms = fs::metadata(parent)?.permissions();
                parent_perms.set_mode(0o700);
                fs::set_permissions(parent, parent_perms)?;
            }
        }

        let tmp_path = path.with_extension("tmp");
        // Cria com 0600 desde o início: fs::write + chmod depois deixava uma
        // janela com o arquivo legível pela umask padrão (tipicamente 0644)
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp_path)?
                .write_all(json.as_bytes())?;
        }
        #[cfg(not(unix))]
        fs::write(&tmp_path, json.as_bytes())?;

        fs::rename(&tmp_path, path)?;
        Ok(())
    }

    /// Converte as preferências para a configuração de áudio do daemon.
    pub fn to_audio_config(&self) -> AudioConfig {
        match self.audio_profile {
            AudioCaptureProfile::GameOnly => AudioConfig {
                mode: SystemAudioMode::Isolated,
                game: true,
                voice: false,
                microphone: false,
                mic_device: None,
                output_device: None,
                separate_tracks: false,
                noise_suppression: self.noise_suppression,
            },
            AudioCaptureProfile::SystemAndMic => AudioConfig {
                mode: SystemAudioMode::DesktopLoopback,
                game: self.output_device != AUDIO_DEVICE_OFF,
                voice: false,
                microphone: self.mic_device != AUDIO_DEVICE_OFF,
                mic_device: if !self.mic_device.is_empty()
                    && self.mic_device != AUDIO_DEVICE_DEFAULT
                    && self.mic_device != AUDIO_DEVICE_OFF
                {
                    Some(self.mic_device.clone())
                } else {
                    None
                },
                output_device: if !self.output_device.is_empty()
                    && self.output_device != AUDIO_DEVICE_DEFAULT
                    && self.output_device != AUDIO_DEVICE_OFF
                {
                    Some(self.output_device.clone())
                } else {
                    None
                },
                separate_tracks: true,
                noise_suppression: self.noise_suppression,
            },
        }
    }

    /// Converte para parâmetros de início do Replay Buffer.
    pub fn to_replay_start_params(&self) -> ReplayStartParams {
        let (width, height) = self.resolution.dimensions();
        ReplayStartParams {
            source: SourceKind::Screen,
            fps: self.fps,
            video: VideoRecordConfig {
                width,
                height,
                quality: QualityPreset::High,
                bitrate_kbps: Some(self.bitrate_kbps),
            },
            audio: self.to_audio_config(),
            format: self.format,
            duration_secs: self.replay_duration_secs,
            max_ram_mb: self.estimated_buffer_ram_mb(),
            hotkey: true,
        }
    }

    /// Converte para parâmetros de salvamento do Replay Buffer.
    pub fn to_replay_save_params(&self) -> ReplaySaveParams {
        ReplaySaveParams {
            last_secs: None,
            clear_after_save: self.clear_after_save,
            format: self.format,
            output_dir: None,
            game_name: None,
        }
    }

    /// Converte para parâmetros de início de gravação contínua.
    pub fn to_record_start_params(&self) -> RecordStartParams {
        let (width, height) = self.resolution.dimensions();
        RecordStartParams {
            output: None,
            output_dir: None,
            game_name: None,
            format: self.format,
            source: SourceKind::Screen,
            fps: self.fps,
            video: VideoRecordConfig {
                width,
                height,
                quality: QualityPreset::High,
                bitrate_kbps: Some(self.bitrate_kbps),
            },
            audio: self.to_audio_config(),
        }
    }

    /// Converte para parâmetros de configuração de atalhos globais no daemon.
    pub fn to_hotkeys_configure_params(&self) -> HotkeysConfigureParams {
        HotkeysConfigureParams {
            bindings: HOTKEY_IDS
                .iter()
                .map(|id| HotkeyBinding {
                    id: (*id).to_string(),
                    trigger: self.hotkey_for_id(id).unwrap_or_default().to_string(),
                })
                .collect(),
            record_defaults: self.to_record_start_params(),
            replay_defaults: self.to_replay_start_params(),
            clip_duration_secs: self.clip_duration_secs,
        }
    }

    /// Verifica se a alteração entre duas configurações exige reiniciar uma sessão de captura ativa.
    pub fn requires_session_restart(&self, other: &Self) -> bool {
        self.replay_duration_secs != other.replay_duration_secs
            || self.bitrate_kbps != other.bitrate_kbps
            || self.fps != other.fps
            || self.resolution != other.resolution
            || self.format != other.format
            || self.audio_profile != other.audio_profile
            || self.noise_suppression != other.noise_suppression
            || self.output_device != other.output_device
            || self.mic_device != other.mic_device
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(
        min_bitrate: u32,
        max_bitrate: u32,
        min_fps: u32,
        max_fps: u32,
    ) -> SystemCapabilitiesResult {
        SystemCapabilitiesResult {
            min_bitrate_kbps: min_bitrate,
            max_bitrate_kbps: max_bitrate,
            min_fps,
            max_fps,
            ..Default::default()
        }
    }

    #[test]
    fn sanitize_with_caps_clamps_and_tolerates_inverted_limits() {
        let prefs = UiPreferences {
            bitrate_kbps: 100_000,
            fps: 300,
            ..UiPreferences::default()
        };

        let prefs = prefs.sanitize_with_caps(&caps(8_000, 60_000, 15, 240));
        assert_eq!(prefs.bitrate_kbps, 60_000);
        assert_eq!(prefs.fps, 240);

        // Limites invertidos pelo daemon não podem fazer `clamp` panicar.
        let prefs = prefs.sanitize_with_caps(&caps(60_000, 8_000, 240, 15));
        assert_eq!(prefs.bitrate_kbps, 60_000);
        assert_eq!(prefs.fps, 240);
    }

    #[test]
    fn session_restart_includes_noise_but_not_general_controls() {
        let base = UiPreferences::default();

        let mut noise = base.clone();
        noise.noise_suppression = NoiseSuppression::Good;
        assert!(base.requires_session_restart(&noise));

        let mut bitrate = base.clone();
        bitrate.bitrate_kbps = 20_000;
        assert!(base.requires_session_restart(&bitrate));

        let mut general = base.clone();
        general.overlay_enabled = !base.overlay_enabled;
        general.clear_after_save = !base.clear_after_save;
        assert!(!base.requires_session_restart(&general));
    }
}
