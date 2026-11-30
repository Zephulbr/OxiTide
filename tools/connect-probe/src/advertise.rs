//! `bench-host --advertise`: announces TIDAL's receiver binary over mDNS
//! (`_tidalconnect._tcp`), which the binary does not do itself (that is its
//! host's job, receiver spike note), so OxiTide's device list and the phone's
//! TIDAL app can find the bench. Local testing only.
//!
//! The record is TIDAL desktop's own (receiver spike: `mn=RemoteDesktop`,
//! `ca=0`, `ve=1`), with a made-up fixed `id` and the friendly name as `fn`.
//! It lists this PC's own IPv4 addresses that OxiTide accepts as cast targets
//! (`oxitide-connect`'s `net.rs`, spec §6): the receiver listens on
//! `[::]:2019`, so each of them reaches it.

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use mdns_sd::{IfKind, ServiceDaemon, ServiceInfo};

use crate::discover::SERVICE_TYPE;
use crate::log::Log;

/// The friendly name (`fn`) when `--advertise` has none.
pub const DEFAULT_NAME: &str = "OxiTide bench";
/// The receiver binary's TLS port for controllers.
pub const DEFAULT_RECEIVER_PORT: u16 = 2019;
/// Made up, and fixed so OxiTide's known-device list keeps one entry for the
/// bench across runs.
pub const BENCH_ID: &str = "oxitide-bench-0001";
/// TIDAL desktop's model string for its receiver.
const MODEL: &str = "RemoteDesktop";
const HOST_NAME: &str = "oxitide-bench.local.";
/// mDNS instance labels are at most 63 bytes.
const MAX_NAME: usize = 63;

pub struct Options {
    pub name: String,
    pub port: u16,
}

/// The TXT record OxiTide's discovery reads: `id` keys the device, `fn` names
/// it, `mn` and `ve` are shown as model and version.
pub fn txt(name: &str) -> Vec<(&'static str, &str)> {
    vec![
        ("fn", name),
        ("id", BENCH_ID),
        ("mn", MODEL),
        ("ca", "0"),
        ("ve", "1"),
    ]
}

/// OxiTide's cast-target rule (`oxitide-connect` `net.rs`, repeated because
/// the probe stays standalone): RFC 1918, link-local, CGNAT `100.64/10` and
/// loopback.
fn is_cast_target(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private()
        || ip.is_link_local()
        || (a == 100 && (64..128).contains(&b))
        || ip.is_loopback()
}

/// OxiTide's preference: home LAN, then CGNAT, link-local, loopback.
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

/// The addresses to advertise among this PC's: only ones OxiTide accepts,
/// in the order OxiTide prefers them, without repeats.
pub fn bench_addresses(addrs: impl IntoIterator<Item = Ipv4Addr>) -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = addrs.into_iter().filter(|ip| is_cast_target(*ip)).collect();
    out.sort_by_key(|ip| (rank(*ip), *ip));
    out.dedup();
    out
}

pub fn check_name(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        bail!("--advertise needs a non-empty name");
    }
    if name.len() > MAX_NAME {
        bail!("--advertise: the name is longer than {MAX_NAME} bytes");
    }
    Ok(())
}

/// A registered advertisement. [`Advert::withdraw`] (or dropping it) sends
/// the goodbye and stops the mDNS daemon.
pub struct Advert {
    daemon: Option<ServiceDaemon>,
    fullname: String,
}

impl Advert {
    pub fn start(log: &Log, opts: &Options) -> Result<Self> {
        check_name(&opts.name)?;
        let interfaces = if_addrs::get_if_addrs().context("listing this PC's addresses")?;
        let addrs =
            bench_addresses(interfaces.iter().filter(|i| i.is_oper_up()).filter_map(
                |i| match i.ip() {
                    IpAddr::V4(ip) => Some(ip),
                    IpAddr::V6(_) => None,
                },
            ));
        if addrs.is_empty() {
            bail!("advertise: this PC has no address OxiTide would cast to");
        }
        let daemon = ServiceDaemon::new().context("starting mDNS")?;
        // OxiTide and TIDAL's controllers use IPv4 only.
        let _ = daemon.disable_interface(IfKind::IPv6);
        let ips: Vec<IpAddr> = addrs.iter().copied().map(IpAddr::V4).collect();
        let txt = txt(&opts.name);
        let info = ServiceInfo::new(
            SERVICE_TYPE,
            &opts.name,
            HOST_NAME,
            &ips[..],
            opts.port,
            &txt[..],
        )
        .context("building the mDNS record")?;
        let fullname = info.get_fullname().to_string();
        daemon
            .register(info)
            .context("registering the mDNS record")?;
        let shown = addrs
            .iter()
            .map(|ip| ip.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let txt = txt
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ");
        log.line(format!(
            "bench: advertising \"{}\" ({SERVICE_TYPE}) on port {} at {shown} (TXT: {txt}). \
             If Windows Firewall asks, allow access on private networks.",
            opts.name, opts.port
        ));
        Ok(Self {
            daemon: Some(daemon),
            fullname,
        })
    }

    /// Unregisters (mDNS goodbye) and stops the daemon, waiting up to a
    /// second for each. Idempotent.
    pub fn withdraw(&mut self) -> bool {
        let Some(daemon) = self.daemon.take() else {
            return false;
        };
        let wait = Duration::from_secs(1);
        let unregistered = daemon
            .unregister(&self.fullname)
            .ok()
            .and_then(|rx| rx.recv_timeout(wait).ok())
            .is_some();
        if let Ok(rx) = daemon.shutdown() {
            let _ = rx.recv_timeout(wait);
        }
        unregistered
    }
}

impl Drop for Advert {
    fn drop(&mut self) {
        self.withdraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    #[test]
    fn only_addresses_oxitide_casts_to_are_advertised_best_first() {
        let picked = bench_addresses([
            ip("8.8.8.8"),
            ip("127.0.0.1"),
            ip("169.254.3.4"),
            ip("100.100.1.1"),
            ip("172.20.0.1"),
            ip("10.0.0.7"),
            ip("192.168.0.20"),
            ip("192.168.0.20"),
            ip("224.0.0.251"),
            ip("100.128.0.1"),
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
        assert!(bench_addresses([ip("1.1.1.1")]).is_empty());
    }

    #[test]
    fn the_txt_record_has_what_oxitide_reads() {
        let txt = txt("Desk bench");
        let get = |k: &str| txt.iter().find(|(key, _)| *key == k).map(|(_, v)| *v);
        assert_eq!(get("fn"), Some("Desk bench"));
        assert_eq!(get("id"), Some(BENCH_ID));
        assert_eq!(get("mn"), Some("RemoteDesktop"));
        assert_eq!(get("ca"), Some("0"));
        assert_eq!(get("ve"), Some("1"));
    }

    #[test]
    fn names_must_fit_an_mdns_label() {
        assert!(check_name(DEFAULT_NAME).is_ok());
        assert!(check_name(" ").is_err());
        assert!(check_name(&"x".repeat(64)).is_err());
    }
}
