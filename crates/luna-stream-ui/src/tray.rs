//! Integração com a bandeja do sistema via especificação Freedesktop/KDE StatusNotifierItem (ksni).

use crate::keybind::{DEFAULT_RECORD_HOTKEY, DEFAULT_REPLAY_HOTKEY, format_hotkey_label};
use ksni::menu::{MenuItem, StandardItem};
use ksni::{Icon, Tray, TrayMethods};
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    SaveClip,
    ToggleReplay,
    ToggleRecord,
    OpenClipsDir,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayVisualState {
    Idle,
    ReplayActive,
    Recording,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayState {
    pub replay_active: bool,
    pub can_save_clip: bool,
    pub recording: bool,
    pub replay_hotkey_label: String,
    pub record_hotkey_label: String,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            replay_active: false,
            can_save_clip: false,
            recording: false,
            replay_hotkey_label: format_hotkey_label(DEFAULT_REPLAY_HOTKEY),
            record_hotkey_label: format_hotkey_label(DEFAULT_RECORD_HOTKEY),
        }
    }
}

impl TrayState {
    pub fn visual_state(&self) -> TrayVisualState {
        if self.recording {
            TrayVisualState::Recording
        } else if self.replay_active {
            TrayVisualState::ReplayActive
        } else {
            TrayVisualState::Idle
        }
    }
}

const TRAY_IDLE_32: &[u8] = include_bytes!("../assets/tray-idle-32.png");
const TRAY_IDLE_64: &[u8] = include_bytes!("../assets/tray-idle-64.png");
const TRAY_RECORDING_32: &[u8] = include_bytes!("../assets/tray-recording-32.png");
const TRAY_RECORDING_64: &[u8] = include_bytes!("../assets/tray-recording-64.png");

fn decode_tray_icon(png: &[u8]) -> Icon {
    let pixmap =
        tiny_skia::Pixmap::decode_png(png).expect("ícone da bandeja embutido é PNG válido");
    let mut data = Vec::with_capacity((pixmap.width() * pixmap.height()) as usize * 4);
    for px in pixmap.pixels() {
        let c = px.demultiply();
        data.extend_from_slice(&[c.alpha(), c.red(), c.green(), c.blue()]);
    }
    Icon {
        width: pixmap.width() as i32,
        height: pixmap.height() as i32,
        data,
    }
}

/// Ícones da bandeja nos estados ocioso e replay/gravação ativos.
pub fn tray_icons(state: TrayVisualState) -> Vec<Icon> {
    match state {
        TrayVisualState::Idle => vec![
            decode_tray_icon(TRAY_IDLE_32),
            decode_tray_icon(TRAY_IDLE_64),
        ],
        TrayVisualState::ReplayActive | TrayVisualState::Recording => vec![
            decode_tray_icon(TRAY_RECORDING_32),
            decode_tray_icon(TRAY_RECORDING_64),
        ],
    }
}

pub struct LunaTray {
    pub state: TrayState,
    pub action_tx: mpsc::UnboundedSender<TrayAction>,
}

impl LunaTray {
    pub fn new(state: TrayState, action_tx: mpsc::UnboundedSender<TrayAction>) -> Self {
        Self { state, action_tx }
    }
}

impl Tray for LunaTray {
    fn id(&self) -> String {
        "luna-stream".to_string()
    }

    fn title(&self) -> String {
        "Luna Stream".to_string()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        tray_icons(self.state.visual_state())
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.action_tx.send(TrayAction::ShowWindow);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let tx = self.action_tx.clone();

        let show_item = StandardItem {
            label: "Abrir Luna Stream".into(),
            activate: Box::new({
                let tx = tx.clone();
                move |_| {
                    let _ = tx.send(TrayAction::ShowWindow);
                }
            }),
            ..Default::default()
        }
        .into();

        let save_label = format!("Salvar clipe ({})", self.state.replay_hotkey_label);
        let save_item = StandardItem {
            label: save_label,
            enabled: self.state.replay_active && self.state.can_save_clip,
            activate: Box::new({
                let tx = tx.clone();
                move |_| {
                    let _ = tx.send(TrayAction::SaveClip);
                }
            }),
            ..Default::default()
        }
        .into();

        let replay_label = if self.state.replay_active {
            "Desligar Replay"
        } else {
            "Ligar Replay"
        };
        let replay_item = StandardItem {
            label: replay_label.into(),
            activate: Box::new({
                let tx = tx.clone();
                move |_| {
                    let _ = tx.send(TrayAction::ToggleReplay);
                }
            }),
            ..Default::default()
        }
        .into();

        let record_label = if self.state.recording {
            format!("Parar gravação ({})", self.state.record_hotkey_label)
        } else {
            format!("Iniciar gravação ({})", self.state.record_hotkey_label)
        };
        let record_item = StandardItem {
            label: record_label,
            activate: Box::new({
                let tx = tx.clone();
                move |_| {
                    let _ = tx.send(TrayAction::ToggleRecord);
                }
            }),
            ..Default::default()
        }
        .into();

        let clips_item = StandardItem {
            label: "Abrir pasta de capturas".into(),
            activate: Box::new({
                let tx = tx.clone();
                move |_| {
                    let _ = tx.send(TrayAction::OpenClipsDir);
                }
            }),
            ..Default::default()
        }
        .into();

        let quit_item = StandardItem {
            label: "Sair".into(),
            activate: Box::new({
                let tx = tx.clone();
                move |_| {
                    let _ = tx.send(TrayAction::Quit);
                }
            }),
            ..Default::default()
        }
        .into();

        vec![
            show_item,
            save_item,
            replay_item,
            record_item,
            clips_item,
            MenuItem::Separator,
            quit_item,
        ]
    }
}

pub struct TrayController {
    handle: ksni::Handle<LunaTray>,
    last_state: Mutex<TrayState>,
}

impl TrayController {
    pub async fn update(&self, state: TrayState) {
        let changed = {
            let mut guard = self.last_state.lock().unwrap();
            if *guard != state {
                *guard = state.clone();
                true
            } else {
                false
            }
        };

        if changed {
            let _ = self
                .handle
                .update(move |tray| {
                    tray.state = state;
                })
                .await;
        }
    }
}

/// Tenta registrar a bandeja do sistema via StatusNotifierItem (ksni).
/// Retorna `Some(TrayController)` se bem-sucedido, ou `None` se o barramento D-Bus
/// do sistema não responder dentro de 1500 ms.
pub async fn spawn_tray(action_tx: mpsc::UnboundedSender<TrayAction>) -> Option<TrayController> {
    let tray = LunaTray::new(TrayState::default(), action_tx);
    let spawn_fut = tray.spawn();

    match tokio::time::timeout(Duration::from_millis(1500), spawn_fut).await {
        Ok(Ok(handle)) => Some(TrayController {
            handle,
            last_state: Mutex::new(TrayState::default()),
        }),
        Ok(Err(e)) => {
            tracing::warn!("Bandeja do sistema indisponível no D-Bus: {e}");
            None
        }
        Err(_) => {
            tracing::warn!("Timeout ao registrar bandeja StatusNotifierItem no D-Bus");
            None
        }
    }
}
