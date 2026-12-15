//! Stub de atalhos globais para Windows.
//! O Windows usa um mecanismo diferente (Win32 RegisterHotKey) que será
//! implementado no marco W2. Por enquanto, este stub retorna "não implementado".

use luna_stream_proto::{HotkeyBinding, HotkeyStatus, HotkeysConfigureResult};
use std::path::Path;
use tokio::sync::mpsc::UnboundedSender;
use tracing::warn;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    SaveClip,
    ToggleRecord,
    TogglePauseRecord,
    ToggleCapture,
    ToggleWindow,
}

pub struct HotkeyHandle;

impl HotkeyHandle {
    pub fn new() -> Self {
        Self
    }

    pub fn is_finished(&self) -> bool {
        true
    }

    pub fn close(self) {}
}

pub async fn bind_global_hotkeys(
    bindings: &[HotkeyBinding],
    _action_tx: UnboundedSender<HotkeyAction>,
) -> (Option<HotkeyHandle>, HotkeysConfigureResult) {
    warn!("Atalhos globais não implementados no Windows ainda (marco W2).");
    (
        None,
        HotkeysConfigureResult {
            bindings: bindings
                .iter()
                .map(|b| HotkeyStatus {
                    id: b.id.clone(),
                    trigger: b.trigger.clone(),
                    bound: false,
                })
                .collect(),
        },
    )
}

pub async fn dispatch_window_toggle() {
    // Stub: toggle de janela via IPC ainda não implementado no Windows.
}

pub async fn dispatch_overlay_to_socket(_sock_path: &Path, _json: &str) {
    // No Windows, o IPC usa Named Pipe/TCP (marco W1/W2). Stub vazio por enquanto.
}

pub async fn dispatch_overlay_notification(_json: &str) {
    // Stub: notificações via socket ainda não implementadas no Windows.
}

pub async fn notify_clip_saved(_path: &Path) {
    // Stub.
}

pub async fn notify_recording_state(_started: bool, _path: &Path) {
    // Stub.
}

pub async fn notify_error(_title: &str, _message: &str) {
    // Stub.
}
