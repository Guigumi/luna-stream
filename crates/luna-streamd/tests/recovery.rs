use luna_stream_proto::{RecordStatusResult, paths::daemon_socket_path};
use luna_streamctl::client::call;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use serde_json::{Value, json};
use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;
use tempfile::tempdir;

fn test_encoder() -> &'static str {
    // No runner do GitHub o openh264enc quebra (cmInitParaError); o x264enc funciona nos dois ambientes
    gstreamer::init().ok();
    if gstreamer::ElementFactory::find("x264enc").is_some() {
        "x264enc"
    } else {
        "openh264enc"
    }
}

fn spawn_daemon(runtime_dir: &Path, encoder: &str) -> Child {
    Command::new(env!("CARGO_BIN_EXE_luna-streamd"))
        .env("XDG_RUNTIME_DIR", runtime_dir)
        .env("LUNA_STREAM_ENCODER", encoder)
        .spawn()
        .expect("spawn daemon")
}

fn spawn_daemon_with_write_limit(runtime_dir: &Path, encoder: &str) -> Child {
    // SIGXFSZ ignorada é herdada pelo exec: escrita acima do limite vira EFBIG, como disco cheio
    Command::new("bash")
        .arg("-c")
        .arg("trap '' XFSZ; ulimit -f 32; exec \"$@\"")
        .arg("_")
        .arg(env!("CARGO_BIN_EXE_luna-streamd"))
        .env("XDG_RUNTIME_DIR", runtime_dir)
        .env("LUNA_STREAM_ENCODER", encoder)
        .spawn()
        .expect("spawn daemon com limite de escrita")
}

// Paniquear no meio do teste não pode deixar daemon gravando na máquina
struct KillOnDrop(i32);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = kill(Pid::from_raw(self.0), Signal::SIGKILL);
    }
}

async fn wait_socket(sock: &Path) {
    for _ in 0..50 {
        if sock.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("socket {} nunca foi criado", sock.display());
}

async fn wait_ping(sock: &Path) {
    for _ in 0..50 {
        if call(sock, "daemon.ping", Value::Null).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("daemon nunca respondeu ao ping em {}", sock.display());
}

async fn wait_exit(child: &mut Child, timeout: Duration) -> std::process::ExitStatus {
    match tokio::time::timeout(timeout, async {
        loop {
            if let Ok(Some(s)) = child.try_wait() {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    {
        Ok(s) => s,
        Err(_) => {
            let _ = child.kill();
            panic!("daemon não saiu em {timeout:?}");
        }
    }
}

#[tokio::test]
async fn sigkill_during_record_then_restart_recovers() {
    let enc = test_encoder();
    let dir = tempdir().unwrap();
    let runtime_dir = dir.path().to_path_buf();
    let sock = daemon_socket_path(Some(runtime_dir.as_os_str())).unwrap();

    let mut first = spawn_daemon(&runtime_dir, enc);
    let _guard_first = KillOnDrop(first.id() as i32);
    wait_socket(&sock).await;
    wait_ping(&sock).await;

    let out1 = dir.path().join("antes_do_crash.mkv");
    call(
        &sock,
        "record.start",
        json!({ "output": out1, "source": "test", "fps": 30 }),
    )
    .await
    .expect("record start");
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let _ = kill(Pid::from_raw(first.id() as i32), Signal::SIGKILL);
    first.wait().unwrap();

    // SIGKILL não deixa limpar: o socket fica órfão no disco
    assert!(sock.exists(), "socket órfão esperado após SIGKILL");

    // Reinício deve substituir o socket órfão e o daemon deve funcionar de novo
    let mut second = spawn_daemon(&runtime_dir, enc);
    let _guard_second = KillOnDrop(second.id() as i32);
    wait_ping(&sock).await;

    let out2 = dir.path().join("depois_do_restart.mkv");
    call(
        &sock,
        "record.start",
        json!({ "output": out2, "source": "test", "fps": 30 }),
    )
    .await
    .expect("record start após restart");
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let stop: Value = call(&sock, "record.stop", Value::Null)
        .await
        .expect("record stop");
    assert!(
        stop.get("path").is_some(),
        "stop deve reportar o caminho do arquivo: {stop}"
    );

    kill(Pid::from_raw(second.id() as i32), Signal::SIGTERM).expect("sigterm");
    let status = wait_exit(&mut second, Duration::from_secs(6)).await;
    assert!(status.success(), "daemon reiniciado deve sair com sucesso");
    assert!(!sock.exists(), "socket deve ser removido no encerramento");
}

#[tokio::test]
async fn record_write_error_surfaces_last_error() {
    let enc = test_encoder();
    let dir = tempdir().unwrap();
    let runtime_dir = dir.path().to_path_buf();
    let sock = daemon_socket_path(Some(runtime_dir.as_os_str())).unwrap();

    let mut daemon = spawn_daemon_with_write_limit(&runtime_dir, enc);
    let _guard = KillOnDrop(daemon.id() as i32);
    wait_socket(&sock).await;
    wait_ping(&sock).await;

    let out = dir.path().join("disco_cheio.mkv");
    call(
        &sock,
        "record.start",
        json!({ "output": out, "source": "test", "fps": 30 }),
    )
    .await
    .expect("record start");

    // Com o limite de ~16KB a muxagem quebra sozinha em ~1s; o daemon deve sobreviver
    // e o erro deve aparecer no status (a gravação segue "ativa" até o stop, como no
    // caminho de fila cheia)
    let mut erro_visivel = false;
    for _ in 0..75 {
        let val: Value = call(&sock, "record.status", Value::Null)
            .await
            .expect("record status");
        let status: RecordStatusResult = serde_json::from_value(val).unwrap();
        if status.last_error.is_some() {
            erro_visivel = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(
        erro_visivel,
        "falha de escrita durante gravação deve aparecer no status (last_error)"
    );
    // Erro é one-shot: o poll seguinte não pode repetir o mesmo aviso.
    let next: Value = call(&sock, "record.status", Value::Null)
        .await
        .expect("record status after error");
    let next_status: RecordStatusResult = serde_json::from_value(next).unwrap();
    assert!(
        next_status.last_error.is_none(),
        "last_error deve ser consumido pelo primeiro status, obtido: {:?}",
        next_status.last_error
    );

    // Daemon continua vivo e responsivo após o erro
    wait_ping(&sock).await;

    // O stop deve falhar explicitamente, nunca reportar "salvo" fantasma
    let stop = call(&sock, "record.stop", Value::Null).await;
    assert!(
        stop.is_err(),
        "stop após falha de escrita deve retornar erro, obtido: {stop:?}"
    );

    kill(Pid::from_raw(daemon.id() as i32), Signal::SIGTERM).expect("sigterm");
    let status = wait_exit(&mut daemon, Duration::from_secs(6)).await;
    assert!(status.success());
}
