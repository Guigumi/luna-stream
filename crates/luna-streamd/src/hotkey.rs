//! Gerenciamento de atalhos globais via portal XDG e notificações do sistema.

use ashpd::desktop::notification::{Notification, NotificationProxy};
use ashpd::zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use ashpd::zbus::{self, MatchRule, MessageStream};
use futures_util::StreamExt;
use luna_stream_proto::{
    HOTKEY_SAVE_CLIP, HOTKEY_TOGGLE_CAPTURE, HOTKEY_TOGGLE_PAUSE_RECORD, HOTKEY_TOGGLE_RECORD,
    HOTKEY_TOGGLE_WINDOW, HotkeyBinding, HotkeyStatus, HotkeysConfigureResult,
};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::sync::mpsc::UnboundedSender;
use tracing::{info, warn};

const APP_ID: &str = "br.com.lunagg.LunaStream";
const COMPONENT_NAME: &str = "Luna Stream";
const KGLOBALACCEL_DEST: &str = "org.kde.kglobalaccel";
const KGLOBALACCEL_PATH: &str = "/kglobalaccel";
const KGLOBALACCEL_IFACE: &str = "org.kde.KGlobalAccel";

/// O portal GlobalShortcuts exige app info (arquivo .desktop) para o app ID.
/// Rodando sem instalação (ex.: target/debug), grava um .desktop mínimo em
/// $XDG_DATA_HOME/applications; se já existe em algum XDG_DATA_DIRS, não faz nada.
fn ensure_desktop_file() {
    let desktop_name = format!("{APP_ID}.desktop");
    if env::var_os("XDG_DATA_DIRS").is_some_and(|dirs| {
        env::split_paths(&dirs).any(|d| d.join("applications").join(&desktop_name).exists())
    }) {
        return;
    }

    let Some(data_home) = env::var_os("XDG_DATA_HOME").or_else(|| {
        env::var_os("HOME").map(|h| {
            PathBuf::from(h)
                .join(".local")
                .join("share")
                .into_os_string()
        })
    }) else {
        return;
    };
    let dir = PathBuf::from(data_home).join("applications");
    let file = dir.join(&desktop_name);
    if file.exists() {
        return;
    }

    let Ok(exe) = env::current_exe() else {
        return;
    };
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=Luna Stream\nExec={}\n",
        exe.display()
    );
    if fs::create_dir_all(&dir).is_ok()
        && let Err(e) = fs::write(&file, content)
    {
        warn!("Não foi possível gravar {}: {e}", file.display());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    SaveClip,
    ToggleRecord,
    TogglePauseRecord,
    ToggleCapture,
    ToggleWindow,
}

pub fn action_for_shortcut_id(id: &str) -> Option<HotkeyAction> {
    match id {
        HOTKEY_SAVE_CLIP => Some(HotkeyAction::SaveClip),
        HOTKEY_TOGGLE_RECORD => Some(HotkeyAction::ToggleRecord),
        HOTKEY_TOGGLE_PAUSE_RECORD => Some(HotkeyAction::TogglePauseRecord),
        HOTKEY_TOGGLE_CAPTURE => Some(HotkeyAction::ToggleCapture),
        HOTKEY_TOGGLE_WINDOW => Some(HotkeyAction::ToggleWindow),
        _ => None,
    }
}

/// Compara triggers ignorando caixa e separadores ("ALT+F8" == "Alt+F8").
pub fn triggers_match(a: &str, b: &str) -> bool {
    fn norm(s: &str) -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .collect()
    }
    norm(a) == norm(b)
}

/// Extrai (session_handle, shortcut_id) do sinal Activated.
/// A spec define (o,s,t,a{sv}); KDE antigo emite (o,s,t).
pub fn parse_activated_body(body: &zbus::message::Body) -> Option<(OwnedObjectPath, String)> {
    body.deserialize::<(OwnedObjectPath, String, u64, HashMap<String, OwnedValue>)>()
        .ok()
        .map(|(session, id, _, _)| (session, id))
        .or_else(|| {
            body.deserialize::<(OwnedObjectPath, String, u64)>()
                .ok()
                .map(|(session, id, _)| (session, id))
        })
}

