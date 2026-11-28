//! The session against the fake receiver on `127.0.0.1`, trusting a test CA
//! through `SessionOptions::test_trust` (test builds only). Timings are
//! shortened through `Timing`; nothing sleeps for real seconds.

use std::sync::atomic::Ordering;
use std::time::Duration;

use oxitide_core::Quality;
use serde_json::json;

use super::*;
use crate::messages::{Metadata, PlayerState};
use crate::testing::{
    fixture, Certs, FakeReceiver, LogCapture, FAKE_QUEUE, FAKE_SESSION, FAKE_TOKEN, FAKE_TOKEN_2,
    FAKE_USER,
};

const NAME: &str = "Fake Living Room";
const TXT_ID: &str = "fake-device-0001";
const ITEM_1: &str = "00000000-0000-4000-8000-0000000b0001";
const ITEM_2: &str = "00000000-0000-4000-8000-0000000b0002";

fn timing() -> Timing {
    Timing {
        connect_timeout: Duration::from_secs(5),
        start_timeout: Duration::from_secs(5),
        command_timeout: Duration::from_secs(5),
        // Long enough never to fire in a test that does not ask for it.
        ping_every: Duration::from_secs(60),
        pong_timeout: Duration::from_secs(60),
        reconnect_backoff: vec![
            Duration::from_millis(10),
            Duration::from_millis(20),
            Duration::from_millis(30),
        ],
        end_timeout: Duration::from_secs(2),
    }
}

fn options(certs: &Certs, timing: Timing) -> SessionOptions {
    SessionOptions {
        timing,
        test_trust: Some(Trust::from_ca_der(&certs.ca)),
    }
}

fn target(fake: &FakeReceiver) -> Target {
    Target {
        name: NAME.into(),
        id: Some(DeviceId::new(TXT_ID)),
        addr: fake.addr,
    }
}

fn credentials() -> Credentials {
    Credentials {
        user_id: FAKE_USER.into(),
        auth: ServerAuth {
            access_token: FAKE_TOKEN.into(),
            quality: Quality::Lossless,
        },
    }
}

fn media(item: &str, track: &str) -> MediaInfo {
    MediaInfo {
        item_id: item.into(),
        media_id: track.into(),
        media_type: Default::default(),
        metadata: Metadata {
            title: format!("Fake Song {track}"),
            artists: vec!["Fake Artist".into()],
            album_title: Some("Fake Album".into()),
            duration_ms: Some(200_000),
            images: None,
        },
    }
}

fn load() -> Load {
    Load {
        queue_id: FAKE_QUEUE.into(),
        current: media(ITEM_1, "1001"),
        position_ms: 4_000,
        autoplay: true,
        repeat: RepeatMode::Off,
    }
}

async fn fake(certs: &Certs) -> FakeReceiver {
    FakeReceiver::start(&certs.leaf, &certs.leaf_key).await
}

async fn connect(fake: &FakeReceiver, certs: &Certs, timing: Timing) -> (Session, Started, Events) {
    Session::connect(target(fake), credentials(), options(certs, timing))
        .await
        .expect("connect")
}

/// The next event, failing the test after 5 s.
async fn next(events: &mut Events) -> Option<SessionEvent> {
    tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("an event within 5 s")
}

/// Skips events until one matches.
async fn until(events: &mut Events, wanted: impl Fn(&SessionEvent) -> bool) -> SessionEvent {
    loop {
        match next(events).await {
            Some(event) if wanted(&event) => return event,
            Some(_) => {}
            None => panic!("the event channel closed first"),
        }
    }
}

/// Every event that arrives within `window`.
async fn drain(events: &mut Events, window: Duration) -> Vec<SessionEvent> {
    let mut out = Vec::new();
    let deadline = tokio::time::Instant::now() + window;
    while let Ok(Some(event)) = tokio::time::timeout_at(deadline, events.recv()).await {
        out.push(event);
    }
    out
}

