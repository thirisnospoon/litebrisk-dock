//! The weather from Open-Meteo: the addresses to ask, and reading the answers. No I/O.

use serde::Deserialize;

/// Names are the user's to type; no town's is longer.
const MOST_NAME: usize = 100;
/// The most towns of one name to choose from.
const MOST_PLACES: usize = 5;
const MOST_DAYS: usize = 7;

/// A town, as Open-Meteo names it.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    /// The region and the country, to tell towns of one name apart.
    pub region: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunderstorm,
}

impl Sky {
    /// From a WMO weather code. `None` for one that is not known.
    fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 | 1 => Self::Clear,
            2 => Self::PartlyCloudy,
            3 => Self::Cloudy,
            45 | 48 => Self::Fog,
            51..=57 => Self::Drizzle,
            61..=67 | 80..=82 => Self::Rain,
            71..=77 | 85 | 86 => Self::Snow,
            95..=99 => Self::Thunderstorm,
            _ => return None,
        })
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::PartlyCloudy => "Partly cloudy",
            Self::Cloudy => "Cloudy",
            Self::Fog => "Fog",
            Self::Drizzle => "Drizzle",
            Self::Rain => "Rain",
            Self::Snow => "Snow",
            Self::Thunderstorm => "Thunderstorm",
        }
    }
}

/// The weather at one time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Now {
    pub degrees: f64,
    pub sky: Option<Sky>,
    pub daylight: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Day {
    /// The year, the month and the day.
    pub date: (i32, u32, u32),
    pub low: f64,
    pub high: f64,
    pub sky: Option<Sky>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Forecast {
    pub now: Now,
    pub days: Vec<Day>,
}

/// Asks for the towns of a name, in any language; `language` is of two letters and only for
/// how the answer writes them.
#[must_use]
pub fn search_url(name: &str, language: &str) -> String {
    let language = Some(language)
        .filter(|tag| tag.len() == 2 && tag.bytes().all(|b| b.is_ascii_lowercase()))
        .unwrap_or("en");
    let name: String = name.trim().chars().take(MOST_NAME).collect();
    format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count={MOST_PLACES}&language={language}&format=json",
        escaped(&name)
    )
}

/// Asks for the weather around a place: to a hundredth of a degree, about a kilometre, which
/// the forecast is no finer than.
#[must_use]
pub fn forecast_url(latitude: f64, longitude: f64, fahrenheit: bool) -> String {
    let unit = if fahrenheit { "fahrenheit" } else { "celsius" };
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={latitude:.2}&longitude={longitude:.2}\
         &current=temperature_2m,weather_code,is_day\
         &daily=weather_code,temperature_2m_max,temperature_2m_min\
         &timezone=auto&forecast_days={MOST_DAYS}&temperature_unit={unit}"
    )
}

fn escaped(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The towns in an answer; none when there is no such town. `None` when it is not an answer.
#[must_use]
pub fn places(answer: &[u8]) -> Option<Vec<Place>> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        results: Vec<Found>,
    }
    #[derive(Deserialize)]
    struct Found {
        name: String,
        latitude: f64,
        longitude: f64,
        admin1: Option<String>,
        country: Option<String>,
    }
    let answer: Answer = serde_json::from_slice(answer).ok()?;
    let short = |text: String| text.chars().take(MOST_NAME).collect::<String>();
    Some(
        answer
            .results
            .into_iter()
            .filter(|found| found.latitude.abs() <= 90.0 && found.longitude.abs() <= 180.0)
            .take(MOST_PLACES)
            .map(|found| Place {
                region: [found.admin1, found.country]
                    .into_iter()
                    .flatten()
                    .map(short)
                    .collect::<Vec<_>>()
                    .join(", "),
                name: short(found.name),
                latitude: found.latitude,
                longitude: found.longitude,
            })
            .collect(),
    )
}

/// The weather in an answer.
#[must_use]
pub fn forecast(answer: &[u8]) -> Option<Forecast> {
    #[derive(Deserialize)]
    struct Answer {
        current: Current,
        daily: Daily,
    }
    #[derive(Deserialize)]
    struct Current {
        temperature_2m: f64,
        weather_code: Option<u8>,
        is_day: Option<u8>,
    }
    #[derive(Deserialize)]
    struct Daily {
        time: Vec<String>,
        weather_code: Vec<Option<u8>>,
        temperature_2m_max: Vec<Option<f64>>,
        temperature_2m_min: Vec<Option<f64>>,
    }
    let Answer { current, daily } = serde_json::from_slice(answer).ok()?;
    let sane = |degrees: &f64| degrees.abs() < 200.0;
    let days = daily
        .time
        .iter()
        .zip(&daily.weather_code)
        .zip(
            daily
                .temperature_2m_min
                .iter()
                .zip(&daily.temperature_2m_max),
        )
        .take(MOST_DAYS)
        // A day without numbers is left out.
        .filter_map(|((date, code), (low, high))| {
            Some(Day {
                date: date_of(date)?,
                low: (*low).filter(sane)?,
                high: (*high).filter(sane)?,
                sky: code.and_then(Sky::from_code),
            })
        })
        .collect();
    Some(Forecast {
        now: Now {
            degrees: Some(current.temperature_2m).filter(sane)?,
            sky: current.weather_code.and_then(Sky::from_code),
            daylight: current.is_day != Some(0),
        },
        days,
    })
}

/// `2026-12-24`.
fn date_of(text: &str) -> Option<(i32, u32, u32)> {
    let mut parts = text.split('-');
    let date = (
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    );
    parts.next().is_none().then_some(date)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_change_the_address() {
        let url = search_url(" Київ&count=9#/ ", "uk");
        assert!(
            url.contains("name=%D0%9A%D0%B8%D1%97%D0%B2%26count%3D9%23%2F&count=5&language=uk")
        );
        assert!(search_url("x", "e&").contains("&language=en&"));
        assert!(search_url(&"я".repeat(5000), "ru").len() < 1000);
    }

    #[test]
    fn towns_are_read() {
        let answer = r#"{"results":[
            {"name":"Berlin","latitude":52.52437,"longitude":13.41053,"admin1":"State of Berlin","country":"Germany","population":3426354},
            {"name":"Nowhere","latitude":520.0,"longitude":13.0}],"generationtime_ms":0.6}"#;
        let found = places(answer.as_bytes()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].region, "State of Berlin, Germany");
        assert_eq!(places(br#"{"generationtime_ms":0.6}"#), Some(Vec::new()));
        assert_eq!(places(b"<html>"), None);
    }

    #[test]
    fn a_forecast_is_read() {
        let answer = r#"{"current":{"time":"2026-12-24T12:00","interval":900,"temperature_2m":-0.4,"weather_code":71,"is_day":0},
            "daily":{"time":["2026-12-24","2026-12-25","bad"],"weather_code":[3,250,0],
            "temperature_2m_max":[1.2,null,1.0],"temperature_2m_min":[-3.0,-4.0,0.0]}}"#;
        let forecast = forecast(answer.as_bytes()).unwrap();
        assert_eq!(forecast.now.sky, Some(Sky::Snow));
        assert!(!forecast.now.daylight);
        assert_eq!(forecast.days.len(), 1);
        assert_eq!(forecast.days[0].date, (2026, 12, 24));
        assert_eq!(super::forecast(b"{}"), None);
    }
}
