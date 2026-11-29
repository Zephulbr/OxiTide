//! The on-demand device browse behind `get_cast_devices` (TC-D8).
//!
//! One browse at a time: a call while one runs joins it and gets the list so far. Each
//! change (a device found, renamed or gone) hands the whole list to the caller's `emit`
//! (`cast_devices_changed`). The browse ends after its timeout or on [`Discovery::stop`],
//! and its stream, and with it the mDNS socket, is dropped then.
//!
//! The browse is a task on the caller's Tokio runtime (the command's): it owns no runtime,
//! so it can end or be dropped inside an async command (the `TidalResolver` rule). The
//! [`Browser`] seam lets tests feed parsed events; they never open a multicast socket.

use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{Stream, StreamExt};
use oxitide_connect::BrowseEvent;
use tokio::sync::oneshot;

use super::CastDeviceDto;

/// A browse's changes; dropping it ends the browse and closes its socket.
pub type DeviceStream = Pin<Box<dyn Stream<Item = BrowseEvent> + Send>>;

/// Opens a browse.
pub trait Browser: Send + Sync {
    /// Starts a browse of at most `timeout`. Called inside a Tokio runtime.
    fn browse(&self, timeout: Duration) -> Result<DeviceStream, String>;
}

/// The real browse: `oxitide_connect::browse`, every Connect device on the LAN.
pub struct MdnsBrowser;

impl Browser for MdnsBrowser {
    fn browse(&self, timeout: Duration) -> Result<DeviceStream, String> {
        let browse = oxitide_connect::browse(timeout, None).map_err(|e| e.to_string())?;
        Ok(Box::pin(futures_util::stream::unfold(
            browse,
            |mut browse| async move { browse.next().await.map(|event| (event, browse)) },
        )))
    }
}

type Emit = Arc<dyn Fn(Vec<CastDeviceDto>) + Send + Sync>;

struct Running {
    id: u64,
    devices: Vec<CastDeviceDto>,
    /// Dropped (or sent) to end the browse.
    _stop: oneshot::Sender<()>,
}

pub struct Discovery {
    browser: Arc<dyn Browser>,
    running: Mutex<Option<Running>>,
    next_id: AtomicU64,
}

impl Discovery {
    pub fn new(browser: Arc<dyn Browser>) -> Self {
        Self {
            browser,
            running: Mutex::new(None),
            next_id: AtomicU64::new(1),
        }
    }

    /// Starts a browse, or joins the one running; returns the devices found so far.
    /// Must be called inside a Tokio runtime.
    pub fn start(
        self: &Arc<Self>,
        timeout: Duration,
        emit: impl Fn(Vec<CastDeviceDto>) + Send + Sync + 'static,
    ) -> Result<Vec<CastDeviceDto>, String> {
        let mut running = self.running.lock().unwrap();
        if let Some(current) = running.as_ref() {
            return Ok(current.devices.clone());
        }
        let stream = self.browser.browse(timeout)?;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (stop, stopped) = oneshot::channel();
        *running = Some(Running {
            id,
            devices: Vec::new(),
            _stop: stop,
        });
        drop(running);
        let emit: Emit = Arc::new(emit);
        tokio::spawn(self.clone().drive(id, stream, stopped, emit));
        Ok(Vec::new())
    }

    /// Ends the running browse, if any (`stop_cast_discovery`). Returns whether one ran.
    pub fn stop(&self) -> bool {
        self.running.lock().unwrap().take().is_some()
    }

