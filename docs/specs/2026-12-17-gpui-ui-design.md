# Design: Troca da UI nativa de Slint para GPUI

- **Status:** aceita — implementada
- **Data:** 2026-12-17
- **Relação:** formaliza no [ADR-0005](../adr/0005-toolkit-ui-gpui-ksni.md) a decisão que *supersedes* o [ADR-0003](../adr/0003-toolkit-ui-nativa-slint.md) (toolkit Slint). Este documento é a referência de design dentro do repo; o plano de trabalho está versionado em [docs/plans/2026-12-17-gpui-ui-swap.md](../plans/2026-12-17-gpui-ui-swap.md).

## 1. Contexto e motivação

Reavaliação do ADR-0003 em 2026-12-17:

- O argumento de licença caiu: o GPUI virou projeto independente em 2026-12-09 sob **Apache 2.0** (crate `gpui` + `gpui_platform` no crates.io), e o repositório não vai mais abrigar produtos fechados do ecossistema Luna.
- As metas de recursos ociosos permanecem (< 30 MB RAM, ~0% CPU, 0 MB VRAM escondida na bandeja).
- Decisão do usuário: **decidir com dados** (spike de fase 0) e, aprovado o go, **seguir com GPUI aceitando o trade-off** de footprint com a janela aberta.

### Dados da Fase 0 (spike descartável, gpui 0.3.0)

Máquina: Intel UHD 620 (iGPU), KDE Wayland, Rust 1.100.1, build release. Footprint amostrado via `/proc` a cada 1 s:

| Estado | RAM | CPU | Threads | fds `/dev/dri` |
|---|---|---|---|---|
| App vivo, zero janelas | 16,5 MB | 0,00% | 17 | 0 |
| Janela aberta 480×580, ociosa | 80,5 MB | 0,00% | 24 | 6 |
| Última janela fechada (modo default) | app auto-sai em ~56 ms, GPU liberada (6→0) | — | — | — |
| `QuitMode::Explicit` + janela removida | app sobrevive, **mas GPU retida** (6 fds) | — | — | — |

Mecânica de respawn validada: `application().run()` pode ser chamado duas vezes no mesmo processo; fechar a última janela no modo default retorna do `run()` e libera o contexto GPU; reabrir readquire (6 fds) e funciona.

Outros achados:

- Build frio: 790 s; binário: 38 MB.
- Testes headless funcionam **sem display**: `#[gpui::test]` + `TestAppContext`/`VisualTestContext` passaram sem `WAYLAND_DISPLAY`/`DISPLAY` (2/2, 0,01 s).
- Armadilhas de API (pre-1.0, drift vs. docs): o task de `open_window` **precisa ser awaitado** (senão a janela não abre); o contexto assíncrono é `AsyncApp`; `spawn` aceita async closure (`async move |cx: &mut AsyncApp| { ... }`); `QuitMode::Explicit` = "só sai via `App::quit`".

**Trade-off aceito:** ~80 MB + contexto GPU com a janela aberta (contra < 30 MB/0 GPU do Slint). A meta "zero sem interação" continua valendo para o estado escondido, atingida via respawn.

## 2. Decisões de arquitetura

### 2.1 Toolkit

- `gpui = "0.3"` + `gpui_platform = "0.3"` com features `wayland` + `x11` (paridade com os backends que o Slint tinha).
- Versão **pinada** (pre-1.0, breaking changes prováveis); acompanhar release notes em cada bump.
- Dev-dependency: feature `test-support` do `gpui` para testes.
- Removidos do workspace: `slint`, `slint-build`, `i-slint-backend-testing`; o hack `SLINT_BACKEND=winit-software` em `main.rs` sai junto.
- MSRV: o GPUI não garante MSRV (trackeia stable mais recente). Resolver o `rust-version` do workspace na implementação (máquina de dev em 1.100.1).

### 2.2 Ciclo de vida e modo dorme — dois processos (host + filho UI)

