//! Which addresses a client may connect to: the lists of banned ranges. `bowerbird-http` holds
//! a client to one by checking each address a name resolves to and connecting to that very one.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use url::{Host, Url};

pub const LINK_LOCAL: &str = "not allowed, as cloud machines give out their passwords there";
pub const NO_MACHINE: &str = "not allowed, as it is not the address of one machine";
pub const INTERNAL: &str = "an internal address";

#[derive(Debug, Clone, Copy)]
pub struct AddressFilter {
    /// Each an address, the length of its prefix, and why.
    banned: &'static [(IpAddr, u32, &'static str)],
    or_loopback: bool,
}

const fn v4(a: u8, b: u8, c: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(a, b, c, 0))
}

const fn v6(first: u16, second: u16) -> IpAddr {
    IpAddr::V6(Ipv6Addr::new(first, second, 0, 0, 0, 0, 0, 0))
}

impl AddressFilter {
    const fn of(banned: &'static [(IpAddr, u32, &'static str)]) -> Self {
        Self {
            banned,
            or_loopback: false,
        }
    }

    /// Loopback too, if `or_loopback`.
    pub fn or_loopback(self, or_loopback: bool) -> Self {
        Self {
            or_loopback,
            ..self
        }
    }

    /// For a webhook. A receiver is as often at home as on the internet, so private and
    /// loopback addresses are fine.
    pub const WEBHOOK: Self = Self::of(&[
        (v4(169, 254, 0), 16, LINK_LOCAL),
        (v6(0xfe80, 0), 10, LINK_LOCAL),
        (v4(0, 0, 0), 32, NO_MACHINE),
        (v4(224, 0, 0), 4, NO_MACHINE),
        (IpAddr::V4(Ipv4Addr::BROADCAST), 32, NO_MACHINE),
        (v6(0, 0), 128, NO_MACHINE),
        (v6(0xff00, 0), 8, NO_MACHINE),
    ]);

    /// For a place another site chose: the public internet alone, so every range set aside by
    /// IANA is banned.
    pub const PUBLIC_ONLY: Self = Self::of(&[
        // This network, private, carrier-grade NAT, loopback, link-local.
        (v4(0, 0, 0), 8, INTERNAL),
        (v4(10, 0, 0), 8, INTERNAL),
        (v4(100, 64, 0), 10, INTERNAL),
        (v4(127, 0, 0), 8, INTERNAL),
        (v4(169, 254, 0), 16, INTERNAL),
        (v4(172, 16, 0), 12, INTERNAL),
        (v4(192, 168, 0), 16, INTERNAL),
        // Protocol assignments, the 6to4 relay, benchmarking, documentation.
        (v4(192, 0, 0), 24, INTERNAL),
        (v4(192, 88, 99), 24, INTERNAL),
        (v4(198, 18, 0), 15, INTERNAL),
        (v4(192, 0, 2), 24, INTERNAL),
        (v4(198, 51, 100), 24, INTERNAL),
        (v4(203, 0, 113), 24, INTERNAL),
        // Multicast, then reserved and broadcast.
        (v4(224, 0, 0), 4, INTERNAL),
        (v4(240, 0, 0), 4, INTERNAL),
        // All but 2000::/3, the only part given out: loopback, unspecified, unique local,
        // link-local and multicast among it.
        (v6(0, 0), 3, INTERNAL),
        (v6(0x4000, 0), 2, INTERNAL),
        (v6(0x8000, 0), 1, INTERNAL),
        // Teredo and other protocol assignments, documentation, 6to4.
        (v6(0x2001, 0), 23, INTERNAL),
        (v6(0x2001, 0xdb8), 32, INTERNAL),
        (v6(0x2002, 0), 16, INTERNAL),
        (v6(0x3fff, 0), 20, INTERNAL),
    ]);

    /// Why `ip` is banned.
    pub fn refused_at(self, ip: IpAddr) -> Option<&'static str> {
        let ip = reached(ip);
        if self.or_loopback && ip.is_loopback() {
            return None;
        }
        (self.banned.iter())
            .find(|(range, prefix, _)| holds(*range, *prefix, ip))
            .map(|(_, _, why)| *why)
    }

    /// [`AddressFilter::refused_at`] for an address in digits; a name says nothing before it
    /// is resolved.
    pub fn refused_host(self, url: &Url) -> Option<&'static str> {
        match url.host() {
            Some(Host::Ipv4(ip)) => self.refused_at(ip.into()),
            Some(Host::Ipv6(ip)) => self.refused_at(ip.into()),
            Some(Host::Domain(_)) => None,
            None => Some(NO_MACHINE),
        }
    }
}

fn holds(range: IpAddr, prefix: u32, ip: IpAddr) -> bool {
    match (range, ip) {
        (IpAddr::V4(range), IpAddr::V4(ip)) => {
            (u32::from(range) ^ u32::from(ip)).leading_zeros() >= prefix
        }
        (IpAddr::V6(range), IpAddr::V6(ip)) => {
            (u128::from(range) ^ u128::from(ip)).leading_zeros() >= prefix
        }
        _ => false,
    }
}

