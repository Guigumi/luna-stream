use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use luna_stream_ui::config::UiPreferences;
use luna_stream_ui::overlay::{OverlayCommand, spawn_overlay_controller};
use luna_stream_ui::single_instance::{InstanceRole, UiIncomingEvent, acquire_or_notify};
use luna_stream_ui::supervisor::{
    SupervisorCallbacks, SupervisorConfig, UiCommand, run_supervisor,
};
use luna_stream_ui::tray::{TrayAction, spawn_tray};
use luna_stream_ui::ui_ipc::{HostUi, should_start_hidden};
use tokio::sync::mpsc;

#[derive(Parser, Debug)]
#[command(
    name = "luna-stream",
    about = "Aplicativo nativo desktop e de bandeja do Luna Stream"
)]
struct Cli {
    /// Inicia o aplicativo minimizado diretamente na bandeja do sistema
    #[arg(long)]
    minimized: bool,

    /// Caminho explícito para o socket do motor (padrão: $XDG_RUNTIME_DIR/luna-stream/daemon.sock)
    #[arg(long)]
    socket: Option<PathBuf>,
}

fn main() -> ExitCode {
    luna_stream_ui::init_logging();

    let cli = Cli::parse();

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("Falha ao inicializar runtime assíncrono: {e}");
            return ExitCode::FAILURE;
        }
    };

    let runtime_dir = env::var_os("XDG_RUNTIME_DIR");
    let ui_sock = match luna_stream_proto::paths::ui_socket_path(runtime_dir.as_deref()) {
        Some(p) => p,
        None => {
            eprintln!("Erro: XDG_RUNTIME_DIR não está definido.");
            return ExitCode::FAILURE;
        }
    };

    let (incoming_tx, mut incoming_rx) = mpsc::unbounded_channel();
    let _instance_guard = match runtime.block_on(acquire_or_notify(ui_sock, incoming_tx)) {
        Ok(InstanceRole::Primary(guard)) => guard,
        Ok(InstanceRole::SecondaryNotified) => {
            // Outra instância já está em execução e recebeu o sinal para exibir a janela
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("Falha no controle de instância única: {e}");
            return ExitCode::FAILURE;
        }
    };

    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (tray_action_tx, mut tray_action_rx) = mpsc::unbounded_channel();

    let tray = runtime.block_on(spawn_tray(tray_action_tx));
    let tray_available = tray.is_some();

    let initial_prefs = UiPreferences::load_from(&UiPreferences::default_path());
    let overlay_sender = spawn_overlay_controller(
        initial_prefs.overlay_enabled,
        initial_prefs.overlay_appearance,
    );

    let mut host_ui = HostUi::new(cmd_tx.clone(), overlay_sender.clone(), tray_available);
    let mut events_rx = host_ui
        .take_events_rx()
        .expect("canal de eventos do filho já consumido");
    let exit_rx = host_ui.take_exit_rx();
    let host_ui = Arc::new(host_ui);

    // Encaminha sinais de socket (show / window:toggle / overlay)
    {
        let cmd_tx = cmd_tx.clone();
        let host_ui = host_ui.clone();
        runtime.spawn(async move {
            while let Some(event) = incoming_rx.recv().await {
                match event {
                    UiIncomingEvent::ShowWindow => {
                        let _ = cmd_tx.send(UiCommand::ShowWindow);
                    }
                    UiIncomingEvent::WindowToggle => host_ui.toggle(),
                    // O supervisor reemite via on_overlay, que dispara a HUD.
                    UiIncomingEvent::Overlay(event) => {
                        let _ = cmd_tx.send(UiCommand::OverlayEvent(event));
                    }
                }
            }
        });
    }

    // Encaminha ações do menu da bandeja para o supervisor
    {
        let cmd_tx = cmd_tx.clone();
        runtime.spawn(async move {
            while let Some(action) = tray_action_rx.recv().await {
                match action {
                    TrayAction::ShowWindow => {
                        let _ = cmd_tx.send(UiCommand::ShowWindow);
                    }
                    TrayAction::SaveClip => {
                        let _ = cmd_tx.send(UiCommand::SaveClip);
                    }
                    TrayAction::ToggleReplay => {
                        let _ = cmd_tx.send(UiCommand::ToggleReplay);
                    }
                    TrayAction::ToggleRecord => {
                        let _ = cmd_tx.send(UiCommand::ToggleRecord);
                    }
                    TrayAction::OpenClipsDir => {
                        let _ = cmd_tx.send(UiCommand::OpenClipsDir);
                    }
                    TrayAction::Quit => {
                        let _ = cmd_tx.send(UiCommand::Quit);
                    }
                }
            }
        });
    }

    // Dreno de eventos do filho da UI (comandos, visibilidade e morte via EOF)
    {
        let host_ui = host_ui.clone();
        runtime.spawn(async move {
            while let Some(event) = events_rx.recv().await {
                host_ui.handle_event(event);
            }
        });
    }

    // Callbacks do Supervisor
    let callbacks = SupervisorCallbacks {
        on_snapshot: Box::new({
            let host_ui = host_ui.clone();
            move |snap| host_ui.set_snapshot(snap)
        }),
        on_show_window: Box::new({
            let host_ui = host_ui.clone();
            move || host_ui.show()
        }),
        on_quit: Box::new({
            let host_ui = host_ui.clone();
            move || host_ui.quit()
        }),
        on_overlay: Box::new(move |event| {
            let _ = overlay_sender.send(OverlayCommand::Show(event));
        }),
    };

    let daemon_sock = cli.socket.unwrap_or_else(|| {
        // XDG_RUNTIME_DIR ausente já aborta no início de main; um fallback em
        // /tmp seria previsível e sequestrável, então não existe
        luna_stream_proto::paths::daemon_socket_path(runtime_dir.as_deref())
            .expect("XDG_RUNTIME_DIR ausente já foi tratado no início de main")
    });

    let sup_cfg = SupervisorConfig {
        socket_path: daemon_sock,
        config_path: UiPreferences::default_path(),
        clips_dir: luna_stream_proto::paths::default_clips_dir(),
        daemon_bin_override: None,
        auto_spawn: true,
    };

    runtime.spawn(run_supervisor(sup_cfg, cmd_rx, tray, callbacks));

    if should_start_hidden(cli.minimized, initial_prefs.start_minimized, tray_available) {
        let _ = cmd_tx.send(UiCommand::WindowVisibilityChanged(false));
    } else {
        host_ui.show();
    }

    let _ = exit_rx.recv();
    ExitCode::SUCCESS
}
