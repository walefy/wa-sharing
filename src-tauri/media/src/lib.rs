mod arrivals;
mod bus;
mod codecs;
mod congestion;
mod host;
mod player;
mod quality;
pub mod stun;
mod webrtc;

pub use codecs::{Benchmark, best_decoder, best_encoder};
pub use gst_webrtc::WebRTCPeerConnectionState as PeerState;
pub use host::Host;
pub use player::{Player, has_sound_output, sound_output};
pub use quality::Quality;

use tokio::sync::mpsc;

#[derive(Debug)]
pub enum MediaEvent {
    Ended(Option<String>),
    Peer { id: u64, state: PeerState },
}

pub type Events = mpsc::UnboundedSender<MediaEvent>;