pub struct HotkeyHandle {
    abort_handle: tokio::task::AbortHandle,
}

impl HotkeyHandle {
    pub fn new(abort_handle: tokio::task::AbortHandle) -> Self {
        Self { abort_handle }
    }

    /// true quando a task do listener terminou (erro de stream, portal morto etc.)
    pub fn is_finished(&self) -> bool {
        self.abort_handle.is_finished()
    }

    pub fn close(self) {
        self.abort_handle.abort();
    }
}

fn description_for_id(id: &str) -> &'static str {
    match id {
        HOTKEY_TOGGLE_CAPTURE => "Iniciar/Parar captura Luna (Replay)",
        HOTKEY_SAVE_CLIP => "Salvar clipe Luna",
        HOTKEY_TOGGLE_RECORD => "Iniciar/Parar gravação Luna",
        HOTKEY_TOGGLE_PAUSE_RECORD => "Pausar/Retomar gravação Luna",
        HOTKEY_TOGGLE_WINDOW => "Mostrar/Ocultar janela Luna",
        _ => "Atalho Luna",
    }
}

fn parse_shortcut_list(v: &OwnedValue) -> Vec<(String, String)> {
    // KDE responde a(sa{sv}) com description/trigger_description nas props
    if let Ok(list) = Vec::<(String, HashMap<String, OwnedValue>)>::try_from(v.clone()) {
        return list
            .into_iter()
            .map(|(id, props)| {
                let trigger = props
                    .get("trigger_description")
                    .and_then(|t| String::try_from(t.clone()).ok())
                    .unwrap_or_default();
                (id, trigger)
            })
            .collect();
    }
    if let Ok(list) = Vec::<(String, String, String)>::try_from(v.clone()) {
        return list.into_iter().map(|(id, _d, t)| (id, t)).collect();
    }
    Vec::new()
}

const PORTAL_DEST: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

/// Chama um método do portal e espera o sinal Request/Response na mesma conexão.
/// O portal associa o app ID do Register à conexão que o fez, então tudo precisa
/// usar a mesma `conn`.
async fn portal_call(
    conn: &zbus::Connection,
    interface: &str,
    member: &str,
    handle_token: &str,
    body: &(impl zbus::export::serde::Serialize + zbus::zvariant::Type),
) -> Result<HashMap<String, OwnedValue>, zbus::Error> {
    let unique = conn
        .unique_name()
        .map(|n| n.to_string())
        .unwrap_or_default();
    let ident = unique.trim_start_matches(':').replace('.', "_");
    let req_path = format!("{PORTAL_PATH}/request/{ident}/{handle_token}");
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")?
        .member("Response")?
        .path(req_path.as_str())?
        .build();
    let mut stream = MessageStream::for_match_rule(rule, conn, None).await?;
    let proxy = zbus::Proxy::new(conn, PORTAL_DEST, PORTAL_PATH, interface).await?;
    let _request = proxy.call_method(member, body).await?;
    // O diálogo de permissão do KDE pode demorar; não trava o daemon pra sempre
    let msg = tokio::time::timeout(std::time::Duration::from_secs(120), stream.next())
        .await
        .map_err(|_| {
            zbus::Error::Failure(format!("timeout esperando resposta do portal ({member})"))
        })?
        .ok_or_else(|| zbus::Error::Failure("stream de resposta do portal fechou".into()))??;
    let (response, results): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize()?;
    if response != 0 {
        return Err(zbus::Error::Failure(format!(
            "portal recusou {member} (code {response})"
        )));
    }
    Ok(results)
}

