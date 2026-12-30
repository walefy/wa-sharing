use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum Body {
    Join {
        name: String,
        #[serde(default)]
        hears_sound: bool,
        #[serde(default)]
        guest: Option<GuestCard>,
    },
    Answer {
        sdp: String,
        #[serde(default)]
        signature: Option<String>,
    },
    Ping,
    Leave,
    Waiting,
    Refused {
        reason: String,
    },
    Offer {
        sdp: String,
        #[serde(default)]
        host: Option<HostCard>,
    },
    Alive,
    Lost,
    Gone,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct GuestCard {
    pub id: String,
    pub signature: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HostCard {
    pub id: String,
    pub name: String,
    pub keeps_guest: bool,
    pub signature: String,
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

    #[derive(Deserialize, Serialize)]
    enum BodyBeforeFriends {
        Join { name: String, hears_sound: bool },
        Answer { sdp: String },
        Offer { sdp: String },
    }

    fn translate<From: Serialize, To: for<'a> Deserialize<'a>>(body: From) -> To {
        serde_json::from_str(&serde_json::to_string(&body).unwrap()).unwrap()
    }

    #[test]
    fn versions_with_and_without_friends_understand_each_other() {
        let sdp = "sdp".to_owned();
        let signature = Some("bb".to_owned());
        let host = Some(HostCard {
            id: "aa".into(),
            name: "Teco".into(),
            keeps_guest: true,
            signature: "bb".into(),
        });
        let answer = Body::Answer {
            sdp: sdp.clone(),
            signature,
        };
        assert!(matches!(translate(answer), BodyBeforeFriends::Answer { sdp } if sdp == "sdp"));
        let offer = Body::Offer { sdp, host };
        assert!(matches!(translate(offer), BodyBeforeFriends::Offer { sdp } if sdp == "sdp"));

        let sdp = "sdp".to_owned();
        let join = BodyBeforeFriends::Join {
            name: "Bia".into(),
            hears_sound: true,
        };
        let answer = BodyBeforeFriends::Answer { sdp: sdp.clone() };
        let offer = BodyBeforeFriends::Offer { sdp };
        assert!(matches!(translate(join), Body::Join { guest: None, .. }));
        assert!(matches!(
            translate(answer),
            Body::Answer {
                signature: None,
                ..
            }
        ));
        assert!(matches!(translate(offer), Body::Offer { host: None, .. }));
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
            guest: Some(GuestCard {
                id: "aa".into(),
                signature: "bb".into(),
            }),
        });
        let BodyBeforeSound::Join { name } = serde_json::from_str(&from_new.unwrap()).unwrap();
        assert_eq!(name, "Bia");
    }
}