**Gate executado em 2026-12-17 (release, 2 runs, janelas reais): NO-GO para respawn in-process.** Depois de `application().run()` retornar (última janela fechada), o processo retém **~69 MB de RSS** estáveis (GPU é liberada de verdade: fds `/dev/dri` 6→0, threads 24→18, CPU 0%; o que retém é heap do allocator, ~9 MB devolvidos no teardown). O re-show in-process é rápido (544–668 ms), mas o resíduo GPUI sozinho — sem tray/supervisor — já estoura a meta de < 30 MB do processo ocioso. Fallback documentado abaixo, acionado conforme previsto.

**Arquitetura adotada — host + filho UI (padrão que o repo já usa no `luna-stream-overlay`):**

- **Host** (binário `luna-stream`, esqueleto atual intacto): tray (ksni), supervisor, single-instance, daemon client e overlay controller no tokio. Não roda GPUI.
- **Filho UI** (novo binário `luna-stream-ui`, mesmo crate): roda o app GPUI; é spawnado pelo host quando precisa aparecer. Fala com o host por **NDJSON em stdin/stdout** (host→filho: `show`, `hide`, `quit`, `snapshot`; filho→host: `UiCommand` + visibilidade).
- **Mostrar** (tray, hotkey, segunda instância via `UiIncomingEvent`): host spawn o filho (se não estiver vivo) e manda `show`. Latência de show = cold start do filho (~1–1,5 s esperado; medir no cutover).
- **Esconder** (fechar a janela ou `hide`): o filho encerra (quit default do GPUI na última janela) → GPU 100% liberada e RAM de volta à base do host. Estado dorme = host sem filho: **0 GPU, RAM de tray+supervisor** (alvo < 30 MB; medir no cutover).
- **Sair**: tray/`quit` → host mata o filho e encerra. Sem tray disponível, fechar a janela também encerra o host (semântica atual de `handle_window_close_request` preservada).
- **`--minimized` / `should_start_hidden`**: host inicia sem spawnar o filho.
- **Bônus:** isolamento de crash — filho UI morto não derruba tray/supervisor.
- **Rejeitado — respawn in-process**: gate mediu ~69 MB retidos após a primeira janela (allocator); fere a meta de dorme.
- **Rejeitado — `QuitMode::Explicit`**: mantém o app vivo após fechar a janela, mas **retém o contexto GPU** (medido na Fase 0).

### 2.3 Estrutura de views

Uma única janela real (`AppWindow`, 480×580); popups são overlays in-window dirigido por estado (como hoje no Slint):

```
RootView (Render)
├── TabBar (Home | Galeria) + engrenagem — enum de estado + estilo de aba ativa
├── Conteúdo (troca conforme a aba)
│   ├── HomeView — LunaCard ×2 (Replay, Gravação) + ações + chips de atalho;
│   │             recentes com fade à direita (status do motor fica em Ajustes → Geral)
│   ├── GalleryView — barra de filtros (chips tipo/formato + menu de data) +
│   │                lista de clipes + estado vazio; atualiza ao abrir a aba e
│   │                ao salvar clipe (sem botão "Atualizar")
│   └── (Ajustes não é mais aba — vive no dropdown)
├── SettingsPopout — dropdown absoluto ancorado na engrenagem, com abas
│                   internas (Geral, Vídeo, Áudio, Atalhos) e backdrop `occlude`
├── CalendarPopup — overlay absoluto (dentro dos filtros da galeria)
└── ErrorBanner — condicional
```

Paridade funcional com as telas atuais (spec de design v1 em `docs/archive/specs/2026-11-08-slint-ui-v2-design.md` como referência de comportamento): calendário com seleção de período, menu de filtros com "Limpar", exclusão com dupla confirmação, ajustes em popout. Sem toasts: o design v1 fixa "canal único de feedback, sem modal nem toast concorrente" (confirmação de save fica no subtexto do card). O "Desfazer" de exclusão do design v1 não foi portado — a exclusão já exige dupla confirmação e o arquivo sai do disco de vez.

