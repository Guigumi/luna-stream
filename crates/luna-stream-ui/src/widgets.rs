//! Controles com estado portados do `theme.slint` (Switch, FlatSelect,
//! NumericStepper) e a captura de atalhos (HotkeyCapture).
//!
//! O estado vive no `RootView`/snapshot: cada widget renderiza a partir dele e,
//! ao mudar, monta o `UiPreferences` completo e emite `UpdatePreferences` — o
//! host já liga o overlay ao receber o comando.

use gpui::prelude::*;
use gpui::{
    AnyElement, Context, ElementId, FontWeight, IntoElement, Keystroke, ParentElement, Role,
    SharedString, div, px,
};

use crate::app::RootView;
use crate::config::UiPreferences;
use crate::keybind::{self, KeyCaptureOutcome};
use crate::supervisor::UiCommand;
use crate::theme;

// Callbacks de preferência compartilhados entre os botões de um mesmo widget;
// `Rc` porque os listeners gpui exigem closure 'static própria por elemento.
type PrefPicker = std::rc::Rc<dyn Fn(&mut UiPreferences, String) + 'static>;
type PrefApplier = std::rc::Rc<dyn Fn(&mut UiPreferences, u32) + 'static>;

/// Traduz um `Keystroke` do gpui para a assinatura de `keybind::parse_key_event`
/// (nomes de tecla estilo Slint, ex.: `"escape"` vira `"Escape"`).
pub fn capture_outcome(keystroke: &Keystroke) -> KeyCaptureOutcome {
    let key = keystroke.key.to_ascii_lowercase();
    let text = match key.as_str() {
        "shift" => "Shift",
        "control" | "ctrl" => "Control",
        "alt" | "altgr" => "Alt",
        "platform" | "meta" | "super" | "cmd" | "win" => "Meta",
        "escape" => "Escape",
        "backspace" => "BackSpace",
        "delete" => "Delete",
        "enter" | "return" => "Enter",
        "space" => "Space",
        "tab" => "Tab",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "insert" => "Insert",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "pause" => "Pause",
        "printscreen" | "print" => "PrintScreen",
        other => {
            // Letras/dígito/F-keys: parse_key_event normaliza (upper case e F1..F24).
            return keybind::parse_key_event(
                other,
                keystroke.modifiers.alt,
                keystroke.modifiers.control,
                keystroke.modifiers.shift,
                keystroke.modifiers.platform,
            );
        }
    };
    keybind::parse_key_event(
        text,
        keystroke.modifiers.alt,
        keystroke.modifiers.control,
        keystroke.modifiers.shift,
        keystroke.modifiers.platform,
    )
}

/// Chip de alternância (FlatFilterChip "Ativado/Desativado" do Slint).
pub struct Switch {
    pub id: String,
    pub aria: &'static str,
    pub on: bool,
    pub on_text: &'static str,
    pub off_text: &'static str,
}

impl Switch {
    pub fn render(
        self,
        cx: &mut Context<RootView>,
        toggle: impl Fn(&mut UiPreferences) + 'static,
    ) -> AnyElement {
        let id = self.id;
        let (text, active) = if self.on {
            (self.on_text, true)
        } else {
            (self.off_text, false)
        };
        theme::flat_filter_chip(text, active, false)
            .id(ElementId::Name(SharedString::from(id.clone())))
            .debug_selector(move || id.clone())
            .role(Role::Button)
            .aria_label(self.aria)
            .on_click(cx.listener(move |this, _, _, cx| {
                let mut prefs = this.snapshot.prefs.clone();
                toggle(&mut prefs);
                this.snapshot.prefs = prefs.clone();
                let _ = this.cmd_tx.send(UiCommand::UpdatePreferences(prefs));
                cx.notify();
            }))
            .into_any_element()
    }
}

/// Opção de um `Select`: rótulo exibido e valor gravado na preferência.
pub struct SelectOption {
    pub label: String,
    pub value: String,
}

/// Seletor (FlatSelect do Slint): trigger com rótulo atual + lista de opções.
///
/// shortcut: opções em fluxo normal em vez de popup flutuante; gpui 0.3 não tem
/// camada de popup, e sobrepor a lista às linhas seguintes exigiria z-index.
pub struct Select {
    pub id: String,
    pub aria: &'static str,
    pub options: Vec<SelectOption>,
    pub selected: usize,
    pub disabled: bool,
}

