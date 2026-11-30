//! S18's set-up against its own fakes (`perf-cast` builds only): the app's controller
//! casts 1,000 items to the fake device through the fake's `Finder` and options, with the
//! fake's placeholder client, and the fake cloud queue ends up holding the engine's queue.
//! Never live TIDAL, never multicast.

use std::sync::Arc;
use std::time::{Duration, Instant};

use oxitide_audio::engine::{Engine, EngineCmd};
use oxitide_audio::queue::{QueueItem, RepeatMode};
use oxitide_connect::testing::{FAKE_TOKEN, FAKE_USER};
use oxitide_core::{Quality, TrackRef};
use oxitide_tidal::connect_queue::{
    ETag, InsertMode, NewItemProperties, NewQueueItem, RepeatMode as CloudRepeat,
};
use serde_json::Value;

use super::*;
use crate::cast::controller::{CastPhaseDto, Controller};
use crate::cast::known::KnownDevices;
use crate::cast::log::{CastLog, StartedBy, StopReason};
use crate::cast::store::CastStore;

struct Silent;

impl oxitide_core::Playback for Silent {
    fn resolve(
        &self,
        track: &TrackRef,
        _quality: Quality,
    ) -> Result<oxitide_core::Resolved, oxitide_core::SourceError> {
        Err(oxitide_core::SourceError::Unavailable(format!(
            "silent: {track}"
        )))
    }
}

fn item(id: u64) -> QueueItem {
    QueueItem {
        title: format!("Synthetic {id}"),
        track_id: TrackRef::tidal(id),
        artist: "Artist".into(),
        album: "Album".into(),
        duration_secs: 200,
        cover: None,
        artist_refs: Vec::new(),
        album_id: None,
        autoplay: false,
        ordinal: None,
    }
}

fn engine(dir: &std::path::Path) -> Engine {
    Engine::new(
        Arc::new(Silent),
        || Arc::new(oxitide_audio::fetch::HttpFetcher::default()),
        Box::new(oxitide_audio::output::NullOutput::new()),
        Quality::High,
        oxitide_audio::cache::DiskCache::new(dir.join("cache"), 1 << 20),
        true,
    )
}