> Revisão visual 2026-12-20/21: Ajustes saiu da tab bar (virou dropdown da engrenagem com abas internas), rodapé encoder saiu da home (status em Ajustes → Geral), galeria perdeu o botão "Atualizar" (auto-refresh), recentes ganharam largura responsiva + fade, janela abre centrada.

### 2.4 Componentes e tema

- Módulo `theme.rs` substitui `theme.slint`: paleta Luna Obsidian (accent `#99C2F9`, fundo `#141414`, neutros) + funções para os visuais **sem estado** (LunaCard, PillBadge, FlatButton, IconButton, chips, Icon) retornando `impl IntoElement`.
- Controles **com estado** (switch, FlatSelect, calendário, NumericStepper, captura de hotkey): structs `Render` pequenos com entity state, ou `use_state` nos casos simples. Captura de hotkey (escuta de teclado) vira um `Render` dedicado.
- Ícones: SVGs Lucide em `assets/lucide/`, embutidos por `src/icons.rs` (AssetSource em memória) com tint por substituição de `currentColor` — o resvg do gpui 0.3 não resolve `currentColor` (regra global do repo: Lucide, nunca ícone próprio).
- Acessibilidade via **AccessKit**: `role()` + `aria_label()` + `aria_selected()`/`aria_expanded()` nos controles (o ADR-0003 exigia acessibilidade; GPUI cobre nativamente).

### 2.5 Fluxo de estado (contrato inalterado)

- `UiSnapshot` (supervisor → UI) e `UiCommand` (UI → supervisor) permanecem os mesmos contratos; o transporte UI↔supervisor passa a ser o IPC NDJSON host↔filho (era canal in-process).
- Snapshots: o supervisor (tokio) atualiza um slot *latest-wins* no host; o host encaminha ao filho vivo (ou envia o último ao spawnar); o filho aplica via `cx.update` — substitui o `slint::invoke_from_event_loop` + `apply_snapshot_to_window` atuais.
- Eventos da UI: mesmos `UiCommand` de hoje (toggle replay/record, salvar clipe, filtros, preferências, hotkeys), serializados no IPC.
- **Exceção mínima aos intactos:** `supervisor.rs`/`gallery.rs` recebem apenas derives `Serialize`/`Deserialize` additionais em `UiSnapshot`/`UiCommand` e tipos de payload (nenhuma mudança de comportamento/contrato) — o IPC exige serialização.
- **Intactos:** `config.rs`, `tray.rs` (ksni/D-Bus), `single_instance.rs`, `keybind.rs`, `overlay.rs` e o binário `luna-stream-overlay` (render software próprio, fora desta troca); `supervisor.rs` quanto a comportamento.
- Thumbnails da galeria: `slint::Image::load_from_path` vira o suporte a imagem do GPUI (asset source/image cache); carregar sob demanda por item visível.

### 2.6 Estrutura de arquivos do crate

- `crates/luna-stream-ui/ui/*.slint` + `build.rs`: removidos.
- Novos em `crates/luna-stream-ui/src/`: `app.rs` (RootView + abas + overlays), `home.rs`, `gallery_view.rs`, `settings.rs`, `theme.rs`, `widgets.rs` (componentes com estado), `icons.rs` (AssetSource dos SVGs Lucide), `ui_ipc.rs` (tipos de mensagem NDJSON + manager no host + loop stdio no filho). `lib.rs` perde `slint::include_modules!()` e a cola Slint; mantém os módulos de lógica.
- `main.rs` (host): mesmo esqueleto (clap, tokio, single-instance, supervisor, tray) com o manager do processo UI no lugar da inicialização Slint.
- `ui.rs` (novo binário `luna-stream-ui`, registrado no `Cargo.toml` do crate): loop stdio + app GPUI.

## 3. Testes

