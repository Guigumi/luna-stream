//! Aba Galeria: barra de filtros (chips tipo/formato + menu de data com
//! calendário), lista de clipes, empty state e confirmação dupla de exclusão.

use chrono::{Datelike, NaiveDate};
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, Div, ElementId, FontWeight, IntoElement, ObjectFit, ParentElement, Role,
    SharedString, div, img, px,
};

use crate::app::RootView;
use crate::gallery::{GalleryFilter, GalleryItem, GallerySortField, MediaKind, SortOrder};
use crate::supervisor::{UiCommand, UiSnapshot};
use crate::theme;

const WEEKDAYS: [&str; 7] = ["Do", "Se", "Te", "Qu", "Qu", "Se", "Sá"];
const MONTHS: [&str; 12] = [
    "Janeiro",
    "Fevereiro",
    "Março",
    "Abril",
    "Maio",
    "Junho",
    "Julho",
    "Agosto",
    "Setembro",
    "Outubro",
    "Novembro",
    "Dezembro",
];

pub fn render_gallery(view: &RootView, cx: &mut Context<RootView>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .p(px(16.))
        .flex_1()
        .child(filter_bar(cx))
        .child(results_card(view, cx))
        .when(view.filter_menu_open, |this| {
            this.child(filter_backdrop(cx)).child(filter_menu(view, cx))
        })
        .into_any_element()
}

/// Clique fora do menu de filtros o fecha. O menu é inserido depois (na frente)
/// e tem `occlude()`, então o clique dentro dele para antes de chegar aqui.
fn filter_backdrop(cx: &mut Context<RootView>) -> impl IntoElement {
    div()
        .id("gallery-filter-backdrop")
        .debug_selector(|| "gallery-filter-backdrop".into())
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .on_click(cx.listener(|this, _, _, cx| {
            this.filter_menu_open = false;
            this.calendar_open = false;
            cx.notify();
        }))
}

fn filter_bar(cx: &mut Context<RootView>) -> Div {
    theme::luna_card(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .p(px(12.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .child(bar_button(
                        cx,
                        "gallery-filters",
                        "Filtros",
                        "Abrir filtros",
                        Some("sliders-horizontal"),
                        |this, _, _, cx| {
                            this.filter_menu_open = !this.filter_menu_open;
                            cx.notify();
                        },
                    ))
                    .child(bar_button(
                        cx,
                        "gallery-clear-filters",
                        "Limpar",
                        "Limpar filtros",
                        None,
                        |this, _, _, cx| {
                            this.filter_kind = None;
                            this.filter_format = None;
                            let _ = this
                                .cmd_tx
                                .send(UiCommand::UpdateGalleryFilter(GalleryFilter::default()));
                            cx.notify();
                        },
                    )),
            )
            .child(bar_button(
                cx,
                "gallery-open-captures-dir",
                "Abrir Pasta",
                "Abrir pasta de capturas",
                None,
                |this, _, _, cx| {
                    let _ = this.cmd_tx.send(UiCommand::OpenCapturesDir);
                    cx.notify();
                },
            )),
    )
}

fn bar_button(
    cx: &mut Context<RootView>,
    id: &'static str,
    label: &'static str,
    aria: &'static str,
    icon: Option<&'static str>,
    on_click: impl Fn(&mut RootView, &gpui::ClickEvent, &mut gpui::Window, &mut Context<RootView>)
    + 'static,
) -> AnyElement {
    let base = match icon {
        Some(name) => theme::flat_button_icon(name, theme::TEXT_PRIMARY, label),
        None => theme::flat_button(label),
    };
    base.id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(aria)
        .on_click(cx.listener(on_click))
        .into_any_element()
}

fn filter_menu(view: &RootView, cx: &mut Context<RootView>) -> impl IntoElement {
    div()
        .absolute()
        .debug_selector(|| "gallery-filter-menu".into())
        // Bloqueia cliques na galeria atrás do menu (gpui 0.3 só para de
        // disparar nos hitboxes de trás com BlockMouse).
        .occlude()
        .top(px(84.))
        // top+bottom prendem o menu à janela; com o calendário aberto ele
        // assume o menu e se adapta à altura disponível — a rolagem fica só
        // como rede de segurança da lista de filtros.
        .bottom(px(16.))
        .id("gallery-filter-menu-scroll")
        .overflow_y_scroll()
        .left(px(16.))
        .w(px(280.))
        .when(view.calendar_open, |s| s.flex().flex_col().items_stretch())
        .child(
            theme::luna_card(
                div()
                    .flex()
                    .flex_col()
                    // Com o calendário aberto o card aperta o espaçamento para
                    // caber na janela mínima (640x420) sem rolagem.
                    .gap(px(if view.calendar_open { 4. } else { 10. }))
                    .p(px(if view.calendar_open { 6. } else { 12. }))
                    .flex_1()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Filtros"),
                            )
                            .child(
                                div()
                                    .id("gallery-filter-close")
                                    .debug_selector(|| "gallery-filter-close".into())
                                    .role(Role::Button)
                                    .aria_label("Fechar filtros")
                                    .size(px(28.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(6.))
                                    .hover(|s| s.bg(theme::SURFACE_HOVER))
                                    .cursor_pointer()
                                    .child(theme::lucide("close", theme::TEXT_SECONDARY, 16.))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.filter_menu_open = false;
                                        this.calendar_open = false;
                                        cx.notify();
                                    })),
                            ),
                    )
                    // Com o calendário aberto os chips (e o rótulo "Data", já que
                    // o gatilho fica colado no popup) somem para caber na janela
                    // mínima; fechar o calendário restaura tudo.
                    .when(!view.calendar_open, |this| {
                        this.child(section_label("Tipo"))
                            .child(kind_chips_row(view, cx))
                            .child(section_label("Formato"))
                            .child(format_chips_row(view, cx))
                            .child(section_label("Data"))
                    })
                    .child(date_trigger(view, cx))
                    .when(view.calendar_open, |this| {
                        this.child(calendar_panel(view, cx))
                    }),
            )
            .flex()
            .flex_col()
            .flex_1(),
        )
}

