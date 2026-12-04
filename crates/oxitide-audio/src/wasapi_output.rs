#![cfg(windows)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rtrb::{Producer, RingBuffer};
use wasapi::{DeviceEnumerator, DeviceState, Direction, SampleType, StreamMode, WaveFormat};

use crate::decode::PcmBuffer;
use crate::endpoint_volume::EndpointVolume;
use crate::error::{Error, Result};
use crate::gain::{scale_le_words, GainRamp, WordKind};
use crate::output::{
    aligned_period_frames, audio_client_error_name, exclusive_formats, exclusive_volume, platform,
    volume_gain, AudioOutput, AudioOutputSpec, ExclusiveFallback, ExclusiveVolume, OutputMode,
    OutputStatus, VolumeControl, AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED, EXCLUSIVE_ALIGN_BYTES,
    NO_DEVICE_VOLUME_ERROR, SOFTWARE_VOLUME_NOTICE,
};
use crate::ring::{self, pop_frames_le, push_samples, Starvation};

/// Floor for the ring so tiny formats still leave room for the device period.
const MIN_RING_SAMPLES: usize = 4096;

/// The shared-mode device buffer, in device periods (~10 ms each). The pump
/// tops it up every period, so it rides out this much delay of the pump
/// thread, less one period, before the device plays a gap. One period left
/// no margin at all (issue #20); exclusive mode already used four.
const SHARED_BUFFER_PERIODS: i64 = 4;

/// At most one "ran dry" warning this often; every gap is still counted.
const DRY_LOG_EVERY: Duration = Duration::from_secs(10);

/// Watches a shared-mode device buffer for gaps the ring's own count cannot
/// see: the ring holds audio, but the pump woke too late to pass it on, so
/// the device played silence (issue #20 reported zero underruns with blips).
struct DryWatch {
    buffer_frames: usize,
    buffer_time: Duration,
    /// When the device buffer was last known full (a write, or a wake that
    /// found no room).
    topped_up: Option<Instant>,
    last_log: Option<Instant>,
}

/// The device buffer is empty and more than its whole length has passed
/// since it was last full: the device needed audio it did not have.
fn device_ran_dry(
    available: usize,
    buffer_frames: usize,
    since_full: Duration,
    buffer_time: Duration,
) -> bool {
    buffer_frames > 0 && available >= buffer_frames && since_full > buffer_time
}

/// Handshake with the pump thread for a mid-session flush (seek): the caller
/// bumps `requested` and waits until `completed` catches up. Keeps the device
/// open, so exclusive-mode DACs do not re-lock (audible click/hiss).
#[derive(Default)]
struct FlushSignal {
    requested: AtomicU64,
    completed: Mutex<u64>,
    cond: Condvar,
}

impl FlushSignal {
    fn request(&self) -> u64 {
        self.requested.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn pending(&self) -> bool {
        *self.completed.lock().unwrap() < self.requested.load(Ordering::SeqCst)
    }

    fn complete(&self) {
        let mut completed = self.completed.lock().unwrap();
        *completed = self.requested.load(Ordering::SeqCst);
        self.cond.notify_all();
    }

    /// Wait until `seq` has been completed. False on timeout.
    fn wait(&self, seq: u64) -> bool {
        let completed = self.completed.lock().unwrap();
        let (completed, timeout) = self
            .cond
            .wait_timeout_while(completed, Duration::from_secs(1), |done| *done < seq)
            .unwrap();
        let timed_out = timeout.timed_out();
        drop(completed);
        !timed_out
    }
}

pub struct WasapiOutput {
    device_id: Option<String>,
    resolved_device_id: Option<String>,
    producer: Option<Producer<u32>>,
    /// Rate × channels of the open stream; paces waits on a full ring.
    samples_per_sec: usize,
    /// The device buffer negotiated at open, in ms. The pump keeps it full,
    /// so it adds to the ring in `queued_ms`.
    device_ms: u32,
    worker: Option<JoinHandle<()>>,
    stop: Arc<AtomicBool>,
    flush: Option<Arc<FlushSignal>>,
    /// The volume the device thread applies (the engine's, once attached).
    control: Arc<VolumeControl>,
    device_lost: Arc<AtomicBool>,
    /// Set by device notifications when this open fell back from the selected
    /// device and that device (or the default) is back: see `needs_reopen`.
    rejoin: Arc<AtomicBool>,
    status: Arc<Mutex<OutputStatus>>,
    /// Shared with every pump thread this output starts, so the count spans
    /// reopens.
    starvation: Arc<Starvation>,
}

impl WasapiOutput {
    pub fn new() -> Self {
        Self {
            device_id: None,
            resolved_device_id: None,
            producer: None,
            samples_per_sec: 0,
            device_ms: 0,
            worker: None,
            stop: Arc::new(AtomicBool::new(false)),
            flush: None,
            control: Arc::new(VolumeControl::default()),
            device_lost: Arc::new(AtomicBool::new(false)),
            rejoin: Arc::new(AtomicBool::new(false)),
            status: Arc::new(Mutex::new(OutputStatus::default())),
            starvation: Arc::new(Starvation::default()),
        }
    }

