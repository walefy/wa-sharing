use crate::{Events, MediaEvent, PeerState, stun};
use anyhow::{Context, Result, anyhow, bail};
use gst::prelude::*;
use gst_webrtc::{WebRTCICEGatheringState, WebRTCSDPType, WebRTCSessionDescription};
use std::time::Duration;
use tokio::{
    sync::{mpsc, oneshot},
    time::timeout,
};

pub const REPORTS_ID: u32 = 1;
pub const REPORTS_URI: &str =
    "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01";
const LATENCY_MS: u32 = 60;
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
const GATHERING_TIMEOUT: Duration = Duration::from_secs(6);

pub fn new_element(id: u64, events: Events) -> Result<gst::Element> {
    let webrtc = gst::ElementFactory::make("webrtcbin")
        .property_from_str("bundle-policy", "max-bundle")
        .property("latency", LATENCY_MS)
        .build()?;
    webrtc.connect_notify(Some("connection-state"), move |webrtc, _| {
        let state = connection_state(webrtc);
        let _ = events.send(MediaEvent::Peer { id, state });
    });
    Ok(webrtc)
}

pub fn connection_state(webrtc: &gst::Element) -> PeerState {
    webrtc.property("connection-state")
}

pub async fn create_offer(webrtc: &gst::Element) -> Result<String> {
    choose_stun_server(webrtc).await;
    let offer = create_description(webrtc, "create-offer", "offer").await?;
    publish_local(webrtc, offer).await
}

pub async fn create_answer(webrtc: &gst::Element, offer: &str) -> Result<String> {
    choose_stun_server(webrtc).await;
    set_remote(webrtc, WebRTCSDPType::Offer, offer).await?;
    let answer = create_description(webrtc, "create-answer", "answer").await?;
    let answer = accept_network_reports(answer, offer);
    publish_local(webrtc, answer).await
}

fn accept_network_reports(
    answer: WebRTCSessionDescription,
    offer: &str,
) -> WebRTCSessionDescription {
    let extension = format!("{REPORTS_ID} {REPORTS_URI}");
    if !offer.contains(&extension) {
        return answer;
    }
    let mut sdp = answer.sdp().to_owned();
    if let Some(video) = sdp.media_mut(0) {
        video.add_attribute("extmap", Some(&extension));
    }
    WebRTCSessionDescription::new(WebRTCSDPType::Answer, sdp)
}

pub async fn set_remote(webrtc: &gst::Element, kind: WebRTCSDPType, sdp: &str) -> Result<()> {
    let sdp = gst_sdp::SDPMessage::parse_buffer(sdp.as_bytes())
        .map_err(|_| anyhow!("Resposta de conexão inválida."))?;
    let description = WebRTCSessionDescription::new(kind, sdp);
    wait_reply(|promise| {
        webrtc.emit_by_name::<()>("set-remote-description", &[&description, promise])
    })
    .await?;
    Ok(())
}

async fn choose_stun_server(webrtc: &gst::Element) {
    if let Some(server) = stun::first_to_answer().await {
        webrtc.set_property("stun-server", format!("stun://{server}"));
    }
}

async fn create_description(
    webrtc: &gst::Element,
    signal: &str,
    field: &str,
) -> Result<WebRTCSessionDescription> {
    let no_options = None::<gst::Structure>;
    let reply =
        wait_reply(|promise| webrtc.emit_by_name::<()>(signal, &[&no_options, promise])).await?;
    let description = reply.context("resposta vazia")?.get(field)?;
    Ok(description)
}

async fn publish_local(
    webrtc: &gst::Element,
    description: WebRTCSessionDescription,
) -> Result<String> {
    let (changed_tx, mut changed) = mpsc::unbounded_channel();
    let handler = webrtc.connect_notify(Some("ice-gathering-state"), move |_, _| {
        let _ = changed_tx.send(());
    });
    wait_reply(|promise| {
        webrtc.emit_by_name::<()>("set-local-description", &[&description, promise])
    })
    .await?;

    let gathered = async { while !has_all_candidates(webrtc) && changed.recv().await.is_some() {} };
    let _ = timeout(GATHERING_TIMEOUT, gathered).await;
    webrtc.disconnect(handler);

    let local = webrtc
        .property::<Option<WebRTCSessionDescription>>("local-description")
        .context("sem descrição local")?;
    Ok(local.sdp().as_text()?)
}

fn has_all_candidates(webrtc: &gst::Element) -> bool {
    let state: WebRTCICEGatheringState = webrtc.property("ice-gathering-state");
    state == WebRTCICEGatheringState::Complete
}

async fn wait_reply(send: impl FnOnce(&gst::Promise)) -> Result<Option<gst::Structure>> {
    let (reply_tx, reply) = oneshot::channel();
    let promise = gst::Promise::with_change_func(move |result| {
        let result = result
            .map(|structure| structure.map(|s| s.to_owned()))
            .map_err(|error| anyhow!("WebRTC: {error:?}"));
        let _ = reply_tx.send(result);
    });
    send(&promise);

    let reply = timeout(REPLY_TIMEOUT, reply)
        .await
        .context("WebRTC não respondeu")???;
    let error = reply
        .as_ref()
        .and_then(|structure| structure.get::<gst::glib::Error>("error").ok());
    if let Some(error) = error {
        bail!("WebRTC: {error}");
    }
    Ok(reply)
}