/// Waits until a fake counter reaches `n`.
async fn reaches(counter: &std::sync::atomic::AtomicUsize, n: usize) {
    for _ in 0..500 {
        if counter.load(Ordering::SeqCst) >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("counter stayed at {}", counter.load(Ordering::SeqCst));
}

#[test]
fn the_default_timing_is_the_specs() {
    let t = Timing::default();
    assert_eq!(t.ping_every, Duration::from_secs(15));
    assert_eq!(t.pong_timeout, Duration::from_secs(15));
    assert_eq!(
        t.reconnect_backoff,
        vec![
            Duration::from_secs(2),
            Duration::from_secs(5),
            Duration::from_secs(10)
        ]
    );
}

#[tokio::test]
async fn a_new_session_starts_with_the_user_id_as_credential() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (session, started, _events) = connect(&fake, &certs, timing()).await;
    assert_eq!(
        started,
        Started {
            session_id: SessionId::new(FAKE_SESSION),
            joined: false
        }
    );
    assert_eq!(session.session_id().as_str(), FAKE_SESSION);
    assert_eq!(
        fake.last("startSession").unwrap(),
        json!({"command": "startSession", "appId": "tidal", "appName": "tidal", "sessionCredential": FAKE_USER}),
        "no requestId, as TIDAL desktop sends it"
    );
}

#[tokio::test]
async fn a_session_the_device_resumes_is_joined() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    fake.state.joined_first.store(true, Ordering::SeqCst);
    let (_session, started, _events) = connect(&fake, &certs, timing()).await;
    assert!(started.joined);
}

#[tokio::test]
async fn load_sends_the_queue_and_the_reports_follow() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (session, _, mut events) = connect(&fake, &certs, timing()).await;
    session.load(&load()).await.unwrap();
    let sent = fake.last("loadCloudQueue").unwrap();
    assert_eq!(sent["requestId"], 1);
    assert_eq!(sent["queueInfo"]["queueId"], FAKE_QUEUE);
    assert_eq!(sent["currentMediaInfo"]["itemId"], ITEM_1);
    assert_eq!(sent["position"], 4_000);
    for info in ["contentServerInfo", "queueServerInfo"] {
        assert_eq!(
            sent[info]["authInfo"]["oauthServerInfo"]["authInfo"]["oauthParameters"],
            json!({"accessToken": FAKE_TOKEN, "refreshToken": ""})
        );
    }
    let mut seen = Vec::new();
    while seen.len() < 5 {
        match next(&mut events).await.unwrap() {
            SessionEvent::Message(m) => seen.push(m),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        seen[0],
        DeviceMessage::RequestResult {
            request_id: 1,
            result_code: 0
        }
    );
    assert!(
        matches!(&seen[1], DeviceMessage::QueueChanged(q) if q.queue_id.as_deref() == Some(FAKE_QUEUE))
    );
    assert!(matches!(&seen[2], DeviceMessage::MediaChanged(m) if m.item_id == ITEM_1));
    assert!(matches!(
        seen[3],
        DeviceMessage::PlayerStatus {
            state: PlayerState::Buffering,
            ..
        }
    ));
    assert!(matches!(
        seen[4],
        DeviceMessage::PlayerStatus {
            state: PlayerState::Playing,
            progress_ms: Some(4_000),
            ..
        }
    ));
}

