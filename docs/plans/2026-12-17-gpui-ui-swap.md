# Plano de implementação: troca da UI nativa de Slint para GPUI

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Substituir todo o toolkit da UI nativa (`luna-stream-ui`) de Slint para GPUI 0.3, com paridade funcional completa e modo dorme de zero-GPU via respawn in-process.

**Architecture:** Host + filho UI (o gate de 2026-12-17 reprovou o respawn in-process: ~69 MB retidos pelo allocator após a primeira janela — ver spec §2.2). O host (`luna-stream`: tray + supervisor + tokio, sem GPUI) spawn o filho (`luna-stream-ui`: app GPUI) quando precisa mostrar; fechar a janela mata o filho (GPU e RAM devolvidas 100%); IPC NDJSON em stdin/stdout leva `UiSnapshot`/`UiCommand`, contratos inalterados.

**Tech Stack:** Rust, gpui 0.3 + gpui_platform 0.3 (wayland/x11), tokio, ksni (inalterados).

**Spec:** `docs/specs/2026-12-17-gpui-ui-design.md` (decisões, dados da Fase 0, arquitetura de lifecycle).

## Global Constraints

- GPUI pinado em `0.3` (Cargo.lock versionado); nenhuma outra dependência de UI/toolkit é adicionada.
- **Intactos (não editar):** `config.rs`, `tray.rs`, `single_instance.rs`, `keybind.rs`, `overlay.rs`, binário `luna-stream-overlay`, crates daemon/ctl/proto. **Exceção mínima:** `supervisor.rs`/`gallery.rs` aceitam apenas derives `Serialize`/`Deserialize` additionais em `UiSnapshot`/`UiCommand` e tipos de payload (o IPC exige serialização; nenhuma mudança de comportamento). **Exceção 2 (ruling T4):** a variante aditiva `UiCommand::UiError(String)` + handler correspondente no supervisor é permitida — o IPC exige um caminho de erro de spawn que nenhum variante existente carrega; nenhuma variante existente muda de comportamento.
- Contrato `UiSnapshot`/`UiCommand` é imutável — a UI nova consome/produz exatamente os mesmos tipos.
- Invariantes visuais do tema (herdadas de `ui/theme.slint`): paleta flat sólida Luna Obsidian (accent `#99C2F9`, fundo `#141414`), zero degradês, zero animações pulsantes, zero emojis; strings da UI em pt-BR.
- Ícones: shapes desenhados em código (como o `Icon` atual) ou SVGs Lucide já em `crates/luna-stream-ui/assets/`; não desenhar ícones próprios.
- Acessibilidade: `role()` + `aria_label()` nos controles interativos. Em gpui 0.3 isso só existe em `Stateful<E>` (exige `.id()`) — os builders de `theme.rs` retornam `Div` puro e não aplicam aria; os **call sites** (views, Tasks 4–7) aplicam `.id()` + `.role()` + `.aria_label()` junto do `.on_click()`.
- Máquina de dev é low-end: **nunca** rodar `cargo test` completo; sempre `cargo check`/`cargo build` e testes escopados (`cargo test -p luna-stream-ui --test <alvo>`).
- Builds fora do repo usam `CARGO_TARGET_DIR` em disco (o tmpfs da máquina de dev é pequeno).
- Commits enxutos, mensagem em inglês, linguagem simples.
- Nunca citar caminhos privados/locais fora do repositório em código, docs ou commits.

## Review Focus

Falhas mais prováveis que nenhum teste de tela sozinho pega — cada uma tem teste/guia na task dona:

1. **Sem tray (KSNI indisponível) + fechar a janela** → o processo deve encerrar limpo, sem zumbi sem bandeja. (Task 4: teste do caminho de close + guia manual.)
2. **Dois "mostrar" com o filho já vivo** (dois cliques no tray) → um único processo filho, um único spawn. (Task 4: guard isolado em função pura `should_spawn` + teste; resto no guia manual.)
3. **Snapshot do supervisor chega com a UI dormindo** → nenhum pânico; o snapshot mais recente é aplicado no próximo show (latest-wins, sem acumular). (Task 4: teste do slot latest-wins.)
4. **Captura de hotkey: Escape cancela, modificador sozinho é ignorado, conflito mostra erro** → estado de captura sempre limpo. (Task 7: testes do widget; lógica de parse já coberta em `tests/keybind.rs`.)
5. **Galeria: confirmação de exclusão pendente + banner "Desfazer" + estado vazio com filtro ativo** → interações não se atropelam. (Task 6: testes.)

---

