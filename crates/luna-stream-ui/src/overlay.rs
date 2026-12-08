//! Controle do processo da HUD overlay in-game.
//!
//! O processo `luna-stream-overlay` é one-shot: nasce a cada evento, desenha o
//! cartão sobre o jogo e encerra sozinho. Sem evento, nenhum processo ou GPU é gasto.

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

pub use luna_stream_overlay::{OverlayAppearance, OverlayEvent, OverlayKind};
use luna_stream_overlay::OverlayRequest;

/// Comando interno para o loop do controlador da overlay.
#[derive(Debug, Clone)]
pub enum OverlayCommand {
    /// Mostra a HUD com o evento dado.
    Show(OverlayEvent),
    /// Liga/desliga a HUD sem interromper um cartão já visível.
    SetEnabled(bool),
    /// Atualiza a aparência usada nos próximos eventos.
    SetAppearance(OverlayAppearance),
}

/// Inicia o controlador da HUD e devolve o canal usado pela UI.
pub fn spawn_overlay_controller(
    overlay_enabled: bool,
    appearance: OverlayAppearance,
) -> mpsc::Sender<OverlayCommand> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut enabled = overlay_enabled;
        let mut appearance = appearance;

        while let Ok(command) = receiver.recv() {
            match command {
                OverlayCommand::SetEnabled(value) => enabled = value,
                OverlayCommand::SetAppearance(value) => appearance = value,
                OverlayCommand::Show(event) => {
                    if !enabled || !cfg!(target_os = "linux") {
                        continue;
                    }
                    match spawn_child(&event, appearance) {
                        // Uma thread por filho reapa o zumbi assim que ele sai.
                        Ok(child) => {
                            std::thread::spawn(move || {
                                let _ = child.wait_with_output();
                            });
                        }
                        Err(e) => tracing::warn!("falha ao iniciar luna-stream-overlay: {e}"),
                    }
                }
            }
        }
    });
    sender
}

fn spawn_child(
    event: &OverlayEvent,
    appearance: OverlayAppearance,
) -> std::io::Result<Child> {
    let exe = std::env::current_exe()?
        .parent()
        .map(|dir| dir.join("luna-stream-overlay"))
        .unwrap_or_else(|| "luna-stream-overlay".into());

    let mut child = Command::new(exe)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()?;

    let request = OverlayRequest {
        event: event.clone(),
        appearance,
    };
    if let Some(mut stdin) = child.stdin.take()
        && let Ok(json) = serde_json::to_string(&request)
    {
        let _ = writeln!(stdin, "{json}");
    }
    Ok(child)
}
