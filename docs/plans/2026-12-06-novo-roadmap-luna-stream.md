# Novo roadmap Luna Stream — gravação e clipes locais

> Plano ativo do ciclo atual. O [ROADMAP](../../ROADMAP.md) resume os marcos; este documento guarda o detalhamento. Os documentos antigos ficam em [`docs/archive/`](../archive/README.md).

**Objetivo:** definir o próximo ciclo do Luna Stream como app local de gravação e clipes, sem GO LIVE/transmissão, com Linux consolidado, paridade do núcleo no Windows e novas funcionalidades depois.

**Escopo permanente fora do plano:** GO LIVE do Discord, LiveKit, RTMP/Twitch/YouTube, viewer remoto, upload de clipes para site, integração de transmissão e retorno de live. A voz do Discord continua apenas como fonte de áudio local.

## Estado atual

- M0–M5 efetivamente entregues: fundação/IPC, captura Linux, áudio jogo/voz/mic, gravação anti-crash, replay/clipes e UI Slint base.
- Documentos antigos foram movidos para `docs/archive/`; não reescrever esse histórico.
- Pendências reais confirmadas: Gate Linux, Windows funcional, overlay externa sobre jogos, melhorias de áudio/captura/galeria/codec.
- Código atual não tem publicador de transmissão; `call` foi renomeado para `voice`.
- Áudio ainda usa `pactl`, `pw-dump` e `pw-link` com varredura a cada 2s.
- Overlay externa Wayland Layer-Shell implementada em binário one-shot (`luna-stream-overlay`), validada em KDE Wayland; falta validação manual em outros compositores.
- Windows tem apenas scaffolding; IPC, captura, áudio, hotkeys, tray e UI não funcionam.

## Princípios mantidos

1. Um encode na GPU compartilhado entre replay e gravação quando possível.
2. Trilhas de áudio separadas por destino: jogo, voz, mic e mix.
3. Motor sem UI: `luna-streamd` expõe API local; a UI é cliente.
4. App de bandeja leve quando ocioso.
5. Zero-copy/DMA-BUF como meta, sem declarar isso como já provado em toda a matriz.

## Decisões de UI e uso de recursos

- ~~A janela principal continua em **Slint + ksni**; não trocar a UI inteira por GPUI/Tauri/GTK neste ciclo.~~ **Atualizado 2026-12-17:** decisão revertida — a janela principal migrou para **GPUI + ksni** (arquitetura host + filho UI); ver [ADR-0005](../adr/0005-toolkit-ui-gpui-ksni.md).
- Multi-stack é permitido se as metas forem atingidas: a **HUD/overlay in-game pode ser componente/processo separado**.
- Regra de recurso: **sem interação do usuário, gasto zero/near-zero** (bandeja ~0% CPU, 0 MB VRAM). CPU/GPU leve só quando o usuário interagir (abrir janela, clicar, usar hotkey); depois volta a dormir.
- A **overlay externa TEM que funcionar** e **não será uma janela Slint**: Slint/winit não expõe layer-shell. Stack definida: processo/binário separado `luna-stream-overlay` em Rust puro com `wayland-client`/`smithay-client-toolkit` para `zwlr_layer_shell_v1`, buffer `wl_shm` + render software ARGB (reaproveitando `render_overlay_frame` com `tiny-skia`/`ab_glyph`/`fontdb`), sem GPU. Ele conversa com a UI/daemon via `ui.sock` (`overlay:<json>`).
- Critérios: Wayland Layer-Shell (KDE/Hyprland/Sway) acima de jogos em tela cheia, click-through, sem roubar foco, disparada por hotkey/clique, some sozinha em poucos segundos e libera VRAM. Em X11/headless sem layer-shell, fallback honesto com notificação nativa/toast.
- Critérios de aceite do M8 para overlay: HUD aparece sobre jogo fullscreen após `Alt+F5`/`Alt+F6`, não consome recursos sem interação, não quebra foco/input e tem teste manual por compositor.
- ~~GPUI entra apenas como spike opcional de HUD on-demand; só é aceito se provar que dorme a 0 CPU/VRAM sem interação. Caso contrário, render software próprio.~~ **Atualizado 2026-12-17:** GPUI virou o toolkit da janela principal ([ADR-0005](../adr/0005-toolkit-ui-gpui-ksni.md)); o spike de HUD em GPUI do M8 continua decisão separada.

## Marcos

### M0–M5 — Entregues/histórico

Manter como referência concluída. Não reabrir. Ajustar apenas interpretações obsoletas quando necessário, sem faxina geral.

### M6 — Consolidação Linux inicial