fn kind_chips_row(view: &RootView, cx: &mut Context<RootView>) -> Div {
    div()
        .flex()
        .flex_row()
        .gap(px(6.))
        .child(kind_chip(view, cx, None, "Todos", "gallery-kind-all"))
        .child(kind_chip(
            view,
            cx,
            Some(MediaKind::Clip),
            "Clipes",
            "gallery-kind-clip",
        ))
        .child(kind_chip(
            view,
            cx,
            Some(MediaKind::Recording),
            "Gravações",
            "gallery-kind-recording",
        ))
}

fn format_chips_row(view: &RootView, cx: &mut Context<RootView>) -> Div {
    div()
        .flex()
        .flex_row()
        .gap(px(6.))
        .child(format_chip(view, cx, None, "Todos", "gallery-format-all"))
        .child(format_chip(
            view,
            cx,
            Some("mp4"),
            "MP4",
            "gallery-format-mp4",
        ))
        .child(format_chip(
            view,
            cx,
            Some("mkv"),
            "MKV",
            "gallery-format-mkv",
        ))
}

fn section_label(text: &'static str) -> Div {
    div()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::TEXT_SECONDARY)
        .child(text)
}

fn kind_chip(
    view: &RootView,
    cx: &mut Context<RootView>,
    kind: Option<MediaKind>,
    label: &'static str,
    id: &'static str,
) -> AnyElement {
    let active = view.filter_kind == kind;
    theme::flat_filter_chip(label, active, false)
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(label)
        .aria_selected(active)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.filter_kind = kind;
            let filter = filter_from_state(this);
            let _ = this.cmd_tx.send(UiCommand::UpdateGalleryFilter(filter));
            cx.notify();
        }))
        .into_any_element()
}