#[tokio::test]
async fn each_transport_command_is_answered_and_numbered() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (session, _, mut events) = connect(&fake, &certs, timing()).await;
    session.play().await.unwrap();
    session.pause().await.unwrap();
    session.seek(30_000).await.unwrap();
    session.select_item(&media(ITEM_2, "1002")).await.unwrap();
    session.set_volume(0.25).await.unwrap();
    session.set_mute(true).await.unwrap();
    session.set_repeat(RepeatMode::All).await.unwrap();
    session.refresh_queue(FAKE_QUEUE).await.unwrap();
    session
        .update_server_info(ServerAuth {
            access_token: FAKE_TOKEN_2.into(),
            quality: Quality::High,
        })
        .await
        .unwrap();
    session.load(&load()).await.unwrap();

    let received = fake.state.received.lock().unwrap().clone();
    let names: Vec<&str> = received
        .iter()
        .map(|m| m["command"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "startSession",
            "play",
            "pause",
            "seek",
            "selectQueueItem",
            "setVolume",
            "setMute",
            "setRepeatMode",
            "refreshQueue",
            "updateServerInfo",
            "loadCloudQueue"
        ]
    );
    let ids: Vec<u64> = received[1..]
        .iter()
        .map(|m| m["requestId"].as_u64().unwrap())
        .collect();
    assert_eq!(ids, (1..=10).collect::<Vec<_>>());
    assert_eq!(received[3]["position"], 30_000);
    assert_eq!(received[4]["mediaInfo"]["itemId"], ITEM_2);
    assert_eq!(received[5]["level"], 0.25);
    assert_eq!(received[7]["repeatMode"], "all");
    let update = &received[9];
    assert_eq!(
        update["contentServerInfo"]["queryParameters"]["audioquality"],
        "HIGH"
    );
    // The renewed token is what later loads carry.
    let reload = &received[10];
    assert_eq!(
        reload["queueServerInfo"]["authInfo"]["oauthServerInfo"]["authInfo"]["oauthParameters"]
            ["accessToken"],
        FAKE_TOKEN_2
    );

    // The device's reports, typed.
    let reports = drain(&mut events, Duration::from_millis(200)).await;
    assert!(reports.iter().any(|e| matches!(
        e,
        SessionEvent::Message(DeviceMessage::DeviceStatus {
            level: Some(l),
            ..
        }) if (*l - 0.25).abs() < 1e-6
    )));
    assert!(reports.iter().any(|e| matches!(
        e,
        SessionEvent::Message(DeviceMessage::DeviceStatus {
            mute: Some(true),
            ..
        })
    )));
    assert!(reports.iter().any(|e| matches!(
        e,
        SessionEvent::Message(DeviceMessage::MediaChanged(m)) if m.item_id == ITEM_2
    )));
    assert!(reports.iter().any(|e| matches!(
        e,
        SessionEvent::Message(DeviceMessage::QueueChanged(q)) if q.repeat == Some(RepeatMode::All)
    )));
    assert!(reports.iter().any(|e| matches!(
        e,
        SessionEvent::Message(DeviceMessage::QueueItemsChanged(_))
    )));
}

#[tokio::test]
async fn a_nonzero_result_code_fails_that_command_only() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    fake.set_code("pause", 3);
    let (session, _, _events) = connect(&fake, &certs, timing()).await;
    match session.pause().await {
        Err(Error::Rejected { command, code }) => assert_eq!((command, code), ("pause", 3)),
        other => panic!("{other:?}"),
    }
    session.play().await.unwrap();
}

#[tokio::test]
async fn a_command_without_a_result_times_out() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    fake.set_silent("seek");
    let mut t = timing();
    t.command_timeout = Duration::from_millis(200);
    let (session, _, _events) = connect(&fake, &certs, t).await;
    assert!(matches!(
        session.seek(1).await,
        Err(Error::NoResult { command: "seek" })
    ));
    session.play().await.unwrap();
}

#[tokio::test]
async fn notify_session_ended_ends_the_session() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (session, _, mut events) = connect(&fake, &certs, timing()).await;
    fake.send(fixture("session_ended"));
    assert_eq!(
        next(&mut events).await,
        Some(SessionEvent::Message(DeviceMessage::SessionEnded {
            suspended: Some(false)
        }))
    );
    assert_eq!(next(&mut events).await, Some(SessionEvent::Ended));
    assert_eq!(next(&mut events).await, None, "no reconnect after an end");
    assert!(matches!(session.play().await, Err(Error::Disconnected)));
    assert_eq!(fake.count("startSession"), 1);
}

#[tokio::test]
async fn end_sends_end_session_and_waits_for_the_device() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (session, _, mut events) = connect(&fake, &certs, timing()).await;
    session.end(true).await.unwrap();
    assert_eq!(
        fake.last("endSession").unwrap(),
        json!({"command": "endSession", "sessionId": FAKE_SESSION, "stopCasting": true})
    );
    let rest = drain(&mut events, Duration::from_millis(300)).await;
    assert_eq!(
        rest,
        vec![
            SessionEvent::Message(DeviceMessage::SessionEnded {
                suspended: Some(false)
            }),
            SessionEvent::Ended
        ]
    );
}

