# ADR-0005: Toolkit da UI Nativa — GPUI + ksni

- **Status:** aceita — *supersedes* [ADR-0003](0003-toolkit-ui-nativa-slint.md)
- **Data:** 2026-12-17

## Contexto

Reavaliação do [ADR-0003](0003-toolkit-ui-nativa-slint.md) em 2026-12-17:

- O argumento de licença caiu: o GPUI virou projeto independente em 2026-12-09 sob **Apache 2.0** (crates `gpui` + `gpui_platform` no crates.io), e o repositório não vai mais abrigar produtos fechados do ecossistema Luna.
- As metas de recursos ociosos permanecem: **< 30 MB RAM, ~0% CPU e 0 MB de VRAM escondida** na bandeja.
- Decisão do usuário: decidir com dados (spike da Fase 0) e, aprovado o go, seguir com GPUI aceitando o trade-off de footprint com a janela aberta.

### Dados da Fase 0 (spike descartável, gpui 0.3.0)

Máquina: Intel UHD 620 (iGPU), KDE Wayland, build release; footprint amostrado via `/proc`:

| Estado | RAM | CPU | fds `/dev/dri` |
|---|---|---|---|
| App vivo, zero janelas | 16,5 MB | 0,00% | 0 |
| Janela aberta 480×580, ociosa | 80,5 MB | 0,00% | 6 |
| `QuitMode::Explicit` + janela removida | app sobrevive, **mas GPU retida** (6 fds) | — | 6 |

### Gate de validação (Task 1): NO-GO para respawn in-process

Com `application().run()` release e janelas reais (2 runs): depois de fechar a última janela, o processo retém **~69 MB de RSS** estáveis — a GPU é liberada de verdade (fds `/dev/dri` 6→0), mas o heap do allocator fica retido. O re-show in-process é rápido (544–668 ms), porém o resíduo GPUI sozinho — sem tray/supervisor — já estoura a meta de < 30 MB do processo ocioso.

## Decisão

1. **Toolkit: `gpui` 0.3 pinado + `gpui_platform`** com features `wayland` + `x11` (paridade com os backends que o Slint tinha). Versão pinada por ser pré-1.0; bump só com release notes revisadas. Removidos do workspace: `slint`, `slint-build` e `i-slint-backend-testing`.

2. **Bandeja do sistema: `ksni` intacto** (mesma decisão do [ADR-0003](0003-toolkit-ui-nativa-slint.md), sem mudança).

3. **Arquitetura host + filho UI** (padrão que o repo já usa no `luna-stream-overlay`):
   - **Host** (binário `luna-stream`): tray (ksni), supervisor, single-instance, daemon client e overlay controller no tokio. **Não roda GPUI.**
   - **Filho UI** (binário `luna-stream-ui`, mesmo crate): roda o app GPUI; é spawnado pelo host quando a janela precisa aparecer.
   - **IPC NDJSON em stdin/stdout** entre host e filho transporta `UiSnapshot`/`UiCommand` — contratos inalterados, apenas +derives `Serialize`/`Deserialize` e a variante aditiva `UiCommand::UiError`.
   - **Mostrar** (tray, hotkey, segunda instância): host spawn o filho e manda `show`. **Esconder/fechar a janela: o filho morre** → GPU e RAM devolvidas 100%. **Modo dorme = host só** (medido na Task 4: host com **14,6–14,8 MB de RSS, 0 fds `/dev/dri`, 0% CPU**).
   - **Sair**: tray/`quit` → host mata o filho e encerra. Sem tray disponível, fechar a janela também encerra o processo (semântica preservada).

## Alternativas Rejeitadas

- **Respawn in-process** (chamar `application().run()` de novo no mesmo processo): o gate mediu **~69 MB retidos pelo allocator** após a primeira janela — fere a meta de < 30 MB do processo ocioso.
- **`QuitMode::Explicit`** (app sobrevive à última janela): medido na Fase 0 — **retém o contexto GPU** (6 fds `/dev/dri`), violando a meta de 0 MB de VRAM escondida.
- **Processo UI separado com keep-alive** (filho vivo o tempo todo): nega o próprio objetivo — o filho **morre ao esconder**, que é o que devolve GPU/RAM.
- **Manter Slint:** o argumento de licença já não existia (GPUI é Apache 2.0 e o repo não abriga mais produtos fechados); os testes headless do gpui (`#[gpui::test]`, verificados sem display) superam o `i-slint-backend-testing`.

## Consequências

- **~80 MB + contexto GPU com a janela aberta** — trade-off aceito pelo usuário; a meta "zero sem interação" vale para o estado escondido, atingida pela morte do filho.
- **Cold start no show** (~1 s): toda abertura de janela após o modo dorme paga o spawn do filho.
- **Risco pré-1.0:** GPUI pode ter breaking changes → versão pinada no workspace.
- **MSRV do workspace mantido:** gpui 0.3 compilou em 1.87/1.92 sem bump de `rust-version`.
- **Benefícios:** testes headless sem display (`#[gpui::test]`) e isolamento de crash — filho UI morto não derruba tray/supervisor.
