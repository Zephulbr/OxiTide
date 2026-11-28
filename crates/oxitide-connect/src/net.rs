//! Which IPv4 addresses a cast may go to (spec §6), and which of a device's
//! addresses to use.
//!
//! The ranges are the phone remote's accept rule (`oxitide-app`,
//! `remote/guard.rs`, RM-D3): RFC 1918 private, link-local `169.254/16`,
//! CGNAT `100.64/10` (Tailscale), and loopback. They are repeated here, not
//! shared, so this crate does not depend on the app; the tests pin them.
//! Loopback is kept for the owner's bench (TIDAL's receiver binary on the
//! same PC) and ranks last, so a device that also answers on a LAN address
//! is reached there.

use std::net::Ipv4Addr;

/// Whether `ip` may receive a cast (and with it the access token).
pub fn is_cast_target(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private()
        || ip.is_link_local()
        || (a == 100 && (64..128).contains(&b))
        || ip.is_loopback()
}

/// Preference among a device's cast-target addresses, lowest first: a home
/// LAN (`192.168/16`, then `10/8`, then `172.16/12`), then CGNAT, then
/// link-local, then loopback. The probe's rule, with the CGNAT step the
/// phone remote's interface pick also has.
fn rank(ip: Ipv4Addr) -> u8 {
    match ip.octets() {
        [192, 168, ..] => 0,
        [10, ..] => 1,
        [172, b, ..] if (16..32).contains(&b) => 2,
        [100, b, ..] if (64..128).contains(&b) => 3,
        _ if ip.is_link_local() => 4,
        _ => 5,
    }
}

/// The cast-target addresses among `addrs`, best first, without repeats.
/// Ties within a range order by address, so the pick is stable.
pub fn cast_targets(addrs: impl IntoIterator<Item = Ipv4Addr>) -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = addrs.into_iter().filter(|ip| is_cast_target(*ip)).collect();
    out.sort_by_key(|ip| (rank(*ip), *ip));
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    #[test]
    fn the_phone_remotes_ranges_are_cast_targets() {
        for yes in [
            "10.0.0.1",
            "10.255.255.254",
            "172.16.0.1",
            "172.31.255.1",
            "192.168.1.20",
            "169.254.10.10",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
        ] {
            assert!(is_cast_target(ip(yes)), "{yes}");
        }
    }

    #[test]
    fn public_and_special_addresses_are_not() {
        for no in [
            "8.8.8.8",
            "172.15.255.255",
            "172.32.0.1",
            "100.63.255.255",
            "100.128.0.1",
            "192.169.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.251",
            "1.1.1.1",
        ] {
            assert!(!is_cast_target(ip(no)), "{no}");
        }
    }

    #[test]
    fn a_home_lan_address_is_preferred() {
        let picked = cast_targets([
            ip("127.0.0.1"),
            ip("169.254.3.4"),
            ip("100.100.1.1"),
            ip("172.20.0.1"),
            ip("10.0.0.7"),
            ip("192.168.0.20"),
            ip("8.8.8.8"),
            ip("192.168.0.20"),
        ]);
        assert_eq!(
            picked,
            vec![
                ip("192.168.0.20"),
                ip("10.0.0.7"),
                ip("172.20.0.1"),
                ip("100.100.1.1"),
                ip("169.254.3.4"),
                ip("127.0.0.1"),
            ]
        );
    }

    #[test]
    fn loopback_is_used_only_when_nothing_else_exists() {
        assert_eq!(cast_targets([ip("127.0.0.1")]), vec![ip("127.0.0.1")]);
        assert!(cast_targets([ip("8.8.4.4")]).is_empty());
    }
}
