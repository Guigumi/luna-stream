//! Daemon de captura e gravação nativo Luna Stream.

#[cfg(not(unix))]
compile_error!(
    "luna-streamd requer Unix (portal XDG, PipeWire); suporte Windows planejado para o marco W2"
);

pub mod audio;
pub mod capabilities;
pub mod encoder;
pub mod handlers;
pub mod media_probe;
pub mod muxer;
pub mod naming;
pub mod pipeline;
pub mod replay_buffer;
pub mod session;
pub mod sync;
pub mod token_store;

#[cfg(unix)]
pub mod hotkey;
#[cfg(unix)]
pub mod portal;
#[cfg(unix)]
pub mod server;
#[cfg(unix)]
pub mod socket;
