use super::*;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    thread,
};

fn mock(
    status: &str,
    delay: Duration,
) -> (String, thread::JoinHandle<(String, serde_json::Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/messages", listener.local_addr().unwrap());
    let status = status.to_owned();
    let worker = thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "mock did not receive a connection"
                    );
                    thread::sleep(Duration::from_millis(5));
                }
                Err(e) => panic!("{e}"),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut headers = String::new();
        let mut len = 0;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("content-length")
            {
                len = value.trim().parse().unwrap();
            }
            headers.push_str(&line);
        }
        let mut body = vec![0; len];
        reader.read_exact(&mut body).unwrap();
        thread::sleep(delay);
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        );
        (headers, serde_json::from_slice(&body).unwrap())
    });
    (url, worker)
}

fn run_mock(status: &str) -> String {
    let (url, worker) = mock(status, Duration::ZERO);
    let result = send_to(
        &url,
        "test-key",
        "6281234567890",
        "  Need water  ",
        Duration::from_secs(3),
    );
    let (headers, body) = worker.join().unwrap();
    assert!(headers.starts_with("POST /messages HTTP/1.1"));
    assert!(
        headers
            .to_ascii_lowercase()
            .contains("authorization: bearer test-key")
    );
    assert!(
        headers
            .to_ascii_lowercase()
            .contains("content-type: application/json")
    );
    assert_eq!(
        body,
        serde_json::json!({"to":"6281234567890","text":"⚠️ *URGENT ALERT FROM PATIENT* ⚠️\nNeed water"})
    );
    result
}

#[test]
fn http_200_acceptance() {
    assert_eq!(run_mock("200 OK"), "Caregiver alert accepted by Kilat");
}
#[test]
fn http_202_acceptance() {
    assert_eq!(
        run_mock("202 Accepted"),
        "Caregiver alert accepted by Kilat"
    );
}
#[test]
fn http_400_rejected() {
    assert!(run_mock("400 Bad Request").contains("HTTP 400"));
}
#[test]
fn http_401_rejected() {
    assert!(run_mock("401 Unauthorized").contains("HTTP 401"));
}
#[test]
fn http_403_rejected() {
    assert!(run_mock("403 Forbidden").contains("HTTP 403"));
}
#[test]
fn http_429_rate_limited() {
    assert!(run_mock("429 Too Many Requests").contains("HTTP 429"));
}
#[test]
fn http_500_server_failure() {
    assert!(run_mock("500 Internal Server Error").contains("HTTP 500"));
}
#[test]
fn http_302_not_treated_as_success() {
    assert!(run_mock("302 Found").contains("HTTP 302"));
}

#[test]
fn request_timeout_reports_failure() {
    let (url, worker) = mock("200 OK", Duration::from_millis(500));
    let result = send_to(
        &url,
        "test-key",
        "6281234567890",
        "help",
        Duration::from_millis(200),
    );
    worker.join().unwrap();
    assert_eq!(result, "Caregiver alert failed: network error or timeout");
}

#[test]
fn connection_refused_reports_failure() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    assert_eq!(
        send_to(
            &url,
            "test-key",
            "6281234567890",
            "help",
            Duration::from_secs(1)
        ),
        "Caregiver alert failed: network error or timeout"
    );
}

#[test]
fn missing_credentials_fail_before_network() {
    for (key, to) in [
        ("", "6281234567890"),
        ("   ", "6281234567890"),
        ("test-key", ""),
    ] {
        assert!(
            send_to("invalid-url", key, to, "help", Duration::ZERO)
                .starts_with("Alert unavailable: set")
        );
    }
}

#[test]
fn invalid_recipient_fails_before_network() {
    for to in [
        "+6281234567890",
        "081234567890",
        "62 812",
        "abc",
        "62-812",
        "６２",
    ] {
        assert!(
            send_to("invalid-url", "test-key", to, "help", Duration::ZERO)
                .contains("recipient must use country code")
        );
    }
}

#[test]
fn unicode_and_multiline_patient_message_preserved() {
    assert_eq!(
        format_message("  水\nI'm in pain.  "),
        "⚠️ *URGENT ALERT FROM PATIENT* ⚠️\n水\nI'm in pain."
    );
}