/// Registra as 4 ações no KGlobalAccel (KDE) via D-Bus antes de criar a sessão
/// do portal, evitando o QuickDialog na primeira instalação. Os atalhos em si
/// ficam com o portal, que preserva o que o usuário já salvou no KDE.
async fn try_kde_global_accel_setup(conn: &zbus::Connection, bindings: &[HotkeyBinding]) {
    let Some(proxy) = kde_proxy(conn).await else {
        return;
    };

    for b in bindings {
        let action_id = kde_action_id(&b.id);
        if let Err(e) = proxy.call_method("doRegister", &(action_id,)).await {
            warn!("doRegister falhou para {}: {}", b.id, e);
        }
    }

    // Remover ações legadas conhecidas
    const LEGACY_ACTIONS: &[&str] = &[
        "toggle_capture_probe",
        "save_clip_g",
        "save_clip_a",
        "save_clip_alt_f8",
        "toggle_record_g",
        "toggle_record_alt_f9",
    ];
    for legacy_id in LEGACY_ACTIONS {
        let _ = proxy
            .call_method("unregister", &(APP_ID.to_string(), legacy_id.to_string()))
            .await;
    }
}

/// Aplica no KGlobalAccel os atalhos que a app pediu e o portal não aplicou
/// (o KDE ignora o trigger preferred quando a ação já tem tecla salva).
/// Só roda depois que o listener está pronto, para não grabbing sem despacho.
async fn apply_kde_shortcuts(conn: &zbus::Connection, forced: &[&HotkeyBinding]) {
    if forced.is_empty() {
        return;
    }
    let Some(proxy) = kde_proxy(conn).await else {
        return;
    };

    // SetPresent (2) | NoAutoloading (4) = 6
    const FLAGS: u32 = 6;

    for b in forced {
        let key_code = parse_xdg_trigger_to_qkeysequence(&b.trigger);
        if key_code == 0 {
            warn!("Trigger não suportado pelo KGlobalAccel: {}", b.trigger);
            continue;
        }
        let action_id = kde_action_id(&b.id);
        match proxy
            .call_method("setShortcut", &(action_id, vec![key_code], FLAGS))
            .await
        {
            Ok(_) => info!("KGlobalAccel: {} -> {}", b.id, b.trigger),
            Err(e) => warn!("setShortcut falhou para {}: {}", b.id, e),
        }
    }
}

async fn kde_proxy(conn: &zbus::Connection) -> Option<zbus::Proxy<'_>> {
    match zbus::Proxy::new(
        conn,
        KGLOBALACCEL_DEST,
        KGLOBALACCEL_PATH,
        KGLOBALACCEL_IFACE,
    )
    .await
    {
        Ok(p) => Some(p),
        Err(e) => {
            warn!("KGlobalAccel não disponível: {e}");
            None
        }
    }
}

fn kde_action_id(id: &str) -> Vec<String> {
    vec![
        APP_ID.to_string(),
        id.to_string(),
        COMPONENT_NAME.to_string(),
        description_for_id(id).to_string(),
    ]
}

/// Atalhos que a app precisa forçar no KGlobalAccel: os pedidos ainda não
/// valem no KDE e a diferença não veio de uma mudança feita direto no KDE.
fn bindings_to_force<'a>(
    previous: &[HotkeyBinding],
    reported: &[(String, String)],
    next: &'a [HotkeyBinding],
) -> Vec<&'a HotkeyBinding> {
    next.iter()
        .filter(|b| {
            let Some((_, rep)) = reported.iter().find(|(id, _)| id == &b.id) else {
                return false;
            };
            if rep.is_empty() || triggers_match(rep, &b.trigger) {
                return false;
            }
            match previous.iter().find(|p| p.id == b.id) {
                // O portal já tinha o atalho anterior: a diferença veio da app.
                Some(p) => triggers_match(&p.trigger, rep),
                // Primeiro configure do processo: as preferências da app mandam.
                None => true,
            }
        })
        .collect()
}

