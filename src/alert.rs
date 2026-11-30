use std::sync::mpsc::Sender;

#[cfg(target_os = "linux")]
pub fn start(sender: Sender<String>) {
    std::thread::spawn(move || {
        if let Err(error) = listen(&sender) {
            let _ = sender.send(format!("Alert unavailable: {error}"));
        }
    });
}

#[cfg(not(target_os = "linux"))]
pub fn start(_sender: Sender<String>) {}

#[cfg(target_os = "linux")]
fn listen(sender: &Sender<String>) -> Result<(), Box<dyn std::error::Error>> {
    use reqwest::blocking::Client;
    use rppal::gpio::{Gpio, Trigger};
    use std::{env, time::Duration};

    let key = env::var("KILAT_API_KEY").unwrap_or_default();
    let to = env::var("KILAT_TO_NUMBER").unwrap_or_default();
    if key.trim().is_empty() || to.is_empty() {
        return Err("set KILAT_API_KEY and KILAT_TO_NUMBER in .env".into());
    }
    if !to.bytes().all(|b| b.is_ascii_digit()) || to.starts_with('0') {
        return Err("recipient must use country code and digits only".into());
    }
    let gpio: u8 = env::var("AAC_ALERT_GPIO")
        .unwrap_or_else(|_| "17".into())
        .parse()?;
    let message = env::var("AAC_ALERT_MESSAGE")
        .unwrap_or_else(|_| "AAC caregiver alert: I need assistance.".into());
    let client = Client::builder().timeout(Duration::from_secs(20)).build()?;
    let mut button = Gpio::new()?.get(gpio)?.into_input_pullup();
    button.set_interrupt(Trigger::FallingEdge, Some(Duration::from_millis(50)))?;

    while button.poll_interrupt(true, None)?.is_some() {
        if sender.send("Sending caregiver alert...".into()).is_err() {
            break;
        }
        let result = client
            .post("https://dxmnqemkssquaolmmyjy.supabase.co/functions/v1/api/v1/whatsapp/messages")
            .bearer_auth(&key)
            .json(&serde_json::json!({"to": &to, "text": &message}))
            .send();
        let notice = match result {
            Ok(response) if response.status().is_success() => {
                "Caregiver alert accepted by Kilat".into()
            }
            Ok(response) => format!("Caregiver alert failed: HTTP {}", response.status()),
            Err(_) => "Caregiver alert failed: network error or timeout".into(),
        };
        if sender.send(notice).is_err() {
            break;
        }
    }
    Ok(())
}
