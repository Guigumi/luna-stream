//! Auditoria de layout multi-tamanho (revisão visual de 2026-12-20, fase 1).
//! Abre o RootView real em 3 tamanhos de janela e verifica se elementos
//! críticos (abas, ações, overlays) jamais saem dos bounds da janela.
//! Vira a trava de regressão da fase 4: falhar aqui = quebra de resize.

use gpui::{Modifiers, Point, Size, TestAppContext, VisualTestContext, prelude::*, px};
use luna_stream_ui::app::{RootView, Tab};
use luna_stream_ui::gallery::{GalleryItem, MediaKind};
use luna_stream_ui::supervisor::{UiCommand, UiSnapshot};
use tokio::sync::mpsc;

const SIZES: [(f32, f32); 3] = [(400.0, 520.0), (480.0, 580.0), (720.0, 900.0)];
const EPS: f32 = 1.5;

async fn open_root(
    cx: &mut TestAppContext,
) -> (
    gpui::WindowHandle<RootView>,
    mpsc::UnboundedReceiver<UiCommand>,
) {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<UiCommand>();
    let window = cx
        .update(move |cx| {
            cx.open_window(Default::default(), move |_, cx| {
                cx.new(|_| RootView::new(cmd_tx.clone()))
            })
        })
        .await
        .unwrap();
    (window, cmd_rx)
}

fn resize(vcx: &mut VisualTestContext, window: &gpui::WindowHandle<RootView>, w: f32, h: f32) {
    vcx.simulate_window_resize(**window, Size::new(px(w), px(h)));
    vcx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("elemento '{selector}' não renderizado"));
    let center: Point<gpui::Pixels> = bounds.center();
    cx.simulate_click(center, Modifiers::none());
}