### Task 1: Gate de validação em release (spike descartável)

Medir, em build release, a RAM do gap pós-janela e a latência de show. Nada no repo muda além de uma linha na spec.

**Files:**
- Create (fora do repo): projeto descartável `gpui-gate/`
- Modify: `docs/specs/2026-12-17-gpui-ui-design.md` (linha do resultado do gate na seção 2.2)

**Interfaces:**
- Produces: decisão GO/NO-GO registrada na spec; nenhuma interface de código.

- [ ] **Step 1: Criar o projeto gate**

`gpui-gate/Cargo.toml`:

```toml
[package]
name = "gpui-gate"
version = "0.1.0"
edition = "2021"

[dependencies]
gpui = "0.3"
gpui_platform = { version = "0.3", features = ["wayland", "x11"] }
```

`gpui-gate/src/main.rs` — dois ciclos de `run()` no mesmo processo; o ciclo 2 mede o gap e a latência de re-show:

```rust
use gpui::{
    application, App, AsyncApp, Bounds, Context, Render, Window, div, prelude::*, px, rgb, size,
};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Gate;

impl Render for Gate {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().bg(rgb(0x141414)).child("gate")
    }
}

fn main() {
    let t0 = Instant::now();
    for round in 1..=2usize {
        if round == 2 {
            eprintln!("[gate] gap_start_ms={}", t0.elapsed().as_millis());
            std::thread::sleep(Duration::from_secs(8));
            eprintln!("[gate] gap_end_ms={}", t0.elapsed().as_millis());
        }
        let show_t = Instant::now();
        application().run(move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(480.0), px(580.0)), cx);
            let open = cx.open_window(
                gpui::WindowOptions {
                    window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                move |_, cx| cx.new(|_| Gate),
            );
            cx.spawn(async move |cx: &mut AsyncApp| {
                let handle = open.await.expect("window opened");
                eprintln!("[gate] round{round}_shown_ms={}", show_t.elapsed().as_millis());
                cx.background_executor()
                    .timer(Duration::from_secs(4))
                    .await;
                handle.update(cx, |_, window, _| window.remove_window()).ok();
            })
            .detach();
        });
    }
    eprintln!("[gate] exit_ms={}", t0.elapsed().as_millis());
}
```

Se a API reclamar (drift pré-1.0), ajustar pelo compilador — as armadilhas mapeadas estão na spec §1 (task do `open_window` awaitado; `AsyncApp` como tipo do contexto assíncrono).

- [ ] **Step 2: Build release + medir**

```bash
cd gpui-gate
CARGO_TARGET_DIR=<dir-em-disco> cargo build --release
```

Build frio: ~13 min. Depois, amostrar RSS/CPU/fds `/dev/dri` a cada 1 s (loop `grep VmRSS /proc/<pid>/status` + `ls /proc/<pid>/fd | grep dri`) enquanto roda `./target/release/gpui-gate`, e gravar os logs em `gpui-gate/results/`.

- [ ] **Step 3: Julgar o gate**

Critérios (spec §2.2):
- **GO** se: RSS mínimo do gap (entre `gap_end_ms` do ciclo 1 e o show do ciclo 2) ≤ 25 MB **e** `round2_shown_ms - gap_end` ≤ 3000 ms.
- **NO-GO** se o RSS do gap estourar (retenção do allocator) → parar e reportar ao usuário; o fallback é processo UI separado (spec §2.2).

Registrar o resultado (números + veredito) numa linha na seção 2.2 da spec.

- [ ] **Step 4: Commit**

```bash
git add docs/specs/2026-12-17-gpui-ui-design.md
git commit -m "docs: record gpui validation gate results"
```

---

### Task 2: Dependências GPUI + CI

Adiciona gpui ao workspace mantendo Slint compilável (remoção só na Task 8). Cada commit do branch fica com CI verde.

**Files:**
- Modify: `Cargo.toml` (workspace: `[workspace.dependencies]` + possivelmente `rust-version`)
- Modify: `crates/luna-stream-ui/Cargo.toml`
- Modify: `.github/workflows/ci.yml` (bloco apt, ~linha 23)

**Interfaces:**
- Produces: crates `gpui` e `gpui_platform` disponíveis para `luna-stream-ui`; feature `test-support` para testes.

- [ ] **Step 1: Workspace `Cargo.toml`**

Em `[workspace.dependencies]`, adicionar (Slint permanece por enquanto):

```toml
gpui = "0.3"
gpui_platform = { version = "0.3", features = ["wayland", "x11"] }
```

