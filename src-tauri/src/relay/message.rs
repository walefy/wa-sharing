use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum Body {
    Join {
        name: String,
        #[serde(default)]
        hears_sound: bool,
    },
    Answer {
        sdp: String,
    },
    Ping,
    Leave,
    Waiting,
    Refused {
        reason: String,
    },
    Offer {
        sdp: String,
    },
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

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    enum BodyBeforeSound {
        Join { name: String },
    }

    #[test]
    fn versions_with_and_without_sound_understand_each_other() {
        let from_old = serde_json::from_str(r#"{"Join":{"name":"Bia"}}"#).unwrap();
        assert!(matches!(
            from_old,
            Body::Join {
                hears_sound: false,
                ..
            }
        ));

        let from_new = serde_json::to_string(&Body::Join {
            name: "Bia".into(),
            hears_sound: true,
        });
        let BodyBeforeSound::Join { name } = serde_json::from_str(&from_new.unwrap()).unwrap();
        assert_eq!(name, "Bia");
    }
}
