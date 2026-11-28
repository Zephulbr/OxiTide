//! mDNS discovery of TIDAL Connect devices (`_tidalconnect._tcp`, TC-D8).
//!
//! Only on demand: [`browse`] opens the mDNS socket (mdns-sd's daemon
//! thread) and the browse closes it when its time is up or when the
//! [`Browse`] is dropped, whichever comes first. Nothing listens otherwise.
//!
//! Devices are keyed by TXT `id`, named by `fn` (`mn` is the model, `ve` the
//! version), and merged across addresses and service instances. Only cast
//! targets are kept (`net::is_cast_target`), best first: a device with no
//! such address is not reported. The merge is [`Table`], tested on parsed
//! records; tests never open a multicast socket.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use mdns_sd::{ServiceDaemon, ServiceEvent};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{sleep_until, Instant};

use crate::error::{Error, Result};
use crate::ids::DeviceId;
use crate::net::cast_targets;

/// The Connect service type.
pub const SERVICE_TYPE: &str = "_tidalconnect._tcp.local.";

/// A Connect device on the LAN. `Debug` leaves the addresses out.
#[derive(Clone, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    /// TXT `fn` (the instance name when it has none). Device text: show it
    /// as text only (spec §6).
    pub name: String,
    /// TXT `mn`.
    pub model: Option<String>,
    /// TXT `ve`.
    pub version: Option<String>,
    /// Its cast-target IPv4 addresses, preferred first; never empty.
    pub addrs: Vec<Ipv4Addr>,
    pub port: u16,
}

impl Device {
    /// The address a cast connects to.
    pub fn addr(&self) -> Option<SocketAddrV4> {
        self.addrs
            .first()
            .map(|ip| SocketAddrV4::new(*ip, self.port))
    }
}

impl fmt::Debug for Device {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Device")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("model", &self.model)
            .field("version", &self.version)
            .field("addrs", &format_args!("<{} redacted>", self.addrs.len()))
            .finish_non_exhaustive()
    }
}

/// A change a browse saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowseEvent {
    /// A device appeared, or its name, addresses or port changed.
    Found(Device),
    /// Every instance of the device said goodbye.
    Gone(DeviceId),
}

/// One resolved service instance, as mDNS gave it.
#[derive(Clone)]
pub(crate) struct Record {
    pub fullname: String,
    pub port: u16,
    pub addrs: Vec<Ipv4Addr>,
    pub txt: Vec<(String, String)>,
}

impl Record {
    fn txt(&self, key: &str) -> Option<&str> {
        self.txt
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
            .filter(|v| !v.is_empty())
    }

    fn instance_name(&self) -> String {
        let suffix = format!(".{SERVICE_TYPE}");
        let name = self
            .fullname
            .strip_suffix(&suffix)
            .unwrap_or(&self.fullname);
        name.replace("\\.", ".").replace("\\\\", "\\")
    }
}

struct Instance {
    id: DeviceId,
    name: String,
    model: Option<String>,
    version: Option<String>,
    addrs: HashSet<Ipv4Addr>,
    port: u16,
    /// When it was last resolved (a counter).
    seq: u64,
}

/// The merge of one browse's records into devices.
pub(crate) struct Table {
    filter: Option<HashSet<DeviceId>>,
    /// By mDNS fullname.
    instances: HashMap<String, Instance>,
    /// What was last reported per device.
    reported: HashMap<DeviceId, Device>,
    seq: u64,
}

impl Table {
    pub(crate) fn new(filter: Option<&[DeviceId]>) -> Self {
        Self {
            filter: filter.map(|ids| ids.iter().cloned().collect()),
            instances: HashMap::new(),
            reported: HashMap::new(),
            seq: 0,
        }
    }

