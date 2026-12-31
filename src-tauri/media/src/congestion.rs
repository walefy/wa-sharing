use std::{collections::VecDeque, time::Duration};

const WINDOW: Duration = Duration::from_secs(1);
const BASELINE_LIFETIME: Duration = Duration::from_secs(15);
const CLOCK_JUMP_MS: f64 = 10_000.0;

const HIGH_DELAY_MS: f64 = 60.0;
const SEVERE_DELAY_MS: f64 = 300.0;
const STANDING_DELAY_MS: f64 = 20.0;
const STANDING_TIME: Duration = Duration::from_millis(150);
const LOW_DELAY_MS: f64 = 15.0;
const OVERFLOW_DELAY_MS: f64 = 15.0;
const HIGH_LOSS: f64 = 0.10;
const LOW_LOSS: f64 = 0.03;

const REDUCTION_INTERVAL: Duration = Duration::from_millis(400);
const CALM_BEFORE_GROWTH: Duration = Duration::from_millis(1500);
const GROWTH_INTERVAL: Duration = Duration::from_millis(500);
const FIRST_GROWTH: f64 = 1.10;
const GROWTH: f64 = 1.06;
const CAREFUL_GROWTH: f64 = 1.005;
const NEAR_CEILING: f64 = 0.88;
const ABOVE_CEILING: f64 = 1.1;
const REDUCED_SHARE: f64 = 0.8;
const DRAINING_SHARE: f64 = 0.5;
const MIN_USAGE_TO_GROW: f64 = 0.5;

#[derive(Clone, Copy, Debug)]
pub struct Packet {
    pub sent: Duration,
    pub received: Option<Duration>,
    pub bytes: u32,
}

pub struct RateControl {
    kbps: f64,
    limits: (f64, f64),
    ceiling: Option<f64>,
    recent: VecDeque<Packet>,
    baseline: Baseline,
    queued_since: Option<Duration>,
    last_reduction: Duration,
    last_growth: Duration,
}

impl RateControl {
    pub fn new(start_kbps: u32, min_kbps: u32, max_kbps: u32) -> Self {
        Self {
            kbps: start_kbps.into(),
            limits: (min_kbps.into(), max_kbps.into()),
            ceiling: None,
            recent: VecDeque::new(),
            baseline: Baseline::default(),
            queued_since: None,
            last_reduction: Duration::ZERO,
            last_growth: Duration::ZERO,
        }
    }

    pub fn report(&mut self, packets: &[Packet]) -> u32 {
        let Some(now) = packets.last().map(|packet| packet.sent) else {
            return self.kbps as u32;
        };
        self.remember(packets, now);
        let delay = self.baseline.queueing_delay(packets, now);
        let loss = self.loss();

        let is_overflowing = delay > OVERFLOW_DELAY_MS && loss > LOW_LOSS;
        let is_congested =
            delay > HIGH_DELAY_MS || is_overflowing || self.has_standing_queue(delay, now);
        if is_congested || loss > HIGH_LOSS {
            self.reduce(delay, loss, is_congested, now);
        } else if delay < LOW_DELAY_MS && loss < LOW_LOSS {
            self.grow(now);
        }
        self.kbps = self.kbps.clamp(self.limits.0, self.limits.1);
        self.kbps as u32
    }

    fn has_standing_queue(&mut self, delay: f64, now: Duration) -> bool {
        if delay < STANDING_DELAY_MS {
            self.queued_since = None;
            return false;
        }
        now >= *self.queued_since.get_or_insert(now) + STANDING_TIME
    }

    fn remember(&mut self, packets: &[Packet], now: Duration) {
        self.recent.extend(packets);
        while let Some(oldest) = self.recent.front()
            && oldest.sent + WINDOW < now
        {
            self.recent.pop_front();
        }
    }

