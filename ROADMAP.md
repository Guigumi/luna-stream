# Luna Stream — Roadmap

> Motor nativo de captura (gravar e clipar) para a Luna. Linux primeiro; Windows só depois do Gate Linux.
> Inspiração conceitual: gpu-screen-recorder (sem copiar código).
> Detalhamento do ciclo atual: [plano ativo](docs/plans/2026-12-06-novo-roadmap-luna-stream.md).

## Visão final

Um app de bandeja que fica **quase parado** quando ocioso e só gasta recursos ao gravar, salvar clipes ou quando o usuário interage com a interface.

| Estado | Meta de recursos |
|---|---|
| Ocioso na bandeja | < 30 MB RAM, ~0% CPU, 0% GPU |
| Replay buffer ligado | encode na GPU, < 3% CPU, RAM = tamanho do buffer |
| Gravando + buffer | **um único encode** compartilhado |
| Janela/HUD após interação do usuário | CPU/GPU leve e temporária, sem custo quando ocioso |

## Princípios

1. **Um encode, vários destinos**: captura → encode GPU → `tee` → replay buffer / arquivo.
2. **Zero-copy** sempre que possível (DMA-BUF do PipeWire → VAAPI/NVENC).
3. **Áudio em mix único**: jogo, voz e mic são capturados e gravados juntos; as trilhas separadas (separação de voz do Discord) foram removidas por simplificação.
4. **Motor sem UI**: o motor (`luna-streamd`) expõe uma API local; a UI é cliente dele.
5. **Sem interação, sem gasto**: CPU/GPU só sob ação do usuário; nada de loop ocioso.

## Arquitetura alvo

```mermaid
flowchart LR
  subgraph Motor["luna-streamd (Rust + GStreamer)"]
    CAP["Captura vídeo: portal + PipeWire"] --> ENC["Encode GPU: VAAPI / NVENC"]
    AUD["Áudio PipeWire: jogo / voz / mic"] --> AENC["Opus / AAC"]
    ENC --> TEE{{tee}}
    AENC --> TEE
    TEE --> RB["Replay buffer RAM: jogo + voz + mic"]
    TEE --> REC["Gravação MKV: jogo + voz + mic"]
  end
  UI["UI bandeja nativa (GPUI + ksni)"] <-->|"socket local JSON-RPC"| Motor
  OVL["HUD in-game (processo separado, layer-shell)"] <-->|"evento via ui.sock"| Motor
```

## Marcos entregues

- **M0 — Fundação do repositório** (v0.0.1): workspace Rust (`luna-streamd`, `luna-stream-proto`, `luna-streamctl`), CI e release versionada. [Plano arquivado](docs/archive/plans/2026-11-05-m0-m1-fundacao-captura.md).
- **M1 — Captura de vídeo Linux** (v0.1.0): XDG ScreenCast com restore token, PipeWire e detecção de encoder. [Gate M1](docs/testing/m1-manual.md).
- **M2 — Áudio Linux** (v0.2.0): jogo, voz e mic em trilhas separadas e sincronizadas. [Gate M2](docs/testing/m2-manual.md) · [plano arquivado](docs/archive/plans/2026-11-06-m2-audio-linux.md).
- **M3 — Gravação longa anti-crash** (v0.3.0): MP4 fragmentado/MKV clusterizado, layout OBS, presets e naming automático. [Gate M3](docs/testing/m3-manual.md) · [spec](docs/archive/specs/2026-11-06-m3-recording-design.md) · [plano](docs/archive/plans/2026-11-06-m3-recording-plan.md).
- **M4 — Replay buffer / clipes** (v0.4.0): buffer circular em RAM de pacotes já codificados, clipe em < 1 s e sessão compartilhada. [Gate M4](docs/testing/m4-manual.md) · [spec](docs/archive/specs/2026-11-06-m4-replay-buffer-design.md) · [plano](docs/archive/plans/2026-11-06-m4-replay-buffer-plan.md).
- **M5 — UI nativa** (v0.6.0): app Slint + ksni com Home, Galeria e Ajustes, responsividade, calendário e toast interno. Toolkit substituído por GPUI na v0.7.0 (ADR-0005). [Guia manual](docs/testing/slint-ui-manual.md) · [spec](docs/archive/specs/2026-11-08-slint-ui-v2-design.md) · [plano](docs/archive/plans/2026-11-08-slint-ui-v2-plan.md).
- **UI em GPUI** (v0.7.0): host + filho UI (zero GPU dormindo), ícones Lucide embutidos, dropdown de Ajustes com abas. [Guia manual](docs/testing/gpui-ui-manual.md) · [ADR-0005](docs/adr/0005-toolkit-ui-gpui-ksni.md) · [spec](docs/specs/2026-12-17-gpui-ui-design.md).

## Marcos do ciclo atual

- **M6 — Consolidação Linux inicial**: corrigir bugs dos fluxos centrais (gravação, replay, clipe, áudio, hotkeys, UI, encerramento) e validar soak/recuperação.
- **M7 — Windows: paridade do núcleo**: IPC, WGC/DXGI, WASAPI process loopback, gravação, replay, hotkeys, tray, UI GPUI, NVENC/AMF/QSV e instalador básico.
- **M8 — Áudio recriado + overlay real**: fontes de áudio combináveis (desktop, app em foco, jogo, mic, apps específicos), ganho por app/fonte/perfil, PipeWire sem comandos externos no loop e HUD externa in-game funcionando.
- **M9 — Captura avançada + câmera virtual/VTuber**: escolher monitor/janela, controlar cursor, câmera virtual de entrada e saída, avatar VTuber na captura.
- **M10 — Galeria, player e corte simples**: player embutido, corte início/fim, renomear/organizar e pastas personalizadas.
- **M11 — HDR/10-bit e AV1**: 10-bit/HDR quando suportado e AV1 como padrão com fallback H.264.
- **M12 — Gate Linux final**: matriz completa de ambientes/GPUs, soak de 8h, Flatpak/AppImage/`.deb`, auto-update e benchmarks publicados.

Detalhamento, critérios e decisões em aberto: [plano ativo](docs/plans/2026-12-06-novo-roadmap-luna-stream.md).

## Fora de escopo permanente

- GO LIVE do Discord, LiveKit, RTMP, Twitch, YouTube e qualquer retorno de transmissão.
- Viewer remoto, upload de clipes para site e integração de live.
- Electron legado e paridade com o antigo Luna Share.

## Decisões em aberto (ADRs)

| ID | Decisão | Quando |
|---|---|---|
| ADR-1 | Licença do repo — MIT (aceita) | M0 |
| ADR-3 | Toolkit da UI nativa — Slint Royalty-Free 2.0 + ksni (superseded by ADR-0005) | M5 |
| ADR-4 | Contrato IPC (JSON-RPC sobre unix socket) (aceita) | M0 |
| ADR-5 | Toolkit da UI nativa — GPUI + ksni, host + filho UI (aceita) | v0.7.0 |

Novas decisões de UI/overlay, áudio e recursos entram no [plano ativo](docs/plans/2026-12-06-novo-roadmap-luna-stream.md).
