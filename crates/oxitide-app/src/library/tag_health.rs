//! The tag-health ignores in `library.db` (V2-D40): the issues the user chose to leave
//! alone, keyed by the issue's `subject` and `kind`. They live here, not in `local.db`,
//! because `local.db` is a cache that a rescan rebuilds and an ignore is the user's own
//! choice; here it is backed up and restored with the favorites and playlists.
//!
//! An ignore is not tied to an issue that exists: one whose issue is gone stays and
//! applies again if the issue comes back (the same album, the same problem). A subject can
//! hold a tag value, so nothing here logs one.

use std::sync::Arc;

use oxitide_local::db::rusqlite::{self, params, Connection, Transaction};
use oxitide_local::health::IssueKind;

use super::playlists::clock;
use super::{Error, Library};

/// The longest subject accepted: an album ref, a hashed folder, or a name.
const SUBJECT_MAX: usize = 2_000;

/// One ignored issue.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Ignore {
    pub subject: String,
    pub kind: String,
}

fn store_error(error: Error) -> String {
    format!("library.db: {error}")
}

/// Every ignore, on the given connection.
pub(crate) fn read_all(connection: &Connection) -> rusqlite::Result<Vec<Ignore>> {
    let mut statement = connection.prepare_cached(
        "SELECT subject, kind FROM tag_health_ignores ORDER BY created_at, subject",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok(Ignore {
                subject: row.get(0)?,
                kind: row.get(1)?,
            })
        })?
        .collect();
    rows
}

/// Every ignore, read on the library's read connection.
pub(crate) async fn list(library: &Library) -> Result<Vec<Ignore>, String> {
    library.read(read_all).await.map_err(store_error)
}

/// [`list`] for a plain thread (the recompute worker). Blocking.
pub(crate) fn list_blocking(library: &Library) -> Result<Vec<Ignore>, String> {
    library.read_blocking(read_all).map_err(store_error)
}

/// What a request to ignore or restore may name: a known kind and a subject that is not
/// empty or absurd. Refused with a fixed message that holds no value.
fn check(subject: &str, kind: &str) -> Result<(), String> {
    if !IssueKind::ALL.iter().any(|known| known.as_str() == kind) {
        return Err("not a tag-health issue kind".to_owned());
    }
    if subject.is_empty() || subject.chars().count() > SUBJECT_MAX {
        return Err("not a tag-health subject".to_owned());
    }
    Ok(())
}

/// Ignores the issue `(subject, kind)`. Already ignored is not an error. Returns whether
/// a row was added.
pub(crate) async fn add(
    library: &Arc<Library>,
    subject: String,
    kind: String,
) -> Result<bool, String> {
    check(&subject, &kind)?;
    let library = Arc::clone(library);
    tauri::async_runtime::spawn_blocking(move || {
        library.write(move |connection| {
            let added = connection.execute(
                "INSERT OR IGNORE INTO tag_health_ignores (subject, kind, created_at)
                 VALUES (?1, ?2, ?3)",
                params![subject, kind, clock()],
            )?;
            Ok(added > 0)
        })
    })
    .await
    .map_err(|error| format!("the library write stopped: {error}"))?
    .map_err(store_error)
}

/// Stops ignoring the issue `(subject, kind)`. Returns whether a row was removed.
pub(crate) async fn remove(
    library: &Arc<Library>,
    subject: String,
    kind: String,
) -> Result<bool, String> {
    check(&subject, &kind)?;
    let library = Arc::clone(library);
    tauri::async_runtime::spawn_blocking(move || {
        library.write(move |connection| {
            let removed = connection.execute(
                "DELETE FROM tag_health_ignores WHERE subject = ?1 AND kind = ?2",
                params![subject, kind],
            )?;
            Ok(removed > 0)
        })
    })
    .await
    .map_err(|error| format!("the library write stopped: {error}"))?
    .map_err(store_error)
}