**Meta:** deixar os fluxos centrais confiáveis antes de novas features e antes do Windows.

**Entra:**
- corrigir bugs de gravação, replay, clipe, áudio, hotkeys, UI, encerramento e reinício do daemon;
- soak e recuperação: longa sessão, suspensão, troca de monitor, pouco espaço em disco, crash do daemon;
- validar que hotkeys atuais (`ALT+F5` clipe, `ALT+F6` gravação) funcionam pelo daemon + UI;
- deixar claro nos docs ativos que a overlay externa ainda não funciona, se M8 ainda não tiver sido entregue.

**Sai:** matriz completa de ambientes, pacotes oficiais, auto-update e benchmarks extensos.

**Saída:** relatório de testes, lista de bugs bloqueantes corrigidos e regressões cobertas.

### M7 — Windows: paridade do núcleo

**Meta:** primeira versão utilizável do Windows com o mesmo núcleo do produto Linux.

**Entra:**
- IPC/daemon/CLI funcionando no Windows;
- captura por Windows Graphics Capture, com DXGI como fallback;
- WASAPI process loopback para isolar voz;
- gravação MP4/MKV com o mesmo contrato lógico;
- replay buffer e clipes;
- hotkeys, notificações, tray e UI GPUI;
- encoders NVENC/AMF/QSV;
- instalador básico e mesmo contrato de configuração quando aplicável.

**Sai:** novas features Linux de M8–M11 não precisam estar no primeiro Windows.

**Saída:** `luna-streamctl ping`, `record` e `replay` utilizáveis no Windows; UI abre e controla o daemon.

### M8 — Áudio recriado + overlay real

**Meta:** tornar o sistema de som planejado, nativo e previsível, e entregar HUD externa de verdade.

**Modelo de fontes de áudio aprovado:**
- fontes combináveis por checkboxes na UI, com presets para combinações comuns;
- **desktop (tudo)** = saída do desktop apenas; não inclui mic e é mutuamente exclusivo com captura separada de app/jogo/app específico;
- **app em foco** = janela ativa do compositor → PID → nó de áudio no PipeWire, com fallback manual/X11;
- **somente jogo** = app/janela em foco identificado como jogo; se o foco não for jogo, esse perfil não captura áudio de app;
- **mic** = dispositivo de entrada sempre como trilha separada, podendo combinar com desktop;
- **voz** continua classificada automaticamente, generalizando além de Discord;
- **adicionar/remover app específico** é exceção e vence todas as regras: removido não entra em nenhum perfil; adicionado entra mesmo fora de foco;
- quando uma fonte de app está separada, ela não deve entrar também no desktop — a UI não permite essa combinação;
- ganho/volume é por app/fonte e por perfil, em dB, aplicado na trilha gravada do clipe/gravação, com medidor na UI; não usar só controle “geral”;
- trilhas por destino continuam podendo ser escolhidas por gravação, clipe e futuros consumidores.

**Áudio técnico:**
- substituir roteamento por comandos externos e polling de 2s por integração PipeWire nativa/robusta;
- UI com dispositivos, fontes, exceções por app, níveis, pré-visualização, presets e salvamento previsível.

**Overlay (obrigatória):**
- implementar Wayland Layer-Shell externo como componente isolado, com click-through, sem roubar foco e tempo de exibição curto;
- disparo apenas por interação do usuário (hotkey/clique/tray); sem interação, zero CPU/VRAM; após o evento, volta a dormir e libera GPU;
- fazer a preferência de overlay controlar de fato o comportamento;
- fallback honesto em X11/headless sem layer-shell: notificação nativa/toast, sem travar o app.

**Overlay — estado atual:**
- implementado como binário one-shot `crates/luna-stream-overlay`: a UI spawna por evento, envia o JSON no stdin, o filho desenha 280×56 no canto superior direito (`Layer::Overlay`, margem 20 px, região de input vazia, `KeyboardInteractivity::None`), dorme 2,5 s e sai;
- sem evento não existe processo, thread ou buffer; a preferência "overlay" liga/desliga o spawn;
- validado em KDE Wayland 6.x: cartão visível sobre janela, encerra sem processo/zumbi residual;
- teste manual pendente em GNOME (sem layer-shell → só toast), Hyprland e Sway, além de clique atravessando e foco intacto sobre jogo fullscreen.

**Saída:** áudio sem processos externos em loop e HUD aparecendo sobre jogo em tela cheia quando o usuário acionar, sem gasto contínuo de recursos.

### M9 — Captura avançada + câmera virtual/VTuber

