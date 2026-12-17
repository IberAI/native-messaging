#![cfg(feature = "tokio")]

use native_messaging::host::{event_loop_with_max_size, NmError, MAX_FROM_BROWSER};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const CHILD_MODE: &str = "NATIVE_MESSAGING_LIMIT_TEST_CHILD";

#[test]
fn event_loop_applies_the_selected_limit_and_hard_cap() {
    let accepted = br#"{"a":1} "#;
    let mut accepted_frame = (accepted.len() as u32).to_ne_bytes().to_vec();
    accepted_frame.extend_from_slice(accepted);

    for (mode, frame) in [
        ("accepted", accepted_frame),
        ("selected_limit", 9_u32.to_ne_bytes().to_vec()),
        (
            "hard_cap",
            (MAX_FROM_BROWSER as u32 + 1).to_ne_bytes().to_vec(),
        ),
    ] {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "limited_host_child"])
            .env(CHILD_MODE, mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&frame).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{mode}: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[tokio::test]
async fn limited_host_child() {
    let Ok(mode) = std::env::var(CHILD_MODE) else {
        return;
    };
    let handled = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&handled);
    let max_size = if mode == "hard_cap" { usize::MAX } else { 8 };
    let result = event_loop_with_max_size(max_size, move |raw, _sender| {
        let count = Arc::clone(&count);
        async move {
            assert_eq!(raw, r#"{"a":1} "#);
            count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    })
    .await;

    match mode.as_str() {
        "accepted" => {
            result.unwrap();
            assert_eq!(handled.load(Ordering::SeqCst), 1);
        }
        "selected_limit" => assert!(matches!(
            result,
            Err(NmError::IncomingTooLarge { len: 9, max: 8 })
        )),
        "hard_cap" => assert!(matches!(
            result,
            Err(NmError::IncomingTooLarge { len, max })
                if len == MAX_FROM_BROWSER + 1 && max == MAX_FROM_BROWSER
        )),
        other => panic!("unknown child mode: {other}"),
    }
}
