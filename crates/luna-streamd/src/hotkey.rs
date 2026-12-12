//! Gerenciamento de atalhos globais via portal XDG e notificações do sistema.

use ashpd::desktop::notification::{Notification, NotificationProxy};
use ashpd::zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use ashpd::zbus::{self, MatchRule, MessageStream};
use futures_util::StreamExt;
use luna_stream_proto::HotkeysConfigureResult;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use tokio::sync::mpsc::UnboundedSender;
use tracing::{info, warn};

const APP_ID: &str = "br.com.lunagg.LunaStream";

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
}

pub struct HotkeyHandle {
    abort_handle: tokio::task::AbortHandle,
}

impl HotkeyHandle {
    pub fn new(abort_handle: tokio::task::AbortHandle) -> Self {
        Self { abort_handle }
    }

    pub fn close(self) {
        self.abort_handle.abort();
    }
}

pub fn shortcut_id_for_trigger(prefix: &str, trigger: &str) -> String {
    let mut clean = String::with_capacity(trigger.len());
    for ch in trigger.chars() {
        if ch.is_ascii_alphanumeric() {
            clean.push(ch.to_ascii_lowercase());
        } else if ch == '+' || ch == '_' || ch == '-' {
            clean.push('_');
        }
    }
    format!("{prefix}_{clean}")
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

pub async fn bind_global_hotkeys(
    replay_trigger: &str,
    record_trigger: &str,
    action_tx: UnboundedSender<HotkeyAction>,
) -> (Option<HotkeyHandle>, HotkeysConfigureResult) {
    let unbound = |replay_bound, replay_actual: &str, record_bound, record_actual: &str| {
        (
            None,
            HotkeysConfigureResult {
                replay_bound,
                replay_trigger: replay_actual.to_string(),
                record_bound,
                record_trigger: record_actual.to_string(),
            },
        )
    };

    let sandboxed = ashpd::is_sandboxed().await;
    if !sandboxed {
        ensure_desktop_file();
    }

    let conn = match zbus::Connection::session().await {
        Ok(c) => c,
        Err(e) => {
            warn!("Sem conexão com o barramento de sessão: {e}");
            return unbound(false, replay_trigger, false, record_trigger);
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
                        return unbound(false, replay_trigger, false, record_trigger);
                    }
                }
            }
            None => {
                warn!("CreateSession sem session_handle na resposta");
                return unbound(false, replay_trigger, false, record_trigger);
            }
        },
        Err(e) => {
            warn!("Não foi possível criar sessão no GlobalShortcuts: {e}");
            return unbound(false, replay_trigger, false, record_trigger);
        }
    };

    let replay_id = shortcut_id_for_trigger("save_clip", replay_trigger);
    let record_id = shortcut_id_for_trigger("toggle_record", record_trigger);

    // BindShortcuts: (session, a(sa{sv}) shortcuts, parent_window s, options a{sv});
    // KDE exige "description" nas props; o trigger vai em "preferred_trigger"
    let mk_shortcut = |id: String, desc: &str, trigger: &str| {
        let mut props = HashMap::new();
        props.insert("description".to_string(), Value::from(desc.to_string()));
        props.insert(
            "preferred_trigger".to_string(),
            Value::from(trigger.to_string()),
        );
        (id, props)
    };
    let shortcuts = vec![
        mk_shortcut(
            replay_id.clone(),
            "Salvar clipe Luna (Replay)",
            replay_trigger,
        ),
        mk_shortcut(
            record_id.clone(),
            "Iniciar/Parar gravação Luna",
            record_trigger,
        ),
    ];
    let mut bind_opts = HashMap::new();
    bind_opts.insert("handle_token".to_string(), Value::from("luna_bind"));
    let bound = match portal_call(
        &conn,
        "org.freedesktop.portal.GlobalShortcuts",
        "BindShortcuts",
        "luna_bind",
        &(session_handle, shortcuts, String::new(), bind_opts),
    )
    .await
    {
        Ok(res) => match res.get("shortcuts") {
            // KDE responde a(sa{sv}) com description/trigger_description nas props
            Some(v) => {
                if let Ok(list) = Vec::<(String, HashMap<String, OwnedValue>)>::try_from(v.clone())
                {
                    list.into_iter()
                        .map(|(id, props)| {
                            let trigger = props
                                .get("trigger_description")
                                .and_then(|t| String::try_from(t.clone()).ok())
                                .unwrap_or_default();
                            (id, trigger)
                        })
                        .collect()
                } else if let Ok(list) = Vec::<(String, String, String)>::try_from(v.clone()) {
                    list.into_iter().map(|(id, _d, t)| (id, t)).collect()
                } else {
                    Vec::new()
                }
            }
            None => Vec::new(),
        },
        Err(e) => {
            warn!("Falha ao vincular atalhos no GlobalShortcuts: {e}");
            return unbound(false, replay_trigger, false, record_trigger);
        }
    };

    let mut replay_bound = false;
    let mut replay_actual = replay_trigger.to_string();
    let mut record_bound = false;
    let mut record_actual = record_trigger.to_string();

    for (id, trigger) in &bound {
        if *id == replay_id {
            replay_bound = true;
            replay_actual = trigger.clone();
        } else if *id == record_id {
            record_bound = true;
            record_actual = trigger.clone();
        }
    }

    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.GlobalShortcuts")
        .and_then(|b| b.member("Activated"))
        .and_then(|b| b.path(PORTAL_PATH));
    let rule = match rule {
        Ok(b) => b.build(),
        Err(e) => {
            warn!("Falha ao montar regra do sinal Activated: {e}");
            return unbound(replay_bound, &replay_actual, record_bound, &record_actual);
        }
    };
    let stream = match MessageStream::for_match_rule(rule, &conn, None).await {
        Ok(s) => s,
        Err(e) => {
            warn!("Falha ao escutar ativação de atalhos: {e}");
            return unbound(replay_bound, &replay_actual, record_bound, &record_actual);
        }
    };

    let replay_id_cloned = replay_id.clone();
    let record_id_cloned = record_id.clone();
    let handle = tokio::spawn(async move {
        let mut stream = stream;
        while let Some(Ok(msg)) = stream.next().await {
            // KDE emite Activated com 3 campos; a spec define 4 (com options)
            let body = msg.body();
            let id = body
                .deserialize::<(Value, String, u64)>()
                .ok()
                .map(|(_, id, _)| id)
                .or_else(|| {
                    body.deserialize::<(Value, String, u64, HashMap<String, OwnedValue>)>()
                        .ok()
                        .map(|(_, id, _, _)| id)
                });
            if let Some(id) = id {
                if id == replay_id_cloned {
                    info!("Atalho global de Replay acionado ({id})!");
                    let _ = action_tx.send(HotkeyAction::SaveClip);
                } else if id == record_id_cloned {
                    info!("Atalho global de Gravação acionado ({id})!");
                    let _ = action_tx.send(HotkeyAction::ToggleRecord);
                }
            }
        }
    });

    (
        Some(HotkeyHandle::new(handle.abort_handle())),
        HotkeysConfigureResult {
            replay_bound,
            replay_trigger: replay_actual,
            record_bound,
            record_trigger: record_actual,
        },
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
