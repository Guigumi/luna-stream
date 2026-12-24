//! IPC NDJSON entre o host (`luna-stream`) e o processo filho da UI (`luna-stream-ui`),
//! mais o manager no host e o loop stdio do filho.

use std::env;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui::{AsyncApp, WindowHandle};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use crate::app::{RootView, open_app_window};
use crate::overlay::OverlayCommand;
use crate::supervisor::{UiCommand, UiSnapshot};

/// Mensagem do host para o filho.
// Show/Hide/Quit dominam; boxing em Snapshot só adicionaria alocação em IPC transitório.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum HostMessage {
    Show,
    Hide,
    Quit,
    Snapshot(UiSnapshot),
}

/// Mensagem do filho para o host.
// IPC transitório serializado em JSON; boxing em Command só adicionaria alocação.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ChildMessage {
    Command(UiCommand),
    Visibility(bool),
}

/// Tempo que o filho tem para sair sozinho após `Hide` antes do kill de fallback.
const HIDE_KILL_TIMEOUT: Duration = Duration::from_secs(2);

/// Guarda de spawn: nunca subir um segundo filho com um vivo.
pub fn should_spawn(alive: bool) -> bool {
    !alive
}

/// Mata o filho quando ele não morre sozinho dentro do prazo.
fn kill_after_timeout(mut child: Child, timeout: Duration) {
    std::thread::spawn(move || {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    });
}

/// Sem tray não há como reexibir a janela; fechar a janela encerra o app.
pub fn loop_should_exit(tray_available: bool) -> bool {
    !tray_available
}

/// Inicia oculto quando pedido (CLI ou preferência) e existe tray para reexibir.
pub fn should_start_hidden(minimized: bool, start_minimized: bool, tray_available: bool) -> bool {
    (minimized || start_minimized) && tray_available
}

/// Slot latest-wins: guarda apenas o snapshot mais recente, nunca acumula.
pub struct LatestSnapshot<T> {
    slot: Mutex<Option<T>>,
}

impl<T> Default for LatestSnapshot<T> {
    fn default() -> Self {
        Self {
            slot: Mutex::new(None),
        }
    }
}

impl<T> LatestSnapshot<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, value: T) {
        *self.slot.lock().unwrap() = Some(value);
    }

    pub fn take(&self) -> Option<T> {
        self.slot.lock().unwrap().take()
    }

    pub fn is_same(&self, value: &T) -> bool
    where
        T: PartialEq,
    {
        self.slot.lock().unwrap().as_ref() == Some(value)
    }
}

/// Evento vindo do leitor do stdout do filho; `session` identifica a instância do
/// filho que o emitiu, para ignorar eventos de filhos já substituídos.
// Evento transitório do leitor stdio; boxing em Message só adicionaria alocação.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum ChildEvent {
    Message(u64, ChildMessage),
    Dead(u64),
}

struct UiState {
    session: u64,
    alive: bool,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    latest: LatestSnapshot<UiSnapshot>,
}

/// Caminho do binário irmão do executável atual.
fn sibling_binary(name: &str) -> Option<PathBuf> {
    let exe = env::current_exe().ok()?;
    let dir = exe.parent().map_or_else(PathBuf::new, Path::to_path_buf);
    Some(dir.join(name))
}

/// Manager do processo filho da UI no host: spawn sob demanda, encaminha snapshots
/// e roteia comandos do filho para o supervisor e a HUD overlay.
pub struct HostUi {
    state: Mutex<UiState>,
    events_tx: UnboundedSender<ChildEvent>,
    events_rx: Option<UnboundedReceiver<ChildEvent>>,
    cmd_tx: UnboundedSender<UiCommand>,
    overlay_tx: std::sync::mpsc::Sender<OverlayCommand>,
    tray_available: bool,
    exit_tx: std::sync::mpsc::Sender<()>,
    exit_rx: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    /// Binário do filho; `None` cai no irmão do executável atual.
    child_bin: Option<PathBuf>,
}

impl HostUi {
    pub fn new(
        cmd_tx: UnboundedSender<UiCommand>,
        overlay_tx: std::sync::mpsc::Sender<OverlayCommand>,
        tray_available: bool,
    ) -> Self {
        Self::with_child_bin(cmd_tx, overlay_tx, tray_available, None)
    }

    /// Igual a [`HostUi::new`], com o binário do filho explícito (testes de lifecycle).
    pub fn with_child_bin(
        cmd_tx: UnboundedSender<UiCommand>,
        overlay_tx: std::sync::mpsc::Sender<OverlayCommand>,
        tray_available: bool,
        child_bin: Option<PathBuf>,
    ) -> Self {
        let (events_tx, events_rx) = mpsc::unbounded_channel();
        let (exit_tx, exit_rx) = std::sync::mpsc::channel();
        Self {
            state: Mutex::new(UiState {
                session: 0,
                alive: false,
                child: None,
                stdin: None,
                latest: LatestSnapshot::new(),
            }),
            events_tx,
            events_rx: Some(events_rx),
            cmd_tx,
            overlay_tx,
            tray_available,
            exit_tx,
            exit_rx: Mutex::new(Some(exit_rx)),
            child_bin,
        }
    }

