//! Native Messaging host-side protocol helpers.
//!
//! This module provides:
//! - Framing: 4-byte native-endian length prefix + UTF-8 JSON payload
//! - Size limits: 1 MiB outgoing (host->browser), 64 MiB incoming (browser->host).
//!   Firefox documents a larger incoming allowance, but this crate uses the
//!   Chrome-compatible cap for every browser.
//! - Structured errors with actionable messages
//! - Sync helpers for Read/Write
//! - Tokio helpers (requires tokio features: rt, sync, macros, rt-multi-thread)
//!
//! The synchronous framing helpers are always available. The background reader,
//! writer, one-shot stdin/stdout helpers, `Sender`, `event_loop`, and
//! `event_loop_with_max_size` are available only when the crate's `tokio`
//! feature is enabled.

use serde::{de::DeserializeOwned, Serialize};
#[cfg(feature = "tokio")]
use std::thread;
use std::{
    error::Error as StdError,
    fmt,
    io::{self, Read, Write},
};

/// 1 MB (host -> browser)
pub const MAX_TO_BROWSER: usize = 1_048_576;

/// 64 MB (browser -> host)
pub const MAX_FROM_BROWSER: usize = 64 * 1_048_576;
/// Rich, actionable error type.
#[derive(Debug)]
pub enum NmError {
    /// Browser closed stdin / disconnected (clean shutdown).
    Disconnected,

    /// Outgoing payload too large for the browser’s limit.
    OutgoingTooLarge {
        /// Serialized JSON payload length in bytes.
        len: usize,
        /// Maximum allowed outgoing payload length in bytes.
        max: usize,
    },

    /// Incoming payload too large (either user max_size or hard cap).
    IncomingTooLarge {
        /// Claimed incoming payload length in bytes.
        len: usize,
        /// Maximum allowed incoming payload length in bytes.
        max: usize,
    },

    /// Invalid UTF-8 in the incoming JSON bytes.
    IncomingNotUtf8(std::string::FromUtf8Error),

    /// JSON serialization failed.
    SerializeJson(serde_json::Error),

    /// JSON deserialization failed.
    DeserializeJson(serde_json::Error),

    /// Tokio join error (if awaiting a JoinHandle).
    #[cfg(feature = "tokio")]
    TokioJoin(tokio::task::JoinError),

    /// Oneshot receive error (sender dropped before sending).
    #[cfg(feature = "tokio")]
    OneshotRecv(tokio::sync::oneshot::error::RecvError),

    /// Underlying I/O error.
    Io(io::Error),
}

