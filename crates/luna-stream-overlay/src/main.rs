//! HUD in-game: cartão Wayland layer-shell one-shot.
//!
//! Lê um `OverlayEvent` JSON do stdin, mostra o cartão acima de janelas em tela
//! cheia por 2,5 s e encerra. Sem processo residente e sem GPU.

use std::io::Read;
use std::time::Duration;

use luna_stream_overlay::{OverlayAppearance, OverlayEvent};

const SHOW_MS: u64 = 2500;

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    let mut input = String::new();
    if std::io::stdin().read_to_string(&mut input).is_err() {
        return;
    }
    let Ok(event) = serde_json::from_str::<OverlayEvent>(input.trim()) else {
        return;
    };

    // Compositor travado não pode deixar o processo da HUD vivo.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(10));
        std::process::exit(0);
    });

    if let Err(e) = imp::show(&event) {
        eprintln!("luna-stream-overlay: {e}");
    }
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

    struct App {
        registry_state: RegistryState,
        output_state: OutputState,
        shm: Shm,
        pool: SlotPool,
        layer: LayerSurface,
        configured: bool,
        closed: bool,
        event: OverlayEvent,
    }

    pub fn show(event: &OverlayEvent) -> Result<(), Box<dyn std::error::Error>> {
        let conn = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<App>(&conn)?;
        let qh = queue.handle();

        let compositor_state = CompositorState::bind(&globals, &qh)?;
        let shm = Shm::bind(&globals, &qh)?;
        // Sem zwlr_layer_shell_v1 (GNOME/X11) o fallback fica com o toast da UI.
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
        layer.set_margin(MARGIN, MARGIN, MARGIN, MARGIN);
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
            event: event.clone(),
        };

        while !app.configured && !app.closed {
            queue.blocking_dispatch(&mut app)?;
        }
        if app.configured {
            std::thread::sleep(Duration::from_millis(SHOW_MS));
        }
        conn.flush()?;
        Ok(())
    }

    impl LayerShellHandler for App {
        fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
            self.closed = true;
        }

        fn configure(
            &mut self,
            conn: &Connection,
            _: &QueueHandle<Self>,
            _: &LayerSurface,
            _: LayerSurfaceConfigure,
            _: u32,
        ) {
            if self.configured {
                return;
            }
            let frame = luna_stream_overlay::render_overlay_frame(
                &self.event,
                &OverlayAppearance::default(),
                1.0,
            );
            let Ok((buffer, canvas)) = self.pool.create_buffer(
                WIDTH as i32,
                HEIGHT as i32,
                (WIDTH * 4) as i32,
                wl_shm::Format::Argb8888,
            ) else {
                return;
            };
            if canvas.len() < frame.len() {
                return;
            }
            canvas[..frame.len()].copy_from_slice(&frame);

            self.layer
                .wl_surface()
                .damage_buffer(0, 0, WIDTH as i32, HEIGHT as i32);
            if buffer.attach_to(self.layer.wl_surface()).is_err() {
                return;
            }
            self.layer.commit();
            // Sem flush o compositor só veria o cartão no encerramento do processo.
            let _ = conn.flush();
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

        fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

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
