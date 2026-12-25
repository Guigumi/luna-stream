//! Binário filho da UI: processo GPUI spawnado pelo host quando a janela
//! precisa aparecer. Comunicação por NDJSON em stdin/stdout.

fn main() {
    luna_stream_ui::init_logging();
    luna_stream_ui::ui_ipc::run_child();
}