- [ ] **Step 2: `crates/luna-stream-ui/Cargo.toml`**

Em `[dependencies]`: adicionar `gpui.workspace = true` e `gpui_platform.workspace = true`.
Em `[dev-dependencies]`: adicionar `gpui = { workspace = true, features = ["test-support"] }` (features somam só em build de teste).

- [ ] **Step 3: Verificar compilação + MSRV**

Run: `cargo check --workspace`
Expected: PASS. Se o gpui exigir `rust-version` maior que o do workspace (1.87) ou do crate (1.92), subir `rust-version` no `[workspace.package]` para o mínimo que o compilador exigir e anotar o valor no commit.

- [ ] **Step 4: Smoke test headless**

Criar `crates/luna-stream-ui/tests/gpui_smoke.rs`:

```rust
use gpui::{Context, Render, TestAppContext, Window, div, prelude::*};

struct OkView;

impl Render for OkView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child("ok")
    }
}

#[gpui::test]
fn headless_renders(cx: &mut TestAppContext) {
    let entity = cx.new(|_| OkView);
    entity.update(cx, |_, _| {});
}
```

Run: `env -u WAYLAND_DISPLAY -u DISPLAY cargo test -p luna-stream-ui --test gpui_smoke`
Expected: PASS sem display. Este é o esqueleto de testes reusado nas Tasks 3–7; para janela aberta, ver as armadilhas de API na spec §1.

- [ ] **Step 5: CI**

Em `.github/workflows/ci.yml`, no `apt-get install`, adicionar: `libxcb1-dev`, `libxkbcommon-x11-dev`, `libvulkan1`.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml Cargo.lock crates/luna-stream-ui/Cargo.toml crates/luna-stream-ui/tests/gpui_smoke.rs .github/workflows/ci.yml
git commit -m "build: add gpui 0.3 deps and CI system libs"
```

---

### Task 3: `theme.rs` — paleta e componentes sem estado

Porta `ui/theme.slint` para Rust: constantes da paleta + funções de estilo puras. Interação (cliques) fica no call site (`.on_click`), nunca dentro dos builders.

**Files:**
- Create: `crates/luna-stream-ui/src/theme.rs`
- Modify: `crates/luna-stream-ui/src/lib.rs` (adicionar `pub mod theme;`)
- Test: `crates/luna-stream-ui/tests/theme.rs`

**Interfaces:**
- Consumes: nada (só gpui).
- Produces (usado pelas Tasks 5–7):
  - `pub const BACKGROUND / SURFACE / SURFACE_ELEVATED / SURFACE_HOVER / BORDER / BORDER_ACTIVE / ACCENT / ACCENT_HOVER / ACCENT_MUTED / TEXT_PRIMARY / TEXT_SECONDARY / TEXT_MUTED / ON_ACCENT / DANGER: gpui::HSLA` (valores de `ui/theme.slint`, ex.: BACKGROUND `#141414`, ACCENT `#99C2F9`);
  - Builders, todos retornando `impl IntoElement` e **sem handler de clique embutido**:
    - `pub fn luna_card(child: impl IntoElement) -> Div`
    - `pub fn pill_badge(text: impl Into<SharedString>) -> Div`
    - `pub fn flat_button(text: impl Into<SharedString>) -> Div`
    - `pub fn icon_button(aria_label: impl Into<SharedString>) -> Div`
    - `pub fn hotkey_chip(text: impl Into<SharedString>) -> Div`
    - `pub fn flat_filter_chip(text: impl Into<SharedString>, active: bool) -> Div`
    - `pub fn icon(aria_label: impl Into<SharedString>) -> Div` (shape fixo desenhado em código, como o `Icon` do Slint)

- [ ] **Step 1: Teste falho**

`tests/theme.rs`: abrir janela headless (padrão `VisualTestContext::from_window` + task de `open_window` awaitada — ver armadilhas na spec §1) com uma view que chama todos os builders no `render`; assert: sem pânico e `window.root(...)` ok.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p luna-stream-ui --test theme`
Expected: FAIL (módulo `theme` não existe).

- [ ] **Step 3: Implementar `src/theme.rs`**

Constantes `HSLA` com os valores exatos de `ui/theme.slint` (ler o arquivo — ele ainda existe nesta task). Builders com o visual do `.slint` correspondente: cantos, paddings, cores, pesos de fonte. `flat_filter_chip(text, active)` usa `ACCENT_MUTED` + `ACCENT` quando `active`, `SURFACE` + `TEXT_SECONDARY` quando não.

- [ ] **Step 4: Teste passa**

Run: `cargo test -p luna-stream-ui --test theme`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/luna-stream-ui/src/theme.rs crates/luna-stream-ui/src/lib.rs crates/luna-stream-ui/tests/theme.rs
git commit -m "feat: add gpui theme module with palette and style builders"
```

