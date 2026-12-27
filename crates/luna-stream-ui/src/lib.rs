pub mod app;
pub mod config;
pub mod gallery;
pub mod gallery_view;
pub mod home;
pub mod icons;
pub mod keybind;
pub mod overlay;
pub mod settings;
pub mod single_instance;
pub mod supervisor;
pub mod theme;
pub mod tray;
pub mod ui_ipc;
pub mod widgets;

/// Registra o logging padrão; `LUNA_STREAM_LOG` controla o filtro (mesmo padrão do daemon).
pub fn init_logging() {
    use tracing_subscriber::EnvFilter;

    // O filho da UI fala o protocolo NDJSON pelo stdout: log em stdout corromperia
    // cada mensagem.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_env("LUNA_STREAM_LOG").unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
}