    /// The running browse's list so far (empty when none runs).
    pub fn devices(&self) -> Vec<CastDeviceDto> {
        self.running
            .lock()
            .unwrap()
            .as_ref()
            .map(|running| running.devices.clone())
            .unwrap_or_default()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_running(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    async fn drive(
        self: Arc<Self>,
        id: u64,
        mut stream: DeviceStream,
        mut stopped: oneshot::Receiver<()>,
        emit: Emit,
    ) {
        loop {
            let event = tokio::select! {
                event = stream.next() => event,
                _ = &mut stopped => None,
            };
            let Some(event) = event else { break };
            if let Some(list) = self.apply(id, event) {
                emit(list);
            }
        }
        // Closes the socket before the slot frees, so a new browse never overlaps it.
        drop(stream);
        let mut running = self.running.lock().unwrap();
        if running.as_ref().is_some_and(|r| r.id == id) {
            *running = None;
        }
    }

    /// Applies one change to browse `id`'s list; the new list when it changed.
    fn apply(&self, id: u64, event: BrowseEvent) -> Option<Vec<CastDeviceDto>> {
        let mut running = self.running.lock().unwrap();
        let current = running.as_mut().filter(|r| r.id == id)?;
        let devices = &mut current.devices;
        match event {
            BrowseEvent::Found(device) => {
                let dto = CastDeviceDto::from_device(&device);
                match devices.iter_mut().find(|d| d.id == dto.id) {
                    Some(existing) if *existing == dto => return None,
                    Some(existing) => *existing = dto,
                    None => devices.push(dto),
                }
            }
            BrowseEvent::Gone(gone) => {
                let before = devices.len();
                devices.retain(|d| d.id != gone.as_str());
                if devices.len() == before {
                    return None;
                }
            }
        }
        devices.sort_by_key(|device| device.name.to_lowercase());
        Some(devices.clone())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use oxitide_connect::{Device, DeviceId};
    use std::sync::atomic::AtomicUsize;
    use tokio::sync::mpsc;

    /// A browser fed by the test. Counts browses and notices when a stream is dropped
    /// (the socket closing).
    #[derive(Default)]
    pub(crate) struct FakeBrowser {
        pub browses: AtomicUsize,
        pub closed: Arc<AtomicUsize>,
        feed: Mutex<Option<mpsc::UnboundedSender<BrowseEvent>>>,
    }

    struct Closing {
        events: mpsc::UnboundedReceiver<BrowseEvent>,
        closed: Arc<AtomicUsize>,
    }

    impl Drop for Closing {
        fn drop(&mut self) {
            self.closed.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl FakeBrowser {
        pub(crate) fn send(&self, event: BrowseEvent) {
            if let Some(feed) = self.feed.lock().unwrap().as_ref() {
                let _ = feed.send(event);
            }
        }

        /// Ends the current browse as a timeout does.
        fn end(&self) {
            self.feed.lock().unwrap().take();
        }
    }

    impl Browser for FakeBrowser {
        fn browse(&self, _timeout: Duration) -> Result<DeviceStream, String> {
            self.browses.fetch_add(1, Ordering::SeqCst);
            let (feed, events) = mpsc::unbounded_channel();
            *self.feed.lock().unwrap() = Some(feed);
            let closing = Closing {
                events,
                closed: self.closed.clone(),
            };
            Ok(Box::pin(futures_util::stream::unfold(
                closing,
                |mut closing| async move { closing.events.recv().await.map(|e| (e, closing)) },
            )))
        }
    }

    pub(crate) fn device(id: &str, name: &str) -> Device {
        Device {
            id: DeviceId::new(id),
            name: name.into(),
            model: Some("Fake Sound".into()),
            version: None,
            addrs: vec!["192.168.1.40".parse().unwrap()],
            port: 2019,
        }
    }

    type Lists = Arc<Mutex<Vec<Vec<CastDeviceDto>>>>;

    fn recorder() -> (Lists, impl Fn(Vec<CastDeviceDto>) + Send + Sync + 'static) {
        let lists: Lists = Arc::default();
        let sink = lists.clone();
        (lists, move |list| sink.lock().unwrap().push(list))
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    fn names(list: &[CastDeviceDto]) -> Vec<&str> {
        list.iter().map(|d| d.name.as_str()).collect()
    }

    #[tokio::test]
    async fn changes_emit_the_whole_list_and_a_second_call_joins() {
        let browser = Arc::new(FakeBrowser::default());
        let discovery = Arc::new(Discovery::new(browser.clone()));
        let (lists, emit) = recorder();
        assert!(discovery
            .start(Duration::from_secs(5), emit)
            .unwrap()
            .is_empty());
        browser.send(BrowseEvent::Found(device("b", "Living room")));
        browser.send(BrowseEvent::Found(device("a", "Kitchen")));
        browser.send(BrowseEvent::Found(device("a", "Kitchen"))); // no change
        settle().await;
        {
            let lists = lists.lock().unwrap();
            assert_eq!(lists.len(), 2, "one list per change");
            assert_eq!(names(&lists[1]), vec!["Kitchen", "Living room"]);
            assert_eq!(lists[1][0].id, "a");
            assert_eq!(lists[1][0].model.as_deref(), Some("Fake Sound"));
        }

        // A second call joins: no new browse, the list so far.
        let (_, other) = recorder();
        let joined = discovery.start(Duration::from_secs(5), other).unwrap();
        assert_eq!(names(&joined), vec!["Kitchen", "Living room"]);
        assert_eq!(browser.browses.load(Ordering::SeqCst), 1);

        browser.send(BrowseEvent::Found(device("a", "Den")));
        browser.send(BrowseEvent::Gone(DeviceId::new("b")));
        browser.send(BrowseEvent::Gone(DeviceId::new("zz"))); // not listed
        settle().await;
        let lists = lists.lock().unwrap();
        assert_eq!(lists.len(), 4);
        assert_eq!(names(&lists[2]), vec!["Den", "Living room"]);
        assert_eq!(names(&lists[3]), vec!["Den"]);
    }

    #[tokio::test]
    async fn stop_and_the_timeout_close_the_browse() {
        let browser = Arc::new(FakeBrowser::default());
        let discovery = Arc::new(Discovery::new(browser.clone()));
        let (lists, emit) = recorder();
        discovery.start(Duration::from_secs(5), emit).unwrap();
        assert!(discovery.is_running());
        assert!(discovery.stop());
        settle().await;
        assert_eq!(
            browser.closed.load(Ordering::SeqCst),
            1,
            "the socket closed"
        );
        assert!(!discovery.is_running());
        assert!(!discovery.stop(), "nothing left to stop");
        browser.send(BrowseEvent::Found(device("a", "Kitchen")));
        settle().await;
        assert!(
            lists.lock().unwrap().is_empty(),
            "a stopped browse emits nothing"
        );

        // The next call browses afresh; a browse that ends on its own frees the slot.
        let (_, emit) = recorder();
        discovery.start(Duration::from_secs(5), emit).unwrap();
        assert_eq!(browser.browses.load(Ordering::SeqCst), 2);
        browser.end();
        settle().await;
        assert!(!discovery.is_running());
        assert_eq!(browser.closed.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn the_setting_off_returns_nothing_and_opens_no_browse() {
        let browser = Arc::new(FakeBrowser::default());
        let discovery = Arc::new(Discovery::new(browser.clone()));
        let (lists, emit) = recorder();
        assert!(crate::cast::cast_devices(false, &discovery, emit)
            .unwrap()
            .is_empty());
        assert_eq!(browser.browses.load(Ordering::SeqCst), 0, "no socket");
        assert!(!discovery.is_running());
        assert!(lists.lock().unwrap().is_empty());

        let (_, emit) = recorder();
        crate::cast::cast_devices(true, &discovery, emit).unwrap();
        assert_eq!(browser.browses.load(Ordering::SeqCst), 1);
        discovery.stop();
    }

    struct Failing;

    impl Browser for Failing {
        fn browse(&self, _timeout: Duration) -> Result<DeviceStream, String> {
            Err("no network".into())
        }
    }

    #[tokio::test]
    async fn a_browse_that_cannot_start_is_an_error_and_leaves_nothing_running() {
        let discovery = Arc::new(Discovery::new(Arc::new(Failing)));
        assert!(discovery.start(Duration::from_secs(5), |_| {}).is_err());
        assert!(!discovery.is_running());
    }

    /// The browse lives on the command's runtime: dropping everything inside an async
    /// context must not panic (the `TidalResolver` rule).
    #[tokio::test]
    async fn the_browse_drops_inside_an_async_context() {
        let browser = Arc::new(FakeBrowser::default());
        let discovery = Arc::new(Discovery::new(browser.clone()));
        discovery.start(Duration::from_secs(5), |_| {}).unwrap();
        drop(discovery);
        drop(browser);
        settle().await;
    }
}
