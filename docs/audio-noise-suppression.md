# Supressão de Ruído (Microfone)

A Luna aplica supressão de ruído **apenas na trilha do microfone**; as trilhas de jogo
e voz do sistema ficam intactas.

## Modos (Ajustes → Áudio)

| Modo | Motor | Dependência |
|---|---|---|
| Desligada | — | — |
| Leve | `webrtcdsp` nível `moderate` | GStreamer com suporte a WebRTC (abaixo) |
| Boa | RNNoise (LADSPA) | `noise-suppression-for-voice` (abaixo) |

O daemon detecta o motor de cada modo ao montar a sessão. Se o motor não está
instalado nesta máquina, o modo degrada para **sem supressão** — a gravação nunca
falha por plugin ausente.

## Instalando o RNNoise (modo Boa)

- Arch/CachyOS: `sudo pacman -S noise-suppression-for-voice`
- Outras distros: compile a partir do
  [código-fonte do plugin](https://github.com/werman/noise-suppression-for-voice)
  (instala `librnnoise_ladspa.so` no diretório LADSPA do sistema).

O daemon detecta o plugin ao montar cada sessão (GStreamer ≥ 1.28 registra um elemento
por plugin LADSPA instalado). Sem o plugin, o modo Boa degrada para `webrtcdsp` nível
`very-high` (se houver) ou para sem supressão.

## Sobre o `webrtcdsp` (modos Leve e fallback de Boa)

O elemento `webrtcdsp` faz parte do `gstreamer1.0-plugins-bad`, mas só é compilado quando
a build tem a biblioteca WebRTC do sistema — ausente em várias distros (ex.: Ubuntu).
Quando não existe, os modos que o usam degradam para sem supressão, sem quebrar a
gravação.

## Notas técnicas

- Elemento RNNoise: nome derivado do arquivo do plugin + descritor
  (`ladspa-librnnoise-ladspa-so-noise-suppressor-stereo`).
- O fragmento entra depois do `audioresample` e antes do cap `channels=2` da cadeia;
  a taxa de amostragem não é forçada, pois o `audiomixer` exige a mesma taxa em todas
  as trilhas.
- `webrtcdsp` roda com `echo-cancel=false` (AEC exigiria um `webrtcechoprobe` no
  pipeline; Luna só quer supressão de ruído).