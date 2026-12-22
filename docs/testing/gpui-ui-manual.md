# Guia de Validação Manual — App Nativo GPUI (`luna-stream`)

Este roteiro valida em hardware real Linux (Wayland / KDE Plasma / GNOME) o aplicativo desktop nativo e bandeja do sistema construído em Rust com **GPUI 0.3** e **`ksni`**, na arquitetura **host + filho UI** do [ADR-0005](../adr/0005-toolkit-ui-gpui-ksni.md).

Arquitetura em uma linha: o host (`luna-stream`, tray + supervisor, sem GPUI) spawn o filho (`luna-stream-ui`, app GPUI) quando a janela precisa aparecer; fechar a janela mata o filho → GPU/RAM devolvidas 100%.

---

## 1. Compilação e Inicialização

```bash
# roda na raiz do repositório

# Compilar os binários (host `luna-stream` + filho `luna-stream-ui`)
cargo build --release -p luna-stream-ui

# Iniciar o app (sobe o daemon automaticamente se necessário)
./target/release/luna-stream

# Ou iniciar minimizado direto na bandeja do sistema
./target/release/luna-stream --minimized
```

Em desenvolvimento: `cargo run --bin luna-stream` (e `-- --minimized` para iniciar escondido).

### Validações imediatas

- [ ] O ícone do Luna Stream aparece na bandeja do sistema (*StatusNotifierItem*).
- [ ] Com `--minimized`, nenhuma janela abre e **nenhum processo `luna-stream-ui` existe** (o host não spawn o filho).
- [ ] A janela (960×560 = 120×35 células de 8×16 px, centrada no monitor) abre com o tema Luna Obsidian (fundo `#141414`, accent `#99C2F9`), 2 abas (Home, Galeria) + engrenagem de Ajustes na barra superior.

---

## 2. Ciclo de Vida: Mostrar, Esconder e Sair

### 2.1 Mostrar

- [ ] Clique **Abrir Luna Stream** no menu da bandeja → janela abre (cold start do filho; ver §4).
- [ ] Com a janela fechada, pressione o **hotkey de mostrar** configurado → janela abre.
- [ ] Com o app rodando, execute o binário de novo em outro terminal → a segunda instância traz a janela para frente e sai com código `0` (instância única preservada).

### 2.2 Esconder (modo dorme)

- [ ] Feche a janela no **X**: a janela some **e o processo `luna-stream-ui` morre** (verifique com `pgrep -a luna-stream-ui` → vazio).
- [ ] O host continua vivo na bandeja: ícone presente, tray responsivo.
- [ ] Meça o host (§5): RSS < 30 MB, **0 fds `/dev/dri`**, CPU ~0%.
- [ ] Mostrar de novo → o filho é respawnado e a janela abre (sem estado anterior, como esperado).

### 2.3 Sair

- [ ] Clique **Sair** no menu da bandeja: o filho UI (se vivo) é morto e o processo `luna-stream` encerra de forma limpa — nenhum processo residual (`pgrep -a luna-stream`).
- [ ] Replay/gravação em andamento ao sair é finalizado (comportamento herdado do tray).

### 2.4 Sem tray disponível

- [ ] Desabilite o *StatusNotifierItem* do ambiente (ou rode sem D-Bus de sessão) e inicie o app.
- [ ] Fechar a janela **encerra o processo inteiro** (semântica preservada da UI Slint: sem tray, esconder não faz sentido).

---

## 3. Funcionalidade (paridade com a UI anterior)

- [ ] **Home:** cards de Replay e Gravação (ícone do título no accent, chips de atalho com ícone); iniciar/salvar/finalizar; carrossel de capturas recentes com fade à direita quando há mais itens que cabem; status do motor em Ajustes → Geral (não há rodapé na home).
- [ ] **Galeria:** chips de filtro (tipo/formato), menu de filtros com calendário (seleção de intervalo por 2 cliques + "Limpar"), ordenação, exclusão em 2 passos, banner "Desfazer"; a lista atualiza sozinha ao abrir a aba e ao salvar clipe por atalho (sem botão "Atualizar").
- [ ] **Ajustes:** a engrenagem abre um **dropdown** ancorado nela, com abas internas Geral/Vídeo/Áudio/Atalhos (sublinhado accent na aba ativa); Geral traz o status do sistema + Sistema & Sobre; captura de hotkey por linha (Alterar → pressionar teclas → emite; Escape cancela); "Restaurar Padrões"; cliques dentro do dropdown **não** atravessam para a UI atrás.
- [ ] **Banner de erro:** condição de erro do daemon/supervisor aparece e some.

---

## 4. Latência de Show (cold start do filho)

Toda abertura de janela após o modo dorme paga o spawn do processo UI.

- [ ] Cronometre: da ação de mostrar (tray/hotkey) até a janela visível — **alvo ≤ 3 s** (esperado ~1 s).
- [ ] Repetir 3× e registrar piores/medias abaixo:

| Run | Latência de show |
|---|---|
| 1 | ____ |
| 2 | ____ |
| 3 | ____ |

---

## 5. Medição de Recursos (metas do roadmap)

Com a janela **fechada** (modo dorme), em outro terminal:

```bash
# PID do host
pgrep -a luna-stream

# RSS do host (meta: < 30 MB = < 30720 KB)
grep VmRSS /proc/<pid-do-host>/status

# Fds de GPU do host (meta: 0)
ls -l /proc/<pid-do-host>/fd 2>/dev/null | grep -c dri
```

| Métrica | Meta | Medido na Task 4 (binário real) | Resultado desta passada |
|---|---|---|---|
| RAM do host dormindo | < 30 MB | 14,6–14,8 MB RSS | ____ |
| Fds `/dev/dri` do host | 0 | 0 | ____ |
| CPU do host ocioso | ~0% | 0% | ____ |
| Processo `luna-stream-ui` dormindo | morto | morto | ____ |

Com a janela **aberta**, o footprint sobe (esperado ~80 MB + 6 fds `/dev/dri` no filho, release) — isso é o trade-off aceito no ADR-0005; confirme apenas que ao esconder tudo volta ao estado da tabela acima.

---

## 6. Checklist da Passada Visual (pendente)

Itens reais apontados nos reviews das Tasks 6–7 — validação headless não cobre visual em janela real (960×560):

- [ ] **Menu de filtros da galeria:** sobreposto à lista, **com o calendário aberto**, não estoura a viewport 960×560 nem fica inacessível (Task 6).
- [ ] **Card do dropdown de ajustes:** cabe inteiro na janela real 960×560 (largura clampada em 200–400), com header e botão de fechar visíveis (Task 7).
- [ ] **Captura de hotkey em janela real:** o observer de keystrokes do `RootView` recebe teclas de verdade (o caminho headless não prova entrega de keystrokes fora de teste) (Task 7).
- [ ] **Labels longos de dispositivo de áudio:** os selects de saída/microfone clipam limpo (`overflow_hidden`) sem expandir a linha além da janela (Task 7).
- [ ] **Abas internas do dropdown:** Geral/Vídeo/Áudio/Atalhos alternam o painel rolável com separação visual clara (revisão 2026-12-21).
- [ ] **Fade dos recentes:** sem quadrado preto; dissolve suave à direita quando há mais capturas que cabem (revisão 2026-12-21).
- [ ] **Cliques no dropdown:** nada atrás (abas, cards, botões) reage a cliques dentro do card de Ajustes ou no backdrop (revisão 2026-12-21).