impl fmt::Display for NmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use NmError::*;
        match self {
            Disconnected => write!(f, "native messaging disconnected (stdin closed)"),
            OutgoingTooLarge { len, max } => write!(
                f,
                "outgoing native message is {len} bytes (max {max}); \
                 reduce size (chunk/compress) before sending"
            ),
            IncomingTooLarge { len, max } => write!(
                f,
                "incoming native message is {len} bytes (max {max}); \
                 extension must send smaller messages (chunk/compress)"
            ),
            IncomingNotUtf8(e) => write!(f, "incoming native message is not valid UTF-8: {e}"),
            SerializeJson(e) => write!(f, "failed to serialize JSON: {e}"),
            DeserializeJson(e) => write!(f, "failed to deserialize JSON: {e}"),
            #[cfg(feature = "tokio")]
            TokioJoin(e) => write!(f, "internal task join error: {e}"),
            #[cfg(feature = "tokio")]
            OneshotRecv(e) => write!(f, "internal oneshot receive error: {e}"),
            Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl StdError for NmError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        use NmError::*;
        match self {
            IncomingNotUtf8(e) => Some(e),
            SerializeJson(e) => Some(e),
            DeserializeJson(e) => Some(e),
            #[cfg(feature = "tokio")]
            TokioJoin(e) => Some(e),
            #[cfg(feature = "tokio")]
            OneshotRecv(e) => Some(e),
            Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for NmError {
    fn from(e: io::Error) -> Self {
        NmError::Io(e)
    }
}

/// Encode any serde-serializable value into the native-messaging frame:
/// 4-byte native-endian length + JSON bytes.
///
/// Returns the full frame bytes (len prefix + payload).
/// The payload may be at most [`MAX_TO_BROWSER`] bytes; the four prefix bytes
/// are not included in that limit.
///
/// # Examples
///
/// ```
/// use native_messaging::host::{decode_message, encode_message, MAX_FROM_BROWSER};
/// use std::io::Cursor;
///
/// let frame = encode_message(&serde_json::json!({"ping": true})).unwrap();
/// let raw = decode_message(&mut Cursor::new(frame), MAX_FROM_BROWSER).unwrap();
/// assert_eq!(raw, r#"{"ping":true}"#);
/// ```
pub fn encode_message<T: Serialize>(msg: &T) -> Result<Vec<u8>, NmError> {
    let json = serde_json::to_vec(msg).map_err(NmError::SerializeJson)?;
    frame_json_bytes(&json)
}

fn frame_json_bytes(json: &[u8]) -> Result<Vec<u8>, NmError> {
    if json.len() > MAX_TO_BROWSER {
        return Err(NmError::OutgoingTooLarge {
            len: json.len(),
            max: MAX_TO_BROWSER,
        });
    }

    let mut out = Vec::with_capacity(4 + json.len());
    out.extend_from_slice(&(json.len() as u32).to_ne_bytes());
    out.extend_from_slice(json);
    Ok(out)
}

/// Decode a single framed message from a reader.
///
/// - `Ok(Some(String))` => got a message
/// - `Ok(None)` => clean EOF (browser disconnected)
/// - `Err(_)` => malformed frame or I/O failure
///
/// `max_size` is an application-selected byte limit. The effective limit is
/// the smaller of `max_size` and [`MAX_FROM_BROWSER`]. A partial length prefix
/// or body is an I/O error; only EOF before the first prefix byte is clean.
/// This function returns UTF-8 text without validating its JSON shape. Use
/// [`recv_json`] if the application needs parsed JSON.
///
/// # Examples
///
/// ```
/// use native_messaging::host::{decode_message_opt, encode_message};
/// use std::io::Cursor;
///
/// let mut input = Cursor::new(encode_message(&42).unwrap());
/// assert_eq!(decode_message_opt(&mut input, 32).unwrap(), Some("42".into()));
/// assert_eq!(decode_message_opt(&mut input, 32).unwrap(), None);
/// ```
pub fn decode_message_opt<R: Read>(
    reader: &mut R,
    max_size: usize,
) -> Result<Option<String>, NmError> {
    let cap = max_size.min(MAX_FROM_BROWSER);

    let mut len_buf = [0u8; 4];
    match reader.read(&mut len_buf[..1]) {
        Ok(0) => return Ok(None),
        Ok(1) => {}
        Ok(_) => unreachable!("single-byte buffer cannot read more than one byte"),
        Err(e) => return Err(NmError::Io(e)),
    }
    reader.read_exact(&mut len_buf[1..]).map_err(NmError::Io)?;

    let len = u32::from_ne_bytes(len_buf) as usize;
    if len > cap {
        return Err(NmError::IncomingTooLarge { len, max: cap });
    }

    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).map_err(NmError::Io)?;

    String::from_utf8(buf)
        .map(Some)
        .map_err(NmError::IncomingNotUtf8)
}

/// Decode a required message; returns [`NmError::Disconnected`] on clean EOF.
pub fn decode_message<R: Read>(reader: &mut R, max_size: usize) -> Result<String, NmError> {
    decode_message_opt(reader, max_size)?.ok_or(NmError::Disconnected)
}

/// Decode and parse JSON into a typed value.
///
/// Invalid JSON or a value that does not match `T` returns
/// [`NmError::DeserializeJson`].
pub fn recv_json<T: DeserializeOwned, R: Read>(
    reader: &mut R,
    max_size: usize,
) -> Result<T, NmError> {
    let s = decode_message(reader, max_size)?;
    serde_json::from_str::<T>(&s).map_err(NmError::DeserializeJson)
}

/// Write a pre-encoded frame to a writer and flush it.
///
/// The caller is responsible for framing when using this lower-level helper;
/// use [`send_json`] to serialize and frame a value.
pub fn send_frame<W: Write>(writer: &mut W, frame: &[u8]) -> Result<(), NmError> {
    writer.write_all(frame).map_err(NmError::Io)?;
    writer.flush().map_err(NmError::Io)?;
    Ok(())
}

/// Encode, write, and flush one JSON message to a writer.
///
/// # Examples
///
/// ```
/// use native_messaging::host::{recv_json, send_json};
/// use std::io::Cursor;
///
/// let mut bytes = Vec::new();
/// send_json(&mut bytes, &serde_json::json!({"ok": true})).unwrap();
/// let reply: serde_json::Value = recv_json(&mut Cursor::new(bytes), 1024).unwrap();
/// assert_eq!(reply["ok"], true);
/// ```
pub fn send_json<T: Serialize, W: Write>(writer: &mut W, msg: &T) -> Result<(), NmError> {
    let frame = encode_message(msg)?;
    send_frame(writer, &frame)
}

// -----------------------------
// Tokio async API
// -----------------------------
//
// Requires tokio features: "rt", "sync", "macros" (and often "rt-multi-thread").
//
// NOTE: This async API uses stdin/stdout directly, as expected for native messaging hosts.
// If you want fully deterministic integration tests, add an injectable Host<R,W> wrapper.

/// Spawn a background reader that produces raw JSON strings.
///
/// Returns a receiver that yields `Ok(String)` messages, or `Err(NmError)` on failure.
/// On EOF, it sends `Err(NmError::Disconnected)` and then ends.
///
/// The reader uses a dedicated OS thread because native messaging stdin is a
/// long-lived blocking stream. This avoids occupying Tokio's blocking pool for
/// the lifetime of the host.
#[cfg(feature = "tokio")]
pub fn spawn_reader(max_size: usize) -> tokio::sync::mpsc::Receiver<Result<String, NmError>> {
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<String, NmError>>(32);

    thread::spawn(move || {
        let mut stdin = io::stdin();
        loop {
            match decode_message_opt(&mut stdin, max_size) {
                Ok(Some(msg)) => {
                    if tx.blocking_send(Ok(msg)).is_err() {
                        // Receiver dropped; shut down.
                        break;
                    }
                }
                Ok(None) => {
                    let _ = tx.blocking_send(Err(NmError::Disconnected));
                    break;
                }
                Err(e) => {
                    let _ = tx.blocking_send(Err(e));
                    break;
                }
            }
        }
    });

    rx
}

/// Spawn a background writer that accepts already-framed bytes.
///
/// The writer uses a dedicated OS thread because native messaging stdout is a
/// long-lived blocking stream. Use [`Sender`] or the returned channel to queue
/// frames without writing to stdout from async tasks directly.
#[cfg(feature = "tokio")]
pub fn spawn_writer() -> tokio::sync::mpsc::Sender<Vec<u8>> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(32);

    thread::spawn(move || {
        let mut stdout = io::stdout();

        while let Some(frame) = rx.blocking_recv() {
            // If writing fails, the browser likely disconnected.
            if stdout.write_all(&frame).is_err() {
                break;
            }
            if stdout.flush().is_err() {
                break;
            }
        }
    });

    tx
}

