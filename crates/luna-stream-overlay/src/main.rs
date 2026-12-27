//! HUD in-game: cartão Wayland layer-shell one-shot.
//!
//! Lê um `OverlayRequest` JSON do stdin (evento + aparência), anima a entrada e a
//! saída quando configurado, mantém o cartão visível pelo tempo escolhido e encerra.
//! Sem processo residente e sem GPU.

use std::io::Read;
use std::time::{Duration, Instant};

use luna_stream_overlay::OverlayRequest;

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    // O scan de fontes do sistema roda em paralelo ao setup do Wayland.
    std::thread::spawn(luna_stream_overlay::preload_fonts);

    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        return;
    }
    let Ok(request) = parse_request(&input) else {
        return;
    };

    // Compositor travado não pode deixar o processo da HUD vivo.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(10));
        std::process::exit(0);
    });

    if let Err(e) = imp::show(&request) {
        eprintln!("luna-stream-overlay: {e}");
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_request(input: &str) -> Result<OverlayRequest, serde_json::Error> {
    serde_json::from_str(input.trim())
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;

    use smithay_client_toolkit::{
        compositor::{CompositorHandler, CompositorState},
        delegate_compositor, delegate_layer, delegate_output, delegate_registry, delegate_shm,
        output::{OutputHandler, OutputState},
        registry::{ProvidesRegistryState, RegistryState},
        registry_handlers,
        shell::{
            WaylandSurface,
            wlr_layer::{
                Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
                LayerSurfaceConfigure,
            },
        },
        shm::{Shm, ShmHandler, slot::SlotPool},
    };
    use wayland_client::{
        Connection, Dispatch, QueueHandle,
        globals::registry_queue_init,
        protocol::{wl_output, wl_region, wl_shm, wl_surface},
    };

    const WIDTH: u32 = 280;
    const HEIGHT: u32 = 56;
    const MARGIN: i32 = 20;
    const FRAME_MS: u64 = 16;
    const ENTER_FRAMES: u32 = 10;
    const EXIT_FRAMES: u32 = 8;

    struct App {
        registry_state: RegistryState,
        output_state: OutputState,
        shm: Shm,
        pool: SlotPool,
        layer: LayerSurface,
        configured: bool,
        closed: bool,
        request: OverlayRequest,
    }

    pub fn show(request: &OverlayRequest) -> Result<(), Box<dyn std::error::Error>> {
        let conn = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
        let qh = queue.handle();

        let compositor_state = CompositorState::bind(&globals, &qh)?;
        let shm = Shm::bind(&globals, &qh)?;
        // Sem zwlr_layer_shell_v1 (GNOME/X11) a HUD não tem como aparecer.
        let Ok(layer_shell) = LayerShell::bind(&globals, &qh) else {
            return Ok(());
        };

        let surface = compositor_state.create_surface(&qh);
        let layer = layer_shell.create_layer_surface(
            &qh,
            surface,
            Layer::Overlay,
            Some("luna-stream-overlay"),
            None,
        );
        layer.set_anchor(Anchor::TOP | Anchor::RIGHT);
        layer.set_margin(0, 0, MARGIN, MARGIN);
        layer.set_size(WIDTH, HEIGHT);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_exclusive_zone(-1);

        // Região de input vazia: HUD 100% click-through.
        let region = compositor_state.wl_compositor().create_region(&qh, ());
        layer.set_input_region(Some(&region));
        region.destroy();

        layer.commit();

        let pool = SlotPool::new((WIDTH * HEIGHT * 4) as usize, &shm)?;
        let mut app = App {
            registry_state: RegistryState::new(&globals),
            output_state: OutputState::new(&globals, &qh),
            shm,
            pool,
            layer,
            configured: false,
            closed: false,
            request: request.clone(),
        };

        while !app.configured && !app.closed {
            queue.blocking_dispatch(&mut app)?;
        }
        if app.configured && !app.closed {
            let animated = app.request.appearance.animation_enabled;
            if animated {
                for i in 1..=ENTER_FRAMES {
                    let started = Instant::now();
                    app.present(&conn, i as f32 / ENTER_FRAMES as f32)?;
                    let _ = queue.dispatch_pending(&mut app);
                    sleep_frame(started);
                }
            } else {
                app.present(&conn, 1.0)?;
                let _ = queue.dispatch_pending(&mut app);
            }

            std::thread::sleep(app.request.appearance.visible_duration());

            if animated {
                // Saída mais curta: o ease-out faz o cartão pairar e sumir rápido no fim.
                for i in (0..EXIT_FRAMES).rev() {
                    let started = Instant::now();
                    app.present(&conn, i as f32 / EXIT_FRAMES as f32)?;
                    let _ = queue.dispatch_pending(&mut app);
                    sleep_frame(started);
                }
            }
        }
        conn.flush()?;
        Ok(())
    }

    // Desconta o tempo de raster/commit para o período de frame não escorregar.
    fn sleep_frame(started: Instant) {
        let frame = Duration::from_millis(FRAME_MS);
        let elapsed = started.elapsed();
        if elapsed < frame {
            std::thread::sleep(frame - elapsed);
        }
    }

    impl App {
        // Um buffer novo por quadro: nunca reescreve memória que o compositor ainda possui.
        fn present(
            &mut self,
            conn: &Connection,
            progress: f32,
        ) -> Result<(), Box<dyn std::error::Error>> {
            let frame = luna_stream_overlay::render_overlay_frame(
                &self.request.event,
                &self.request.appearance,
                progress,
            );
            let Ok((buffer, canvas)) = self.pool.create_buffer(
                WIDTH as i32,
                HEIGHT as i32,
                (WIDTH * 4) as i32,
                wl_shm::Format::Argb8888,
            ) else {
                return Ok(());
            };
            if canvas.len() < frame.len() {
                return Ok(());
            }
            canvas[..frame.len()].copy_from_slice(&frame);

            self.layer
                .wl_surface()
                .damage_buffer(0, 0, WIDTH as i32, HEIGHT as i32);
            if buffer.attach_to(self.layer.wl_surface()).is_err() {
                return Ok(());
            }
            self.layer.commit();
            conn.flush()?;
            Ok(())
        }
    }

    impl LayerShellHandler for App {
        fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
            self.closed = true;
        }

        fn configure(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: &LayerSurface,
            _: LayerSurfaceConfigure,
            _: u32,
        ) {
            self.configured = true;
        }
    }

    impl ShmHandler for App {
        fn shm_state(&mut self) -> &mut Shm {
            &mut self.shm
        }
    }

    impl OutputHandler for App {
        fn output_state(&mut self) -> &mut OutputState {
            &mut self.output_state
        }

        fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

        fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {
        }

        fn output_destroyed(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: wl_output::WlOutput,
        ) {
        }
    }

    impl CompositorHandler for App {
        fn scale_factor_changed(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: &wl_surface::WlSurface,
            _: i32,
        ) {
        }

        fn transform_changed(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: &wl_surface::WlSurface,
            _: wl_output::Transform,
        ) {
        }

        fn frame(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: &wl_surface::WlSurface,
            _: u32,
        ) {
        }

        fn surface_enter(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: &wl_surface::WlSurface,
            _: &wl_output::WlOutput,
        ) {
        }

        fn surface_leave(
            &mut self,
            _: &Connection,
            _: &QueueHandle<Self>,
            _: &wl_surface::WlSurface,
            _: &wl_output::WlOutput,
        ) {
        }
    }

    impl ProvidesRegistryState for App {
        fn registry(&mut self) -> &mut RegistryState {
            &mut self.registry_state
        }

        registry_handlers![OutputState];
    }

    impl Dispatch<wl_region::WlRegion, ()> for App {
        fn event(
            _: &mut Self,
            _: &wl_region::WlRegion,
            _: wl_region::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    delegate_compositor!(App);
    delegate_output!(App);
    delegate_shm!(App);
    delegate_layer!(App);
    delegate_registry!(App);
}

#[cfg(test)]
mod tests {
    use super::*;
    use luna_stream_overlay::{OverlayAnimationStyle, OverlaySpeed, OverlayTextSize};

    #[test]
    fn parse_request_uses_appearance() {
        let json = r#"{
            "event": {"kind": "ClipSaved", "title": "Clipe salvo", "subtitle": "clipe.mp4"},
            "appearance": {"speed": "slow", "text_size": "large", "animation_enabled": true, "animation_style": "fade"}
        }"#;
        let request = parse_request(json).expect("JSON válido");
        assert_eq!(request.event.title, "Clipe salvo");
        assert_eq!(request.appearance.speed, OverlaySpeed::Slow);
        assert_eq!(request.appearance.text_size, OverlayTextSize::Large);
        assert!(request.appearance.animation_enabled);
        assert_eq!(
            request.appearance.animation_style,
            OverlayAnimationStyle::Fade
        );

        assert!(parse_request("{not-json").is_err());
    }
}