---

### Task 4: Cutover — host + filho UI + RootView

A task maior: substitui a UI Slint pela arquitetura de dois processos (spec §2.2 — o gate reprovou respawn in-process) e cria o `RootView` (abas + overlays + banner + toasts) consumindo `UiSnapshot`. Conteúdo das abas é placeholder ("Home/Galeria/Ajustes") — as views reais vêm nas Tasks 5–7. Slint fica **dormente** (arquivos e deps intactos, ninguém mais os chama) até a Task 8.

**Files:**
- Create: `crates/luna-stream-ui/src/ui_ipc.rs` (mensagens NDJSON + manager no host + loop stdio no filho)
- Create: `crates/luna-stream-ui/src/ui.rs` (binário filho)
- Create: `crates/luna-stream-ui/src/app.rs` (RootView)
- Rewrite: `crates/luna-stream-ui/src/main.rs` (host: esqueleto clap/tokio/single-instance/tray/supervisor permanece; toda a cola Slint sai)
- Rewrite: `crates/luna-stream-ui/src/lib.rs` (remove `slint::include_modules!()` e os glue `apply_snapshot_to_window`/`read_preferences_from_window`/`handle_window_close_request`; mantém `pub mod` de lógica)
- Modify: `crates/luna-stream-ui/Cargo.toml` (novo `[[bin]] name = "luna-stream-ui" path = "src/ui.rs"`)
- Modify (aditivo, só derives serde): `crates/luna-stream-ui/src/supervisor.rs`, `crates/luna-stream-ui/src/gallery.rs`
- Delete: `crates/luna-stream-ui/tests/ui_headless.rs`, `crates/luna-stream-ui/tests/calendar_popup.rs` (portados nas Tasks 5–7)
- Test: `crates/luna-stream-ui/tests/app_headless.rs`, `crates/luna-stream-ui/tests/ui_ipc.rs`

**Interfaces:**
- Consumes: `UiSnapshot`, `UiCommand`, `SupervisorCallbacks`, `run_supervisor` (supervisor.rs); `spawn_tray`, `TrayAction` (tray.rs — intacto); `acquire_or_notify`, `UiIncomingEvent` (single_instance.rs); `should_start_hidden` (hoje em lib.rs — mover para `ui_ipc.rs` com a mesma assinatura: `pub fn should_start_hidden(minimized: bool, start_minimized: bool, tray_available: bool) -> bool`); `theme` (Task 3); `OverlayCommand`, `spawn_overlay_controller` (overlay.rs — intacto).
- Produces (usado pelas Tasks 5–7):
  - `ui_ipc::HostMessage` (serde): `Show`, `Hide`, `Quit`, `Snapshot(UiSnapshot)` — host → filho;
  - `ui_ipc::ChildMessage` (serde): `Command(UiCommand)`, `Visibility(bool)` — filho → host;
  - `ui_ipc::should_spawn(alive: bool) -> bool` — função pura do guard de spawn duplo;
  - `ui_ipc::LatestSnapshot<T>` — slot latest-wins (`set`/`take`), usado pelo host para snapshots com o filho morto;
  - `ui_ipc::HostUi` — manager no host: `new(cmd_tx, overlay_tx)`, `show()` (spawn se morto + envia último snapshot + `Show`), `hide()`, `quit()`, `is_alive()`, `poll_events()` (drena `ChildMessage` do filho; `UpdatePreferences` também vai para o `overlay_tx`); morte do filho detectada via EOF no stdout;
  - `ui_ipc::run_child()` — loop stdio do filho: lê `HostMessage` do stdin, aplica/encaminha, escreve `ChildMessage` no stdout; fecha a janela ⇒ o processo sai;
  - `app::Tab { Home, Gallery, Settings }`, `app::RootView` (campos públicos: `snapshot: UiSnapshot`, `active_tab: Tab`, `popout_open: bool`, `calendar_open: bool`, `capturing_bind_id: String`, `cmd_tx: tokio::sync::mpsc::UnboundedSender<UiCommand>`) com `impl Render` e `pub fn apply_snapshot(&mut self, snap: UiSnapshot)`;
  - `app::open_app_window(cx: &mut App, ...) -> gpui::Task<WindowHandle<RootView>>` — helper do filho (task do `open_window` **awaitada** dentro de `cx.spawn`; entry point é `gpui_platform::application()` — confirmado no gate).

