//! Stand-in host for TIDAL's own receiver binary (`tidal_connect_application.exe`,
//! shipped with TIDAL desktop): connects to its plain host socket on :9000 and
//! answers like TIDAL desktop's `RemoteDesktopController` would, so the probe
//! can be pointed at the binary on `127.0.0.1:2019` without hardware.
//! With `--advertise` it also announces the binary over mDNS (`advertise.rs`)
//! and stays up while the binary is restarted, reconnecting when it is back.
//! Local testing only; nothing here is meant for the tester.

use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::advertise::{self, Advert};
use crate::log::Log;
use crate::scrub::summarize;

type Stop = Pin<Box<dyn Future<Output = ()>>>;
type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Ctrl+C, Ctrl+Break or closing the console window.
async fn stop_signal() {
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_break, ctrl_close};
        if let (Ok(mut close), Ok(mut brk)) = (ctrl_close(), ctrl_break()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = close.recv() => {}
                _ = brk.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

pub async fn run(log: &Log, port: u16, advertise: Option<advertise::Options>) -> Result<()> {
    let mut stop: Stop = Box::pin(stop_signal());
    let mut advert = match &advertise {
        Some(opts) => Some(Advert::start(log, opts)?),
        None => None,
    };
    let result = serve_all(log, port, advert.is_some(), &mut stop).await;
    if let Some(advert) = advert.as_mut() {
        if advert.withdraw() {
            log.line("bench: advertisement withdrawn (mDNS goodbye sent)");
        } else {
            log.line("bench: advertisement stopped (no confirmation of the goodbye)");
        }
    }
    result
}

/// Serves the receiver's host socket. With `stay` (advertising), a closed
/// socket means the receiver crashed or was restarted: wait for it again
/// instead of exiting, so the advertisement stays up.
async fn serve_all(log: &Log, port: u16, stay: bool, stop: &mut Stop) -> Result<()> {
    let url = format!("ws://127.0.0.1:{port}");
    loop {
        let Some(ws) = connect(log, &url, stay, stop).await? else {
            log.line("bench: stopping");
            return Ok(());
        };
        log.line(format!(
            "bench: connected to the receiver binary's host socket {url}"
        ));
        match serve(log, ws, stop).await {
            Ended::Stopped => {
                log.line("bench: stopping");
                return Ok(());
            }
            Ended::Closed if stay => {
                log.line("bench: waiting for the receiver to come back (restart it; Ctrl+C stops)")
            }
            Ended::Closed => return Ok(()),
            Ended::Failed(e) if stay => log.line(format!(
                "bench: host socket error: {e}; waiting for the receiver"
            )),
            Ended::Failed(e) => return Err(e),
        }
    }
}

/// `None` when stopped while waiting. Without `stay`, gives up after 60 s.
async fn connect(log: &Log, url: &str, stay: bool, stop: &mut Stop) -> Result<Option<Ws>> {
    let started = Instant::now();
    let mut attempts: u32 = 0;
    loop {
        let attempt = tokio::select! {
            r = tokio_tungstenite::connect_async(url) => r,
            _ = &mut *stop => return Ok(None),
        };
        match attempt {
            Ok((ws, _)) => return Ok(Some(ws)),
            Err(e) if stay || started.elapsed() < Duration::from_secs(60) => {
                // While advertising, the wait can be long: log the first
                // failure and then about every 30 s.
                if !stay || attempts.is_multiple_of(15) {
                    log.line(format!("bench: {url} not ready ({e}); retrying"));
                }
                attempts += 1;
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(2)) => {}
                    _ = &mut *stop => return Ok(None),
                }
            }
            Err(e) => bail!("bench: could not reach the receiver binary at {url}: {e}"),
        }
    }
}

enum Ended {
    Stopped,
    Closed,
    Failed(anyhow::Error),
}

async fn serve(log: &Log, ws: Ws, stop: &mut Stop) -> Ended {
    let (mut sink, mut stream) = ws.split();
    let mut ping = tokio::time::interval(Duration::from_secs(15));
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    let mut playing = false;
    let mut progress_ms: u64 = 0;

    loop {
        let reply: Vec<Value> = tokio::select! {
            _ = &mut *stop => {
                let _ = sink.send(Message::Close(None)).await;
                return Ended::Stopped;
            }
            _ = ping.tick() => {
                if let Err(e) = sink.send(Message::Ping(Default::default())).await {
                    return Ended::Failed(e.into());
                }
                continue;
            }
            _ = tick.tick() => {
                if !playing { continue; }
                progress_ms += 1000;
                vec![json!({"command": "onProgressUpdated", "duration": 0, "progress": progress_ms, "type": "media"})]
            }
            next = stream.next() => match next {
                None => { log.line("bench: host socket closed"); return Ended::Closed; }
                Some(Err(e)) => { log.line(format!("bench: host socket error: {e}")); return Ended::Closed; }
                Some(Ok(Message::Text(text))) => {
                    let Ok(msg) = serde_json::from_str::<Value>(text.as_str()) else { continue; };
                    log.line(format!("bench <- {}", summarize(&msg)));
                    let status = |s: &str| json!({"command": "onStatusUpdated", "playerState": s, "type": "media"});
                    match msg.get("command").and_then(Value::as_str).unwrap_or("") {
                        "requestResources" => vec![json!({"command": "grantResources"})],
                        "prepare" => {
                            let id = msg.pointer("/mediaInfo/mediaId").cloned().unwrap_or(Value::Null);
                            log.line(format!("bench: PREPARE track {id}"));
                            progress_ms = 0;
                            vec![status("buffering"), status("paused")]
                        }
                        "play" => { playing = true; vec![status("playing")] }
                        "pause" => { playing = false; vec![status("paused")] }
                        "stop" => { playing = false; progress_ms = 0; vec![status("idle")] }
                        "seek" => {
                            progress_ms = msg.get("position").and_then(Value::as_u64).unwrap_or(0);
                            vec![]
                        }
                        _ => vec![],
                    }
                }
                Some(Ok(_)) => continue,
            },
        };
        for msg in reply {
            if msg["command"] != "onProgressUpdated" {
                log.line(format!("bench -> {}", summarize(&msg)));
            }
            if let Err(e) = sink.send(Message::text(msg.to_string())).await {
                return Ended::Failed(e.into());
            }
        }
    }
}