    fn shutdown_worker(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        self.producer = None;
        self.flush = None;
    }
}

impl Default for WasapiOutput {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioOutput for WasapiOutput {
    fn open(&mut self, spec: &AudioOutputSpec) -> Result<()> {
        self.shutdown_worker();
        platform::ensure_com()?;
        self.device_id = spec.device_id.clone();
        self.resolved_device_id = None;
        self.device_lost.store(false, Ordering::SeqCst);
        // A fresh flag per open: a notification for the previous session's
        // device must not reopen this one.
        self.rejoin = Arc::new(AtomicBool::new(false));

        let sample_rate = spec.info.sample_rate;
        let channels = spec.info.channels;
        self.samples_per_sec = sample_rate as usize * channels as usize;
        let frames = (sample_rate as usize * channels as usize) / 5;
        let (producer, mut consumer) = RingBuffer::<u32>::new(frames.max(MIN_RING_SAMPLES));

        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let spec_thread = spec.clone();
        let lost = self.device_lost.clone();
        let rejoin = self.rejoin.clone();
        let flush = Arc::new(FlushSignal::default());
        let flush_thread = flush.clone();
        self.starvation.disarm();
        let starvation = self.starvation.clone();
        let control = self.control.clone();

        let handle = std::thread::Builder::new()
            .name("oxitide-wasapi".into())
            .spawn(move || {
                // Refills the device buffer every period (issue #20).
                let _priority =
                    crate::thread_priority::raise(crate::thread_priority::AudioThread::Device);
                match setup_device(&spec_thread, &lost, &rejoin, starvation, control) {
                    Ok((mut session, ready)) => {
                        let _ = ready_tx.send(Ok(ready));
                        if let Err(e) = session.pump(&mut consumer, &stop_thread, &flush_thread) {
                            tracing::error!("wasapi output stopped: {e}");
                            // Seen as AUDCLNT_E_DEVICE_INVALIDATED (0x88890004)
                            // when a USB DAC drops off: report the device lost now;
                            // the engine heard nothing for 2 s (the ring's stall
                            // timeout) before.
                            lost.store(true, Ordering::SeqCst);
                        }
                    }
                    Err(e) => {
                        // Setup failed before any audio was written.
                        let _ = ready_tx.send(Err(e.to_string()));
                    }
                }
            })
            .map_err(|e| Error::Output(e.to_string()))?;

        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(ready)) => {
                self.producer = Some(producer);
                self.worker = Some(handle);
                self.stop = stop;
                self.flush = Some(flush);
                self.resolved_device_id = ready.device_id;
                self.device_ms = frames_to_ms(ready.buffer_frames, sample_rate);
                *self.status.lock().unwrap() = ready.status;
            }
            Ok(Err(message)) => {
                stop.store(true, Ordering::SeqCst);
                let _ = handle.join();
                return Err(Error::Output(message));
            }
            Err(_) => {
                stop.store(true, Ordering::SeqCst);
                let _ = handle.join();
                return Err(Error::Output(
                    "audio device did not initialize in time".into(),
                ));
            }
        }
        // The device thread applies the volume from `control` from its first
        // period on.
        Ok(())
    }

    fn start(&mut self) -> Result<()> {
        Ok(())
    }

    fn write(&mut self, buf: &PcmBuffer) -> Result<()> {
        if self.device_lost.load(Ordering::SeqCst) {
            return Err(Error::Output("output device unavailable".into()));
        }
        // The ring holds unscaled samples: volume is applied as they leave
        // for the device (`DeviceSession::write_frames`), so a change is not
        // held back by the ~200 ms already queued. The requested mode can
        // differ from the mode that actually opened (exclusive -> shared
        // fallback), so convert to what the device accepts.
        let actual_mode = self.status.lock().unwrap().mode;
        let rate = self.samples_per_sec;
        let producer = self
            .producer
            .as_mut()
            .ok_or_else(|| Error::Output("output not open".into()))?;
        let pushed = match buf {
            PcmBuffer::F32(v) => push_samples(producer, v, rate, |sample| sample.to_bits()),
            PcmBuffer::I32(v) if actual_mode == OutputMode::Exclusive => {
                push_samples(producer, v, rate, |sample| sample as u32)
            }
            // Shared output fell back from exclusive: the device wants float
            // samples. Left-aligned i32 -> f32 is a pure divide.
            PcmBuffer::I32(v) => push_samples(producer, v, rate, |sample| {
                (sample as f32 / 2_147_483_648.0).to_bits()
            }),
        };
        self.starvation.arm();
        pushed
    }

    /// Picked up by the device thread within one period, as a glide of the
    /// samples. The device's own (endpoint) volume is never set: exclusive
    /// output on a device with hardware volume gets unity from the engine.
    fn set_volume(&mut self, volume: f32) -> Result<()> {
        self.control.set(volume);
        Ok(())
    }

    fn attach_volume(&mut self, control: Arc<VolumeControl>) {
        self.control = control;
    }