fn format_chip(
    view: &RootView,
    cx: &mut Context<RootView>,
    format: Option<&'static str>,
    label: &'static str,
    id: &'static str,
) -> AnyElement {
    let active = view.filter_format.as_deref() == format;
    theme::flat_filter_chip(label, active, false)
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(label)
        .aria_selected(active)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.filter_format = format.map(str::to_string);
            let filter = filter_from_state(this);
            let _ = this.cmd_tx.send(UiCommand::UpdateGalleryFilter(filter));
            cx.notify();
        }))
        .into_any_element()
}

/// Filtro atual combinando o estado local de chips com a data vigente do snapshot.
fn filter_from_state(view: &RootView) -> GalleryFilter {
    GalleryFilter {
        kind: view.filter_kind,
        format: view.filter_format.clone(),
        date: non_empty(&view.snapshot.filter_date),
        end_date: non_empty(&view.snapshot.filter_end_date),
        ..Default::default()
    }
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

fn date_trigger(view: &RootView, cx: &mut Context<RootView>) -> AnyElement {
    let label = date_trigger_label(&view.snapshot);
    div()
        .id("gallery-date-trigger")
        .debug_selector(|| "gallery-date-trigger".into())
        .role(Role::Button)
        .aria_label("Selecionar data")
        .h(px(32.))
        .px(px(10.))
        .flex()
        .items_center()
        .bg(theme::SURFACE)
        .border_1()
        .border_color(if view.calendar_open {
            theme::BORDER_ACTIVE
        } else {
            theme::BORDER
        })
        .rounded(px(6.))
        .text_size(px(12.))
        .text_color(if view.snapshot.filter_date.is_empty() {
            theme::TEXT_MUTED
        } else {
            theme::TEXT_PRIMARY
        })
        .child(label)
        .on_click(cx.listener(|this, _, _, cx| {
            this.calendar_open = !this.calendar_open;
            if this.calendar_open {
                let snap = &this.snapshot;
                this.calendar.view_year = snap.current_year;
                this.calendar.view_month = snap.current_month;
                this.calendar.start = snap.filter_date.clone();
                this.calendar.end = snap.filter_end_date.clone();
                this.calendar.pending = false;
            }
            cx.notify();
        }))
        .into_any_element()
}

fn date_trigger_label(snap: &UiSnapshot) -> String {
    match (
        non_empty(&snap.filter_date),
        non_empty(&snap.filter_end_date),
    ) {
        (Some(start), Some(end)) => format!("{} – {}", iso_to_label(&start), iso_to_label(&end)),
        (Some(start), None) => iso_to_label(&start),
        (None, Some(end)) => iso_to_label(&end),
        (None, None) => "Selecionar data".to_string(),
    }
}

fn iso_to_label(iso: &str) -> String {
    NaiveDate::parse_from_str(iso, "%Y-%m-%d")
        .map(|date| date.format("%d/%m/%Y").to_string())
        .unwrap_or_else(|_| iso.to_string())
}

fn calendar_panel(view: &RootView, cx: &mut Context<RootView>) -> Div {
    let (year, month) = (view.calendar.view_year, view.calendar.view_month);
    let first = NaiveDate::from_ymd_opt(year, month, 1);
    let first_weekday = first
        .map(|date| date.weekday().num_days_from_sunday() as usize)
        .unwrap_or(0);
    let days_in_month = first
        .map(|date| date.num_days_in_month() as usize)
        .unwrap_or(31);
    let today = format!(
        "{:04}-{:02}-{:02}",
        view.snapshot.current_year, view.snapshot.current_month, view.snapshot.current_day
    );

    div()
        .debug_selector(|| "calendar-popup".into())
        .flex()
        .flex_col()
        .flex_1()
        .gap(px(2.))
        .pt(px(2.))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(nav_button(
                    cx,
                    "calendar-prev",
                    "Mês anterior",
                    "chevron-left",
                    false,
                ))
                .child(
                    div()
                        .flex_1()
                        .text_center()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!(
                            "{} {}",
                            MONTHS[(month.saturating_sub(1).min(11)) as usize],
                            year
                        )),
                )
                .child(nav_button(
                    cx,
                    "calendar-next",
                    "Próximo mês",
                    "chevron-right",
                    true,
                )),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .children(WEEKDAYS.iter().map(|label| {
                    div()
                        .flex_1()
                        .flex()
                        .justify_center()
                        .text_size(px(10.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme::TEXT_MUTED)
                        .child(*label)
                })),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .justify_center()
                .children(calendar_weeks(
                    view,
                    cx,
                    year,
                    month,
                    days_in_month,
                    first_weekday,
                    &today,
                )),
        )
        .child(
            div().flex().flex_row().justify_end().pt(px(4.)).child(
                theme::flat_button("Limpar")
                    .id("calendar-clear")
                    .debug_selector(|| "calendar-clear".into())
                    .role(Role::Button)
                    .aria_label("Limpar filtro de data")
                    .h(px(22.))
                    .text_size(px(11.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let filter = GalleryFilter {
                            kind: this.filter_kind,
                            format: this.filter_format.clone(),
                            ..Default::default()
                        };
                        let _ = this.cmd_tx.send(UiCommand::UpdateGalleryFilter(filter));
                        this.calendar_open = false;
                        this.calendar.start.clear();
                        this.calendar.end.clear();
                        this.calendar.pending = false;
                        cx.notify();
                    })),
            ),
        )
}