impl Select {
    pub fn render(
        self,
        view: &RootView,
        cx: &mut Context<RootView>,
        pick: impl Fn(&mut UiPreferences, String) + 'static,
    ) -> AnyElement {
        let disabled = self.disabled;
        let open = !disabled && view.open_select.as_deref() == Some(self.id.as_str());
        let id = self.id;
        let current = self
            .options
            .get(self.selected)
            .map(|option| option.label.clone())
            .unwrap_or_else(|| "Selecionar".to_string());

        let selector_id = id.clone();
        let trigger_id = id.clone();
        let click_id = id.clone();
        let mut trigger = div()
            .id(ElementId::Name(SharedString::from(trigger_id)))
            .debug_selector(move || selector_id)
            .role(Role::ComboBox)
            .aria_label(self.aria)
            .aria_expanded(open)
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .bg(theme::SURFACE)
            .border_1()
            .border_color(if disabled {
                theme::BORDER
            } else if open {
                theme::BORDER_ACTIVE
            } else {
                theme::BORDER
            })
            .rounded(px(6.))
            .text_size(px(12.))
            .text_color(if disabled {
                theme::TEXT_MUTED
            } else {
                theme::TEXT_PRIMARY
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .child(current),
            )
            .child(theme::lucide(
                "chevron-down",
                if disabled {
                    theme::TEXT_MUTED
                } else {
                    theme::ACCENT
                },
                14.,
            ));
        if !disabled {
            trigger = trigger
                .hover(|s| s.bg(theme::SURFACE_HOVER))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_select = if this.open_select.as_deref() == Some(click_id.as_str()) {
                        None
                    } else {
                        Some(click_id.clone())
                    };
                    cx.notify();
                }));
        }

        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .w(px(230.))
            .child(trigger);
        if open {
            // Cada opção move o closure para o próprio listener; Rc compartilha
            // uma única cópia entre as opções.
            let pick: PrefPicker = std::rc::Rc::new(pick);
            let options: Vec<(usize, SelectOption)> =
                self.options.into_iter().enumerate().collect();
            column = column.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(px(4.))
                    .bg(theme::SURFACE_ELEVATED)
                    .border_1()
                    .border_color(theme::BORDER_ACTIVE)
                    .rounded(px(6.))
                    .children(options.into_iter().map(|(index, option)| {
                        let pick = std::rc::Rc::clone(&pick);
                        select_option(cx, &id, index, &option, index == self.selected, pick)
                    })),
            );
        }
        column.into_any_element()
    }
}

fn select_option(
    cx: &mut Context<RootView>,
    select_id: &str,
    index: usize,
    option: &SelectOption,
    selected: bool,
    pick: PrefPicker,
) -> AnyElement {
    let option_id = format!("{select_id}-opt-{index}");
    let value = option.value.clone();
    let label = option.label.clone();
    let option = div()
        .id(ElementId::Name(SharedString::from(option_id.clone())))
        .debug_selector(move || option_id.clone())
        .role(Role::Button)
        .aria_label(label.clone())
        .h(px(26.))
        .px(px(8.))
        .flex()
        .items_center()
        .rounded(px(4.))
        .bg(if selected {
            theme::ACCENT_MUTED
        } else {
            gpui::transparent_black()
        })
        .text_size(px(12.))
        .text_color(if selected {
            theme::ACCENT_HOVER
        } else {
            theme::TEXT_PRIMARY
        })
        .cursor_pointer();
    // A opção selecionada já está destacada; hover só nas demais.
    let option = if selected {
        option
    } else {
        option.hover(|s| s.bg(theme::SURFACE_HOVER))
    };
    option
        .child(div().flex_1().min_w(px(0.)).overflow_hidden().child(label))
        .on_click(cx.listener(move |this, _, _, cx| {
            let mut prefs = this.snapshot.prefs.clone();
            pick(&mut prefs, value.clone());
            this.snapshot.prefs = prefs.clone();
            let _ = this.cmd_tx.send(UiCommand::UpdatePreferences(prefs));
            this.open_select = None;
            cx.notify();
        }))
        .into_any_element()
}

/// Contador com passos (NumericStepper do Slint): ícones − valor unidade +.
pub struct Stepper {
    pub id: String,
    pub value: u32,
    pub min: u32,
    pub max: u32,
    pub step: u32,
    pub unit: &'static str,
    pub disabled: bool,
}

