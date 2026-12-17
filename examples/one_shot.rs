//! A one-request native host for `runtime.sendNativeMessage()`.
//! Build with `cargo build --example one_shot`.

use native_messaging::host::NmError;
use native_messaging::{get_message, send_message};
use serde_json::{json, Value};

#[tokio::main]
async fn main() -> Result<(), NmError> {
    let raw = get_message().await?;
    let request: Value = match serde_json::from_str(&raw) {
        Ok(value) => value,
        Err(_) => {
            send_message(&json!({"ok": false, "error": "invalid_json"})).await?;
            return Ok(());
        }
    };

    let reply = match request.get("ping").and_then(Value::as_str) {
        Some(ping) => json!({"ok": true, "pong": ping}),
        None => json!({"ok": false, "error": "expected_ping"}),
    };
    send_message(&reply).await
}