/// Read one message asynchronously from the host's standard input.
///
/// This spawns one blocking task. It fits a browser `sendNativeMessage()` call;
/// for a long-lived `connectNative()` port, use [`event_loop`] or
/// [`spawn_reader`] to avoid one blocking task per message.
#[cfg(feature = "tokio")]
pub async fn get_message() -> Result<String, NmError> {
    let (tx, rx) = tokio::sync::oneshot::channel::<Result<String, NmError>>();

    tokio::task::spawn_blocking(move || {
        let mut stdin = io::stdin();
        let res = decode_message(&mut stdin, MAX_FROM_BROWSER);
        let _ = tx.send(res);
    });

    rx.await.map_err(NmError::OneshotRecv)?
}

/// Send one message asynchronously to the host's standard output.
///
/// This spawns one blocking task. A browser `sendNativeMessage()` call uses
/// only the first response. If you send frequently over a `connectNative()`
/// port, prefer [`spawn_writer`] and [`Sender`].
#[cfg(feature = "tokio")]
pub async fn send_message<T: Serialize>(msg: &T) -> Result<(), NmError> {
    let frame = encode_message(msg)?;
    let (tx, rx) = tokio::sync::oneshot::channel::<Result<(), NmError>>();

    tokio::task::spawn_blocking(move || {
        let mut stdout = io::stdout();
        let res = send_frame(&mut stdout, &frame);
        let _ = tx.send(res);
    });

    rx.await.map_err(NmError::OneshotRecv)?
}

/// A handle you can clone and use inside handlers to send replies safely.
#[cfg(feature = "tokio")]
#[derive(Clone)]
pub struct Sender {
    /// Bounded channel used by the background stdout writer.
    pub writer: tokio::sync::mpsc::Sender<Vec<u8>>,
}