impl Stepper {
    pub fn render(
        self,
        cx: &mut Context<RootView>,
        apply: impl Fn(&mut UiPreferences, u32) + 'static,
    ) -> AnyElement {
        // Dois botões movem o closure para listeners próprios; Rc compartilha.
        let apply: PrefApplier = std::rc::Rc::new(apply);
        let disabled = self.disabled;
        let decrement = self.value.saturating_sub(self.step).max(self.min);
        let increment = self.value.saturating_add(self.step).min(self.max);
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .opacity(if disabled { 0.55 } else { 1.0 })
            .child(stepper_button(
                cx,
                format!("{}-dec", self.id),
                "minus",
                "Diminuir valor",
                decrement,
                std::rc::Rc::clone(&apply),
                disabled,
            ))
            .child(
                div()
                    .w(px(96.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(if disabled {
                        theme::TEXT_MUTED
                    } else {
                        theme::TEXT_PRIMARY
                    })
                    .child(format!("{} {}", self.value, self.unit)),
            )
            .child(stepper_button(
                cx,
                format!("{}-inc", self.id),
                "plus",
                "Aumentar valor",
                increment,
                std::rc::Rc::clone(&apply),
                disabled,
            ))
            .into_any_element()
    }
}

fn stepper_button(
    cx: &mut Context<RootView>,
    id: String,
    icon_name: &'static str,
    aria: &'static str,
    target: u32,
    apply: PrefApplier,
    disabled: bool,
) -> AnyElement {
    // Montado à mão: flat_button só aceita texto e o passo agora é ícone Lucide.
    let mut button = div()
        .h(px(28.))
        .w(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::SURFACE)
        .border_1()
        .border_color(theme::BORDER)
        .rounded(px(6.))
        .id(ElementId::Name(SharedString::from(id.clone())))
        .debug_selector(move || id.clone())
        .role(Role::Button)
        .aria_label(aria)
        .child(theme::lucide(
            icon_name,
            if disabled {
                theme::TEXT_MUTED
            } else {
                theme::TEXT_PRIMARY
            },
            14.,
        ));
    if !disabled {
        button = button
            .hover(|s| s.bg(theme::SURFACE_HOVER))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                let mut prefs = this.snapshot.prefs.clone();
                apply(&mut prefs, target);
                this.snapshot.prefs = prefs.clone();
                let _ = this.cmd_tx.send(UiCommand::UpdatePreferences(prefs));
                cx.notify();
            }));
    }
    button.into_any_element()
}

/// Linha de atalho com captura de teclado (HotkeyRow + FocusScope do Slint).
///
/// A escuta do teclado mora no observer de keystrokes do `RootView`: enquanto
/// `capturing_bind_id` está preenchido, cada tecla da janela passa por
/// [`HotkeyCapture::handle_key`].
pub struct HotkeyCapture;

impl HotkeyCapture {
    pub fn handle_key(root: &mut RootView, keystroke: &Keystroke, cx: &mut Context<RootView>) {
        if root.capturing_bind_id.is_empty() {
            return;
        }
        let bind_id = std::mem::take(&mut root.capturing_bind_id);
        match capture_outcome(keystroke) {
            KeyCaptureOutcome::Captured(trigger) => {
                let _ = root
                    .cmd_tx
                    .send(UiCommand::CaptureHotkey { bind_id, trigger });
            }
            KeyCaptureOutcome::ResetDefault => {
                if let Some(default) = keybind::default_hotkey_for_id(&bind_id) {
                    let _ = root.cmd_tx.send(UiCommand::CaptureHotkey {
                        bind_id,
                        trigger: default.to_string(),
                    });
                }
            }
            KeyCaptureOutcome::Cancelled => {}
            KeyCaptureOutcome::IgnoredModifierOnly => {
                // Modificador sozinho não encerra a captura.
                root.capturing_bind_id = bind_id;
                return;
            }
        }
        cx.notify();
    }