/// Semanas do mês como linhas de altura igual: células de largura igual
/// preenchem o card e as linhas dividem a altura disponível, então o popup
/// se adapta à janela em vez de cortar para fora dela.
fn calendar_weeks(
    view: &RootView,
    cx: &mut Context<RootView>,
    year: i32,
    month: u32,
    days_in_month: usize,
    first_weekday: usize,
    today: &str,
) -> Vec<Div> {
    let row_count = (first_weekday + days_in_month).div_ceil(7);
    (0..row_count)
        .map(|row| {
            let mut line = div()
                .flex()
                .flex_row()
                .flex_1()
                .items_stretch()
                .max_h(px(40.));
            for col in 0..7 {
                let day = (row * 7 + col + 1) as isize - first_weekday as isize;
                if day >= 1 && (day as usize) <= days_in_month {
                    line = line.child(calendar_day(view, cx, year, month, day as u32, today));
                } else {
                    line = line.child(div().flex_1());
                }
            }
            line
        })
        .collect()
}

fn nav_button(
    cx: &mut Context<RootView>,
    id: &'static str,
    aria: &'static str,
    icon: &'static str,
    next: bool,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(aria)
        .size(px(22.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .border_1()
        .border_color(theme::BORDER)
        .child(theme::lucide(icon, theme::TEXT_SECONDARY, 14.))
        .on_click(cx.listener(move |this, _, _, cx| {
            let calendar = &mut this.calendar;
            if next {
                if calendar.view_month == 12 {
                    calendar.view_month = 1;
                    calendar.view_year += 1;
                } else {
                    calendar.view_month += 1;
                }
            } else if calendar.view_month == 1 {
                calendar.view_month = 12;
                calendar.view_year -= 1;
            } else {
                calendar.view_month -= 1;
            }
            cx.notify();
        }))
        .into_any_element()
}

fn calendar_day(
    view: &RootView,
    cx: &mut Context<RootView>,
    year: i32,
    month: u32,
    day: u32,
    today: &str,
) -> AnyElement {
    let iso = format!("{year:04}-{month:02}-{day:02}");
    let selector = format!("calendar-day-{iso}");
    let calendar = &view.calendar;
    let is_today = iso == today;
    let is_selected = !calendar.start.is_empty() && (iso == calendar.start || iso == calendar.end);
    let in_range = !calendar.start.is_empty()
        && !calendar.end.is_empty()
        && iso > calendar.start
        && iso < calendar.end;

    let day_el = div()
        .id(ElementId::Name(SharedString::from(iso.clone())))
        .debug_selector(move || selector)
        .role(Role::Button)
        .aria_label(format!("{day:02}/{month:02}/{year}"))
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .bg(if is_selected {
            theme::ACCENT
        } else if in_range {
            theme::ACCENT_MUTED
        } else {
            gpui::transparent_black()
        })
        .border_1()
        .border_color(if is_today && !is_selected {
            theme::ACCENT
        } else {
            gpui::transparent_black()
        })
        .text_size(px(11.))
        .font_weight(if is_today || is_selected {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(if is_selected {
            theme::ON_ACCENT
        } else {
            theme::TEXT_PRIMARY
        })
        .cursor_pointer();
    // Dia selecionado/em período já está destacado; hover só nos simples.
    let day_el = if is_selected || in_range {
        day_el
    } else {
        day_el.hover(|s| s.bg(theme::SURFACE_HOVER))
    };
    day_el
        .child(day.to_string())
        .on_click(cx.listener(move |this, _, _, cx| {
            select_day(this, &iso);
            cx.notify();
        }))
        .into_any_element()
}

/// Seleção pendente: 1º clique inicia o período, 2º clique o fecha (porta do
/// `CalendarPopup.select-day` em theme.slint).
fn select_day(view: &mut RootView, date: &str) {
    let calendar = &mut view.calendar;
    if !calendar.pending {
        calendar.start = date.to_string();
        calendar.end = date.to_string();
        calendar.pending = true;
    } else if date == calendar.start {
        calendar.pending = false;
    } else if date < calendar.start.as_str() {
        let start = std::mem::take(&mut calendar.start);
        calendar.start = date.to_string();
        calendar.end = start;
        calendar.pending = false;
    } else {
        calendar.end = date.to_string();
        calendar.pending = false;
    }
    let filter = GalleryFilter {
        kind: view.filter_kind,
        format: view.filter_format.clone(),
        date: Some(calendar.start.clone()),
        end_date: Some(calendar.end.clone()),
        ..Default::default()
    };
    let _ = view.cmd_tx.send(UiCommand::UpdateGalleryFilter(filter));
}

fn results_card(view: &RootView, cx: &mut Context<RootView>) -> Div {
    theme::luna_card(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .overflow_hidden()
            .child(sort_row(view, cx))
            .child(div().h(px(1.)).bg(theme::BORDER))
            .when(view.snapshot.gallery_items.is_empty(), |this| {
                this.child(
                    div()
                        .debug_selector(|| "gallery-empty".into())
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.))
                        .text_color(theme::TEXT_MUTED)
                        .child(empty_state_label(view)),
                )
            })
            .when(!view.snapshot.gallery_items.is_empty(), |this| {
                this.child(
                    div()
                        .id("gallery-scroll")
                        .flex_1()
                        .overflow_y_scroll()
                        .children(
                            view.snapshot
                                .gallery_items
                                .iter()
                                .enumerate()
                                .map(|(index, item)| item_row(view, cx, index, item)),
                        ),
                )
            }),
    )
    .flex()
    .flex_col()
    .flex_1()
}

/// Sem filtros ativos a lista vazia é só "ainda não há nada"; com filtros,
/// explica que o filtro é a causa.
fn empty_state_label(view: &RootView) -> &'static str {
    let filtered = view.filter_kind.is_some()
        || view.filter_format.is_some()
        || !view.snapshot.filter_date.is_empty()
        || !view.snapshot.filter_end_date.is_empty();
    if filtered {
        "Nenhuma captura encontrada para os filtros selecionados."
    } else {
        "Nenhuma captura ainda."
    }
}

fn sort_row(view: &RootView, cx: &mut Context<RootView>) -> Div {
    let snap = &view.snapshot;
    div()
        .flex()
        .flex_row()
        // Wraps em janelas estreitas: chips que não cabem caem para a linha
        // de baixo em vez de estourar a janela.
        .flex_wrap()
        .items_center()
        .gap(px(8.))
        .p(px(12.))
        .child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme::TEXT_SECONDARY)
                .child("Ordenar por:"),
        )
        .child(sort_chip(
            snap,
            cx,
            GallerySortField::Recent,
            "Recentes",
            "gallery-sort-recent",
        ))
        .child(sort_chip(
            snap,
            cx,
            GallerySortField::Size,
            "Tamanho",
            "gallery-sort-size",
        ))
        .child(sort_chip(
            snap,
            cx,
            GallerySortField::Duration,
            "Duração",
            "gallery-sort-duration",
        ))
        .child(div().w(px(8.)))
        .child(order_button(snap, cx))
}