Decisões de mecânica já tomadas (não redesenhar):
- **Show duplo:** `show()` só spawn se `!is_alive()`; snapshot mais recente sempre enviado antes do `Show` (slot latest-wins — nunca acumula).
- **Esconder:** fechar a janela ⇒ GPUI quit default ⇒ o filho sai ⇒ host detecta EOF; com tray, host continua vivo (dorme); sem tray (`!tray_available`), host encerra (função pura `loop_should_exit(tray_available: bool) -> bool` em `ui_ipc.rs`, testável).
- **Toggle** (hotkey `WindowToggle`): filho vivo ⇒ `hide()`; morto ⇒ `show()`.
- **Quit:** tray ⇒ host mata o filho e sai; filho também sai se receber `Quit` no stdin.
- **Snapshot no supervisor:** `SupervisorCallbacks::on_snapshot` → `LatestSnapshot::set` + encaminha ao filho se vivo (sem `invoke_from_event_loop`).
- **Overlay:** `UpdatePreferences` recebido do filho → host envia `OverlayCommand::SetEnabled`/`SetAppearance` (movido do callback Slint antigo) e repassa o comando ao supervisor.
- **`--minimized`:** se `should_start_hidden(...)`, o host não spawn o filho inicial.
- **Crash do filho:** EOF ⇒ host marca morto; tray/supervisor seguem; próximo `show()` respawn.
- **Localização do binário filho:** `std::env::current_exe()` → mesmo diretório → `luna-stream-ui` (bins irmãos no target do cargo); fracasso ao spawnar vira `UiCommand` de erro normal (banner), não pânico.

- [ ] **Step 1: Testes falhos**

`tests/ui_ipc.rs`:
1. `latest_snapshot_latest_wins`: `set(a); set(b);` → `take()` devolve `b` uma vez, depois `None`.
2. `should_spawn_guard`: `should_spawn(true) == false`, `should_spawn(false) == true`.
3. `loop_should_exit_no_tray`: `loop_should_exit(false) == true`, `loop_should_exit(true) == false`.
4. `messages_roundtrip`: `HostMessage::Snapshot` e `ChildMessage::Command(UiCommand::UpdateGalleryFilter(...))` sobrevivem a serde_json round-trip (valida os derives em `UiSnapshot`/`UiCommand`/payloads).

`tests/app_headless.rs`:
5. `tab_switch_changes_render`: janela headless com `RootView`; definir `active_tab = Gallery`; assert via `read_with`.
6. `snapshot_applied_on_show`: aplicar snapshot na view; assert `root.read_with(|v| v.snapshot.daemon_connected)` reflete.

- [ ] **Step 2: Rodar e ver falhar**

Run: `cargo test -p luna-stream-ui --test ui_ipc --test app_headless`
Expected: FAIL (módulos não existem).

- [ ] **Step 3: Derives serde (aditivo)**

Adicionar `Serialize`/`Deserialize` em `UiSnapshot`, `UiCommand` e nos tipos de payload que faltarem (`GalleryItem`, `GalleryFilter`, `GalleryFacets`, `GallerySortField`, `SortOrder`, etc. — o compilador/serde aponta). Nada além de derives; nenhum comportamento muda.

- [ ] **Step 4: Implementar `ui_ipc.rs` + `app.rs` + `ui.rs`**

Seguir as mecânicas acima à letra. `RootView::render`: TabBar (3 abas, estilo ativo via `theme`), área de conteúdo com placeholder por aba, `ErrorBanner` condicional (`!snapshot.error_banner.is_empty()`), overlays de `SettingsPopout`/`CalendarPopup`/toasts como `div()` posicionados abs condicionados aos campos de estado (visual mínimo — conteúdo real nas Tasks 5–7). Handlers `.on_click(cx.handler(...))` emitem `UiCommand` via `cmd_tx`.

- [ ] **Step 5: Reescrever `main.rs` (host), `lib.rs` e `Cargo.toml`**

