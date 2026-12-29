use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum Body {
    Join { name: String },
    Answer { sdp: String },
    Ping,
    Leave,
    Waiting,
    Refused { reason: String },
    Offer { sdp: String },
    Alive,
    Gone,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Envelope {
    pub to_host: bool,
    pub peer: u64,
    #[serde(rename = "n")]
    pub message_id: u64,
    pub body: Body,
}