fn sort_chip(
    snap: &UiSnapshot,
    cx: &mut Context<RootView>,
    field: GallerySortField,
    label: &'static str,
    id: &'static str,
) -> AnyElement {
    let active = snap.sort_field == field;
    theme::flat_filter_chip(label, active, false)
        .id(id)
        .debug_selector(move || id.to_string())
        .role(Role::Button)
        .aria_label(label)
        .aria_selected(active)
        .on_click(cx.listener(move |this, _, _, cx| {
            let order = this.snapshot.sort_order;
            let _ = this
                .cmd_tx
                .send(UiCommand::UpdateGallerySort { field, order });
            cx.notify();
        }))
        .into_any_element()
}

fn order_button(snap: &UiSnapshot, cx: &mut Context<RootView>) -> AnyElement {
    let desc = snap.sort_order == SortOrder::Desc;
    let (label, aria) = if desc {
        ("Decrescente", "Ordem decrescente")
    } else {
        ("Crescente", "Ordem crescente")
    };
    div()
        .id("gallery-sort-order")
        .debug_selector(|| "gallery-sort-order".into())
        .role(Role::Button)
        .aria_label(aria)
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .border_1()
        .border_color(theme::BORDER)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme::TEXT_SECONDARY)
        .gap(px(4.))
        .hover(|s| s.bg(theme::SURFACE_HOVER))
        .cursor_pointer()
        .child(label)
        .child(theme::lucide(
            if desc { "chevron-down" } else { "chevron-up" },
            theme::ACCENT,
            14.,
        ))
        .on_click(cx.listener(|this, _, _, cx| {
            let order = if this.snapshot.sort_order == SortOrder::Desc {
                SortOrder::Asc
            } else {
                SortOrder::Desc
            };
            let field = this.snapshot.sort_field;
            let _ = this
                .cmd_tx
                .send(UiCommand::UpdateGallerySort { field, order });
            cx.notify();
        }))
        .into_any_element()
}