#[cfg(feature = "tokio")]
impl Sender {
    /// Queue a JSON-serializable value for the browser.
    ///
    /// Success means the bounded writer channel accepted the frame; it does
    /// not confirm that the browser received it or that stdout was flushed.
    /// A disconnected writer returns [`NmError::Disconnected`].
    pub async fn send<T: Serialize>(&self, msg: &T) -> Result<(), NmError> {
        let frame = encode_message(msg)?;
        self.writer
            .send(frame)
            .await
            .map_err(|_| NmError::Disconnected)?;
        Ok(())
    }

    /// Queue an already serialized JSON value without encoding it as a JSON string.
    ///
    /// This is useful when forwarding a JSON response from another process.
    /// The text must contain exactly one valid JSON value; surrounding whitespace
    /// is accepted and preserved. The payload is limited to [`MAX_TO_BROWSER`]
    /// UTF-8 bytes. Like [`Sender::send`], success confirms queuing, not delivery.
    ///
    /// # Errors
    ///
    /// Returns [`NmError::OutgoingTooLarge`] if the text exceeds the browser
    /// limit, [`NmError::DeserializeJson`] for invalid JSON, or
    /// [`NmError::Disconnected`] if the writer channel is closed.
    ///
    /// # Examples
    ///
    /// ```
    /// use native_messaging::host::{NmError, Sender};
    ///
    /// # #[tokio::main]
    /// # async fn main() -> Result<(), NmError> {
    /// let (writer, mut frames) = tokio::sync::mpsc::channel(1);
    /// let sender = Sender { writer };
    /// sender.send_json_text(r#"{"ok":true}"#).await?;
    /// let frame = frames.recv().await.unwrap();
    /// assert_eq!(&frame[4..], br#"{"ok":true}"#);
    /// # Ok(())
    /// # }
    /// ```
    pub async fn send_json_text(&self, json: &str) -> Result<(), NmError> {
        if json.len() > MAX_TO_BROWSER {
            return Err(NmError::OutgoingTooLarge {
                len: json.len(),
                max: MAX_TO_BROWSER,
            });
        }

        serde_json::from_str::<serde::de::IgnoredAny>(json).map_err(NmError::DeserializeJson)?;
        let frame = frame_json_bytes(json.as_bytes())?;
        self.writer
            .send(frame)
            .await
            .map_err(|_| NmError::Disconnected)
    }
}

/// Run a native host until its browser port closes.
///
/// - Returns `Ok(())` when the browser closes stdin cleanly.
/// - Propagates framing and handler errors.
/// - Uses bounded channels to avoid unbounded memory growth.
///
/// `handler` receives:
/// - the raw JSON string
/// - a `Sender` to respond
#[cfg(feature = "tokio")]
pub async fn event_loop<F, Fut>(handler: F) -> Result<(), NmError>
where
    F: FnMut(String, Sender) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<(), NmError>> + Send,
{
    event_loop_with_max_size(MAX_FROM_BROWSER, handler).await
}

/// Run a native host with an application-selected incoming message limit.
///
/// The limit counts UTF-8 payload bytes, excluding the four-byte frame prefix.
/// It is capped at [`MAX_FROM_BROWSER`], even if `max_size` is larger. A frame
/// claiming more than the effective limit returns [`NmError::IncomingTooLarge`]
/// before its body is allocated or passed to `handler`. Use [`event_loop`] to
/// retain the default 64 MiB limit.
///
/// # Examples
///
/// ```no_run
/// use native_messaging::host::{event_loop_with_max_size, NmError, Sender};
///
/// #[tokio::main]
/// async fn main() -> Result<(), NmError> {
///     event_loop_with_max_size(1024 * 1024, |raw: String, send: Sender| async move {
///         send.send(&serde_json::json!({ "received_bytes": raw.len() })).await
///     })
///     .await
/// }
/// ```
#[cfg(feature = "tokio")]
pub async fn event_loop_with_max_size<F, Fut>(
    max_size: usize,
    mut handler: F,
) -> Result<(), NmError>
where
    F: FnMut(String, Sender) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<(), NmError>> + Send,
{
    let mut rx = spawn_reader(max_size);
    let writer = spawn_writer();
    let sender = Sender { writer };

    while let Some(item) = rx.recv().await {
        match item {
            Ok(msg) => handler(msg, sender.clone()).await?,
            Err(NmError::Disconnected) => return Ok(()),
            Err(e) => return Err(e),
        }
    }

    Ok(())
}