    fn reduce(&mut self, delay: f64, loss: f64, is_congested: bool, now: Duration) {
        if now < self.last_reduction + REDUCTION_INTERVAL {
            return;
        }
        self.last_reduction = now;
        if is_congested {
            self.ceiling = Some(self.delivered_kbps());
        }
        let target = if delay > SEVERE_DELAY_MS {
            self.delivered_kbps() * DRAINING_SHARE
        } else if is_congested {
            self.delivered_kbps() * REDUCED_SHARE
        } else {
            self.kbps * (1.0 - loss / 2.0)
        };
        self.kbps = self.kbps.min(target);
    }

    fn grow(&mut self, now: Duration) {
        let is_calm = now >= self.last_reduction + CALM_BEFORE_GROWTH;
        let is_time = now >= self.last_growth + GROWTH_INTERVAL;
        let is_in_use = self.delivered_kbps() > self.kbps * MIN_USAGE_TO_GROW;
        if is_calm && is_time && is_in_use {
            self.last_growth = now;
            self.kbps *= self.growth();
        }
    }

    fn growth(&mut self) -> f64 {
        let has_never_been_reduced = self.last_reduction.is_zero();
        if has_never_been_reduced {
            return FIRST_GROWTH;
        }
        let Some(ceiling) = self.ceiling else {
            return GROWTH;
        };
        if self.kbps > ceiling * ABOVE_CEILING {
            self.ceiling = None;
        }
        if self.kbps < ceiling * NEAR_CEILING {
            GROWTH
        } else {
            CAREFUL_GROWTH
        }
    }

    fn loss(&self) -> f64 {
        let lost = self
            .recent
            .iter()
            .filter(|packet| packet.received.is_none())
            .count();
        lost as f64 / self.recent.len().max(1) as f64
    }

    fn delivered_kbps(&self) -> f64 {
        let received = || self.recent.iter().filter_map(|packet| packet.received);
        let (Some(first), Some(last)) = (received().min(), received().max()) else {
            return 0.0;
        };
        let bytes: u32 = self
            .recent
            .iter()
            .filter(|packet| packet.received.is_some())
            .map(|packet| packet.bytes)
            .sum();
        let seconds = (last - first).as_secs_f64().max(0.1);
        f64::from(bytes) * 8.0 / 1000.0 / seconds
    }
}

#[derive(Default)]
struct Baseline {
    current: Option<f64>,
    previous: Option<f64>,
    started: Duration,
}

impl Baseline {
    fn queueing_delay(&mut self, packets: &[Packet], now: Duration) -> f64 {
        let Some(travel) = shortest_travel_ms(packets) else {
            return 0.0;
        };
        let jumped = self
            .lowest()
            .is_some_and(|lowest| (travel - lowest).abs() > CLOCK_JUMP_MS);
        if jumped {
            *self = Self::default();
        }
        if now > self.started + BASELINE_LIFETIME {
            self.previous = self.current.take();
            self.started = now;
        }
        self.current = Some(self.current.map_or(travel, |lowest| lowest.min(travel)));
        travel - self.lowest().unwrap_or(travel)
    }

    fn lowest(&self) -> Option<f64> {
        match (self.current, self.previous) {
            (Some(current), Some(previous)) => Some(current.min(previous)),
            (current, previous) => current.or(previous),
        }
    }
}

