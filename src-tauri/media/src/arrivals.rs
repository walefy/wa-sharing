use gst::prelude::*;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const NETWORK_INPUT: &str = "nicesrc";

#[derive(Clone)]
pub struct Arrivals(Arc<Mutex<Instant>>);

impl Arrivals {
    pub fn watch(webrtc: &gst::Element) -> Self {
        let arrivals = Self(Arc::new(Mutex::new(Instant::now())));
        let watched = arrivals.clone();
        if let Some(bin) = webrtc.downcast_ref::<gst::Bin>() {
            bin.connect_deep_element_added(move |_, _, element| watched.include(element));
        }
        arrivals
    }

    pub fn silence(&self) -> Duration {
        self.0.lock().unwrap().elapsed()
    }

    fn include(&self, element: &gst::Element) {
        let is_input = element
            .factory()
            .is_some_and(|factory| factory.name() == NETWORK_INPUT);
        let Some(pad) = element.static_pad("src").filter(|_| is_input) else {
            return;
        };
        let last = self.0.clone();
        let packets = gst::PadProbeType::BUFFER | gst::PadProbeType::BUFFER_LIST;
        pad.add_probe(packets, move |_, _| {
            *last.lock().unwrap() = Instant::now();
            gst::PadProbeReturn::Ok
        });
    }
}