    fn flush(&mut self) -> Result<()> {
        let Some(signal) = self.flush.clone() else {
            return Ok(());
        };
        let seq = signal.request();
        if !signal.wait(seq) {
            return Err(Error::Output("audio device did not flush in time".into()));
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        self.shutdown_worker();
        Ok(())
    }

    fn status(&self) -> OutputStatus {
        let mut status = self.status.lock().unwrap().clone();
        // Unity is a true pass-through, so only a lower volume costs
        // bit-perfect: the app's volume on a device without its own (with a
        // notice), or a sleep fade on a fixed one (brief, no notice).
        if status.mode == OutputMode::Exclusive && self.control.position() < 1.0 {
            status.bit_perfect = false;
            if !status.volume_fixed {
                status
                    .notice
                    .get_or_insert_with(|| SOFTWARE_VOLUME_NOTICE.into());
            }
        }
        if self.device_lost.load(Ordering::SeqCst) {
            status.bit_perfect = false;
            status.notice = Some("output device disconnected".into());
        }
        status
    }

    fn queued_ms(&self) -> Option<u32> {
        let producer = self.producer.as_ref()?;
        let ring = ring::queued_ms(
            producer.buffer().capacity(),
            producer.slots(),
            self.samples_per_sec,
        );
        Some(ring + self.device_ms)
    }

    fn underruns(&self) -> Option<u64> {
        Some(self.starvation.count())
    }

    fn needs_reopen(&self) -> bool {
        self.producer.is_some() && self.rejoin.load(Ordering::SeqCst)
    }

    fn drain(&mut self, cancel: &dyn Fn() -> bool) -> Result<()> {
        if let Some(producer) = self.producer.as_ref() {
            let lost = &self.device_lost;
            ring::wait_drained(producer, self.samples_per_sec, self.device_ms, &|| {
                cancel() || lost.load(Ordering::SeqCst)
            });
        }
        Ok(())
    }
}

fn frames_to_ms(frames: u32, rate: u32) -> u32 {
    if rate == 0 {
        0
    } else {
        (frames as u64 * 1000 / rate as u64) as u32
    }
}

impl Drop for WasapiOutput {
    fn drop(&mut self) {
        self.shutdown_worker();
    }
}

struct DeviceReady {
    device_id: Option<String>,
    status: OutputStatus,
    /// The endpoint buffer, in frames of the stream format.
    buffer_frames: u32,
}

struct DeviceSession {
    client: wasapi::AudioClient,
    render: wasapi::AudioRenderClient,
    event: Option<wasapi::Handle>,
    channels: usize,
    /// One device period of bytes, reused (was one allocation per period).
    scratch: Vec<u8>,
    starvation: Arc<Starvation>,
    control: Arc<VolumeControl>,
    /// The software gain, applied to each period as it leaves for the device.
    ramp: GainRamp,
    /// How the ring words encode samples (the device's format).
    kind: WordKind,
    /// Shared mode only; an exclusive event wake always finds the whole
    /// buffer free.
    dry_watch: Option<DryWatch>,
    // Kept alive so device-change notifications keep firing.
    _registration: Option<wasapi::DeviceEventRegistration>,
}

impl DeviceSession {
    fn pump(
        &mut self,
        consumer: &mut rtrb::Consumer<u32>,
        stop: &AtomicBool,
        flush: &FlushSignal,
    ) -> Result<()> {
        // Prime the buffer before starting.
        self.write_frames(consumer, false)?;
        self.client.start_stream().map_err(to_error)?;
        while !stop.load(Ordering::SeqCst) {
            if flush.pending() {
                let result = self.flush_stream(consumer);
                // Always ack so a failed flush cannot hang the engine.
                flush.complete();
                result?;
                continue;
            }
            match &self.event {
                Some(event) => {
                    if event.wait_for_event(200).is_err() {
                        continue; // timeout: re-check the stop flag
                    }
                }
                // Polling exclusive: no event handle, just poll.
                None => std::thread::sleep(Duration::from_millis(5)),
            }
            self.write_frames(consumer, true)?;
        }
        let _ = self.client.stop_stream();
        Ok(())
    }

    /// Discard everything buffered (ring and device) and restart the stream on
    /// the already-negotiated client. Used by seeks so the endpoint is not
    /// released and exclusive-mode DACs do not re-lock.
    fn flush_stream(&mut self, consumer: &mut rtrb::Consumer<u32>) -> Result<()> {
        self.client.stop_stream().map_err(to_error)?;
        let queued = consumer.slots();
        if let Ok(chunk) = consumer.read_chunk(queued) {
            chunk.commit_all();
        }
        self.starvation.disarm();
        // Shared mode only; in exclusive mode Stop already discards the buffer.
        let _ = self.client.reset_stream();
        self.write_frames(consumer, false)?;
        self.client.start_stream().map_err(to_error)
    }

