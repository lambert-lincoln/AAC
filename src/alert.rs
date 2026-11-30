use std::{env, time::Duration};

use reqwest::blocking::{Client, RequestBuilder};

const URL: &str = "https://dxmnqemkssquaolmmyjy.supabase.co/functions/v1/api/v1/whatsapp/messages";

fn request(client: &Client, key: &str, to: &str, message: &str) -> RequestBuilder {
    client
        .post(URL)
        .bearer_auth(key)
        .json(&serde_json::json!({"to": to, "text": message}))
}

pub fn send() -> String {
    let key = env::var("KILAT_API_KEY").unwrap_or_default();
    let to = env::var("KILAT_TO_NUMBER").unwrap_or_default();
    if key.trim().is_empty() || to.is_empty() {
        return "Alert unavailable: set KILAT_API_KEY and KILAT_TO_NUMBER".into();
    }
    if !to.bytes().all(|b| b.is_ascii_digit()) || to.starts_with('0') {
        return "Alert unavailable: recipient must use country code and digits only".into();
    }
    let message = env::var("AAC_ALERT_MESSAGE")
        .unwrap_or_else(|_| "AAC caregiver alert: I need assistance.".into());
    let Ok(client) = Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return "Caregiver alert failed: HTTP client unavailable".into();
    };

    match request(&client, &key, &to, &message).send() {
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
            serde_json::json!({"to": "6281234567890", "text": "Need assistance"})
        );
    }
}