fn item_row(
    view: &RootView,
    cx: &mut Context<RootView>,
    index: usize,
    item: &GalleryItem,
) -> AnyElement {
    let confirming = !view.snapshot.confirming_delete_path.is_empty()
        && item.path.to_string_lossy().as_ref() == view.snapshot.confirming_delete_path;
    let title = item.title.clone();
    let path = item.path.clone();

    div()
        .id(ElementId::named_usize("gallery-item", index))
        .debug_selector(move || format!("gallery-item-{index}"))
        .h(px(104.))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(16.))
        .px(px(12.))
        .bg(theme::SURFACE)
        .border_b_1()
        .border_color(theme::BORDER)
        .hover(|s| s.bg(theme::SURFACE_HOVER))
        .child(item_thumbnail(item))
        .child(
            div()
                .flex_1()
                .flex_col()
                .gap(px(6.))
                // min_w 0: sem isso o título longo estoura a linha (ver settings.rs).
                .min_w(px(0.))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_ellipsis()
                        .line_clamp(1)
                        .overflow_hidden()
                        .child(title),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(12.))
                        .text_size(px(12.))
                        .child(
                            div()
                                .text_color(theme::TEXT_SECONDARY)
                                .child(item.date_label.clone()),
                        )
                        .child(div().text_color(theme::TEXT_MUTED).child("·"))
                        .child(
                            div()
                                .text_color(theme::TEXT_MUTED)
                                .child(item.size_label.clone()),
                        )
                        .child(div().text_color(theme::TEXT_MUTED).child("·"))
                        .child(
                            div()
                                .text_color(theme::TEXT_MUTED)
                                .child(item.format.to_uppercase()),
                        ),
                ),
        )
        .child(if confirming {
            confirm_actions(cx, &path)
        } else {
            item_actions(cx, index, &path)
        })
        .into_any_element()
}

