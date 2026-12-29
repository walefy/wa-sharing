use std::net::Ipv4Addr;

#[derive(Debug, PartialEq)]
pub enum Cgnat {
    No,
    Yes,
    Unknown,
}

pub fn detect(
    public: Option<Ipv4Addr>,
    router: Option<Ipv4Addr>,
    local: Option<Ipv4Addr>,
) -> Cgnat {
    let is_directly_connected = public.is_some() && (public == local || public == router);
    if is_directly_connected {
        return Cgnat::No;
    }
    match router {
        None => Cgnat::Unknown,
        Some(router) if router.is_unspecified() => Cgnat::Unknown,
        Some(router) if router.is_private() || is_carrier_shared(router) => Cgnat::Yes,
        Some(_) if public.is_some() => Cgnat::Yes,
        Some(_) => Cgnat::Unknown,
    }
}

fn is_carrier_shared(ip: Ipv4Addr) -> bool {
    let [first, second, ..] = ip.octets();
    first == 100 && (64..128).contains(&second)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_cgnat() {
        let ip = |text: &str| Some(text.parse().unwrap());
        let public = ip("8.8.8.8");
        let local = ip("192.168.0.2");
        assert_eq!(detect(public, public, local), Cgnat::No);
        assert_eq!(detect(public, None, public), Cgnat::No);
        assert_eq!(detect(public, ip("100.72.1.1"), local), Cgnat::Yes);
        assert_eq!(detect(public, ip("9.9.9.9"), local), Cgnat::Yes);
        assert_eq!(detect(None, ip("10.0.0.1"), local), Cgnat::Yes);
        assert_eq!(detect(public, None, local), Cgnat::Unknown);
        assert_eq!(detect(public, ip("0.0.0.0"), local), Cgnat::Unknown);
        assert_eq!(detect(None, ip("9.9.9.9"), local), Cgnat::Unknown);
    }
}