    /// Canal de eventos do filho; o loop do host o toma uma única vez.
    pub fn take_events_rx(&mut self) -> Option<UnboundedReceiver<ChildEvent>> {
        self.events_rx.take()
    }

    /// Sinal de saída do processo; a thread principal o toma uma única vez para bloquear.
    pub fn take_exit_rx(&mut self) -> std::sync::mpsc::Receiver<()> {
        self.exit_rx
            .lock()
            .unwrap()
            .take()
            .expect("exit receiver já foi consumido")
    }

    pub fn is_alive(&self) -> bool {
        self.state.lock().unwrap().alive
    }

    /// Exibe a janela: spawn do filho se necessário e envio do snapshot mais
    /// recente antes do `Show` (slot latest-wins).
    pub fn show(&self) {
        let mut state = self.state.lock().unwrap();
        if should_spawn(state.alive)
            && let Err(e) = self.spawn_child(&mut state)
        {
            drop(state);
            tracing::error!("falha ao iniciar o filho da UI: {e}");
            let _ = self.cmd_tx.send(UiCommand::UiError(format!(
                "Falha ao iniciar a interface: {e}"
            )));
            return;
        }
        if let Some(snap) = state.latest.take() {
            self.write_msg(&state, &HostMessage::Snapshot(snap));
        }
        self.write_msg(&state, &HostMessage::Show);
    }

    /// Esconde a janela: o filho fecha a janela e sai (quit default do GPUI).
    /// O kill de fallback cobre o filho que não morre sozinho, senão a janela
    /// escondida continua segurando GPU e RAM.
    pub fn hide(&self) {
        let mut state = self.state.lock().unwrap();
        if !state.alive {
            return;
        }
        state.alive = false;
        self.write_msg(&state, &HostMessage::Hide);
        state.stdin = None;
        if let Some(child) = state.child.take() {
            kill_after_timeout(child, HIDE_KILL_TIMEOUT);
        }
    }

    /// Hotkey `WindowToggle`: vivo ⇒ esconde, morto ⇒ exibe.
    pub fn toggle(&self) {
        if self.is_alive() {
            self.hide();
        } else {
            self.show();
        }
    }