`main.rs` mantém: clap, XDG_RUNTIME_DIR, runtime tokio (2 workers), `acquire_or_notify`, `spawn_tray`, `spawn_overlay_controller`, forward tray→`UiCommand`, `SupervisorConfig`/`run_supervisor`. Troca: cola Slint inteira sai; `HostUi` no lugar; `UiIncomingEvent::ShowWindow` → `UiCommand::ShowWindow` (passa pelo supervisor, como hoje); `WindowToggle` → `HostUi::toggle` (hide se vivo, show se morto); `on_show_window` → `HostUi::show()`; `on_quit` → `HostUi::quit()` + encerrar processo; `on_snapshot` → slot + forward. Loop do host: dreno de eventos do filho + espera; encerra quando `loop_should_exit(tray_available)` e o filho morreu, ou no `quit`. Remover o hack `SLINT_BACKEND`. `lib.rs`: `pub mod` de lógica + `app`, `theme`, `ui_ipc`. `Cargo.toml`: registrar o binário `luna-stream-ui`.

- [ ] **Step 6: Verificar**

```bash
cargo check --workspace
cargo test -p luna-stream-ui --test ui_ipc --test app_headless --test keybind
```

Expected: tudo PASS. Depois, verificação manual (binário real, `cargo run -p luna-stream-ui --bin luna-stream`): a janela abre via tray; fechar a janela mata o filho (`pgrep -f luna-stream-ui` vazio) e o host sobrevive com tray; fds `/dev/dri` do host = 0; RAM do host dormindo < 30 MB (`grep VmRSS /proc/<pid>/status`); `--minimized` inicia sem filho.

- [ ] **Step 7: Commit**

```bash
git add -A crates/luna-stream-ui Cargo.toml
git commit -m "feat: replace slint ui with gpui host and child process"
```

---

### Task 5: HomeView

Porta `ui/home_tab.slint` (referência de comportamento; ler o arquivo antes de apagar nada — ele sai só na Task 8).

**Files:**
- Create: `crates/luna-stream-ui/src/home.rs`
- Modify: `crates/luna-stream-ui/src/app.rs` (placeholder da aba Home → `home::render_home(...)`)
- Test: `crates/luna-stream-ui/tests/home_view.rs`

**Interfaces:**
- Consumes: `UiSnapshot` (replay_active, recording, record_paused, record_status_label, replay_buffer_label, encoder_label, recent_items, can_save_clip, saving_clip, last_saved_label, error_banner...), `UiCommand` (ToggleReplay, ToggleRecord, TogglePauseRecord, SaveClip, OpenCapturesDir, OpenMedia), builders de `theme` (Task 3).
- Produces: `home::render_home(view: &RootView, cx: &mut Context<RootView>) -> AnyElement` — funções de render por aba são o padrão fixo para as Tasks 6–7 (`render_gallery`, `render_settings`); struct `Render` com entidade só quando houver estado interno real (widgets da Task 7).

- [ ] **Step 1: Testes falhos** (`tests/home_view.rs`, padrão `#[gpui::test]` headless)

1. `toggle_replay_sends_command`: com `cmd_tx` capturado em receiver, clicar no botão de replay → `UiCommand::ToggleReplay` chega.
2. `record_card_reflects_snapshot`: snapshot com `recording: true, record_paused: true` → labels/estado do card de gravação batem (assert via `read_with`/árvore renderizada).
3. `save_clip_hidden_when_not_allowed`: `can_save_clip: false` → ação de salvar indisponível.
4. Portar do `ui_headless.rs` removido na Task 4 — achar o commit com `git log --diff-filter=D --oneline -- crates/luna-stream-ui/tests/ui_headless.rs` e ler o conteúdo com `git show <commit>^:caminho` — os asserts de lógica da home que não dependem de Slint.

- [ ] **Step 2: Rodar e ver falhar** — `cargo test -p luna-stream-ui --test home_view` → FAIL.
- [ ] **Step 3: Implementar `home.rs`** — LunaCard ×2 (Replay Buffer, Gravação) + ações + rodapé encoder + lista de itens recentes, espelhando `home_tab.slint`.
- [ ] **Step 4: Testes passam** + `cargo check --workspace`.
- [ ] **Step 5: Commit** — `git commit -m "feat: port home tab to gpui"`.

---

### Task 6: GalleryView + CalendarPopup

Porta `ui/gallery_tab.slint` e o popup de calendário (inclusive o `CalendarPopupTestWindow` de teste vira `#[gpui::test]`).

**Files:**
- Create: `crates/luna-stream-ui/src/gallery_view.rs` (inclui calendário e menu de filtros)
- Modify: `crates/luna-stream-ui/src/app.rs` (aba Galeria + overlays `calendar_open`)
- Rewrite: `crates/luna-stream-ui/tests/calendar_popup.rs` (hoje deletado na Task 4 — recriar do zero em gpui)
- Test: `crates/luna-stream-ui/tests/gallery_view.rs`