/// Converte trigger XDG ("ALT+F5") para QKeySequence combined key code.
/// Retorna 0 se não conseguir converter.
fn parse_xdg_trigger_to_qkeysequence(trigger: &str) -> i32 {
    let parts: Vec<&str> = trigger
        .split(['+', ' ', '-'])
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return 0;
    }

    let mut modifiers = 0u32;
    let mut key = 0u32;

    for part in parts {
        match part.to_ascii_uppercase().as_str() {
            "CTRL" | "CONTROL" => modifiers |= 0x04000000,
            "ALT" => modifiers |= 0x08000000,
            "SHIFT" => modifiers |= 0x02000000,
            "SUPER" | "META" => modifiers |= 0x10000000,
            k if k.len() > 1
                && k.starts_with('F')
                && k[1..].chars().all(|c| c.is_ascii_digit()) =>
            {
                if let Ok(n) = k[1..].parse::<u32>()
                    && (1..=24).contains(&n)
                {
                    key = 0x01000030 + (n - 1);
                }
            }
            k if k.len() == 1 && k.chars().next().unwrap().is_ascii_alphabetic() => {
                key = k.chars().next().unwrap().to_ascii_uppercase() as u32;
            }
            k if k.len() == 1 && k.chars().next().unwrap().is_ascii_digit() => {
                key = 0x30 + (k.chars().next().unwrap() as u32 - '0' as u32);
            }
            _ => {}
        }
    }

    if key == 0 {
        return 0;
    }

    (modifiers | key) as i32
}