    /// Hand the device everything it has room for, from the ring; silence for
    /// what the ring cannot cover (an underrun pads whole frames, see
    /// `ring::pop_frames_le`). `scratch` is reused across periods. `woke` is
    /// false for the writes that fill an emptied buffer (start, flush).
    fn write_frames(&mut self, consumer: &mut rtrb::Consumer<u32>, woke: bool) -> Result<()> {
        let frames = self
            .client
            .get_available_space_in_frames()
            .map_err(to_error)? as usize;
        if let Some(watch) = self.dry_watch.as_mut() {
            let now = Instant::now();
            let since_full = watch.topped_up.map(|at| now.saturating_duration_since(at));
            if let Some(since_full) = since_full.filter(|_| woke) {
                if device_ran_dry(frames, watch.buffer_frames, since_full, watch.buffer_time)
                    && self.starvation.device_dry()
                    && watch
                        .last_log
                        .is_none_or(|at| now.saturating_duration_since(at) >= DRY_LOG_EVERY)
                {
                    watch.last_log = Some(now);
                    tracing::warn!(
                        "shared output ran dry: nothing reached the device for {} ms (its buffer holds {} ms)",
                        since_full.as_millis(),
                        watch.buffer_time.as_millis()
                    );
                }
            }
            watch.topped_up = Some(now);
        }
        if frames == 0 {
            return Ok(());
        }
        self.scratch.resize(frames * self.channels * 4, 0);
        let taken = pop_frames_le(consumer, self.channels, &mut self.scratch);
        self.starvation.observe(taken, frames);
        self.ramp.retarget(volume_gain(self.control.position()));
        let kind = self.kind;
        self.ramp
            .apply_frames(&mut self.scratch, self.channels * 4, |frame, gain| {
                scale_le_words(frame, gain, kind)
            });
        self.render
            .write_to_device(frames, &self.scratch, None)
            .map_err(to_error)
    }
}

/// Resolve the requested device, falling back to the system default when the
/// id no longer exists or is not active (a USB DAC that is off, still waking
/// or unplugged keeps its endpoint id, but cannot be opened). The bool is true
/// when a fallback happened.
fn resolve_device(
    enumerator: &DeviceEnumerator,
    wanted: Option<&str>,
) -> Result<(wasapi::Device, bool)> {
    if let Some(id) = wanted {
        if let Ok(device) = enumerator.get_device(id) {
            // An unreadable state is not proof the device is gone: try it.
            match device.get_state() {
                Ok(DeviceState::Active) | Err(_) => return Ok((device, false)),
                Ok(state) => tracing::debug!("output device {id} is {state}"),
            }
        }
    }
    let device = enumerator
        .get_default_device(&Direction::Render)
        .map_err(to_error)?;
    Ok((device, wanted.is_some()))
}

/// A device notification, as a session that fell back sees it.
#[derive(Debug, Clone, Copy)]
enum DeviceNotice<'a> {
    Added(&'a str),
    State(&'a str, DeviceState),
    Default {
        direction: Direction,
        role: wasapi::Role,
        id: Option<&'a str>,
    },
}

/// True when a session playing on the default in place of `wanted` should
/// reopen: `wanted` arrived or became active, or the render/console default it
/// stands in for moved. The reopen resolves `wanted` again, so a default move
/// while `wanted` is still away just follows the new default.
fn fallback_rejoins(wanted: &str, our_id: Option<&str>, notice: DeviceNotice<'_>) -> bool {
    match notice {
        DeviceNotice::Added(id) => id == wanted,
        DeviceNotice::State(id, state) => id == wanted && state == DeviceState::Active,
        DeviceNotice::Default {
            direction,
            role,
            id,
        } => direction == Direction::Render && role == wasapi::Role::Console && id != our_id,
    }
}

/// True when a default-device change means the device this session opened is
/// no longer the one we are playing to. Only the render/console default
/// matters: wasapi reports changes for every flow and role.
fn default_change_invalidates(
    opened_default: bool,
    direction: Direction,
    role: wasapi::Role,
    our_id: Option<&str>,
    new_id: Option<&str>,
) -> bool {
    opened_default
        && direction == Direction::Render
        && role == wasapi::Role::Console
        && new_id != our_id
}

/// The exclusive device buffer, in device periods (as shared mode's).
const EXCLUSIVE_BUFFER_PERIODS: i64 = 4;

/// A WASAPI failure with its HRESULT spelled out: the system message for the
/// `AUDCLNT_E_*` codes is usually empty, and the code is what tells "not
/// allowed" from "in use" from "unsupported" (issue #25).
fn describe(e: &wasapi::WasapiError) -> String {
    let wasapi::WasapiError::Windows(win) = e else {
        return e.to_string();
    };
    let code = win.code().0 as u32;
    match audio_client_error_name(code) {
        Some(name) => format!("{name} (0x{code:08X})"),
        None => format!("0x{code:08X} {}", win.message())
            .trim_end()
            .to_string(),
    }
}

fn hresult(e: &wasapi::WasapiError) -> Option<u32> {
    match e {
        wasapi::WasapiError::Windows(win) => Some(win.code().0 as u32),
        _ => None,
    }
}

/// Try every negotiated exclusive format in order. The error lists why each
/// one failed, for the log.
fn try_exclusive(
    device: &wasapi::Device,
    spec: &AudioOutputSpec,
    def_time: i64,
    min_time: i64,
) -> Result<wasapi::AudioClient> {
    let formats = exclusive_formats(&spec.info);
    if formats.is_empty() {
        return Err(Error::Output(format!(
            "the stream ({:?}) is not 16- or 24-bit integer PCM",
            spec.info.format
        )));
    }
    let mut failures = Vec::new();
    for format in formats {
        let label = format!("{} Hz {}-bit in 32", format.sample_rate, format.valid_bits);
        let wave = WaveFormat::new(
            32,
            format.valid_bits as usize,
            &SampleType::Int,
            format.sample_rate as usize,
            format.channels as usize,
            None,
        );
        let client = match device.get_iaudioclient() {
            Ok(client) => client,
            Err(e) => {
                failures.push(format!("{label}: {}", describe(&e)));
                continue;
            }
        };
        let accepted = match client.is_supported_exclusive_with_quirks(&wave) {
            Ok(accepted) => accepted,
            Err(_) => {
                // The quirks helper folds every refusal into "unsupported";
                // the plain query keeps the device's own code.
                let why = match client.is_supported(&wave, &wasapi::ShareMode::Exclusive) {
                    Err(e) => describe(&e),
                    Ok(_) => "no accepted channel layout".to_string(),
                };
                failures.push(format!("{label}: format refused, {why}"));
                continue;
            }
        };
        match initialize_exclusive(device, client, &accepted, def_time, min_time) {
            Ok(client) => return Ok(client),
            Err(why) => failures.push(format!("{label}: open failed, {why}")),
        }
    }
    Err(Error::Output(failures.join("; ")))
}

/// Initialize an exclusive polling stream on a device period that fills
/// whole 128-byte blocks. Should the device still ask for another size
/// (`AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED`), retry once with the size it names,
/// as the `IAudioClient::Initialize` documentation describes.
fn initialize_exclusive(
    device: &wasapi::Device,
    mut client: wasapi::AudioClient,
    format: &WaveFormat,
    def_time: i64,
    min_time: i64,
) -> std::result::Result<wasapi::AudioClient, String> {
    let rate = format.get_samplespersec() as i64;
    let to_frames = |hns: i64| ((hns * rate) as f64 / 10_000_000.0).round() as u32;
    let period_frames = aligned_period_frames(
        to_frames(def_time),
        format.get_blockalign(),
        EXCLUSIVE_ALIGN_BYTES,
        ((min_time * rate) as f64 / 10_000_000.0).ceil() as u32,
    );
    let period = wasapi::calculate_period_100ns(period_frames as i64, rate);
    // Polling exclusive supports more devices and avoids the documented
    // USB-driver stutter of event-driven exclusive.
    let mode = StreamMode::PollingExclusive {
        buffer_duration_hns: period * EXCLUSIVE_BUFFER_PERIODS,
        period_hns: period,
    };
    let first = match client.initialize_client(format, &Direction::Render, &mode) {
        Ok(()) => return Ok(client),
        Err(e) => e,
    };
    if hresult(&first) != Some(AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED) {
        return Err(describe(&first));
    }
    // After this failure the client reports the aligned size it wants; a
    // fresh client must take it (one client initializes once).
    let frames = client.get_buffer_size().map_err(|e| {
        format!(
            "{}, then no aligned size: {}",
            describe(&first),
            describe(&e)
        )
    })?;
    let period = wasapi::calculate_period_100ns(frames as i64, rate);
    tracing::info!(
        "exclusive open asked for an aligned buffer: retrying with {frames} frames ({period} hns)"
    );
    let mut client = device.get_iaudioclient().map_err(|e| describe(&e))?;
    let mode = StreamMode::PollingExclusive {
        buffer_duration_hns: period,
        period_hns: period,
    };
    client
        .initialize_client(format, &Direction::Render, &mode)
        .map(|()| client)
        .map_err(|e| format!("{}, then {} on retry", describe(&first), describe(&e)))
}

fn open_shared(
    device: &wasapi::Device,
    spec: &AudioOutputSpec,
    def_time: i64,
) -> Result<(wasapi::AudioClient, Option<wasapi::Handle>)> {
    let mut client = device.get_iaudioclient().map_err(to_error)?;
    let wave = WaveFormat::new(
        32,
        32,
        &SampleType::Float,
        spec.info.sample_rate as usize,
        spec.info.channels as usize,
        None,
    );
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: def_time * SHARED_BUFFER_PERIODS,
    };
    client
        .initialize_client(&wave, &Direction::Render, &mode)
        .map_err(to_error)?;
    let event = client.set_get_eventhandle().map_err(to_error)?;
    Ok((client, Some(event)))
}

/// Whether the device controls its own volume (endpoint hardware volume).
/// Only then does the system volume still apply to an exclusive stream, which
/// bypasses the audio engine; the value is only read, never set.
fn device_has_volume(device_id: Option<&str>) -> bool {
    match EndpointVolume::open(device_id) {
        Ok(volume) => volume.has_hardware_volume(),
        Err(e) => {
            tracing::debug!("no endpoint volume ({e}); treating the device as having none");
            false
        }
    }
}

fn setup_device(
    spec: &AudioOutputSpec,
    lost: &Arc<AtomicBool>,
    rejoin: &Arc<AtomicBool>,
    starvation: Arc<Starvation>,
    control: Arc<VolumeControl>,
) -> Result<(DeviceSession, DeviceReady)> {
    platform::ensure_com()?;
    let enumerator = DeviceEnumerator::new().map_err(to_error)?;
    let (device, fell_back) = resolve_device(&enumerator, spec.device_id.as_deref())?;
    let resolved_id = device.get_id().ok();

    let (def_time, min_time) = device
        .get_iaudioclient()
        .map_err(to_error)?
        .get_device_period()
        .map_err(to_error)?;

    let mut status = OutputStatus::default();
    let (client, event) = match spec.mode {
        OutputMode::Exclusive => match try_exclusive(&device, spec, def_time, min_time) {
            Ok(client) => {
                status.mode = OutputMode::Exclusive;
                status.bit_perfect = true;
                (client, None)
            }
            Err(e) => match spec.exclusive_fallback {
                // The notice stays generic; the log says why, so a pasted
                // diagnostics report can (issue #25).
                ExclusiveFallback::Shared => {
                    tracing::warn!(
                        "exclusive open failed on {}: {e}; using shared output",
                        device.get_friendlyname().unwrap_or_else(|_| "?".into())
                    );
                    status.notice = Some("exclusive mode unavailable; using shared output".into());
                    open_shared(&device, spec, def_time)?
                }
                ExclusiveFallback::WarnOnly => {
                    tracing::warn!(
                        "exclusive open failed on {}: {e}",
                        device.get_friendlyname().unwrap_or_else(|_| "?".into())
                    );
                    return Err(Error::Output(
                        "exclusive mode is not supported by this output device".into(),
                    ));
                }
            },
        },
        OutputMode::Shared => open_shared(&device, spec, def_time)?,
    };
    if status.mode == OutputMode::Exclusive {
        match exclusive_volume(
            device_has_volume(resolved_id.as_deref()),
            spec.exclusive_fallback,
        ) {
            ExclusiveVolume::Fixed => status.volume_fixed = true,
            ExclusiveVolume::Software => {}
            ExclusiveVolume::Refuse => return Err(Error::Output(NO_DEVICE_VOLUME_ERROR.into())),
        }
    }
    if fell_back {
        tracing::warn!(
            "output device {} unavailable; playing on the system default {} until it returns",
            spec.device_id.as_deref().unwrap_or_default(),
            resolved_id.as_deref().unwrap_or("?"),
        );
        status.notice = Some("selected output device unavailable; using system default".into());
    }

    let render = client.get_audiorenderclient().map_err(to_error)?;
    // IAudioClient has no stream latency in this binding; the buffer the pump
    // keeps full is the device-side part of the lead.
    let buffer_frames = client.get_buffer_size().unwrap_or(0);

    // Keep the device-change registration alive for the session.
    let mut registration = None;
    if let Ok(notify_enum) = DeviceEnumerator::new() {
        let mut callbacks = wasapi::DeviceEventCallbacks::new();
        {
            let lost = lost.clone();
            let our_id = resolved_id.clone();
            callbacks.set_device_removed_callback(move |id| {
                if our_id.as_deref() == Some(id.as_str()) {
                    lost.store(true, Ordering::SeqCst);
                }
            });
        }
        // A fallback stands in for the selected device: watch for it (or a
        // new default) so playback moves back without waiting for a format
        // change. Not device loss: the engine reopens in place, no pause.
        let wanted = spec.device_id.clone().filter(|_| fell_back);
        if let Some(wanted) = wanted.clone() {
            let rejoin = rejoin.clone();
            callbacks.set_device_added_callback(move |id| {
                if fallback_rejoins(&wanted, None, DeviceNotice::Added(&id)) {
                    rejoin.store(true, Ordering::SeqCst);
                }
            });
        }
        if let Some(wanted) = wanted.clone() {
            let rejoin = rejoin.clone();
            callbacks.set_device_state_callback(move |id, state| {
                if fallback_rejoins(&wanted, None, DeviceNotice::State(&id, state)) {
                    rejoin.store(true, Ordering::SeqCst);
                }
            });
        }
        {
            let lost = lost.clone();
            let rejoin = rejoin.clone();
            let our_id = resolved_id.clone();
            let opened_default = spec.device_id.is_none();
            callbacks.set_default_device_callback(move |direction, role, id| {
                if default_change_invalidates(
                    opened_default,
                    direction,
                    role,
                    our_id.as_deref(),
                    id.as_deref(),
                ) {
                    lost.store(true, Ordering::SeqCst);
                }
                if let Some(wanted) = wanted.as_deref() {
                    let notice = DeviceNotice::Default {
                        direction,
                        role,
                        id: id.as_deref(),
                    };
                    if fallback_rejoins(wanted, our_id.as_deref(), notice) {
                        rejoin.store(true, Ordering::SeqCst);
                    }
                }
            });
        }
        registration = notify_enum.register_notification_callback(callbacks).ok();
    }
    // The selected device may have come up between the resolve and the
    // registration, with no notification left to tell us.
    if fell_back {
        let back = spec
            .device_id
            .as_deref()
            .and_then(|id| enumerator.get_device(id).ok());
        if back.is_some_and(|device| matches!(device.get_state(), Ok(DeviceState::Active))) {
            rejoin.store(true, Ordering::SeqCst);
        }
    }

    let exclusive = status.mode == OutputMode::Exclusive;
    let start_gain = volume_gain(control.position());
    let session = DeviceSession {
        client,
        render,
        event,
        channels: spec.info.channels as usize,
        scratch: Vec::new(),
        starvation,
        control,
        ramp: GainRamp::new(start_gain, spec.info.sample_rate),
        // Exclusive streams take the engine's left-aligned integers; shared
        // ones take floats.
        kind: if exclusive {
            WordKind::I32
        } else {
            WordKind::F32
        },
        dry_watch: (!exclusive && spec.info.sample_rate > 0).then(|| DryWatch {
            buffer_frames: buffer_frames as usize,
            buffer_time: Duration::from_secs_f64(
                f64::from(buffer_frames) / f64::from(spec.info.sample_rate),
            ),
            topped_up: None,
            last_log: None,
        }),
        _registration: registration,
    };
    Ok((
        session,
        DeviceReady {
            device_id: resolved_id,
            status,
            buffer_frames,
        },
    ))
}

fn to_error(e: wasapi::WasapiError) -> Error {
    Error::Output(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::{PcmFormat, StreamInfo};

    #[test]
    fn the_device_ran_dry_only_when_empty_for_longer_than_its_buffer() {
        let buffer = Duration::from_millis(40);
        let ms = Duration::from_millis;
        assert!(device_ran_dry(1764, 1764, ms(55), buffer));
        assert!(
            !device_ran_dry(1764, 1764, ms(30), buffer),
            "empty, but the last write is still playing"
        );
        assert!(
            !device_ran_dry(441, 1764, ms(55), buffer),
            "audio was still queued"
        );
        assert!(
            !device_ran_dry(0, 0, ms(55), buffer),
            "no buffer size known"
        );
    }

    #[test]
    fn default_change_only_invalidates_render_console_defaults() {
        assert!(default_change_invalidates(
            true,
            Direction::Render,
            wasapi::Role::Console,
            Some("old"),
            Some("new")
        ));
        assert!(!default_change_invalidates(
            true,
            Direction::Render,
            wasapi::Role::Console,
            Some("same"),
            Some("same")
        ));
        assert!(!default_change_invalidates(
            true,
            Direction::Capture,
            wasapi::Role::Console,
            Some("old"),
            Some("new")
        ));
        assert!(!default_change_invalidates(
            true,
            Direction::Render,
            wasapi::Role::Communications,
            Some("old"),
            Some("new")
        ));
        assert!(!default_change_invalidates(
            false,
            Direction::Render,
            wasapi::Role::Console,
            Some("old"),
            Some("new")
        ));
    }

    #[test]
    fn a_fallback_rejoins_when_the_selected_device_comes_back() {
        let dac = "{dac}";
        let ours = Some("{monitor}");
        assert!(fallback_rejoins(dac, ours, DeviceNotice::Added(dac)));
        assert!(!fallback_rejoins(dac, ours, DeviceNotice::Added("{other}")));
        assert!(fallback_rejoins(
            dac,
            ours,
            DeviceNotice::State(dac, DeviceState::Active)
        ));
        assert!(!fallback_rejoins(
            dac,
            ours,
            DeviceNotice::State(dac, DeviceState::Unplugged)
        ));
        assert!(!fallback_rejoins(
            dac,
            ours,
            DeviceNotice::State("{other}", DeviceState::Active)
        ));
    }

    #[test]
    fn a_fallback_follows_a_new_render_console_default() {
        let dac = "{dac}";
        let ours = Some("{monitor}");
        let default = |direction, role, id| DeviceNotice::Default {
            direction,
            role,
            id,
        };
        assert!(fallback_rejoins(
            dac,
            ours,
            default(Direction::Render, wasapi::Role::Console, Some(dac))
        ));
        assert!(fallback_rejoins(
            dac,
            ours,
            default(Direction::Render, wasapi::Role::Console, Some("{tv}"))
        ));
        assert!(!fallback_rejoins(
            dac,
            ours,
            default(Direction::Render, wasapi::Role::Console, ours)
        ));
        assert!(!fallback_rejoins(
            dac,
            ours,
            default(Direction::Capture, wasapi::Role::Console, Some(dac))
        ));
        assert!(!fallback_rejoins(
            dac,
            ours,
            default(Direction::Render, wasapi::Role::Communications, Some(dac))
        ));
    }

    #[test]
    fn frames_to_ms_converts_at_the_stream_rate() {
        assert_eq!(frames_to_ms(480, 48_000), 10);
        assert_eq!(frames_to_ms(1_764, 44_100), 40);
        assert_eq!(frames_to_ms(480, 0), 0);
    }

    #[test]
    #[ignore = "requires an audio device"]
    fn opens_default_device_and_plays_a_second_of_silence() {
        let mut out = WasapiOutput::new();
        out.open(&AudioOutputSpec {
            device_id: None,
            info: StreamInfo {
                sample_rate: 44100,
                channels: 2,
                bits_per_sample: 16,
                format: PcmFormat::I32 { bits: 16 },
            },
            mode: OutputMode::Shared,
            exclusive_fallback: ExclusiveFallback::Shared,
        })
        .unwrap();
        out.start().unwrap();
        out.write(&PcmBuffer::F32(vec![0.0f32; 44100 * 2])).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        out.flush().unwrap();
        out.stop().unwrap();
    }

    /// Exclusive at 44.1 kHz / 24-bit and 16-bit, the issue #25 stream; a
    /// refusal fails with every format's reason. Needs a device that allows
    /// exclusive control and nothing else holding it.
    #[test]
    #[ignore = "requires an audio device that allows exclusive mode"]
    fn opens_the_default_device_exclusive_at_44_1_khz() {
        platform::ensure_com().unwrap();
        let enumerator = DeviceEnumerator::new().unwrap();
        let device = enumerator.get_default_device(&Direction::Render).unwrap();
        let (def_time, min_time) = device
            .get_iaudioclient()
            .unwrap()
            .get_device_period()
            .unwrap();
        for bits in [24, 16] {
            let spec = AudioOutputSpec {
                device_id: None,
                info: StreamInfo {
                    sample_rate: 44100,
                    channels: 2,
                    bits_per_sample: bits,
                    format: PcmFormat::I32 { bits },
                },
                mode: OutputMode::Exclusive,
                exclusive_fallback: ExclusiveFallback::WarnOnly,
            };
            let client = try_exclusive(&device, &spec, def_time, min_time)
                .unwrap_or_else(|e| panic!("{bits}-bit: {e}"));
            let frames = client.get_buffer_size().unwrap();
            println!("{bits}-bit: exclusive buffer {frames} frames");
            assert_eq!(frames * 8 % EXCLUSIVE_ALIGN_BYTES, 0);
        }
    }

    /// The device-gap watch (issue #20) must not count a steadily fed stream.
    #[test]
    #[ignore = "requires an audio device"]
    fn a_steadily_fed_shared_stream_counts_no_gaps() {
        let mut out = WasapiOutput::new();
        out.open(&AudioOutputSpec {
            device_id: None,
            info: StreamInfo {
                sample_rate: 44100,
                channels: 2,
                bits_per_sample: 16,
                format: PcmFormat::I32 { bits: 16 },
            },
            mode: OutputMode::Shared,
            exclusive_fallback: ExclusiveFallback::Shared,
        })
        .unwrap();
        out.start().unwrap();
        // 3 s in 50 ms writes; `write` waits while the ring is full.
        for _ in 0..60 {
            out.write(&PcmBuffer::F32(vec![0.0f32; 2205 * 2])).unwrap();
        }
        // Before the drain, whose end empties the ring on purpose.
        assert_eq!(out.underruns(), Some(0));
        out.stop().unwrap();
    }

    /// The end of the queue: `write` returns with the ring full, so a stop
    /// right after it would drop that audio. `drain` must wait for the ring
    /// and the device buffer to play out, then the ring reads empty.
    #[test]
    #[ignore = "requires an audio device"]
    fn drain_waits_until_the_written_audio_has_played() {
        let mut out = WasapiOutput::new();
        out.open(&AudioOutputSpec {
            device_id: None,
            info: StreamInfo {
                sample_rate: 44100,
                channels: 2,
                bits_per_sample: 16,
                format: PcmFormat::I32 { bits: 16 },
            },
            mode: OutputMode::Shared,
            exclusive_fallback: ExclusiveFallback::Shared,
        })
        .unwrap();
        out.start().unwrap();
        // One second: more than the ring holds, so `write` blocks until all
        // but the ring's worth has played.
        out.write(&PcmBuffer::F32(vec![0.0f32; 44100 * 2])).unwrap();
        let queued = out.queued_ms().unwrap();
        let started = std::time::Instant::now();
        out.drain(&|| false).unwrap();
        let took = started.elapsed();
        eprintln!(
            "queued after write: {queued} ms; drain took {took:?} (device {} ms)",
            out.device_ms
        );
        let ring_left = out.queued_ms().unwrap().saturating_sub(out.device_ms);
        out.stop().unwrap();
        assert!(
            queued > 100,
            "the ring should be nearly full after the write: {queued} ms"
        );
        assert!(
            took >= Duration::from_millis(100),
            "drain returned before the audio played: {took:?}"
        );
        assert!(took < Duration::from_secs(1), "drain overran: {took:?}");
        assert_eq!(ring_left, 0, "the ring still held audio after the drain");
    }
}
