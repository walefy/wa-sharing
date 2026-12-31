use super::bitrate::Bitrate;
use anyhow::{Context, Result};
use gst::prelude::*;
use std::{
    sync::Mutex,
    thread::sleep,
    time::{Duration, Instant},
};

const SPEED: f64 = 2.5;
const TOLERANCE: Duration = Duration::from_millis(2);
const MAX_WAITING_FRAMES: u32 = 3;

pub fn spread_packets(
    packets: &gst::Element,
    frames: &gst::Element,
    bitrate: Bitrate,
) -> Result<()> {
    let pacer = Mutex::new(Pacer::new(Instant::now()));
    let frames = frames.clone();
    packets.static_pad("src").context("pad")?.add_probe(
        gst::PadProbeType::BUFFER,
        move |_, info| {
            let bytes = info.buffer().map_or(0, |packet| packet.size());
            let is_late = frames.property::<u32>("current-level-buffers") > MAX_WAITING_FRAMES;
            let wait = pacer
                .lock()
                .unwrap()
                .send(bytes, bitrate.kbps(), Instant::now());
            if !is_late && wait > TOLERANCE {
                sleep(wait);
            }
            gst::PadProbeReturn::Ok
        },
    );
    Ok(())
}

struct Pacer {
    free_at: Instant,
}

impl Pacer {
    fn new(now: Instant) -> Self {
        Self { free_at: now }
    }

    fn send(&mut self, bytes: usize, kbps: u32, now: Instant) -> Duration {
        let wait = self.free_at.saturating_duration_since(now);
        let bits = bytes as f64 * 8.0;
        let transmission = bits / (f64::from(kbps) * 1000.0 * SPEED);
        self.free_at = self.free_at.max(now) + Duration::from_secs_f64(transmission);
        wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_takes_less_than_the_time_until_the_next() {
        let start = Instant::now();
        let mut pacer = Pacer::new(start);
        let packets = 50_000_000 / 8 / 60 / 1200;
        let waits: Vec<_> = (0..packets)
            .map(|_| pacer.send(1200, 50_000, start))
            .collect();
        assert_eq!(waits[0], Duration::ZERO);
        assert!(waits.is_sorted());
        let last = waits.last().unwrap().as_millis();
        assert!((5..8).contains(&last), "{last}");
    }

    #[test]
    fn a_pause_does_not_save_up_a_burst() {
        let start = Instant::now();
        let mut pacer = Pacer::new(start);
        let later = start + Duration::from_secs(1);
        pacer.send(1200, 10_000, later);
        assert!(pacer.send(1200, 10_000, later) > Duration::ZERO);
    }
}
