use crate::{
    identity::{Identity, is_signed_by},
    relay::{GuestCard, HostCard},
};
use anyhow::Result;

pub struct Meeting {
    pub topic: String,
    pub peer: u64,
}

impl Meeting {
    pub fn guest_card(&self, guest: &Identity) -> Result<GuestCard> {
        let signature = guest.sign(&["join", &self.topic, &self.peer.to_string()])?;
        Ok(GuestCard {
            id: guest.id(),
            signature,
        })
    }

    pub fn proven_guest(&self, card: Option<GuestCard>) -> Option<String> {
        let GuestCard { id, signature } = card?;
        let parts = ["join", &self.topic, &self.peer.to_string()];
        is_signed_by(&id, &parts, &signature).then_some(id)
    }

    pub fn host_card(
        &self,
        host: &Identity,
        name: &str,
        keeps_guest: bool,
        offer: &str,
    ) -> Result<HostCard> {
        let mut card = HostCard {
            id: host.id(),
            name: name.into(),
            keeps_guest,
            signature: String::new(),
        };
        card.signature =
            host.sign(&self.host_parts(&card, offer).each_ref().map(|p| p.as_str()))?;
        Ok(card)
    }

    pub fn proven_host(&self, card: Option<HostCard>, offer: &str) -> Option<HostCard> {
        let card = card?;
        let parts = self.host_parts(&card, offer);
        let is_proven = is_signed_by(
            &card.id,
            &parts.each_ref().map(|part| part.as_str()),
            &card.signature,
        );
        is_proven.then_some(card)
    }

    pub fn sign_answer(&self, guest: &Identity, offer: &str, answer: &str) -> Result<String> {
        guest.sign(&["answer", &self.topic, &self.peer.to_string(), offer, answer])
    }

    pub fn is_answer_from(&self, id: &str, offer: &str, answer: &str, signature: &str) -> bool {
        let parts = ["answer", &self.topic, &self.peer.to_string(), offer, answer];
        is_signed_by(id, &parts, signature)
    }

    fn host_parts(&self, card: &HostCard, offer: &str) -> [String; 6] {
        [
            "offer".into(),
            self.topic.clone(),
            self.peer.to_string(),
            card.name.clone(),
            card.keeps_guest.to_string(),
            offer.into(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meeting(peer: u64) -> Meeting {
        Meeting {
            topic: "sala".into(),
            peer,
        }
    }

    #[test]
    fn a_card_only_works_in_its_own_meeting() {
        let guest = Identity::generate();
        let card = meeting(1).guest_card(&guest).unwrap();
        assert_eq!(
            meeting(1).proven_guest(Some(card.clone())),
            Some(guest.id())
        );
        assert_eq!(meeting(2).proven_guest(Some(card)), None);
        assert_eq!(meeting(1).proven_guest(None), None);
    }

    #[test]
    fn an_offer_cannot_be_changed_on_the_way() {
        let host = Identity::generate();
        let card = meeting(1).host_card(&host, "Bia", false, "oferta").unwrap();
        assert!(
            meeting(1)
                .proven_host(Some(card.clone()), "oferta")
                .is_some()
        );
        assert!(
            meeting(1)
                .proven_host(Some(card.clone()), "outra")
                .is_none()
        );
        let promoted = HostCard {
            keeps_guest: true,
            ..card
        };
        assert!(meeting(1).proven_host(Some(promoted), "oferta").is_none());
    }

    #[test]
    fn an_answer_belongs_to_one_offer() {
        let guest = Identity::generate();
        let signature = meeting(1)
            .sign_answer(&guest, "oferta", "resposta")
            .unwrap();
        let is_valid =
            |offer| meeting(1).is_answer_from(&guest.id(), offer, "resposta", &signature);
        assert!(is_valid("oferta") && !is_valid("oferta antiga"));
    }
}