- **Sobrevivem intactos** (lógica toolkit-free): `tests/supervisor_ipc.rs`, `tests/tray.rs`, `tests/single_instance.rs`, `tests/keybind.rs`, `tests/gallery.rs`.
- **Portados para `#[gpui::test]`**: `tests/ui_headless.rs` (967 linhas, removido no cutover) e `tests/calendar_popup.rs` (245 linhas):
  - estado/lógica de views → `TestAppContext`;
  - comportamento de janela (trocar de aba, menu de filtros, calendário, callbacks) → `VisualTestContext` + `simulate_click`/`simulate_keystrokes`;
  - tudo headless (verificado sem display na Fase 0).
- **Removidos:** teste de conformidade da atribuição "Interface construída com Slint" (Apache 2.0 não exige atribuição) e `CalendarPopupTestWindow` (janela só de teste).
- **Novo, não unit-testável (nível de processo):** ciclo de vida dormir/acordar → guia manual `docs/testing/gpui-ui-manual.md`: mostrar/esconder/sair, hotkeys com a janela fechada, tray, latência de show, RAM do processo ocioso.
- Regra do repo: `cargo test` completo trava a máquina low-end — validação local com `cargo check`/`cargo build` e testes escopados (`cargo test -p luna-stream-ui --test <alvo> <filtro>`).

## 4. CI

`ci.yml` (ubuntu-24.04): adicionar ao apt `libxcb1-dev`, `libxkbcommon-x11-dev`, `libvulkan1` (wayland/xkbcommon/fontconfig já presentes). Os testes continuam headless — sem GPU no runner. `cargo audit`, `clippy -D warnings`, `fmt --check` e `test --workspace` inalterados.

## 5. Docs e roadmap

- **ADR-0005** (novo): "Toolkit da UI nativa — GPUI + ksni"; *supersedes* ADR-0003. Contexto com a tabela da Fase 0 e o gate (§2.2), decisão (host + filho UI), alternativas rejeitadas com números (respawn in-process: 69 MB retidos; Explicit: retém GPU; manter Slint: licença já não era argumento) e consequências.
- **ADR-0003:** status → *superseded by ADR-0005*; conteúdo preservado como histórico.
- **`docs/plans/2026-12-06-novo-roadmap-luna-stream.md`:** atualizar as linhas de decisão de UI ("janela principal continua em Slint"; "GPUI só como spike de HUD") para apontar ao ADR-0005 — evitar orientação velha para agentes futuros.
- **ROADMAP.md:** M7 "UI Slint" → "UI GPUI"; M5 permanece como histórico (entregue em Slint).
- **README.md** e **`docs/testing/`:** atualizados no cutover (fim da migração), não antes.

## 6. Riscos e mitigações

| Risco | Mitigação |
|---|---|
| GPUI pre-1.0 com breaking changes | Versão pinada; bump só com release notes revisadas |
| RAM do gap pós-janela acima de 30 MB (retenção do allocator) | **Realizado**: gate NO-GO (69 MB retidos in-process); fallback adotado — host + filho UI, morte do filho devolve 100% da RAM |
| Latência de show (cold start do filho UI) | Medir no cutover; documentar no guia manual; se incomodar, discutir pre-warm conscientemente (contra a meta de recursos) |
| Drift de API vs. docs | Armadilhas já mapeadas na Fase 0 (2.1); compilar cedo e pequeno |
| CI sem GPU | Testes headless verificados; `libvulkan1` no runner |
| MSRV do workspace vs. GPUI | Resolver `rust-version` na primeira task de implementação |

## 7. Fora de escopo

- `luna-stream-overlay` (HUD externa, layer-shell, render software) — intocado; o spike de HUD em GPUI do M8 continua decisão separada.
- Port para Windows (M7) — o GPUI suporta Windows nativamente, mas o port é trabalho do M7, não desta troca.
- `luna-streamd`, `luna-streamctl`, `luna-stream-proto` — sem mudança.