**Meta:** flexibilizar o que é capturado e suportar fluxos com câmera virtual/avatar.

**Entra:**
- escolher monitor;
- escolher janela/aplicativo quando o portal suportar;
- controle de cursor embutido;
- câmera virtual de saída via v4l2loopback para usar o Luna como webcam;
- capturar câmera virtual como fonte adicional;
- avatar VTuber na captura/overlay de vídeo, sem exigir integração profunda com software específico nesta fase.

**Sai:** múltiplos monitores simultâneos e integração profunda com apps VTuber.

### M10 — Galeria, player e corte simples

**Meta:** tornar a galeria utilizável dentro do app.

**Entra:**
- player embutido para MP4/MKV;
- corte de início/fim;
- renomear, organizar, favoritar/etiquetar;
- indexar pastas personalizadas além de `Luna` e `Luna/Clips`.

**Sai:** restaurar exclusão e editor completo.

### M11 — HDR/10-bit e AV1

**Meta:** melhorar qualidade e eficiência quando o hardware suportar.

**Entra:**
- pipeline de 10-bit/HDR quando captura, encoder e container suportarem;
- AV1 como padrão quando suportado, com fallback H.264;
- testes de compatibilidade por GPU/encoder/container.

**Sai:** transmissão e codecs exclusivos de streaming.

### M12 — Gate Linux final

**Meta:** fechar o ciclo Linux com distribuição e medições públicas.

**Entra:**
- matriz completa: GNOME, KDE, Hyprland, Sway × Wayland/X11 × AMD, Intel, NVIDIA;
- soak de 8h;
- Flatpak/Flathub, AppImage e `.deb`;
- auto-update;
- benchmarks publicados de RAM, CPU, GPU/VRAM e comparação entre versões.

**Critério de saída:** matriz verde, soak sem perda/corrompimento, pacotes instaláveis e benchmarks dentro das metas declaradas.

## Decisões ainda em aberto

**Bloqueantes para iniciar a execução:**
- orçamentos numéricos de recurso: quanto RAM/VRAM/CPU a janela e a HUD podem usar com interação do usuário, e como medir;
- critério de saída do M6: quais fluxos são bloqueantes e o que conta como soak/recuperação aprovado;
- transporte IPC no Windows: named pipe vs TCP localhost, e versionamento do contrato JSON-RPC;
- formato final do plano no repositório: este arquivo em `docs/plans/` com o `ROADMAP.md` como resumo.

**Definir dentro do próprio marco:**
- M8 áudio: contrato novo (`audio.*`), regras de foco por compositor, formato de exceções/ganhos por app no `$XDG_CONFIG_HOME/luna-stream/ui.json`, política de classificação de voz;
- M8 overlay: tamanho, conteúdo e duração da HUD, âncora por monitor, processo separado vs thread, go/no-go do spike GPUI;
- M9: limites do portal para janela/app, permissões do v4l2loopback, formato do avatar VTuber na captura;
- M10: player embutido com GStreamer vs player externo, corte por remux vs re-encode, onde ficam tags e favoritos;
- M11: ordem de encoders AV1, política de fallback e suporte HDR por container;
- M12: prioridade de pacotes, mecanismo de auto-update por formato e metodologia dos benchmarks.

## Fora de escopo do novo plano

- GO LIVE do Discord e qualquer retorno de live/transmissão;
- LiveKit, RTMP, Twitch, YouTube, viewer remoto e upload automático para site;
- Electron legado e paridade com antigo Luna Share;
- edição avançada além de corte início/fim;
- múltiplos monitores simultâneos nesta rodada;
- restauração de exclusão nesta rodada;
- integração profunda com software VTuber específico nesta rodada.

## Tratamento documental

- `ROADMAP.md` é o resumo ativo dos marcos; este arquivo é o detalhamento do ciclo atual.
- Planos e specs antigos ficam em `docs/archive/plans/` e `docs/archive/specs/`, preservados como histórico e sem reescrita.
- `docs/testing/` e `docs/adr/` continuam ativos.
- Em referências novas, usar a terminologia atual: `voz` no lugar de `call`, hotkeys atuais e sem LiveKit/transmissão.

## Riscos principais

- M8 é o marco mais fundo: mexer em PipeWire pode quebrar M2–M4; precisa de gates de regressão de áudio.
- M7 pode exigir adaptação de IPC, paths, hotkeys e tray; não assumir que stubs atuais compilam.
- Overlay externa depende de Wayland Layer-Shell; precisa de fallback claro.
- Alegações de performance do roadmap ainda não estão medidas em toda a matriz; M12 deve medir de verdade.
