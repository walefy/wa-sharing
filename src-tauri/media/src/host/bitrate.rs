use crate::{
    Quality,
    congestion::{Packet, RateControl},
};
use gst::{glib::ValueArray, prelude::*};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

const REPORT: &str = "RTPTWCCPackets";
const START_KBPS: u32 = 4_000;
const MIN_KBPS: u32 = 1_000;
const RELEVANT_CHANGE: f64 = 0.05;

#[derive(Clone)]
pub struct Bitrate {
    shared: Arc<Mutex<Shared>>,
}

struct Shared {
    encoder: gst::Element,
    max_kbps: u32,
    applied_kbps: u32,
    viewers: HashMap<u64, Viewer>,
}

struct Viewer {
    control: RateControl,
    kbps: u32,
}

impl Bitrate {
    pub fn new(encoder: gst::Element, quality: Quality) -> Self {
        let shared = Shared {
            encoder,
            max_kbps: quality.kbps,
            applied_kbps: quality.kbps,
            viewers: HashMap::new(),
        };
        let bitrate = Self {
            shared: Arc::new(Mutex::new(shared)),
        };
        bitrate.shared.lock().unwrap().follow_slowest_viewer();
        bitrate
    }

    pub fn kbps(&self) -> u32 {
        self.shared.lock().unwrap().applied_kbps
    }

    pub fn add(&self, id: u64) {
        let mut shared = self.shared.lock().unwrap();
        let kbps = shared.applied_kbps;
        let control = RateControl::new(kbps, MIN_KBPS, shared.max_kbps);
        shared.viewers.insert(id, Viewer { control, kbps });
    }

    pub fn remove(&self, id: u64) {
        let mut shared = self.shared.lock().unwrap();
        shared.viewers.remove(&id);
        shared.follow_slowest_viewer();
    }

    pub fn report_listener(&self, id: u64) -> Option<gst::Element> {
        let listener = gst::ElementFactory::make("identity").build().ok()?;
        let bitrate = self.clone();
        listener
            .static_pad("src")?
            .add_probe(gst::PadProbeType::EVENT_UPSTREAM, move |_, info| {
                let packets = info
                    .event()
                    .and_then(|event| event.structure())
                    .and_then(read_report);
                if let Some(packets) = packets {
                    bitrate.adjust(id, &packets);
                }
                gst::PadProbeReturn::Ok
            });
        Some(listener)
    }

    fn adjust(&self, id: u64, packets: &[Packet]) {
        let mut shared = self.shared.lock().unwrap();
        if let Some(viewer) = shared.viewers.get_mut(&id) {
            viewer.kbps = viewer.control.report(packets);
            shared.follow_slowest_viewer();
        }
    }
}

impl Shared {
    fn follow_slowest_viewer(&mut self) {
        let slowest = self.viewers.values().map(|viewer| viewer.kbps).min();
        let kbps = slowest.unwrap_or(START_KBPS.min(self.max_kbps));
        let change = f64::from(kbps.abs_diff(self.applied_kbps));
        let is_relevant = change > f64::from(self.applied_kbps) * RELEVANT_CHANGE;
        let reached_maximum = kbps == self.max_kbps && change > 0.0;
        if is_relevant || reached_maximum {
            self.encoder
                .set_property_from_str("bitrate", &kbps.to_string());
            self.applied_kbps = kbps;
        }
    }
}

fn read_report(report: &gst::StructureRef) -> Option<Vec<Packet>> {
    if report.name() != REPORT {
        return None;
    }
    let packets = report.get::<ValueArray>("packets").ok()?;
    Some(packets.iter().filter_map(read_packet).collect())
}

fn read_packet(value: &gst::glib::Value) -> Option<Packet> {
    let packet = value.get::<gst::Structure>().ok()?;
    let is_lost = packet.get::<bool>("lost").ok()?;
    let received = packet.get::<u64>("remote-ts").ok();
    Some(Packet {
        sent: Duration::from_nanos(packet.get("local-ts").ok()?),
        received: received.filter(|_| !is_lost).map(Duration::from_nanos),
        bytes: packet.get("size").ok()?,
    })
}
