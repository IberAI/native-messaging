#![cfg(feature = "tokio")]

use native_messaging::host::{NmError, Sender, MAX_TO_BROWSER};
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

#[tokio::test]
async fn sender_queues_json_text_without_escaping_it() {
    let (writer, mut receiver) = tokio::sync::mpsc::channel(1);
    let sender = Sender { writer };
    let json = " {\"text\":\"héllo 🌍\"} \n";

    sender.send_json_text(json).await.unwrap();

    let frame = receiver.recv().await.unwrap();
    assert_eq!(
        u32::from_ne_bytes(frame[..4].try_into().unwrap()) as usize,
        json.len()
    );
    assert_eq!(&frame[4..], json.as_bytes());
    assert_eq!(
        serde_json::from_slice::<Value>(&frame[4..]).unwrap(),
        json!({"text": "héllo 🌍"})
    );
}

#[tokio::test]
async fn sender_rejects_invalid_or_oversized_json_text_before_queuing() {
    let (writer, mut receiver) = tokio::sync::mpsc::channel(1);
    let sender = Sender { writer };

    for invalid in ["", "{broken}", "{} {}", r#"{"nested":[1,]}"#, r#""\q""#] {
        assert!(matches!(
            sender.send_json_text(invalid).await,
            Err(NmError::DeserializeJson(_))
        ));
    }
    let oversized = "x".repeat(MAX_TO_BROWSER + 1);
    assert!(matches!(
        sender.send_json_text(&oversized).await,
        Err(NmError::OutgoingTooLarge { len, max })
            if len == MAX_TO_BROWSER + 1 && max == MAX_TO_BROWSER
    ));
    assert!(receiver.try_recv().is_err());
}

#[tokio::test]
async fn sender_accepts_all_json_value_kinds() {
    let (writer, mut receiver) = tokio::sync::mpsc::channel(6);
    let sender = Sender { writer };

    for json in ["null", "true", "42", r#""text""#, "[1,2]", r#"{"ok":true}"#] {
        sender.send_json_text(json).await.unwrap();
        let frame = receiver.recv().await.unwrap();
        assert_eq!(&frame[4..], json.as_bytes());
    }
}

#[tokio::test]
async fn sender_accepts_json_text_at_the_outgoing_limit() {
    let (writer, mut receiver) = tokio::sync::mpsc::channel(1);
    let sender = Sender { writer };
    let json = format!("\"{}\"", "x".repeat(MAX_TO_BROWSER - 2));

    sender.send_json_text(&json).await.unwrap();

    let frame = receiver.recv().await.unwrap();
    assert_eq!(frame.len(), MAX_TO_BROWSER + 4);
    assert_eq!(&frame[4..], json.as_bytes());
}

#[tokio::test]
async fn sender_json_text_reports_closed_writer() {
    let (writer, receiver) = tokio::sync::mpsc::channel(1);
    drop(receiver);

    assert!(matches!(
        (Sender { writer }).send_json_text("null").await,
        Err(NmError::Disconnected)
    ));
}