    /// The devices reported so far.
    #[cfg(test)]
    pub(crate) fn devices(&self) -> Vec<Device> {
        let mut out: Vec<Device> = self.reported.values().cloned().collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// A resolved instance: `Found` for each device it adds or changes
    /// (and `Gone` for one it no longer speaks for).
    pub(crate) fn resolved(&mut self, record: Record) -> Vec<BrowseEvent> {
        let Some(id) = record.txt("id").map(DeviceId::new) else {
            tracing::debug!("connect: skipped a service without a TXT id");
            return Vec::new();
        };
        if self.filter.as_ref().is_some_and(|f| !f.contains(&id)) {
            return Vec::new();
        }
        let name = record
            .txt("fn")
            .map(str::to_string)
            .unwrap_or_else(|| record.instance_name());
        self.seq += 1;
        let instance = self
            .instances
            .entry(record.fullname.clone())
            .or_insert_with(|| Instance {
                id: id.clone(),
                name: String::new(),
                model: None,
                version: None,
                addrs: HashSet::new(),
                port: record.port,
                seq: 0,
            });
        let previous = std::mem::replace(&mut instance.id, id.clone());
        if previous != id {
            // The instance now speaks for another device: its old addresses
            // were the old device's.
            instance.addrs.clear();
        }
        instance.name = name;
        instance.model = record.txt("mn").map(str::to_string);
        instance.version = record.txt("ve").map(str::to_string);
        instance.addrs.extend(record.addrs.iter().copied());
        instance.port = record.port;
        instance.seq = self.seq;
        let mut changes = Vec::new();
        if previous != id {
            changes.extend(self.refresh(&previous));
        }
        changes.extend(self.refresh(&id));
        changes
    }

    /// An instance said goodbye.
    pub(crate) fn removed(&mut self, fullname: &str) -> Vec<BrowseEvent> {
        match self.instances.remove(fullname) {
            Some(instance) => self.refresh(&instance.id).into_iter().collect(),
            None => Vec::new(),
        }
    }

    /// Rebuilds `id` from its instances and reports what changed.
    fn refresh(&mut self, id: &DeviceId) -> Option<BrowseEvent> {
        let instances: Vec<&Instance> = self.instances.values().filter(|i| &i.id == id).collect();
        // The most recently resolved instance's name and port win.
        let device = instances.iter().max_by_key(|i| i.seq).and_then(|latest| {
            let addrs = cast_targets(instances.iter().flat_map(|i| i.addrs.iter().copied()));
            (!addrs.is_empty()).then(|| Device {
                id: id.clone(),
                name: latest.name.clone(),
                model: latest.model.clone(),
                version: latest.version.clone(),
                addrs,
                port: latest.port,
            })
        });
        match device {
            Some(device) => {
                if self.reported.get(id) == Some(&device) {
                    return None;
                }
                tracing::debug!(
                    device = device.name.as_str(),
                    id = device.id.hashed(),
                    addresses = device.addrs.len(),
                    "connect: found a device"
                );
                self.reported.insert(id.clone(), device.clone());
                Some(BrowseEvent::Found(device))
            }
            None => {
                let gone = self.reported.remove(id)?;
                tracing::debug!(
                    device = gone.name.as_str(),
                    id = gone.id.hashed(),
                    "connect: a device left"
                );
                Some(BrowseEvent::Gone(gone.id))
            }
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.reported.len()
    }
}

/// A running browse. Events arrive until its time is up; dropping it stops
/// the browse and closes the mDNS socket at once.
pub struct Browse {
    events: mpsc::UnboundedReceiver<BrowseEvent>,
    task: JoinHandle<()>,
}

impl fmt::Debug for Browse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Browse").finish_non_exhaustive()
    }
}

impl Browse {
    /// The next change, or `None` once the browse ended.
    pub async fn next(&mut self) -> Option<BrowseEvent> {
        self.events.recv().await
    }
}

impl Drop for Browse {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Stops the browse and the daemon thread with it, however the task ends.
struct Daemon(ServiceDaemon);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.stop_browse(SERVICE_TYPE);
        let _ = self.0.shutdown();
    }
}