pub async fn bind_global_hotkeys(
    bindings: &[HotkeyBinding],
    action_tx: UnboundedSender<HotkeyAction>,
    previous: &[HotkeyBinding],
) -> (Option<HotkeyHandle>, HotkeysConfigureResult) {
    let unbound_result = || HotkeysConfigureResult {
        bindings: bindings
            .iter()
            .map(|b| HotkeyStatus {
                id: b.id.clone(),
                trigger: b.trigger.clone(),
                bound: false,
            })
            .collect(),
    };

    let sandboxed = ashpd::is_sandboxed().await;
    if !sandboxed {
        ensure_desktop_file();
    }

    let conn = match zbus::Connection::session().await {
        Ok(c) => c,
        Err(e) => {
            warn!("Sem conexão com o barramento de sessão: {e}");
            return (None, unbound_result());
        }
    };

    if !sandboxed {
        if let Err(e) = conn
            .call_method(
                Some(PORTAL_DEST),
                PORTAL_PATH,
                Some("org.freedesktop.host.portal.Registry"),
                "Register",
                &(APP_ID, HashMap::<String, Value>::new()),
            )
            .await
        {
            warn!("Falha ao registrar app ID {APP_ID} no portal: {e}");
        }
    }

    // Tentar configurar via KGlobalAccel (KDE) antes de CreateSession
    // para evitar QuickDialog na primeira instalação
    try_kde_global_accel_setup(&conn, bindings).await;

    let mut create_opts = HashMap::new();
    create_opts.insert("handle_token".to_string(), Value::from("luna_create"));
    create_opts.insert(
        "session_handle_token".to_string(),
        Value::from("luna_session"),
    );
    let session_handle: OwnedObjectPath = match portal_call(
        &conn,
        "org.freedesktop.portal.GlobalShortcuts",
        "CreateSession",
        "luna_create",
        &create_opts,
    )
    .await
    {
        Ok(res) => match res.get("session_handle") {
            // KDE manda como string; a spec diz object path — aceita os dois
            Some(v) => {
                let as_path = OwnedObjectPath::try_from(v.clone()).ok().or_else(|| {
                    String::try_from(v.clone())
                        .ok()
                        .and_then(|s| OwnedObjectPath::try_from(s).ok())
                });
                match as_path {
                    Some(p) => p,
                    None => {
                        warn!("CreateSession retornou session_handle inválido: {v:?}");
                        return (None, unbound_result());
                    }
                }
            }
            None => {
                warn!("CreateSession sem session_handle na resposta");
                return (None, unbound_result());
            }
        },
        Err(e) => {
            warn!("Não foi possível criar sessão no GlobalShortcuts: {e}");
            return (None, unbound_result());
        }
    };

    // O listener é instalado antes do bind para não perder ativações na transição
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.GlobalShortcuts")
        .and_then(|b| b.member("Activated"))
        .and_then(|b| b.path(PORTAL_PATH));
    let rule = match rule {
        Ok(b) => b.build(),
        Err(e) => {
            warn!("Falha ao montar regra do sinal Activated: {e}");
            return (None, unbound_result());
        }
    };
    let stream = match MessageStream::for_match_rule(rule, &conn, None).await {
        Ok(s) => s,
        Err(e) => {
            warn!("Falha ao escutar ativação de atalhos: {e}");
            return (None, unbound_result());
        }
    };

    // ListShortcuts devolve os atalhos que o app já tinha registrado antes
    // (KDE persiste entre sessões). Se nada mudou, pular o BindShortcuts
    // evita reabrir a janela de configuração da DE a cada inicialização.
    let mut list_opts = HashMap::new();
    list_opts.insert("handle_token".to_string(), Value::from("luna_list"));
    let restored = match portal_call(
        &conn,
        "org.freedesktop.portal.GlobalShortcuts",
        "ListShortcuts",
        "luna_list",
        &(session_handle.clone(), list_opts),
    )
    .await
    {
        Ok(res) => res.get("shortcuts").map(parse_shortcut_list),
        Err(_) => None,
    }
    .unwrap_or_default();

    let all_restored = !bindings.is_empty()
        && bindings.iter().all(|b| {
            restored
                .iter()
                .any(|(id, trig)| id == &b.id && triggers_match(trig, &b.trigger))
        });

    let (mut statuses, reported) = if all_restored {
        (
            bindings
                .iter()
                .map(|b| HotkeyStatus {
                    id: b.id.clone(),
                    trigger: b.trigger.clone(),
                    bound: true,
                })
                .collect::<Vec<_>>(),
            restored.clone(),
        )
    } else {
        // BindShortcuts: (session, a(sa{sv}), parent_window s, options a{sv});
        // KDE exige "description" nas props; o trigger vai em "preferred_trigger"
        let shortcuts: Vec<_> = bindings
            .iter()
            .map(|b| {
                let mut props = HashMap::new();
                props.insert(
                    "description".to_string(),
                    Value::from(description_for_id(&b.id).to_string()),
                );
                props.insert(
                    "preferred_trigger".to_string(),
                    Value::from(b.trigger.clone()),
                );
                (b.id.clone(), props)
            })
            .collect();
        let mut bind_opts = HashMap::new();
        bind_opts.insert("handle_token".to_string(), Value::from("luna_bind"));
        let bound = match portal_call(
            &conn,
            "org.freedesktop.portal.GlobalShortcuts",
            "BindShortcuts",
            "luna_bind",
            &(session_handle.clone(), shortcuts, String::new(), bind_opts),
        )
        .await
        {
            Ok(res) => res.get("shortcuts").map(parse_shortcut_list),
            Err(e) => {
                warn!("Falha ao vincular atalhos no GlobalShortcuts: {e}");
                return (None, unbound_result());
            }
        }
        .unwrap_or_default();

        let reported = bound;
        let statuses = bindings
            .iter()
            .map(|b| {
                let actual = reported.iter().find(|(id, _)| id == &b.id);
                HotkeyStatus {
                    id: b.id.clone(),
                    trigger: actual
                        .map(|(_, t)| t.clone())
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| b.trigger.clone()),
                    bound: actual.is_some(),
                }
            })
            .collect::<Vec<_>>();
        (statuses, reported)
    };

    let session_for_task = session_handle.clone();
    let handle = tokio::spawn(async move {
        let mut stream = stream;
        while let Some(Ok(msg)) = stream.next().await {
            match parse_activated_body(&msg.body()) {
                Some((session, id)) if session == session_for_task => {
                    if let Some(action) = action_for_shortcut_id(&id) {
                        info!("Atalho global acionado ({id})");
                        let _ = action_tx.send(action);
                    }
                }
                Some(_) => {}
                None => warn!("Sinal Activated com corpo inválido foi ignorado"),
            }
        }
    });

    // O portal ignora o trigger preferred quando a ação do KDE já tem tecla
    // salva; a app só força quando a mudança veio dela (rebind explícito).
    let forced = bindings_to_force(previous, &reported, bindings);
    apply_kde_shortcuts(&conn, &forced).await;
    for b in &forced {
        if let Some(status) = statuses.iter_mut().find(|s| s.id == b.id) {
            status.trigger = b.trigger.clone();
        }
    }

    (
        Some(HotkeyHandle::new(handle.abort_handle())),
        HotkeysConfigureResult { bindings: statuses },
    )
}