    /// Renderiza uma linha de bind: título, descrição, chip do atalho e botão
    /// de captura (ou estado "Pressione as teclas..." durante a captura).
    pub fn row(
        view: &RootView,
        cx: &mut Context<RootView>,
        prefix: &str,
        bind_id: &'static str,
        title: &'static str,
        description: &'static str,
    ) -> AnyElement {
        let capturing = view.capturing_bind_id == bind_id;
        let conflict = view.snapshot.hotkey_conflict_bind_id == bind_id;
        let requested = view
            .snapshot
            .prefs
            .hotkey_for_id(bind_id)
            .unwrap_or_default();
        let label = crate::home::hotkey_label(&view.snapshot, bind_id, requested);
        // Sem status do daemon (ainda não conectado), o atalho conta como bound.
        let bound = view
            .snapshot
            .hotkeys
            .iter()
            .find(|status| status.id == bind_id)
            .is_none_or(|status| status.bound);

        let alter_id = format!("{prefix}-hotkey-alter-{bind_id}");
        let cancel_id = format!("{prefix}-hotkey-cancel");

        let controls = if capturing {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(
                    // Max-width: num popout estreito a pill sem limite estoura a linha.
                    theme::pill_badge("Pressione as teclas...")
                        .bg(theme::ACCENT_MUTED)
                        .text_color(theme::ACCENT_HOVER)
                        .max_w(px(160.))
                        .text_ellipsis()
                        .line_clamp(1),
                )
                .child(
                    theme::flat_button("Cancelar")
                        .id(ElementId::Name(SharedString::from(cancel_id.clone())))
                        .debug_selector(move || cancel_id.clone())
                        .role(Role::Button)
                        .aria_label("Cancelar captura de atalho")
                        .h(px(28.))
                        .text_size(px(11.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.capturing_bind_id.clear();
                            cx.notify();
                        })),
                )
        } else {
            let mut row = div().flex().flex_row().items_center().gap(px(8.)).child(
                theme::hotkey_chip(crate::home::hotkey_icon(bind_id, &view.snapshot), label)
                    .max_w(px(160.))
                    .text_ellipsis()
                    .line_clamp(1),
            );
            if !bound {
                row = row.child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme::DANGER)
                        .child("indisponível"),
                );
            }
            row = row.child(
                theme::flat_button("Alterar")
                    .id(ElementId::Name(SharedString::from(alter_id.clone())))
                    .debug_selector(move || alter_id.clone())
                    .role(Role::Button)
                    .aria_label(format!("Alterar atalho de {title}"))
                    .h(px(28.))
                    .text_size(px(11.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.capturing_bind_id = bind_id.to_string();
                        cx.notify();
                    })),
            );
            row
        };

        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .when(conflict, |this| {
                this.border_1()
                    .border_color(theme::DANGER)
                    .rounded(px(4.))
                    .p(px(8.))
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .flex_1()
                            // min_w 0: sem isso o texto empurra a linha para
                            // fora da largura da janela (ver settings.rs).
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(theme::TEXT_SECONDARY)
                                    .child(description),
                            ),
                    )
                    .child(controls),
            )
            .when(conflict, |this| {
                this.child(
                    div()
                        .text_size(px(11.))
                        .text_color(theme::DANGER)
                        .child("Este atalho já está em uso por outra ação."),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::capture_outcome;
    use crate::keybind::KeyCaptureOutcome;
    use gpui::Keystroke;

    #[test]
    fn captured_key_maps_modifiers_and_key() {
        let keystroke = Keystroke::parse("alt-f7").unwrap();
        assert_eq!(
            capture_outcome(&keystroke),
            KeyCaptureOutcome::Captured("ALT+F7".into())
        );
    }

    #[test]
    fn escape_cancela_e_backspace_restaura() {
        assert_eq!(
            capture_outcome(&Keystroke::parse("escape").unwrap()),
            KeyCaptureOutcome::Cancelled
        );
        assert_eq!(
            capture_outcome(&Keystroke::parse("backspace").unwrap()),
            KeyCaptureOutcome::ResetDefault
        );
    }

    #[test]
    fn standalone_modifiers_are_ignored() {
        for name in ["shift", "control", "alt", "platform"] {
            assert_eq!(
                capture_outcome(&Keystroke::parse(name).unwrap()),
                KeyCaptureOutcome::IgnoredModifierOnly,
                "modificador '{name}' deveria ser ignorado"
            );
        }
    }

    #[test]
    fn plain_letter_is_captured_uppercase() {
        assert_eq!(
            capture_outcome(&Keystroke::parse("g").unwrap()),
            KeyCaptureOutcome::Captured("G".into())
        );
    }
}