/// Browses for up to `timeout` (TC-D8: while the picker is open, or 5 s when
/// a cast starts or reconnects). With `filter_ids`, only those devices are
/// reported. Must run inside a Tokio runtime. The first browse may raise a
/// firewall prompt for UDP 5353 (spec §5.8).
pub fn browse(timeout: Duration, filter_ids: Option<&[DeviceId]>) -> Result<Browse> {
    let daemon = ServiceDaemon::new().map_err(|e| Error::Discovery(e.to_string()))?;
    let daemon = Daemon(daemon);
    let receiver = daemon
        .0
        .browse(SERVICE_TYPE)
        .map_err(|e| Error::Discovery(e.to_string()))?;
    let mut table = Table::new(filter_ids);
    let (tx, events) = mpsc::unbounded_channel();
    let deadline = Instant::now() + timeout;
    tracing::info!(
        seconds = timeout.as_secs_f32(),
        filtered = filter_ids.is_some(),
        "connect: browsing for devices"
    );
    let task = tokio::spawn(async move {
        let _daemon = daemon;
        loop {
            let event = tokio::select! {
                event = receiver.recv_async() => match event {
                    Ok(event) => event,
                    Err(_) => break,
                },
                _ = sleep_until(deadline) => break,
            };
            let changes = match event {
                ServiceEvent::ServiceResolved(service) => table.resolved(Record {
                    fullname: service.get_fullname().to_string(),
                    port: service.get_port(),
                    addrs: service.get_addresses_v4().into_iter().collect(),
                    txt: service
                        .txt_properties
                        .iter()
                        .map(|p| (p.key().to_string(), p.val_str().to_string()))
                        .collect(),
                }),
                ServiceEvent::ServiceRemoved(_, fullname) => table.removed(&fullname),
                _ => Vec::new(),
            };
            for change in changes {
                if tx.send(change).is_err() {
                    return;
                }
            }
        }
        tracing::info!(found = table.len(), "connect: browse ended");
    });
    Ok(Browse { events, task })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(fullname: &str, addrs: &[&str], txt: &[(&str, &str)]) -> Record {
        Record {
            fullname: fullname.into(),
            port: 2019,
            addrs: addrs.iter().map(|a| a.parse().unwrap()).collect(),
            txt: txt
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    const WIIM: &str = "Fake WiiM._tidalconnect._tcp.local.";
    const WIIM_2: &str = "Fake WiiM (2)._tidalconnect._tcp.local.";

    fn wiim_txt() -> Vec<(&'static str, &'static str)> {
        vec![
            ("fn", "Fake Living Room"),
            ("id", "fake-device-0001"),
            ("mn", "Fake Sound"),
            ("ve", "1"),
            ("ca", "0"),
        ]
    }

    /// The one `Found` a change produced.
    fn found(changes: Vec<BrowseEvent>) -> Device {
        match changes.as_slice() {
            [BrowseEvent::Found(d)] => d.clone(),
            other => panic!("expected one Found, got {other:?}"),
        }
    }

    #[test]
    fn a_device_is_keyed_by_id_and_named_by_fn() {
        let mut t = Table::new(None);
        let d = found(t.resolved(record(WIIM, &["192.168.1.40"], &wiim_txt())));
        assert_eq!(d.id, DeviceId::new("fake-device-0001"));
        assert_eq!(d.name, "Fake Living Room");
        assert_eq!(d.model.as_deref(), Some("Fake Sound"));
        assert_eq!(d.version.as_deref(), Some("1"));
        assert_eq!(d.addr(), Some("192.168.1.40:2019".parse().unwrap()));
    }

    #[test]
    fn addresses_merge_across_records_and_instances_and_a_lan_one_wins() {
        let mut t = Table::new(None);
        found(t.resolved(record(WIIM, &["169.254.7.7"], &wiim_txt())));
        let d = found(t.resolved(record(WIIM, &["10.0.0.40", "8.8.8.8"], &wiim_txt())));
        assert_eq!(d.addrs, vec![ip("10.0.0.40"), ip("169.254.7.7")]);
        // A second instance (another interface) with the same TXT id.
        let d = found(t.resolved(record(WIIM_2, &["192.168.1.40"], &wiim_txt())));
        assert_eq!(
            d.addrs,
            vec![ip("192.168.1.40"), ip("10.0.0.40"), ip("169.254.7.7")]
        );
        assert_eq!(t.devices().len(), 1, "one device, not one per address set");
        // The same record again changes nothing.
        assert!(t
            .resolved(record(WIIM_2, &["192.168.1.40"], &wiim_txt()))
            .is_empty());
    }

    #[test]
    fn only_cast_targets_are_kept() {
        let mut t = Table::new(None);
        assert!(
            t.resolved(record(WIIM, &["8.8.8.8", "224.0.0.251"], &wiim_txt()))
                .is_empty(),
            "no local address: not a cast target"
        );
        let d = found(t.resolved(record(WIIM, &["100.100.1.2"], &wiim_txt())));
        assert_eq!(d.addrs, vec![ip("100.100.1.2")]);
    }

    #[test]
    fn a_service_without_an_id_is_skipped_and_fn_falls_back() {
        let mut t = Table::new(None);
        assert!(t
            .resolved(record(WIIM, &["192.168.1.40"], &[("fn", "No Id")]))
            .is_empty());
        let d = found(t.resolved(record(
            "Kitchen\\.Speaker._tidalconnect._tcp.local.",
            &["192.168.1.41"],
            &[("id", "fake-device-0002")],
        )));
        assert_eq!(d.name, "Kitchen.Speaker");
    }

    #[test]
    fn the_filter_keeps_only_the_wanted_ids() {
        let wanted = [DeviceId::new("fake-device-0002")];
        let mut t = Table::new(Some(&wanted));
        assert!(t
            .resolved(record(WIIM, &["192.168.1.40"], &wiim_txt()))
            .is_empty());
        let d = found(t.resolved(record(
            "Other._tidalconnect._tcp.local.",
            &["192.168.1.41"],
            &[("id", "fake-device-0002"), ("fn", "Kitchen")],
        )));
        assert_eq!(d.name, "Kitchen");
    }

    #[test]
    fn a_goodbye_from_every_instance_reports_the_device_gone() {
        let mut t = Table::new(None);
        found(t.resolved(record(WIIM, &["192.168.1.40"], &wiim_txt())));
        found(t.resolved(record(WIIM_2, &["10.0.0.40"], &wiim_txt())));
        let d = found(t.removed(WIIM));
        assert_eq!(d.addrs, vec![ip("10.0.0.40")]);
        assert_eq!(
            t.removed(WIIM_2),
            vec![BrowseEvent::Gone(DeviceId::new("fake-device-0001"))]
        );
        assert!(t.removed(WIIM_2).is_empty());
    }

    #[test]
    fn an_instance_that_changes_its_id_moves_to_the_new_device() {
        let mut t = Table::new(None);
        found(t.resolved(record(WIIM, &["192.168.1.40"], &wiim_txt())));
        let changes = t.resolved(record(
            WIIM,
            &["192.168.1.42"],
            &[("id", "fake-device-0003"), ("fn", "Replaced")],
        ));
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert_eq!(
            changes[0],
            BrowseEvent::Gone(DeviceId::new("fake-device-0001"))
        );
        let BrowseEvent::Found(d) = &changes[1] else {
            panic!("{changes:?}")
        };
        assert_eq!(d.addrs, vec![ip("192.168.1.42")], "no stale address");
    }

    #[test]
    fn a_rename_is_reported_and_the_latest_record_names_the_device() {
        let mut t = Table::new(None);
        found(t.resolved(record(WIIM, &["192.168.1.40"], &wiim_txt())));
        let mut txt = wiim_txt();
        txt[0] = ("fn", "Fake Den");
        assert_eq!(
            found(t.resolved(record(WIIM_2, &[], &txt))).name,
            "Fake Den"
        );
        txt[0] = ("fn", "Fake Attic");
        assert_eq!(
            found(t.resolved(record(WIIM, &[], &txt))).name,
            "Fake Attic"
        );
    }

    #[test]
    fn debug_leaves_the_addresses_out() {
        let mut t = Table::new(None);
        let d = found(t.resolved(record(WIIM, &["192.168.1.40"], &wiim_txt())));
        let shown = format!("{d:?}");
        assert!(!shown.contains("192.168"), "{shown}");
        assert!(!shown.contains("fake-device-0001"), "{shown}");
        assert!(shown.contains("Fake Living Room"), "{shown}");
    }
}
