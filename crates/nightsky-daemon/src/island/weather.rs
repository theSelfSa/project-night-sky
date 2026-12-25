//! What the dashboard fetches in the background: the weather and the system's load.

use std::time::Duration;

use super::{Island, Show, Weather};

/// Weather from wttr.in on a worker thread, at most every 30 minutes, and sooner
/// after it failed. Either way the island hears how it went.
pub(super) fn fetch_weather(island: Island, city: String) {
    let _ = std::thread::Builder::new().name("nightsky-weather".into()).spawn(move || {
        island.show(weather(&city).map_or(Show::WeatherFailed, Show::Weather));
    });
}

fn weather(city: &str) -> Option<Weather> {
    let path = format!("/{}?format=j1", city.replace(' ', "+"));
    let body = nightsky_win::http::get("wttr.in", &path)?;
    let v = serde_json::from_slice::<serde_json::Value>(&body).ok()?;
    let now = &v["current_condition"][0];
    let num = |x: &serde_json::Value| x.as_str().and_then(|s| s.parse::<i32>().ok());
    let (temp_c, feels_c) = (num(&now["temp_C"])?, num(&now["FeelsLikeC"])?);
    let text = now["weatherDesc"][0]["value"].as_str().unwrap_or_default().trim().to_string();
    let place = v["nearest_area"][0]["areaName"][0]["value"].as_str().unwrap_or_default().to_string();
    let code = num(&now["weatherCode"]).unwrap_or(113);
    let icon = match code {
        113 => "sun",
        116 | 119 | 122 => "cloud",
        200 | 386 | 389 | 392 | 395 => "storm",
        227 | 230 | 323..=377 => "snow",
        143 | 248 | 260 => "fog",
        _ => "rain",
    };
    let today = &v["weather"][0];
    Some(Weather {
        temp_c,
        feels_c,
        text,
        place,
        icon: icon.into(),
        humidity: num(&now["humidity"]),
        wind_kmh: num(&now["windspeedKmph"]),
        high: num(&today["maxtempC"]),
        low: num(&today["mintempC"]),
    })
}

/// Samples system load for the open dashboard on its own thread: opening the
/// counters can take a couple of hundred milliseconds, which would stall the
/// island. Stops soon after it is dropped.
pub(super) struct LoadSampler(#[allow(dead_code)] crate::desk::pc::Watching);

impl LoadSampler {
    pub fn start(island: Island) -> Self {
        Self(crate::desk::pc::watch(Duration::from_secs(1), move |load| {
            island.show(Show::Load(load));
        }))
    }
}