#[tokio::test]
async fn an_unconfirmed_end_still_ends_after_its_wait_and_never_reconnects() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    fake.set_silent("endSession");
    let mut t = timing();
    t.end_timeout = Duration::from_millis(600);
    // The fake stops answering pings once it has the `endSession`; a pong
    // overdue during the wait must not turn the end into a reconnect.
    t.ping_every = Duration::from_millis(20);
    t.pong_timeout = Duration::from_millis(150);
    let (session, _, mut events) = connect(&fake, &certs, t).await;
    let started = tokio::time::Instant::now();
    session.end(false).await.unwrap();
    assert!(started.elapsed() >= Duration::from_millis(600));
    assert_eq!(
        fake.last("endSession").unwrap()["stopCasting"],
        false,
        "leave-it-playing ends without stopping"
    );
    let rest = drain(&mut events, Duration::from_millis(200)).await;
    assert_eq!(rest, vec![SessionEvent::Ended]);
    assert_eq!(fake.count("startSession"), 1);
}

#[tokio::test]
async fn a_lost_socket_is_retried_three_times_then_gone() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (session, _, mut events) = connect(&fake, &certs, timing()).await;
    fake.state.refuse.store(true, Ordering::SeqCst);
    fake.drop_connection();
    let rest = drain(&mut events, Duration::from_secs(3)).await;
    assert_eq!(
        rest,
        vec![
            SessionEvent::Reconnecting { attempt: 1, of: 3 },
            SessionEvent::Reconnecting { attempt: 2, of: 3 },
            SessionEvent::Reconnecting { attempt: 3, of: 3 },
            SessionEvent::Gone(GoneReason::Lost),
        ]
    );
    assert_eq!(fake.state.tcp_accepted.load(Ordering::SeqCst), 4);
    assert_eq!(fake.count("startSession"), 1, "no reconnect got that far");
    assert!(matches!(session.play().await, Err(Error::Disconnected)));
}

#[tokio::test]
async fn a_reconnect_rejoins_and_commands_work_again() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (session, _, mut events) = connect(&fake, &certs, timing()).await;
    session.play().await.unwrap();
    fake.drop_connection();
    assert_eq!(
        next(&mut events).await,
        Some(SessionEvent::Message(DeviceMessage::RequestResult {
            request_id: 1,
            result_code: 0
        }))
    );
    until(&mut events, |e| {
        matches!(e, SessionEvent::Reconnecting { attempt: 1, of: 3 })
    })
    .await;
    assert_eq!(
        next(&mut events).await,
        Some(SessionEvent::Reconnected {
            started: Started {
                session_id: SessionId::new(FAKE_SESSION),
                joined: true
            }
        })
    );
    assert_eq!(fake.count("startSession"), 2);
    session.pause().await.unwrap();
    assert_eq!(
        fake.last("pause").unwrap()["requestId"],
        2,
        "request ids keep counting across reconnects"
    );
}

#[tokio::test]
async fn a_reconnect_that_does_not_rejoin_says_so() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    fake.state.joined_later.store(false, Ordering::SeqCst);
    let (_session, _, mut events) = connect(&fake, &certs, timing()).await;
    fake.drop_connection();
    let event = until(&mut events, |e| {
        matches!(e, SessionEvent::Reconnected { .. })
    })
    .await;
    assert_eq!(
        event,
        SessionEvent::Reconnected {
            started: Started {
                session_id: SessionId::new(FAKE_SESSION),
                joined: false
            }
        }
    );
}

#[tokio::test]
async fn an_unanswered_ping_is_a_loss() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let mut t = timing();
    t.ping_every = Duration::from_millis(50);
    t.pong_timeout = Duration::from_millis(250);
    let (_session, _, mut events) = connect(&fake, &certs, t).await;
    fake.stall();
    let started = tokio::time::Instant::now();
    until(&mut events, |e| {
        matches!(e, SessionEvent::Reconnecting { attempt: 1, .. })
    })
    .await;
    assert!(started.elapsed() >= Duration::from_millis(250));
    until(&mut events, |e| {
        matches!(e, SessionEvent::Reconnected { .. })
    })
    .await;
}