/// The IPv4 address a mapped or a NAT64 one (`64:ff9b::/96`) leads to, else `ip`. An IPv6-only
/// network reaches every IPv4 address through NAT64, the public ones too.
fn reached(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => match v6.segments() {
            [0x64, 0xff9b, 0, 0, 0, 0, high, low] => {
                Ipv4Addr::from(u32::from(high) << 16 | u32::from(low)).into()
            }
            _ => v6.into(),
        },
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_webhook_goes_home_or_out_and_to_no_link_local_address() {
        for (host, refused) in [
            ("127.0.0.1", None),
            ("[::1]", None),
            ("[fd12::7]:8123", None),
            ("203.0.113.9", None),
            ("receiver.example", None),
            // A cloud machine's credentials, as one number and mapped into IPv6.
            ("2852039166", Some(LINK_LOCAL)),
            ("[::ffff:a9fe:a9fe]", Some(LINK_LOCAL)),
            ("[fe80::1]", Some(LINK_LOCAL)),
            ("0.0.0.0", Some(NO_MACHINE)),
            ("[::]", Some(NO_MACHINE)),
            ("224.0.0.1", Some(NO_MACHINE)),
            ("[ff02::1]", Some(NO_MACHINE)),
            ("255.255.255.255", Some(NO_MACHINE)),
        ] {
            let url = Url::parse(&format!("http://{host}/hook")).unwrap();
            assert_eq!(AddressFilter::WEBHOOK.refused_host(&url), refused, "{host}");
        }
    }

    /// Each range by its first and last address, and the public ones beside it.
    #[test]
    fn only_a_public_address_is_public() {
        for (class, internal, public) in [
            (
                "this network",
                vec!["0.0.0.0", "0.255.255.255"],
                vec!["1.0.0.0"],
            ),
            (
                "private 10",
                vec!["10.0.0.0", "10.255.255.255"],
                vec!["9.255.255.255", "11.0.0.0"],
            ),
            (
                "private 172",
                vec!["172.16.0.0", "172.31.255.255"],
                vec!["172.15.255.255", "172.32.0.0"],
            ),
            (
                "private 192",
                vec!["192.168.0.0", "192.168.255.255"],
                vec!["192.167.255.255", "192.169.0.0"],
            ),
            (
                "carrier-grade NAT",
                vec!["100.64.0.0", "100.127.255.255"],
                vec!["100.63.255.255", "100.128.0.0"],
            ),
            (
                "loopback",
                vec!["127.0.0.1", "127.255.255.255"],
                vec!["126.0.0.1", "128.0.0.1"],
            ),
            (
                "link-local",
                vec!["169.254.0.0", "169.254.169.254"],
                vec!["169.253.255.255", "169.255.0.0"],
            ),
            (
                "set aside",
                vec![
                    "192.0.0.1",
                    "192.0.2.1",
                    "192.88.99.1",
                    "198.18.0.1",
                    "198.19.255.255",
                    "198.51.100.1",
                    "203.0.113.1",
                ],
                vec!["192.0.1.1", "198.17.255.255", "198.20.0.0"],
            ),
            (
                "multicast and reserved",
                vec![
                    "224.0.0.1",
                    "239.255.255.255",
                    "240.0.0.1",
                    "255.255.255.255",
                ],
                vec!["223.255.255.255"],
            ),
            (
                "IPv6 loopback, unspecified, compatible",
                vec!["::1", "::", "::7f00:1", "1fff:ffff::1"],
                vec!["2606:4700::1", "2a01:4f8::1"],
            ),
            (
                "unique local, link-local, site-local, multicast",
                vec![
                    "fc00::1",
                    "fd12:3456::1",
                    "fe80::1",
                    "febf::1",
                    "fec0::1",
                    "ff02::1",
                ],
                vec!["3ffe::1"],
            ),
            (
                "IPv4 mapped",
                vec![
                    "::ffff:127.0.0.1",
                    "::ffff:192.168.1.1",
                    "::ffff:169.254.169.254",
                ],
                vec!["::ffff:9.9.9.9"],
            ),
            (
                "NAT64",
                vec![
                    "64:ff9b::10.0.0.1",
                    "64:ff9b::127.0.0.1",
                    "64:ff9b:1::9.9.9.9",
                ],
                vec!["64:ff9b::9.9.9.9"],
            ),
            (
                "6to4, Teredo, documentation",
                vec![
                    "2002:a00:1::1",
                    "2001::1",
                    "2001:1ff::1",
                    "2001:db8::1",
                    "3fff:fff::1",
                ],
                vec!["2001:200::1", "2001:4860::1", "2003::1", "3fff:1000::1"],
            ),
            (
                "unassigned",
                vec!["4000::1", "7fff::1", "8000::1", "e000::1"],
                vec![],
            ),
        ] {
            let refused = |ip: &str| AddressFilter::PUBLIC_ONLY.refused_at(ip.parse().unwrap());
            for ip in internal {
                assert_eq!(refused(ip), Some(INTERNAL), "{class}: {ip}");
            }
            for ip in public {
                assert_eq!(refused(ip), None, "{class}: {ip}");
            }
        }
        let filter = AddressFilter::PUBLIC_ONLY.or_loopback(true);
        for (ip, why) in [
            ("127.0.0.1", None),
            ("::1", None),
            ("fd12::1", Some(INTERNAL)),
        ] {
            assert_eq!(filter.refused_at(ip.parse().unwrap()), why, "{ip}");
        }
    }
}