async fn eventually(what: &str, within: Duration, check: impl Fn() -> bool) {
    let until = Instant::now() + within;
    while !check() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Every string under `key`, anywhere in `value`.
fn strings_under(value: &Value, key: &str, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                if k == key {
                    if let Some(s) = v.as_str() {
                        out.push(s.to_string());
                    }
                }
                strings_under(v, key, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| strings_under(v, key, out)),
        _ => {}
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn s18_casts_1000_items_to_the_fake_and_follows_the_edits() {
    let fake = PerfCast::start(None).expect("the fakes start");
    let dir = fake.dir();
    let engine = engine(&dir);
    let controller = Controller::with_parts(
        Arc::new(KnownDevices::with_path(Some(dir.join("cast_devices.json")))),
        Arc::new(CastLog::with_path(Some(dir.join("cast.jsonl")))),
        Arc::new(CastStore::with_path(Some(dir.join("cast.json")))),
        fake.finder(),
        fake.options(),
    );
    engine
        .handle(EngineCmd::RestoreSession {
            items: (0..1000).map(|n| item(900_000_000 + n)).collect(),
            start: 0,
            position_ms: 0,
            shuffle: false,
            repeat: RepeatMode::Off,
        })
        .unwrap();
    // The context a cast command gets in S18: signed out and devices off are no matter.
    let mut ctx = CastContext {
        engine: Some(engine.clone()),
        client: None,
        show_devices: false,
        quality: Quality::Lossless,
    };
    fake.apply(&mut ctx);
    controller
        .cast_to(ctx, DEVICE_ID.into(), None, StartedBy::Desktop)
        .await
        .expect("the cast starts");
    assert_eq!(controller.status().phase, CastPhaseDto::Casting);

    // The mirror pages the rest in after the first page.
    eventually("1,000 items in the cloud", Duration::from_secs(30), || {
        let s = fake.status(Some(&engine));
        s.in_sync && s.queue_len == Some(1000)
    })
    .await;

    // Edits of every kind the scenario makes, as the UI's commands send them.
    let edits = [
        EngineCmd::Remove(500),
        EngineCmd::EnqueueNext {
            items: vec![item(900_100_000)],
        },
        EngineCmd::Reorder { from: 700, to: 300 },
        EngineCmd::Enqueue {
            items: vec![item(900_100_001)],
        },
        EngineCmd::Remove(42),
    ];
    for edit in edits {
        engine.handle(edit).unwrap();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    eventually("the edits in the cloud", Duration::from_secs(30), || {
        fake.status(Some(&engine)).in_sync
    })
    .await;
    let status = fake.status(Some(&engine));
    assert_eq!(status.queue_len, Some(1000));
    assert_eq!(status.engine_len, 1000);
    assert!(status.requests > 10, "{status:?}");
    assert_eq!(status.foreign_auth, 0, "only the placeholder token");
    assert_eq!(status.unexpected, 0);
    assert_eq!(status.stale, 0, "every write chained on the ETag");

    // A stop ends the session and deletes the queue.
    controller.stop(false, StopReason::User);
    eventually("the queue deleted", Duration::from_secs(15), || {
        fake.status(Some(&engine)).deletes == 1
    })
    .await;

    // The device saw placeholder credentials only.
    let received = fake.device_commands();
    let mut users = Vec::new();
    let mut tokens = Vec::new();
    for message in &received {
        strings_under(message, "sessionCredential", &mut users);
        strings_under(message, "accessToken", &mut tokens);
    }
    assert!(!users.is_empty() && users.iter().all(|u| u == FAKE_USER));
    assert!(!tokens.is_empty() && tokens.iter().all(|t| t == FAKE_TOKEN));
    assert!(received.iter().any(|m| m["command"] == "endSession"));
    assert_eq!(fake.device_connections(), 1);
    engine.shutdown();
    drop(fake);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn the_cloud_queue_applies_inserts_moves_and_removals_and_refuses_stale_writes() {
    let fake = PerfCast::start(None).expect("the fakes start");
    let queues = fake.client().connect_queues();
    let new = |media: u64| {
        NewQueueItem::track(
            media.to_string(),
            NewItemProperties {
                active: false,
                original_order: 0,
                source_id: String::new(),
                source_type: String::new(),
            },
        )
    };
    let (queue, etag) = queues
        .create(&[new(1), new(2), new(3)], 0, CloudRepeat::Off)
        .await
        .unwrap();
    let ids: Vec<String> = queue.items.iter().map(|i| i.id.clone()).collect();
    let (_, etag) = queues
        .append(
            &queue.id,
            &etag,
            Some(&ids[0]),
            &[new(9)],
            InsertMode::Append,
        )
        .await
        .unwrap();
    let (_, etag) = queues
        .append(
            &queue.id,
            &etag,
            Some(&ids[0]),
            &[new(8)],
            InsertMode::Prepend,
        )
        .await
        .unwrap();
    // 8 1 9 2 3 -> move 3 to the front -> 3 8 1 9 2
    let etag = queues
        .move_items(&queue.id, &etag, None, std::slice::from_ref(&ids[2]))
        .await
        .unwrap();
    let etag = queues.remove_item(&queue.id, &etag, &ids[1]).await.unwrap();
    let media: Vec<String> = queues
        .items(&queue.id, 0, 100)
        .await
        .unwrap()
        .items
        .into_iter()
        .map(|i| i.media_id)
        .collect();
    assert_eq!(media, ["3", "8", "1", "9"]);
    // A write on an old ETag is refused and changes nothing.
    let stale = queues
        .remove_item(&queue.id, &ETag::new("\"e1\""), &ids[0])
        .await;
    assert!(
        matches!(stale, Err(oxitide_tidal::Error::QueueStale)),
        "{stale:?}"
    );
    queues.delete(&queue.id, &etag).await.unwrap();
    let status = fake.status(None);
    assert_eq!(status.deletes, 1);
    assert_eq!(status.stale, 1);
    assert_eq!(status.foreign_auth, 0);
    let _ = std::fs::remove_dir_all(fake.dir());
}