**Interfaces:**
- Consumes: `UiSnapshot` (gallery_items, recent_items, facets, filter_date, filter_end_date, sort_field, sort_order, confirming_delete_path, undo_banner_visible), `GalleryFilter`/`GallerySortField`/`MediaKind`/`SortOrder` (gallery.rs — intacto), `UiCommand` (UpdateGalleryFilter, UpdateGallerySort, RequestDeleteMedia, CancelDeleteMedia, ConfirmDeleteMedia, OpenMedia, UndoDeleteClip, RefreshGallery), builders de `theme`.
- Produces: `gallery_view::render_gallery(view: &RootView, cx: &mut Context<RootView>) -> AnyElement` (padrão da Task 5); overlays de calendário/filtro dirigidos por `RootView::calendar_open` e estado local de menu.

Thumbnails: carregar imagem por item visível via o suporte a imagem do gpui 0.3 (`AssetSource` ou API de `Image` — o que compilar; verificar na implementação). Se der atrito grande, fallback: placeholder cinza com extensão do arquivo + comentário `shortcut: thumbnails sem preview, trocar quando a API de imagem do gpui estabilizar`.

- [ ] **Step 1: Testes falhos**
  - `gallery_view.rs`: 1. filtro de tipo envia `UpdateGalleryFilter` com `kind` certo; 2. ordenação envia `UpdateGallerySort`; 3. estado vazio com filtro ativo renderiza a mensagem vazia; 4. confirmação de exclusão: `RequestDeleteMedia` → item pendente visível → `ConfirmDeleteMedia`/`CancelDeleteMedia` conforme clique; 5. banner "Desfazer" visível só com `undo_banner_visible`.
  - `calendar_popup.rs` (port): seleção única por data envia filtro com `date`/`end_date`; "Limpar" reseta; navegação mês anterior/próximo atualiza o mês exibido.
- [ ] **Step 2: Rodar e ver falhar** → FAIL.
- [ ] **Step 3: Implementar** — barra de filtros (chips tipo/formato + menu de data com calendário), lista de clipes, empty state, banner desfazer, confirmação de delete; calendário com seleção única (comportamento do `CalendarPopup` atual).
- [ ] **Step 4: Testes passam** + `cargo check --workspace`.
- [ ] **Step 5: Commit** — `git commit -m "feat: port gallery tab and calendar popup to gpui"`.

---

### Task 7: Settings + Popout + widgets com estado + captura de hotkey

Porta os 4 painéis + popout + componentes com estado (`ui/Settings*.slint`, switch/FlatSelect/NumericStepper/captura de `theme.slint`).

**Files:**
- Create: `crates/luna-stream-ui/src/settings.rs`
- Create: `crates/luna-stream-ui/src/widgets.rs` (switch, FlatSelect, NumericStepper, HotkeyCapture)
- Modify: `crates/luna-stream-ui/src/app.rs` (aba Ajustes + `popout_open`)
- Test: `crates/luna-stream-ui/tests/settings_view.rs`

**Interfaces:**
- Consumes: `UiSnapshot` (hotkeys, audio_inputs/outputs, caps, prefs: UiPreferences), `UiCommand` (UpdatePreferences, CaptureHotkey, ResetDefaultHotkeys, RefreshAudioDevices, OpenSlintWebsite→**remover**/OpenGithubWebsite manter), `keybind::parse_key_event`, `keybind::KeyCaptureOutcome`, `keybind::default_hotkey_for_id`, `keybind::format_hotkey_label` (keybind.rs — intacto), widgets da Task anterior só por reuso interno.
- Produces: `settings::render_settings(view: &RootView, cx: &mut Context<RootView>) -> AnyElement` (padrão das Tasks 5–6); `widgets::` com `pub struct`s `Render` (Switch, Select, Stepper, HotkeyCapture) reutilizáveis.

Captura de hotkey: `HotkeyCapture` dedicado que, com `capturing_bind_id` não-vazio, escuta teclado da janela e chama `keybind::parse_key_event`; `Captured` → `UiCommand::CaptureHotkey` + limpa; `ResetDefault` → usa `default_hotkey_for_id`; `Cancelled`/Escape → limpa; `IgnoredModifierOnly` → ignora.

Preferências: toda mudança em um controle monta `UiPreferences` completo a partir de `snapshot.prefs` e emite `UiCommand::UpdatePreferences` — a ligação com o overlay já existe no host (Task 4: `HostUi` recebe `UpdatePreferences` do filho e envia `SetEnabled`/`SetAppearance`); a UI não toca em overlay diretamente.