pub async fn dispatch_overlay_to_socket(sock_path: &Path, json: &str) {
    let send_fut = async {
        use tokio::io::AsyncWriteExt;
        let mut stream = tokio::net::UnixStream::connect(sock_path).await?;
        let line = format!("overlay:{json}\n");
        stream.write_all(line.as_bytes()).await?;
        stream.flush().await?;
        std::io::Result::Ok(())
    };
    let _ = tokio::time::timeout(std::time::Duration::from_millis(100), send_fut).await;
}

pub async fn dispatch_overlay_notification(json: &str) {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR");
    let Some(sock_path) = luna_stream_proto::paths::ui_socket_path(runtime_dir.as_deref()) else {
        return;
    };
    dispatch_overlay_to_socket(&sock_path, json).await;
}

pub async fn dispatch_window_toggle_to_socket(sock_path: &Path) {
    let send_fut = async {
        use tokio::io::AsyncWriteExt;
        let mut stream = tokio::net::UnixStream::connect(sock_path).await?;
        stream.write_all(b"window:toggle\n").await?;
        stream.flush().await?;
        std::io::Result::Ok(())
    };
    let _ = tokio::time::timeout(std::time::Duration::from_millis(100), send_fut).await;
}

pub async fn dispatch_window_toggle() {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR");
    let Some(sock_path) = luna_stream_proto::paths::ui_socket_path(runtime_dir.as_deref()) else {
        return;
    };
    dispatch_window_toggle_to_socket(&sock_path).await;
}

pub async fn notify_clip_saved(path: &Path) {
    let file_name = path.file_name().and_then(|f| f.to_str()).unwrap_or("clipe");
    let payload = serde_json::json!({
        "kind": "ClipSaved",
        "title": "Clipe salvo",
        "subtitle": file_name,
    });
    if let Ok(json) = serde_json::to_string(&payload) {
        dispatch_overlay_notification(&json).await;
    }

    if let Ok(proxy) = NotificationProxy::new().await {
        let body = format!("Arquivo salvo em: {file_name}");
        let notif = Notification::new("Clipe salvo com sucesso!").body(body.as_str());
        let _ = proxy
            .add_notification("br.com.lunagg.LunaStream.clip", notif)
            .await;
    }
}

