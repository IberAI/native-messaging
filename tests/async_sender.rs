#![cfg(feature = "tokio")]

use native_messaging::host::{Sender, MAX_TO_BROWSER};
use serde_json::{json, Value};

#[tokio::test]
async fn sender_queues_decodable_frame() {
    let (writer, mut receiver) = tokio::sync::mpsc::channel(1);
    let sender = Sender { writer };
    sender.send(&json!({"ok": true})).await.unwrap();

    let frame = receiver.recv().await.unwrap();
    let length = u32::from_ne_bytes(frame[..4].try_into().unwrap()) as usize;
    assert_eq!(length, frame.len() - 4);
    let reply: Value = serde_json::from_slice(&frame[4..]).unwrap();
    assert_eq!(reply, json!({"ok": true}));
}

#[tokio::test]
async fn sender_reports_disconnect_when_writer_is_gone() {
    let (writer, receiver) = tokio::sync::mpsc::channel(1);
    drop(receiver);
    let sender = Sender { writer };
    assert!(matches!(
        sender.send(&json!({"ok": true})).await,
        Err(native_messaging::host::NmError::Disconnected)
    ));
}

#[tokio::test]
async fn sender_rejects_oversized_message_before_queuing_it() {
    let (writer, mut receiver) = tokio::sync::mpsc::channel(1);
    let sender = Sender { writer };
    let large = "x".repeat(MAX_TO_BROWSER);
    assert!(matches!(
        sender.send(&large).await,
        Err(native_messaging::host::NmError::OutgoingTooLarge { .. })
    ));
    assert!(receiver.try_recv().is_err());
}
