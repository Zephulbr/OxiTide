//! The desktop portal over D-Bus, as the hotkeys and the accent use it.

use std::time::Duration;

use zbus::{proxy::CacheProperties, Connection, Proxy};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
pub const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
/// How long a call that shows no dialog may take.
pub const LIMIT: Duration = Duration::from_secs(5);

/// A session bus connection whose calls end after [`LIMIT`].
pub async fn connect() -> zbus::Result<Connection> {
    zbus::connection::Builder::session()?
        .method_timeout(LIMIT)
        .build()
        .await
}

pub async fn proxy<'a>(
    connection: &Connection,
    path: &'a str,
    interface: &'a str,
) -> zbus::Result<Proxy<'a>> {
    zbus::proxy::Builder::new(connection)
        .destination(PORTAL)?
        .path(path)?
        .interface(interface)?
        .cache_properties(CacheProperties::No)
        .build()
        .await
}