fn item_actions(cx: &mut Context<RootView>, index: usize, path: &std::path::Path) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(media_button(
            cx,
            format!("gallery-open-{index}"),
            "Abrir",
            "Abrir mídia",
            true,
            false,
            UiCommand::OpenMedia(path.to_path_buf()),
        ))
        .child(media_button(
            cx,
            format!("gallery-delete-{index}"),
            "Excluir",
            "Excluir mídia",
            false,
            false,
            UiCommand::RequestDeleteMedia(path.to_path_buf()),
        ))
}

fn confirm_actions(cx: &mut Context<RootView>, path: &std::path::Path) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::BOLD)
                .text_color(theme::DANGER)
                .child("Excluir?"),
        )
        .child(media_button(
            cx,
            "gallery-confirm-delete".into(),
            "Confirmar",
            "Confirmar exclusão",
            false,
            true,
            UiCommand::ConfirmDeleteMedia(path.to_path_buf()),
        ))
        .child(media_button(
            cx,
            "gallery-cancel-delete".into(),
            "Cancelar",
            "Cancelar exclusão",
            false,
            false,
            UiCommand::CancelDeleteMedia,
        ))
}

fn media_button(
    cx: &mut Context<RootView>,
    id: String,
    label: &'static str,
    aria: &'static str,
    primary: bool,
    danger: bool,
    cmd: UiCommand,
) -> AnyElement {
    // Construído do zero (não flat_button) para que o hover combine com a
    // variante: cinza sobre o azul do "Abrir" seria um erro visual.
    let mut btn = div()
        .h(px(32.))
        .px(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .rounded(px(6.))
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD);
    btn = if primary {
        btn.bg(theme::ACCENT)
            .border_color(theme::ACCENT)
            .text_color(theme::ON_ACCENT)
            .hover(|s| s.bg(theme::ACCENT_HOVER))
    } else if danger {
        btn.bg(theme::DANGER_MUTED)
            .border_color(theme::DANGER)
            .text_color(theme::DANGER)
            .hover(|s| s.bg(theme::DANGER_MUTED_HOVER))
    } else {
        btn.bg(theme::SURFACE)
            .border_color(theme::BORDER)
            .text_color(theme::TEXT_PRIMARY)
            .hover(|s| s.bg(theme::SURFACE_HOVER))
    };
    btn.id(ElementId::Name(SharedString::from(id.clone())))
        .debug_selector(move || id)
        .role(Role::Button)
        .aria_label(aria)
        .cursor_pointer()
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            let _ = this.cmd_tx.send(cmd.clone());
            cx.notify();
        }))
        .into_any_element()
}

fn item_thumbnail(item: &GalleryItem) -> Div {
    let is_clip = item.kind == MediaKind::Clip;
    // shortcut: thumbnail só quando o arquivo já foi extraído pelo probe; senão placeholder com o formato
    let thumb = item.thumb_path.as_deref().filter(|path| path.is_file());
    div()
        .relative()
        .w(px(156.))
        .h(px(88.))
        .bg(theme::BACKGROUND)
        .rounded(px(4.))
        .overflow_hidden()
        .when_some(thumb, |this, path| {
            this.child(
                img(path.to_path_buf())
                    .object_fit(ObjectFit::Cover)
                    .size_full(),
            )
        })
        .when(thumb.is_none(), |this| {
            this.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(4.))
                    .child(theme::lucide("image-off", theme::TEXT_MUTED, 20.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::TEXT_MUTED)
                            .child(item.format.to_uppercase()),
                    ),
            )
        })
        .child(
            div().absolute().left(px(4.)).top(px(4.)).child(
                theme::pill_badge(item.kind.label())
                    .bg(if is_clip {
                        theme::ACCENT
                    } else {
                        theme::SURFACE_ELEVATED
                    })
                    .text_color(if is_clip {
                        theme::ON_ACCENT
                    } else {
                        theme::TEXT_PRIMARY
                    }),
            ),
        )
        .child(
            div()
                .absolute()
                .right(px(4.))
                .bottom(px(4.))
                .child(theme::pill_badge(item.duration_label.clone())),
        )
}