/// Deletes every ignore, in the caller's transaction: removing Local with its data takes
/// the ignores with its favorites, since each is about a file of the Local library.
/// Returns how many there were.
pub(crate) fn delete_all(transaction: &Transaction<'_>) -> rusqlite::Result<u64> {
    let removed = transaction.execute("DELETE FROM tag_health_ignores", [])?;
    Ok(u64::try_from(removed).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::super::testing::{day, Scratch};
    use super::super::{open, schema};
    use super::*;

    fn library(tag: &str) -> (Scratch, Arc<Library>) {
        let scratch = Scratch::new(tag);
        let library = Arc::new(open(&scratch.layout(), day(0)).expect("open"));
        (scratch, library)
    }

    fn run<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    #[test]
    fn an_ignore_round_trips_and_ignoring_twice_adds_one_row() {
        let (_scratch, library) = library("ignores-round-trip");
        assert!(run(list(&library)).expect("list").is_empty());

        let added = run(add(
            &library,
            "local:b1".to_owned(),
            "missing_cover".to_owned(),
        ))
        .expect("add");
        assert!(added);
        let again = run(add(
            &library,
            "local:b1".to_owned(),
            "missing_cover".to_owned(),
        ))
        .expect("add again");
        assert!(!again, "already ignored");
        run(add(
            &library,
            "local:b1".to_owned(),
            "missing_title".to_owned(),
        ))
        .expect("another kind of the same album");

        let listed = run(list(&library)).expect("list");
        assert_eq!(listed.len(), 2);
        assert!(listed.contains(&Ignore {
            subject: "local:b1".to_owned(),
            kind: "missing_cover".to_owned()
        }));

        assert!(run(remove(
            &library,
            "local:b1".to_owned(),
            "missing_cover".to_owned()
        ))
        .expect("remove"));
        assert!(!run(remove(
            &library,
            "local:b1".to_owned(),
            "missing_cover".to_owned()
        ))
        .expect("remove again"));
        assert_eq!(run(list(&library)).expect("list").len(), 1);
    }

    #[test]
    fn an_unknown_kind_or_an_empty_subject_is_refused_without_naming_the_value() {
        let (_scratch, library) = library("ignores-refused");
        let unknown = run(add(
            &library,
            "local:b1".to_owned(),
            "secret-kind".to_owned(),
        ))
        .expect_err("unknown kind");
        assert!(!unknown.contains("secret-kind"), "{unknown}");
        let empty = run(add(&library, String::new(), "missing_cover".to_owned()))
            .expect_err("empty subject");
        assert!(!empty.is_empty());
        let long = "x".repeat(SUBJECT_MAX + 1);
        assert!(run(add(&library, long, "missing_cover".to_owned())).is_err());
        assert!(run(list(&library)).expect("list").is_empty());
    }

    #[test]
    fn ignores_are_backed_up_with_the_library_and_come_back_after_a_reopen() {
        let scratch = Scratch::new("ignores-reopen");
        let layout = scratch.layout();
        {
            let library = Arc::new(open(&layout, day(0)).expect("open"));
            run(add(
                &library,
                "beatles".to_owned(),
                "near_duplicate_artist".to_owned(),
            ))
            .expect("add");
        }
        let library = Arc::new(open(&layout, day(0)).expect("reopen"));
        assert_eq!(run(list(&library)).expect("list").len(), 1);
        // The ignores are in the file a backup copies: its schema is the current one.
        let connection = rusqlite::Connection::open(&layout.database).expect("open");
        let columns: Vec<String> = connection
            .prepare("SELECT name FROM pragma_table_info('tag_health_ignores') ORDER BY cid")
            .expect("prepare")
            .query_map([], |row| row.get(0))
            .expect("query")
            .map(|row| row.expect("row"))
            .collect();
        assert_eq!(columns, ["subject", "kind", "created_at"]);
        let version: u32 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("version");
        assert_eq!(version, schema::supported_version());
    }

    #[test]
    fn delete_all_takes_every_ignore_in_the_callers_transaction() {
        let (_scratch, library) = library("ignores-delete-all");
        for kind in ["missing_cover", "missing_title"] {
            run(add(&library, "local:b1".to_owned(), kind.to_owned())).expect("add");
        }
        let removed = library
            .write(|connection| {
                let transaction = connection.transaction()?;
                let removed = delete_all(&transaction)?;
                transaction.commit()?;
                Ok(removed)
            })
            .expect("delete");
        assert_eq!(removed, 2);
        assert!(run(list(&library)).expect("list").is_empty());
    }
}
