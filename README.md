# Luna Stream

Motor nativo e leve para **gravar e clipar** a tela, feito para a [Luna](https://lunagg.com.br).

> **Status:** M0 a M5 concluídos, e **App Desktop Nativo em GPUI (`luna-stream`) entregue** — < 30 MB RAM ocioso, 0 MB VRAM escondida (o processo da UI é encerrado ao esconder a janela). UI migrada de Slint para GPUI em 2026-12. Veja o [ROADMAP](ROADMAP.md), o [ADR-0005](docs/adr/0005-toolkit-ui-gpui-ksni.md) e o [Guia Manual da UI](docs/testing/gpui-ui-manual.md).

## Como Testar

Instale os pré-requisitos listados em [docs/dev-setup.md](docs/dev-setup.md), depois:

### 1. Aplicativo Desktop Nativo (GPUI + System Tray)

```bash
# A HUD e o filho da UI são binários separados; compile-os antes de rodar o app
cargo build -p luna-stream-overlay -p luna-stream-ui

# Compilar e iniciar o app nativo (sobe o daemon automaticamente se necessário)
cargo run --bin luna-stream

# Ou iniciar minimizado direto na bandeja do sistema
cargo run --bin luna-stream -- --minimized
```

- **Home:** Controle visual do Replay Instantâneo (`Alt+F5` padrão) e Gravação Manual (`Alt+F6` padrão) e carrossel das últimas 6 capturas; o status do motor fica em Ajustes → Geral.
- **Galeria:** Visão unificada de clipes e gravações completas com miniaturas geradas sob demanda, filtros (Tipo, Formato e período), ordenação e confirmação dupla na exclusão.
- **Ajustes:** Dropdown com abas (Geral, Vídeo, Áudio, Atalhos) — bitrate em Kbps, taxas de quadros de 15 a 240 fps, resoluções predefinidas, rebinds globais via XDG Portal e alternador de perfil de áudio (`Somente jogo` isolado via PipeWire ou `Áudio do sistema`).
- **Bandeja:** O ícone reflete o status em tempo real (cinza ocioso, esmeralda replay, carmesim gravação); fechar no `X` esconde a janela e recolhe para a bandeja.
- **Zero VRAM escondida:** com a janela fechada, o processo da UI é encerrado — 0 contexto GPU e ~15 MB de RAM só no host (tray + supervisor).

### 2. Controle via Linha de Comando (CLI)

```bash
# 1. Compilar todo o workspace
cargo build --workspace

# 2. Iniciar o daemon em segundo plano
cargo run -p luna-streamd &

# 3. Testar a conexão IPC
cargo run -p luna-streamctl -- ping

# 4. Listar encoders detectados na GPU
cargo run -p luna-streamctl -- encoders

# --- Replay Buffer & Clipes (Marco M4) ---
# Iniciar o buffer circular de replay na RAM (ex: 30s, máx 512MB RAM, com atalho global ALT+F5)
cargo run -p luna-streamctl -- replay start --duration 30 --max-ram 512

# Consultar o status e uso de memória em tempo real
cargo run -p luna-streamctl -- replay status

# Salvar clipe manualmente (ou pressione o atalho global ALT+F5 em qualquer jogo/janela)
cargo run -p luna-streamctl -- replay save

# Parar o buffer de replay
cargo run -p luna-streamctl -- replay stop

# --- Gravação Contínua Anti-Crash (Marco M3) ---
# Iniciar gravação anti-crash contínua (compartilha encode se o replay já estiver ativo!)
cargo run -p luna-streamctl -- record start --format mp4 --quality high

# Consultar status em tempo real (tempo, MB gravados e encoder ativo)
cargo run -p luna-streamctl -- record status

# Finalizar a gravação
cargo run -p luna-streamctl -- record stop

# Flags de gravação disponíveis (start):
# --format <mp4|mkv>                      (padrão: mp4 fragmentado anti-crash)
# --quality <ultra|high|medium|low>       (padrão: high via CQP por hardware)
# --bitrate-kbps <N>                      (bitrate de vídeo explícito)
# --width <W> --height <H>                (redimensionamento via GPU)
# --fps <N>                               (taxa de quadros, padrão: 60)
# --dir <DIR>                             (pasta de saída, padrão: $XDG_VIDEOS_DIR/Luna)
# --game-name <NOME>                      (força nome do jogo no arquivo)
# --no-separate-tracks                    (grava somente a Faixa 1 Mix)
# --audio-mode <isolated|desktop-loopback> (padrão: isolated)
# --mic-device <NOME>                     (seleciona microfone específico)
# --no-audio                              (desativa todo o áudio)
# --no-voice                              (desativa áudio de voz)
# --no-mic                                (desativa microfone)
```

## A ideia

O Luna Stream é um motor nativo (Rust + GStreamer) de gravação de tela que:

- **Grava** sessões inteiras em arquivo com trilhas de áudio separadas.
- **Faz clipes** com um replay buffer na RAM: aperte uma tecla e os últimos N segundos viram um arquivo, **com o áudio do jogo, da voz (chamadas) e do microfone**.
- Fica **quase parado quando ocioso** e só gasta recursos ao gravar ou salvar clipes.

Ideia central: **uma captura e um encode na GPU, vários destinos**.

```mermaid
flowchart LR
  CAP["Tela (PipeWire)"] --> ENC["Encode GPU"]
  AUD["Áudio: jogo / voz / mic"] --> TEE{{tee}}
  ENC --> TEE
  TEE --> RB["Replay buffer (jogo + voz + mic)"]
  TEE --> REC["Gravação (jogo + voz + mic)"]
```

## Plataformas

1. **Linux** primeiro (Wayland e X11; AMD, Intel e NVIDIA).
2. **Windows** só depois que o Linux passar pelo [Gate Linux](ROADMAP.md#marcos-do-ciclo-atual).

## Inspiração

O desenho conceitual se inspira no [gpu-screen-recorder](https://git.dec05eba.com/gpu-screen-recorder/about/) de dec05eba (encode na GPU, replay buffer, captura de áudio por aplicativo). **Nenhum código dele é copiado**; este projeto é uma implementação independente.

## Desenvolvimento

- Testes rodam **por crate** (`cargo test -p <crate>`); a suíte inteira (`cargo test --workspace`) trava máquinas modestas.

## Documentação

- [ROADMAP.md](ROADMAP.md): visão, arquitetura alvo e marcos.
- [docs/adr/](docs/adr/): registros de decisões técnicas.

## Licença

[MIT](LICENSE)