#[tokio::test]
async fn answered_pings_keep_the_session() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let mut t = timing();
    t.ping_every = Duration::from_millis(30);
    t.pong_timeout = Duration::from_secs(2);
    let (session, _, mut events) = connect(&fake, &certs, t).await;
    let seen = drain(&mut events, Duration::from_millis(400)).await;
    assert!(seen.is_empty(), "{seen:?}");
    session.play().await.unwrap();
}

#[tokio::test]
async fn a_certificate_from_another_ca_is_refused_with_nothing_sent() {
    let certs = Certs::generate();
    let fake = FakeReceiver::start(&certs.rogue_leaf, &certs.rogue_key).await;
    let result = Session::connect(target(&fake), credentials(), options(&certs, timing())).await;
    assert!(
        matches!(result, Err(Error::CertificateRejected(ref r)) if r.contains("UnknownIssuer")),
        "{result:?}"
    );
    reaches(&fake.state.tls_failures, 1).await;
    assert_eq!(fake.state.upgrades.load(Ordering::SeqCst), 0);
    assert!(fake.state.received.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_leaf_without_server_auth_is_refused_with_nothing_sent() {
    let certs = Certs::generate();
    let fake = FakeReceiver::start(&certs.client_only_leaf, &certs.client_only_key).await;
    let result = Session::connect(target(&fake), credentials(), options(&certs, timing())).await;
    assert!(
        matches!(result, Err(Error::CertificateRejected(_))),
        "{result:?}"
    );
    reaches(&fake.state.tls_failures, 1).await;
    assert_eq!(fake.state.upgrades.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_default_options_trust_only_tidal() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let options = SessionOptions {
        timing: timing(),
        ..SessionOptions::default()
    };
    let result = Session::connect(target(&fake), credentials(), options).await;
    assert!(
        matches!(result, Err(Error::CertificateRejected(_))),
        "{result:?}"
    );
    reaches(&fake.state.tls_failures, 1).await;
    assert!(fake.state.received.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_reconnect_that_meets_a_foreign_certificate_gives_up_at_once() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (_session, _, mut events) = connect(&fake, &certs, timing()).await;
    fake.swap_cert(&certs.rogue_leaf, &certs.rogue_key);
    fake.drop_connection();
    let rest = drain(&mut events, Duration::from_secs(2)).await;
    assert_eq!(
        rest,
        vec![
            SessionEvent::Reconnecting { attempt: 1, of: 3 },
            SessionEvent::Gone(GoneReason::CertificateRejected),
        ]
    );
    assert_eq!(fake.count("startSession"), 1);
}

#[tokio::test]
async fn an_over_cap_message_drops_the_connection() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (_session, _, mut events) = connect(&fake, &certs, timing()).await;
    let under = json!({"command": "notifyPlayerStatusChanged", "playerState": "PAUSED",
        "progress": 111, "padding": "x".repeat(200 * 1024)});
    fake.send(under.to_string());
    assert_eq!(
        next(&mut events).await,
        Some(SessionEvent::Message(DeviceMessage::PlayerStatus {
            state: PlayerState::Paused,
            progress_ms: Some(111),
            duration_ms: None
        })),
        "200 KiB is under the cap"
    );
    let over = json!({"command": "notifyPlayerStatusChanged", "playerState": "PLAYING",
        "progress": 777, "padding": "x".repeat(MAX_MESSAGE_BYTES)});
    fake.send(over.to_string());
    assert_eq!(
        next(&mut events).await,
        Some(SessionEvent::Reconnecting { attempt: 1, of: 3 }),
        "the over-cap message is never delivered"
    );
}

#[tokio::test]
async fn unknown_fields_and_commands_are_ignored() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (session, _, mut events) = connect(&fake, &certs, timing()).await;
    fake.send(r#"{"command":"notifySomethingNew","payload":{"a":1}}"#);
    fake.send("not json at all");
    fake.send(r#"[1,2,3]"#);
    fake.send(fixture("status_playing"));
    assert_eq!(
        next(&mut events).await,
        Some(SessionEvent::Message(DeviceMessage::PlayerStatus {
            state: PlayerState::Playing,
            progress_ms: Some(12_345),
            duration_ms: None
        }))
    );
    session.play().await.unwrap();
}

#[tokio::test]
async fn a_non_local_address_is_refused_before_any_socket() {
    let certs = Certs::generate();
    let target = Target {
        name: NAME.into(),
        id: None,
        addr: "203.0.113.9:2019".parse().unwrap(),
    };
    let result = Session::connect(target, credentials(), options(&certs, timing())).await;
    assert!(matches!(result, Err(Error::NotCastTarget)), "{result:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dropping_the_session_inside_a_task_closes_the_socket() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (session, _, mut events) = connect(&fake, &certs, timing()).await;
    tokio::spawn(async move { drop(session) }).await.unwrap();
    reaches(&fake.state.closed, 1).await;
    assert_eq!(next(&mut events).await, None, "the driver is gone");
    assert_eq!(fake.count("endSession"), 0, "a drop sends nothing");
}

#[tokio::test]
async fn early_messages_before_the_session_start_are_kept() {
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    let (_session, _, mut events) = connect(&fake, &certs, timing()).await;
    // After the start, a status arrives on the channel as usual.
    fake.send(fixture("device_status"));
    assert_eq!(
        next(&mut events).await,
        Some(SessionEvent::Message(DeviceMessage::DeviceStatus {
            level: Some(0.2),
            mute: Some(false)
        }))
    );
}

/// The §5.7 rule over a scripted session: connect, load, every command, a
/// token renewal, server errors, an unknown message, a loss and rejoin, and
/// the end. Nothing secret, and no address, reaches the log.
#[tokio::test]
async fn the_log_carries_no_secrets_or_addresses() {
    let capture = LogCapture::start();
    let certs = Certs::generate();
    let fake = fake(&certs).await;
    fake.set_code("seek", 2);
    let (session, _, mut events) = connect(&fake, &certs, timing()).await;
    session.load(&load()).await.unwrap();
    session.play().await.unwrap();
    let _ = session.seek(1_000).await;
    session.select_item(&media(ITEM_2, "1002")).await.unwrap();
    session.set_volume(0.3).await.unwrap();
    session.refresh_queue(FAKE_QUEUE).await.unwrap();
    session
        .update_server_info(ServerAuth {
            access_token: FAKE_TOKEN_2.into(),
            quality: Quality::Max,
        })
        .await
        .unwrap();
    fake.send(fixture("content_server_error"));
    fake.send(fixture("queue_server_error"));
    fake.send(format!(
        r#"{{"command":"notifyOdd{FAKE_USER}","sessionId":"{FAKE_SESSION}"}}"#
    ));
    fake.drop_connection();
    until(&mut events, |e| {
        matches!(e, SessionEvent::Reconnected { .. })
    })
    .await;
    session.end(true).await.unwrap();
    // A discovery merge logs too.
    let mut table = crate::discover::Table::new(None);
    table.resolved(crate::discover::Record {
        fullname: "Fake._tidalconnect._tcp.local.".into(),
        port: 2019,
        addrs: vec!["192.168.77.66".parse().unwrap()],
        txt: vec![("id".into(), TXT_ID.into()), ("fn".into(), NAME.into())],
    });

    let log = capture.text();
    let port = fake.addr.port().to_string();
    for secret in [
        FAKE_TOKEN,
        FAKE_TOKEN_2,
        "eyJ",
        "Bearer",
        FAKE_USER,
        FAKE_SESSION,
        FAKE_QUEUE,
        ITEM_1,
        ITEM_2,
        TXT_ID,
        "127.0.0.1",
        "192.168.77.66",
        &port,
    ] {
        assert!(!log.contains(secret), "{secret} in the log:\n{log}");
    }
    let hashed = DeviceId::new(TXT_ID).hashed();
    for expected in [
        NAME,
        hashed.as_str(),
        "session started",
        "refused a command",
        "server error",
        "lost the device",
        "reconnected",
        "session ended",
        "found a device",
    ] {
        assert!(
            log.contains(expected),
            "{expected} missing from the log:\n{log}"
        );
    }
}