    /// Mata o filho e sinaliza a saída do loop principal do host.
    pub fn quit(&self) {
        let mut state = self.state.lock().unwrap();
        state.alive = false;
        if let Some(mut child) = state.child.take() {
            let _ = child.kill();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        state.stdin = None;
        let _ = self.exit_tx.send(());
    }

    /// Callback `on_snapshot` do supervisor: guarda no slot latest-wins e
    /// encaminha ao filho se ele estiver vivo.
    pub fn set_snapshot(&self, snap: UiSnapshot) {
        let state = self.state.lock().unwrap();
        if state.latest.is_same(&snap) {
            return;
        }
        if state.alive {
            self.write_msg(&state, &HostMessage::Snapshot(snap.clone()));
        }
        state.latest.set(snap);
    }

    /// Processa um evento do filho: comandos seguem para o supervisor,
    /// `UpdatePreferences` também chega à HUD overlay e a morte vem via EOF.
    pub fn handle_event(&self, event: ChildEvent) {
        match event {
            ChildEvent::Message(session, msg) => {
                if session != self.state.lock().unwrap().session {
                    return;
                }
                match msg {
                    ChildMessage::Command(UiCommand::UpdatePreferences(prefs)) => {
                        let _ = self
                            .overlay_tx
                            .send(OverlayCommand::SetEnabled(prefs.overlay_enabled));
                        let _ = self
                            .overlay_tx
                            .send(OverlayCommand::SetAppearance(prefs.overlay_appearance));
                        let _ = self.cmd_tx.send(UiCommand::UpdatePreferences(prefs));
                    }
                    ChildMessage::Command(cmd) => {
                        let _ = self.cmd_tx.send(cmd);
                    }
                    ChildMessage::Visibility(visible) => {
                        let _ = self
                            .cmd_tx
                            .send(UiCommand::WindowVisibilityChanged(visible));
                    }
                }
            }
            ChildEvent::Dead(session) => {
                let mut state = self.state.lock().unwrap();
                if session != state.session {
                    return;
                }
                let was_alive = state.alive;
                state.alive = false;
                if let Some(mut child) = state.child.take() {
                    std::thread::spawn(move || {
                        let _ = child.wait();
                    });
                }
                state.stdin = None;
                drop(state);
                if was_alive {
                    // Saída inesperada (crash ou X na janela): o supervisor
                    // precisa saber que a janela se foi.
                    let _ = self.cmd_tx.send(UiCommand::WindowVisibilityChanged(false));
                    if loop_should_exit(self.tray_available) {
                        // Sem tray, fechar a janela encerra o app: o supervisor
                        // para as sessões e chama on_quit, que sinaliza a saída.
                        let _ = self.cmd_tx.send(UiCommand::Quit);
                    }
                }
            }
        }
    }

    fn write_msg(&self, state: &UiState, msg: &HostMessage) {
        let Some(mut stdin) = state.stdin.as_ref() else {
            return;
        };
        let Ok(json) = serde_json::to_string(msg) else {
            return;
        };
        // Falha de escrita é absorvida: a morte do filho chega via EOF no stdout.
        let _ = writeln!(stdin, "{json}");
    }

    fn spawn_child(&self, state: &mut UiState) -> Result<(), String> {
        // Filho anterior (ex.: toggle hide→show rápido) é morto e reapado para
        // nunca haver dois filhos vivos ao mesmo tempo.
        if let Some(mut child) = state.child.take() {
            let _ = child.kill();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        state.stdin = None;

        // O filho é um binário irmão no diretório do executável atual.
        let bin = match &self.child_bin {
            Some(bin) => bin.clone(),
            None => sibling_binary("luna-stream-ui").ok_or("executável atual indisponível")?,
        };
        let mut child = Command::new(&bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("{}: {e}", bin.display()))?;

        state.session += 1;
        let session = state.session;
        state.stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or("stdout do filho sem pipe")?;
        let events_tx = self.events_tx.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        match serde_json::from_str::<ChildMessage>(trimmed) {
                            Ok(msg) => {
                                if events_tx.send(ChildEvent::Message(session, msg)).is_err() {
                                    break;
                                }
                            }
                            Err(e) => tracing::warn!("mensagem inválida do filho da UI: {e}"),
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = events_tx.send(ChildEvent::Dead(session));
        });
        state.child = Some(child);
        state.alive = true;
        Ok(())
    }
}

/// Loop stdio do filho: lê `HostMessage` do stdin, aplica/encaminha e escreve
/// `ChildMessage` no stdout. Fechar a janela ⇒ quit default do GPUI ⇒ o processo sai.
pub fn run_child() {
    let (host_tx, mut host_rx) = mpsc::unbounded_channel::<HostMessage>();
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<UiCommand>();

    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match serde_json::from_str::<HostMessage>(trimmed) {
                Ok(msg) => {
                    if host_tx.send(msg).is_err() {
                        break;
                    }
                }
                Err(e) => eprintln!("luna-stream-ui: mensagem inválida do host: {e}"),
            }
        }
        // EOF: o host morreu; host_tx cai e o loop da app encerra.
    });

    std::thread::spawn(move || {
        while let Some(cmd) = cmd_rx.blocking_recv() {
            let Ok(json) = serde_json::to_string(&ChildMessage::Command(cmd)) else {
                continue;
            };
            // Lock por escrita: segurar o stdout durante o recv bloquearia
            // send_child_message (outro writer) para sempre.
            let mut out = std::io::stdout().lock();
            if writeln!(out, "{json}").is_err() {
                break;
            }
        }
    });

    gpui_platform::application()
        .with_assets(crate::icons::LucideAssets)
        .run(|cx| {
            cx.spawn(async move |cx: &mut AsyncApp| {
                let mut window: Option<WindowHandle<RootView>> = None;
                // Snapshot recebido antes da janela existir fica pendente até o Show.
                let mut pending: Option<UiSnapshot> = None;
                while let Some(msg) = host_rx.recv().await {
                    match msg {
                        HostMessage::Snapshot(snap) => match &window {
                            Some(handle) => apply_snapshot(handle, &mut *cx, snap),
                            None => pending = Some(snap),
                        },
                        HostMessage::Show => match window {
                            // Janela já aberta (segundo clique no tray ou no
                            // atalho): só traz para a frente.
                            Some(handle) => {
                                let _ = handle
                                    .update(&mut *cx, |_, window, _| window.activate_window());
                            }
                            None => {
                                let task = cx.update(|app| open_app_window(app, cmd_tx.clone()));
                                match task.await {
                                    Ok(handle) => {
                                        if let Some(snap) = pending.take() {
                                            apply_snapshot(&handle, &mut *cx, snap);
                                        }
                                        window = Some(handle);
                                        send_child_message(ChildMessage::Visibility(true));
                                    }
                                    Err(e) => {
                                        eprintln!("luna-stream-ui: falha ao abrir janela: {e}");
                                        break;
                                    }
                                }
                            }
                        },
                        HostMessage::Hide => {
                            send_child_message(ChildMessage::Visibility(false));
                            if let Some(handle) = window.take() {
                                let _ =
                                    handle.update(&mut *cx, |_, window, _| window.remove_window());
                            }
                            // Última janela fechada ⇒ quit default do GPUI ⇒ o processo sai.
                        }
                        HostMessage::Quit => break,
                    }
                }
                cx.update(|app| app.quit());
            })
            .detach();
        });
}

fn apply_snapshot(handle: &WindowHandle<RootView>, cx: &mut AsyncApp, snap: UiSnapshot) {
    if let Ok(entity) = handle.entity(cx) {
        entity.update(cx, |view, cx| {
            view.apply_snapshot(snap);
            cx.notify();
        });
    }
}

fn send_child_message(msg: ChildMessage) {
    if let Ok(json) = serde_json::to_string(&msg) {
        let _ = writeln!(std::io::stdout().lock(), "{json}");
    }
}
