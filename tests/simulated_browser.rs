//! Exercise the native wire protocol through a real bidirectional local stream.
//! The browser side builds and parses frames independently of this crate.

use native_messaging::host::{decode_message_opt, recv_json, send_json, MAX_FROM_BROWSER};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

fn browser_send(stream: &mut TcpStream, value: &Value) {
    let payload = serde_json::to_vec(value).unwrap();
    stream
        .write_all(&(payload.len() as u32).to_ne_bytes())
        .unwrap();
    stream.write_all(&payload).unwrap();
}

fn browser_recv(stream: &mut TcpStream) -> Value {
    let mut prefix = [0; 4];
    stream.read_exact(&mut prefix).unwrap();
    let length = u32::from_ne_bytes(prefix) as usize;
    assert!(length <= 1_048_576);
    let mut payload = vec![0; length];
    stream.read_exact(&mut payload).unwrap();
    serde_json::from_slice(&payload).unwrap()
}

#[test]
fn browser_and_host_exchange_multiple_messages_then_disconnect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let host = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        for expected_id in [1, 2] {
            let request: Value = recv_json(&mut stream, MAX_FROM_BROWSER).unwrap();
            assert_eq!(request["id"], expected_id);
            send_json(&mut stream, &json!({"id": expected_id, "ok": true})).unwrap();
        }
        assert!(decode_message_opt(&mut stream, MAX_FROM_BROWSER)
            .unwrap()
            .is_none());
    });

    let mut browser = TcpStream::connect(address).unwrap();
    browser
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    browser
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    for id in [1, 2] {
        browser_send(&mut browser, &json!({"id": id, "command": "ping"}));
        assert_eq!(browser_recv(&mut browser), json!({"id": id, "ok": true}));
    }
    drop(browser);
    host.join().unwrap();
}
