use std::{env, time::Duration};

use reqwest::blocking::{Client, RequestBuilder};

const URL: &str = "https://dxmnqemkssquaolmmyjy.supabase.co/functions/v1/api/v1/whatsapp/messages";

fn format_message(message: &str) -> String {
    let message = message.trim();
    let body = if message.is_empty() {
        "I need assistance."
    } else {
        message
    };
    format!("⚠️ *URGENT ALERT FROM PATIENT* ⚠️\n{body}")
}

fn request(client: &Client, url: &str, key: &str, to: &str, message: &str) -> RequestBuilder {
    client
        .post(url)
        .bearer_auth(key)
        .json(&serde_json::json!({"to": to, "text": format_message(message)}))
}

pub fn send(message: &str) -> String {
    let key = env::var("KILAT_API_KEY").unwrap_or_default();
    let to = env::var("KILAT_TO_NUMBER").unwrap_or_default();
    send_to(URL, &key, &to, message, Duration::from_secs(20))
}

// The production endpoint is fixed; tests use an isolated loopback server.
fn send_to(url: &str, key: &str, to: &str, message: &str, timeout: Duration) -> String {
    if key.trim().is_empty() || to.is_empty() {
        return "Alert unavailable: set KILAT_API_KEY and KILAT_TO_NUMBER".into();
    }
    if !to.bytes().all(|b| b.is_ascii_digit()) || to.starts_with('0') {
        return "Alert unavailable: recipient must use country code and digits only".into();
    }
    let Ok(client) = Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return "Caregiver alert failed: HTTP client unavailable".into();
    };

    match request(&client, url, key, to, message).send() {
        Ok(response) if response.status().is_success() => {
            "Caregiver alert accepted by Kilat".into()
        }
        Ok(response) => format!("Caregiver alert failed: HTTP {}", response.status()),
        Err(_) => "Caregiver alert failed: network error or timeout".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_kilat_request_without_sending() {
        let request = request(
            &Client::new(),
            URL,
            "test-key",
            "6281234567890",
            "Need assistance",
        )
        .build()
        .unwrap();
        assert_eq!(request.method(), reqwest::Method::POST);
        assert_eq!(request.url().as_str(), URL);
        assert_eq!(request.headers()["authorization"], "Bearer test-key");
        let body: serde_json::Value =
            serde_json::from_slice(request.body().unwrap().as_bytes().unwrap()).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"to": "6281234567890", "text": "⚠️ *URGENT ALERT FROM PATIENT* ⚠️\nNeed assistance"})
        );
    }

    #[test]
    fn blank_alert_uses_assistance_fallback() {
        for message in ["", "   \t\n"] {
            assert_eq!(
                format_message(message),
                "⚠️ *URGENT ALERT FROM PATIENT* ⚠️\nI need assistance."
            );
        }
    }
}

#[cfg(test)]
#[path = "alert_tests.rs"]
mod regression;
