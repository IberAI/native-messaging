//! A port-based native host. Build with `cargo build --example async_echo`.
//! Configure the browser manifest's `path` to point at the built executable.

use native_messaging::host::{event_loop, NmError, Sender};
use serde_json::{json, Value};

#[tokio::main]
async fn main() -> Result<(), NmError> {
    event_loop(|raw: String, sender: Sender| async move {
        let request: Value = match serde_json::from_str(&raw) {
            Ok(value) => value,
            Err(_) => {
                sender
                    .send(&json!({"ok": false, "error": "invalid_json"}))
                    .await?;
                return Ok(());
            }
        };

        // Replace this narrow request handler with your application's schema.
        let reply = match request.get("ping").and_then(Value::as_str) {
            Some(ping) => json!({"ok": true, "pong": ping}),
            None => json!({"ok": false, "error": "expected_ping"}),
        };
        sender.send(&reply).await
    })
    .await
}