pub async fn notify_recording_state(started: bool, path: &Path) {
    let (ov_kind, ov_title, ov_subtitle) = if started {
        (
            "RecordStarted",
            "Gravação iniciada".to_string(),
            "Capturando vídeo e áudio".to_string(),
        )
    } else {
        let file_name = path
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or("gravação");
        (
            "RecordStopped",
            "Gravação salva".to_string(),
            file_name.to_string(),
        )
    };
    let payload = serde_json::json!({
        "kind": ov_kind,
        "title": ov_title,
        "subtitle": ov_subtitle,
    });
    if let Ok(json) = serde_json::to_string(&payload) {
        dispatch_overlay_notification(&json).await;
    }

    if let Ok(proxy) = NotificationProxy::new().await {
        let (title, body) = if started {
            (
                "Gravação iniciada".to_string(),
                "A captura contínua foi iniciada.".to_string(),
            )
        } else {
            let file_name = path
                .file_name()
                .and_then(|f| f.to_str())
                .unwrap_or("gravação");
            (
                "Gravação finalizada".to_string(),
                format!("Arquivo salvo em: {file_name}"),
            )
        };
        let notif = Notification::new(&title).body(body.as_str());
        let _ = proxy
            .add_notification("br.com.lunagg.LunaStream.record", notif)
            .await;
    }
}

pub async fn notify_error(title: &str, message: &str) {
    if let Ok(proxy) = NotificationProxy::new().await {
        let notif = Notification::new(title).body(message);
        let _ = proxy
            .add_notification("br.com.lunagg.LunaStream.error", notif)
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(id: &str, trigger: &str) -> HotkeyBinding {
        HotkeyBinding {
            id: id.to_string(),
            trigger: trigger.to_string(),
        }
    }

    #[test]
    fn qkeysequence_combina_modificadores_e_teclas() {
        assert_eq!(parse_xdg_trigger_to_qkeysequence("ALT+F5"), 150994996);
        assert_eq!(parse_xdg_trigger_to_qkeysequence("ALT+G"), 134217799);
        assert_eq!(
            parse_xdg_trigger_to_qkeysequence("CTRL+SHIFT+A"),
            0x06000041
        );
        assert_eq!(parse_xdg_trigger_to_qkeysequence("ALT"), 0);
    }

    #[test]
    fn qkeysequence_aceita_letra_f_isolada() {
        assert_ne!(parse_xdg_trigger_to_qkeysequence("ALT+F"), 0);
    }

    #[test]
    fn bindings_to_force_apenas_quando_a_app_mudou_o_atalho() {
        let previous = vec![
            binding("save_clip", "ALT+F5"),
            binding("toggle_record", "ALT+F6"),
        ];
        let reported = vec![
            ("save_clip".to_string(), "Alt+F5".to_string()),
            ("toggle_record".to_string(), "Alt+F6".to_string()),
        ];
        let next = vec![
            binding("save_clip", "Alt+F5"),
            binding("toggle_record", "ALT+F8"),
        ];
        let forced: Vec<&str> = bindings_to_force(&previous, &reported, &next)
            .iter()
            .map(|b| b.id.as_str())
            .collect();
        assert_eq!(forced, vec!["toggle_record"]);
    }

    #[test]
    fn bindings_to_force_respeita_mudanca_feita_no_kde() {
        let previous = vec![binding("save_clip", "ALT+F5")];
        // O usuário trocou a tecla direto no KDE: a app não deve sobrescrever.
        let reported = vec![("save_clip".to_string(), "Alt+F9".to_string())];
        let next = vec![binding("save_clip", "ALT+F5")];
        assert!(bindings_to_force(&previous, &reported, &next).is_empty());
    }

    #[test]
    fn bindings_to_force_usa_preferencias_da_app_no_primeiro_configure() {
        let reported = vec![("save_clip".to_string(), "Alt+F9".to_string())];
        let next = vec![binding("save_clip", "ALT+F5")];
        assert_eq!(bindings_to_force(&[], &reported, &next).len(), 1);
    }

    #[test]
    fn bindings_to_force_ignora_atalho_ja_igual_ao_do_kde() {
        let previous = vec![binding("save_clip", "ALT+F5")];
        let reported = vec![("save_clip".to_string(), "Alt+F5".to_string())];
        let next = vec![binding("save_clip", "ALT+F5")];
        assert!(bindings_to_force(&previous, &reported, &next).is_empty());
    }
}