- [ ] **Step 1: Testes falhos** (`tests/settings_view.rs`)
  1. toggle de switch emite `UpdatePreferences` com o valor trocado; 2. seleção de dispositivo de áudio emite preferência com o device escolhido; 3. captura: tecla capturada emite `CaptureHotkey{bind_id, trigger}` e limpa `capturing_bind_id`; 4. Escape limpa a captura; 5. modificador sozinho não emite nada; 6. popout abre/fecha com `popout_open` e mostra os 4 painéis; 7. "resetar atalhos" emite `ResetDefaultHotkeys`.
- [ ] **Step 2: Rodar e ver falhar** → FAIL.
- [ ] **Step 3: Implementar** — seções roláveis (Buffer, Vídeo, Áudio, Atalhos, Sistema & Sobre) + popout overlay + widgets. Link "site do Slint" vira link do projeto (gpui.rs) ou sai — remover a atribuição Slint.
- [ ] **Step 4: Testes passam** + `cargo check --workspace` + verificação manual das 4 seções na janela real.
- [ ] **Step 5: Commit** — `git commit -m "feat: port settings panels and stateful widgets to gpui"`.

---

### Task 8: Remoção completa do Slint

Com as 3 abas portadas, matar o toolkit velho.

**Files:**
- Delete: `crates/luna-stream-ui/ui/` (inteiro), `crates/luna-stream-ui/build.rs`
- Modify: `Cargo.toml` (workspace: remover `slint`, `slint-build`, `i-slint-backend-testing`), `crates/luna-stream-ui/Cargo.toml` (idem + `[build-dependencies]` sai)
- Test: `crates/luna-stream-ui/tests/keybind.rs` (se usar tipos slint, adaptar para tipos std — `parse_key_event` não muda)

- [ ] **Step 1: Apagar e limpar deps**
- [ ] **Step 2: Verificar** — `cargo check --workspace` e `cargo test -p luna-stream-ui --test keybind` → PASS; `grep -rn "slint" crates/ Cargo.toml` → sem referências (exceto histórico em docs).
- [ ] **Step 3: Commit** — `git commit -m "chore: remove slint dependency and ui sources"`.

---

### Task 9: Docs, ADR e fechamento

- [ ] **Step 1: ADR-0005** — criar `docs/adr/0005-toolkit-ui-gpui-ksni.md`: contexto (tabela da Fase 0 + gate da Task 1), decisão (gpui 0.3 pinado, wayland/x11, respawn in-process, tray ksni intacto), alternativas rejeitadas com números (respawn in-process — gate mediu ~69 MB retidos pelo allocator; QuitMode::Explicit retém GPU — medido na Fase 0; manter Slint — licença já não era argumento), consequências (80 MB + GPU com janela aberta, latência de show, risco pré-1.0 → versão pinada, MSRV). Seguir o formato dos ADRs existentes em `docs/adr/`.
- [ ] **Step 2: ADR-0003** — status para *superseded by ADR-0005*; conteúdo preservado.
- [ ] **Step 3: Roadmap antigo** — em `docs/plans/2026-12-06-novo-roadmap-luna-stream.md`, atualizar as linhas de decisão de UI ("janela principal continua em Slint" / "GPUI só como spike de HUD") apontando para o ADR-0005.
- [ ] **Step 4: ROADMAP.md + README.md** — M7 "UI Slint" → "UI GPUI"; README: remover menções a Slint na descrição da UI e atualizar dependências de build se listadas; atualizar `docs/plans/README.md` (status deste plano → concluído).
- [ ] **Step 5: Guia manual** — `docs/testing/gpui-ui-manual.md`: mostrar/esconder/sair (tray + hotkey + fechar janela), comportamento sem tray, `--minimized`, latência de show, RAM do processo ocioso (alvo < 30 MB), latência de respawn.
- [ ] **Step 6: Verificar links** — `python3 scripts/check_doc_links.py` → PASS.
- [ ] **Step 7: Commit** — `git commit -m "docs: record gpui adoption in adr, roadmap and testing guide"`.

---

## Critério de pronto (branch `gpui-ui`)

- `cargo check --workspace` limpo; testes escopados do crate passando; CI (com as libs novas) verde.
- Zero referências a slint no código e nas deps.
- Paridade funcional: 3 abas, calendário, popout de ajustes, banner de erro, captura de hotkey (sem toasts — design v1 fixa canal único de feedback).
- Modo dorme medido no binário real: filho UI morto, host < 30 MB de RSS, 0 fds dri no host, show (cold spawn do filho) ≤ 3 s (registrar no guia manual).
