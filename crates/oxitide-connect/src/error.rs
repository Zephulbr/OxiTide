use thiserror::Error;

/// Errors carry no token, user id, session or queue id, and no device
/// address: their `Display` may be logged as it is (spec §5.7).
#[derive(Debug, Error)]
pub enum Error {
    /// The device's certificate chain does not verify against TIDAL's
    /// Connect CA (TC-D7). The TLS handshake failed, so nothing was written
    /// to the socket after it: no WebSocket request, no credential. The UI
    /// shows "This device's certificate isn't from TIDAL".
    #[error("the device's certificate isn't from TIDAL ({0})")]
    CertificateRejected(String),
    /// The address is outside the ranges a cast may go to (spec §6).
    #[error("not a local network address")]
    NotCastTarget,
    /// TCP or TLS failed for another reason (refused, reset, a TLS alert).
    #[error("connection failed: {0}")]
    Connect(String),
    /// The WebSocket upgrade or a frame failed.
    #[error("websocket error: {0}")]
    WebSocket(String),
    /// A step did not finish in its time (`what` names the step).
    #[error("timed out: {0}")]
    Timeout(&'static str),
    /// The device answered a command with a `resultCode` other than 0.
    #[error("the device refused {command} (resultCode {code})")]
    Rejected { command: &'static str, code: i64 },
    /// No `notifyRequestResult` for the command arrived in time.
    #[error("the device did not answer {command}")]
    NoResult { command: &'static str },
    /// The socket is down (reconnecting), or the session ended or is gone.
    #[error("not connected to the device")]
    Disconnected,
    /// The mDNS browse could not start (no usable interface, socket error).
    #[error("discovery failed: {0}")]
    Discovery(String),
    /// The TLS client configuration could not be built.
    #[error("tls configuration error: {0}")]
    TlsConfig(String),
    /// The TIDAL login is gone: no access token, or its refresh was refused.
    #[error("signed out of TIDAL")]
    SignedOut,
    /// The cloud-queue API answered 404 / 410 on its base (spec §5.7).
    #[error("TIDAL changed Connect (HTTP {status})")]
    ConnectChanged { status: u16 },
    /// Another cloud-queue failure, described without ids or body text.
    #[error("cloud queue error: {0}")]
    CloudQueue(String),
}

impl Error {
    /// A cloud-queue error as this crate's.
    pub(crate) fn from_queue(e: &oxitide_tidal::Error) -> Self {
        match e {
            oxitide_tidal::Error::Unauthorized => Error::SignedOut,
            oxitide_tidal::Error::ConnectChanged { status } => {
                Error::ConnectChanged { status: *status }
            }
            other => Error::CloudQueue(crate::mirror::describe(other)),
        }
    }

    /// The code the app's `cast_to` error and notices use (`<code>:
    /// <message>`): `certificate_rejected`, `signed_out`,
    /// `connect_changed`, else `failed`.
    pub fn code(&self) -> &'static str {
        match self {
            Error::CertificateRejected(_) => "certificate_rejected",
            Error::SignedOut => "signed_out",
            Error::ConnectChanged { .. } => "connect_changed",
            _ => "failed",
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