fn shortest_travel_ms(packets: &[Packet]) -> Option<f64> {
    packets
        .iter()
        .filter_map(|packet| {
            let received = packet.received?.as_secs_f64();
            Some((received - packet.sent.as_secs_f64()) * 1000.0)
        })
        .min_by(f64::total_cmp)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 60.0;
    const PACKET_BYTES: u32 = 1200;

    struct Link {
        kbps: f64,
        loss_every: usize,
        time: f64,
        free_at: f64,
        sent: usize,
    }

    impl Link {
        fn new(kbps: f64) -> Self {
            Self {
                kbps,
                loss_every: usize::MAX,
                time: 0.0,
                free_at: 0.0,
                sent: 0,
            }
        }

        fn send_for(&mut self, seconds: f64, control: &mut RateControl) -> (u32, f64) {
            let end = self.time + seconds;
            let mut kbps = control.kbps as u32;
            while self.time < end {
                let bytes = f64::from(kbps) * 1000.0 / 8.0 * FRAME;
                let count = (bytes / f64::from(PACKET_BYTES)).ceil() as usize;
                let packets: Vec<Packet> = (0..count).map(|_| self.send_packet()).collect();
                kbps = control.report(&packets);
                self.time += FRAME;
            }
            (kbps, (self.free_at - self.time).max(0.0) * 1000.0)
        }

        fn send_packet(&mut self) -> Packet {
            self.sent += 1;
            let transmission = f64::from(PACKET_BYTES) * 8.0 / 1000.0 / self.kbps;
            self.free_at = self.free_at.max(self.time) + transmission;
            let is_lost = self.sent.is_multiple_of(self.loss_every);
            Packet {
                sent: Duration::from_secs_f64(100.0 + self.time),
                received: (!is_lost).then(|| Duration::from_secs_f64(5.0 + self.free_at)),
                bytes: PACKET_BYTES,
            }
        }
    }

    fn control() -> RateControl {
        RateControl::new(4_000, 1_000, 10_000)
    }

    #[test]
    fn reaches_the_maximum_on_a_fast_link() {
        let (kbps, queue) = Link::new(50_000.0).send_for(20.0, &mut control());
        assert_eq!(kbps, 10_000);
        assert!(queue < 20.0, "{queue}");
    }

    #[test]
    fn stays_below_a_slow_link() {
        for capacity in [2_000.0, 5_000.0, 8_000.0] {
            let (kbps, queue) = Link::new(capacity).send_for(40.0, &mut control());
            println!("{capacity}: {kbps} kbps, fila {queue:.0} ms");
            assert!(f64::from(kbps) > capacity * 0.45);
            assert!(queue < 200.0, "{queue}");
        }
    }

    #[test]
    fn reaches_the_sharpest_level_quickly() {
        let mut control = RateControl::new(4_000, 1_000, 50_000);
        let (kbps, queue) = Link::new(200_000.0).send_for(16.0, &mut control);
        assert_eq!(kbps, 50_000);
        assert!(queue < 20.0, "{queue}");
    }

    #[test]
    fn the_sharpest_level_does_not_flood_a_slower_link() {
        for capacity in [5_000.0, 12_000.0, 20_000.0, 35_000.0] {
            let mut control = RateControl::new(4_000, 1_000, 50_000);
            let mut link = Link::new(capacity);
            let mut worst: f64 = 0.0;
            for _ in 0..400 {
                worst = worst.max(link.send_for(0.1, &mut control).1);
            }
            let kbps = control.kbps;
            println!("{capacity}: {kbps:.0} kbps, pior fila {worst:.0} ms");
            assert!(kbps > capacity * 0.45);
            assert!(worst < 300.0, "{worst}");
        }
    }

    #[test]
    fn a_short_queue_is_noticed_before_packets_are_lost() {
        let mut control = RateControl::new(10_000, 1_000, 50_000);
        let mut link = Link::new(8_000.0);
        let mut worst: f64 = 0.0;
        for _ in 0..20 {
            worst = worst.max(link.send_for(0.1, &mut control).1);
        }
        assert!(control.kbps < 8_000.0 && worst < 70.0, "{worst}");
    }

    #[test]
    fn drains_the_queue_when_the_link_gets_worse() {
        let mut control = control();
        let mut link = Link::new(20_000.0);
        link.send_for(20.0, &mut control);
        link.kbps = 3_000.0;
        let (kbps, queue) = link.send_for(8.0, &mut control);
        assert!(kbps < 3_600 && queue < 200.0, "{kbps} {queue}");
    }

    #[test]
    fn tolerates_a_little_loss() {
        let mut link = Link::new(50_000.0);
        link.loss_every = 50;
        let (kbps, _) = link.send_for(20.0, &mut control());
        assert_eq!(kbps, 10_000);
    }

    #[test]
    fn reduces_with_heavy_loss() {
        let mut link = Link::new(50_000.0);
        link.loss_every = 4;
        let (kbps, _) = link.send_for(10.0, &mut control());
        assert!(kbps < 3_000, "{kbps}");
    }
}