fn check(
    window: &gpui::WindowHandle<RootView>,
    cx: &mut VisualTestContext,
    label: &str,
    selectors: &[&'static str],
    out: &mut Vec<String>,
) {
    let size = window
        .update(cx, |_, w, _| w.bounds().size)
        .unwrap_or_else(|_| Size::default());
    for sel in selectors {
        match cx.debug_bounds(sel) {
            None => out.push(format!("[{label}] '{sel}': NÃO RENDERIZADO")),
            Some(b) => {
                let (x, y) = (b.origin.x.as_f32(), b.origin.y.as_f32());
                let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
                if x < -EPS
                    || y < -EPS
                    || x + w > size.width.as_f32() + EPS
                    || y + h > size.height.as_f32() + EPS
                {
                    out.push(format!(
                        "[{label}] '{sel}': ({x:.0},{y:.0}) {w:.0}x{h:.0} fora da janela {:?}",
                        size
                    ));
                }
            }
        }
    }
}

fn item(i: usize, long: bool) -> GalleryItem {
    GalleryItem {
        path: format!("/tmp/clip-{i}.mp4").into(),
        file_name: format!("clip-{i}.mp4"),
        title: if long {
            "Título de clip bem longo que não cabe em card pequeno".into()
        } else {
            format!("Clip {i}")
        },
        kind: MediaKind::Clip,
        format: "mp4".into(),
        year: 2026,
        month: 5,
        day: 15,
        date_label: "15/05/2026".into(),
        size_bytes: 100 * 1024 * 1024,
        size_label: "100 MB".into(),
        duration_ms: 65_000,
        duration_label: "01:05".into(),
        sort_timestamp_ms: i as u128,
        thumb_path: None,
        probed: true,
    }
}

/// Maio de 2026: dia 1 cai na sexta → mês de 6 linhas no grid com domingo
/// como primeiro dia (pior caso de altura para o popup do calendário).
fn busy_snapshot() -> UiSnapshot {
    UiSnapshot {
        recording: true,
        record_paused: false,
        record_status_label: "12:34 · 500 MB".into(),
        replay_active: true,
        can_save_clip: true,
        last_saved_label: "Salvo: Clip_2026-12-20_001.mp4".into(),
        recent_items: vec![item(0, true), item(1, true), item(2, false)],
        gallery_items: vec![item(0, false), item(1, false)],
        current_year: 2026,
        current_month: 5,
        current_day: 15,
        ..Default::default()
    }
}

#[gpui::test]
async fn critical_elements_stay_within_window_at_every_size(cx: &mut TestAppContext) {
    let mut violations: Vec<String> = Vec::new();

    for (w, h) in SIZES {
        let (window, _cmd_rx) = open_root(cx).await;
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        resize(&mut vcx, &window, w, h);
        let label = format!("{w}x{h}");

        // Home ocupada (gravando + recentes com título longo).
        window
            .update(&mut vcx, |view, _, cx| {
                view.active_tab = Tab::Home;
                view.apply_snapshot(busy_snapshot());
                cx.notify();
            })
            .unwrap();
        vcx.run_until_parked();
        // Itens recentes ficam DENTRO do conteúdo rolável da home: abaixo da
        // dobra em janelas baixas é por design (alcança por rolagem), então
        // não entram na checagem de contenção.
        check(
            &window,
            &mut vcx,
            &format!("{label}/home"),
            &[
                "tab-home",
                "tab-gallery",
                "tab-settings",
                "home-save-clip",
                "home-record-status",
            ],
            &mut violations,
        );

        // Galeria com itens.
        window
            .update(&mut vcx, |view, _, cx| {
                view.active_tab = Tab::Gallery;
                cx.notify();
            })
            .unwrap();
        vcx.run_until_parked();
        check(
            &window,
            &mut vcx,
            &format!("{label}/gallery"),
            &[
                "tab-home",
                "gallery-filters",
                "gallery-item-0",
                "gallery-sort-order",
            ],
            &mut violations,
        );

        // Menu de filtros aberto.
        click(&mut vcx, "gallery-filters");
        check(
            &window,
            &mut vcx,
            &format!("{label}/gallery-menu"),
            &["gallery-filter-menu", "gallery-filter-close"],
            &mut violations,
        );

        // Calendário aberto em mês de 6 linhas (pior caso de altura). O menu
        // de filtros é preso à janela e rola internamente; então o critério é:
        // menu contido em TODOS os tamanhos + popup renderizado; a contenção
        // dos internals só vale onde o menu cabe sem rolagem (h >= 700).
        click(&mut vcx, "gallery-date-trigger");
        check(
            &window,
            &mut vcx,
            &format!("{label}/gallery-calendar"),
            &["gallery-filter-menu", "gallery-date-trigger"],
            &mut violations,
        );
        if vcx.debug_bounds("calendar-popup").is_none() {
            violations.push(format!(
                "[{label}/gallery-calendar] 'calendar-popup': NÃO RENDERIZADO"
            ));
        }
        if h >= 700.0 {
            check(
                &window,
                &mut vcx,
                &format!("{label}/gallery-calendar"),
                &["calendar-clear", "calendar-day-2026-05-15"],
                &mut violations,
            );
        }

        // Aba Ajustes (conteúdo rola dentro de container — só o chrome importa).
        window
            .update(&mut vcx, |view, _, cx| {
                view.active_tab = Tab::Settings;
                cx.notify();
            })
            .unwrap();
        vcx.run_until_parked();
        check(
            &window,
            &mut vcx,
            &format!("{label}/settings"),
            &["tab-home", "tab-gallery", "tab-settings", "settings-gear"],
            &mut violations,
        );

        // Popout aberto (card fixo 456×556 — suspeito em janelas menores).
        click(&mut vcx, "settings-gear");
        check(
            &window,
            &mut vcx,
            &format!("{label}/popout"),
            &["settings-popout-card", "settings-popout-close"],
            &mut violations,
        );
    }

    if !violations.is_empty() {
        println!(
            "LAYOUT AUDIT — {} violação(ões):\n{}",
            violations.len(),
            violations.join("\n")
        );
    }
    assert!(
        violations.is_empty(),
        "auditoria de layout encontrou {} violação(ões)",
        violations.len()
    );
}

#[gpui::test]
async fn popout_survives_live_resize(cx: &mut TestAppContext) {
    let (window, _cmd_rx) = open_root(cx).await;
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    resize(&mut vcx, &window, 480.0, 580.0);

    let mut violations: Vec<String> = Vec::new();
    click(&mut vcx, "settings-gear");
    vcx.run_until_parked();

    // O cenário exato da reclamação: overlay aberto enquanto redimensiona.
    resize(&mut vcx, &window, 400.0, 520.0);
    check(
        &window,
        &mut vcx,
        "resize-480x580→400x520/popout",
        &["settings-popout-card", "settings-popout-close"],
        &mut violations,
    );

    resize(&mut vcx, &window, 720.0, 900.0);
    check(
        &window,
        &mut vcx,
        "resize→720x900/popout",
        &["settings-popout-card", "settings-popout-close"],
        &mut violations,
    );

    if !violations.is_empty() {
        println!(
            "LAYOUT AUDIT (resize ao vivo) — {} violação(ões):\n{}",
            violations.len(),
            violations.join("\n")
        );
    }
    assert!(
        violations.is_empty(),
        "auditoria de resize ao vivo encontrou {} violação(ões)",
        violations.len()
    );
}
