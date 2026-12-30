pub fn json(url: &str) -> Option<serde_json::Value> {
    let timeout = if url.contains("api.bigdatacloud.net/") {
        "2"
    } else {
        "7"
    };
    fetch_json(url, &["--max-time", timeout])
}

fn fetch_json(url: &str, options: &[&str]) -> Option<serde_json::Value> {
    use std::os::windows::process::CommandExt;
    let res = std::process::Command::new("curl.exe")
        .creation_flags(0x08000000)
        .args(["-q", "-fsS", "--max-filesize", "524288"])
        .args(options)
        .arg(url)
        .output()
        .ok()?;
    if !res.status.success() {
        return None;
    }
    serde_json::from_slice(&res.stdout).ok()
}

pub fn ss14() -> Option<serde_json::Value> {
    ss14_from(|url| {
        fetch_json(
            url,
            &["--compressed", "--connect-timeout", "4", "--max-time", "9"],
        )
    })
}

fn ss14_from(
    mut fetch: impl FnMut(&str) -> Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    // Same pair of public hubs as SS14.Launcher (ConfigConstants.DefaultHubUrls).
    for url in [
        "https://hub.spacestation14.com/api/servers",
        "https://hub.fallback.spacestation14.com/api/servers",
    ] {
        let Some(serde_json::Value::Array(mut servers)) = fetch(url) else {
            continue;
        };
        servers.retain(|server| {
            server["address"].as_str().is_some_and(|s| !s.is_empty())
                && server["statusData"]["name"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
                && server["statusData"]["players"].is_u64()
        });
        if !servers.is_empty() {
            return Some(serde_json::Value::Array(servers));
        }
    }
    None
}

#[test]
fn ss14_retries_only_unusable_hubs() {
    use serde_json::json;
    let live = json!([{"address":"ss14://test","statusData":{"name":"Test","players":0}}]);
    for bad in [
        None,
        Some(json!({})),
        Some(json!([])),
        Some(json!([null, {}])),
    ] {
        let result = ss14_from(|url| match url {
            "https://hub.spacestation14.com/api/servers" => bad.clone(),
            "https://hub.fallback.spacestation14.com/api/servers" => Some(live.clone()),
            _ => panic!("unexpected hub"),
        });
        assert_eq!(result.as_ref(), Some(&live));
    }
    let result = ss14_from(|url| {
        assert_eq!(url, "https://hub.spacestation14.com/api/servers");
        Some(live.clone())
    });
    assert_eq!(result, Some(live));
    assert!(ss14_from(|_| None).is_none());
}

fn system_location() -> Option<(f64, f64)> {
    use windows::{Devices::Geolocation::Geolocator, Foundation::TimeSpan};
    let pos = Geolocator::new()
        .ok()
        .and_then(|g| {
            g.GetGeopositionAsyncWithAgeAndTimeout(
                TimeSpan {
                    Duration: 9_000_000_000,
                },
                TimeSpan {
                    Duration: 25_000_000,
                },
            )
            .ok()?
            .get()
            .ok()?
            .Coordinate()
            .ok()?
            .Point()
            .ok()?
            .Position()
            .ok()
        })
        .or_else(|| Geolocator::DefaultGeoposition().ok()?.Value().ok())?;
    Some((
        (pos.Latitude * 10.).round() / 10.,
        (pos.Longitude * 10.).round() / 10.,
    ))
}
fn is_city(v: &serde_json::Value) -> bool {
    matches!(
        v["feature_code"].as_str(),
        Some("PPL" | "PPLC" | "PPLA" | "PPLA2" | "PPLA3" | "PPLA4" | "PPLA5" | "PPLG")
    ) && v["id"].as_u64().is_some()
        && v["name"].as_str().is_some()
        && v["latitude"].is_number()
        && v["longitude"].is_number()
}

pub fn cities(query: &str) -> Option<serde_json::Value> {
    cities_in(query, "ru", false)
}

fn weather_json(url: &str, retry: bool) -> Option<serde_json::Value> {
    if retry {
        fetch_json(
            url,
            &[
                "--connect-timeout",
                "4",
                "--max-time",
                "8",
                "--retry",
                "1",
                "--retry-delay",
                "1",
                "--retry-max-time",
                "10",
            ],
        )
    } else {
        json(url)
    }
}
fn cities_in(query: &str, lang: &str, retry: bool) -> Option<serde_json::Value> {
    let query = query.trim();
    if !(2..=90).contains(&query.chars().count()) {
        return Some(serde_json::json!([]));
    }
    let q = query
        .bytes()
        .map(|b| format!("%{b:02X}"))
        .collect::<String>();
    let result = weather_json(
        &format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={q}&count=30&language={lang}"
        ),
        retry,
    )?;
    Some(serde_json::Value::Array(
        result["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| is_city(v))
            .take(15)
            .cloned()
            .collect(),
    ))
}

// Keep exact matching for the widget. Chat models frequently translate place
// names, so request geocoding in the language of the actual tool argument.
pub fn tool_weather(query: &str) -> Result<serde_json::Value, String> {
    tool_weather_with(
        query,
        |q, lang| cities_in(q, lang, true),
        |url| weather_json(url, true),
    )
}
// Translate WMO codes here so smaller models don't infer cloud cover from
// precipitation probability. https://open-meteo.com/en/docs
fn describe_weather(row: &mut serde_json::Value) {
    let Some(code) = row["weather_code"].as_u64() else {
        return;
    };
    let label = match code {
        0 => "ясно",
        1 => "преимущественно ясно",
        2 => "переменная облачность",
        3 => "пасмурно",
        45 => "туман",
        48 => "туман с изморозью",
        51 | 53 | 55 => "морось",
        56 | 57 => "переохлаждённая морось",
        61 => "небольшой дождь",
        63 => "дождь",
        65 => "сильный дождь",
        66 | 67 => "ледяной дождь",
        71 => "небольшой снег",
        73 => "снег",
        75 => "сильный снег",
        77 => "снежные зёрна",
        80..=82 => "ливневый дождь",
        85 | 86 => "снежные заряды",
        95 => "гроза",
        97 => "сильная гроза",
        96 | 99 => "гроза с градом",
        _ => return,
    };
    row["conditions"] = label.into();
}
fn tool_weather_with(
    query: &str,
    mut lookup: impl FnMut(&str, &str) -> Option<serde_json::Value>,
    mut forecast: impl FnMut(&str) -> Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let mut parts = query.split(',').map(str::trim);
    let city = parts.next().unwrap_or_default();
    if !(2..=90).contains(&city.chars().count()) {
        return Err("Укажите название города".into());
    }
    let region = parts.next().unwrap_or_default().to_lowercase();
    let lang = if city.chars().any(|c| matches!(c, 'А'..='я' | 'ё' | 'Ё')) {
        "ru"
    } else {
        "en"
    };
    let locations = lookup(city, lang)
        .ok_or("Сервис поиска городов Open-Meteo не отвечает. Повторите позже.")?;
    let normalize = |s: &str| s.to_lowercase().replace('ё', "е").replace(['’', '\''], "");
    let key = normalize(city);
    let place = locations.as_array().into_iter().flatten().find(|p|{
        is_city(p) && p["name"].as_str().is_some_and(|s|normalize(s)==key)
            && (region.is_empty() || ["admin1","admin2","country","country_code"].iter().any(|field|
                p[*field].as_str().is_some_and(|s|s.to_lowercase().contains(&region))))
    })
        .ok_or("Город не найден. Передайте только название в именительном падеже, без региона, либо уточните его у пользователя.")?;
    let (x, y) = (
        place["latitude"].as_f64().unwrap(),
        place["longitude"].as_f64().unwrap(),
    );
    let url=format!("https://api.open-meteo.com/v1/forecast?latitude={x}&longitude={y}&current=temperature_2m,weather_code,wind_speed_10m&daily=temperature_2m_max,temperature_2m_min,precipitation_probability_max,precipitation_sum,weather_code,wind_speed_10m_max&forecast_days=8&timezone=auto");
    let data = forecast(&url)
        .ok_or("Сервис прогноза Open-Meteo временно недоступен. Название города распознано.")?;
    let daily = &data["daily"];
    let times = daily["time"]
        .as_array()
        .filter(|d| d.len() >= 2)
        .ok_or("Open-Meteo не вернул прогноз на завтра")?;
    let mut days = vec![];
    for (i, date) in times.iter().enumerate() {
        let mut row = serde_json::json!({"date":date});
        for key in [
            "temperature_2m_max",
            "temperature_2m_min",
            "precipitation_probability_max",
            "precipitation_sum",
            "weather_code",
            "wind_speed_10m_max",
        ] {
            row[key] = daily[key][i].clone();
        }
        describe_weather(&mut row);
        days.push(row)
    }
    let mut current = data["current"].clone();
    describe_weather(&mut current);
    Ok(serde_json::json!({
        "city":place["name"],"timezone":data["timezone"],"current":current,"units":data["daily_units"],
        "today":times[0],"tomorrow":times[1],"days":days
    }))
}
#[test]
fn forecast_language_and_errors() {
    for (city, expected) in [("Симферополь", "ru"), ("Simferopol", "en")] {
        let result=tool_weather_with(city,|q,lang|{
            assert_eq!(lang,expected);
            Some(serde_json::json!([{"id":1,"name":q,"feature_code":"PPLA2","latitude":44.96,"longitude":34.11}]))
        },|url|{
            assert!(url.contains("latitude=44.96&longitude=34.11"));
            Some(serde_json::json!({"daily":{"time":["2026-12-31","2027-01-01"],"temperature_2m_max":[1,3],"weather_code":[0,3]}}))
        }).unwrap();
        assert_eq!(result["tomorrow"], "2027-01-01");
        assert_eq!(result["days"][1]["conditions"], "пасмурно");
        assert_eq!(result["days"][1]["temperature_2m_max"], 3);
    }
    assert!(tool_weather_with("Москва", |_, _| None, |_| None)
        .unwrap_err()
        .contains("не отвечает"));
    assert!(
        tool_weather_with("моск", |_, _| Some(serde_json::json!([])), |_| None)
            .unwrap_err()
            .contains("не найден")
    );
}
pub fn weather(city: &str, id: i64) -> Option<serde_json::Value> {
    let auto = city.is_empty() && id == 0;
    let (x, y, name) = if auto {
        let (x, y) = system_location()?;
        (x, y, String::new())
    } else {
        let loc = if id > 0 {
            json(&format!(
                "https://geocoding-api.open-meteo.com/v1/get?id={id}&language=ru"
            ))?
        } else {
            // Legacy boards stored free text. Only resolve exact matches.
            cities(city)?
                .as_array()?
                .iter()
                .find(|v| {
                    v["name"]
                        .as_str()
                        .is_some_and(|n| n.to_lowercase() == city.trim().to_lowercase())
                })?
                .clone()
        };
        if !is_city(&loc) {
            return None;
        }
        (
            loc["latitude"].as_f64()?,
            loc["longitude"].as_f64()?,
            loc["name"].as_str()?.to_owned(),
        )
    };
    let location=auto.then(||std::thread::spawn(move||{
        json(&format!("https://api.bigdatacloud.net/data/reverse-geocode-client?latitude={x}&longitude={y}&localityLanguage=ru"))
            .and_then(|v| ["city","locality","principalSubdivision"].iter().find_map(|k|v[*k].as_str().filter(|s|!s.is_empty()).map(str::to_owned)))
    }));
    let mut forecast=json(&format!("https://api.open-meteo.com/v1/forecast?latitude={x}&longitude={y}&current=temperature_2m,wind_speed_10m,wind_direction_10m,relative_humidity_2m,apparent_temperature,precipitation,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min,precipitation_sum,weather_code,sunrise,sunset&hourly=temperature_2m,weather_code,precipitation,is_day,wind_speed_10m,wind_direction_10m,relative_humidity_2m,apparent_temperature&forecast_days=8&timezone=auto"))?;
    forecast["current"]["temperature_2m"].as_f64()?;
    let label = if let Some(handle) = location {
        handle
            .join()
            .ok()
            .flatten()
            .unwrap_or_else(|| "Моё местоположение".into())
    } else {
        name
    };
    if let Some(obj) = forecast.as_object_mut() {
        obj.remove("latitude");
        obj.remove("longitude");
    }
    forecast["city"] = label.into();
    Some(forecast)
}
pub fn rates() -> Option<String> {
    Some(
        json("https://api.coinbase.com/v2/exchange-rates?currency=USD")?["data"]["rates"]
            .to_string(),
    )
}
pub fn metrics(prev: &mut Option<(u64, u64)>) -> serde_json::Value {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemTimes(i: *mut u64, k: *mut u64, u: *mut u64) -> i32;
        fn GlobalMemoryStatusEx(m: *mut u64) -> i32;
    }
    let (mut i, mut k, mut u) = (0, 0, 0);
    let mut m = [0u64; 8];
    m[0] = 64;
    unsafe {
        if GetSystemTimes(&mut i, &mut k, &mut u) == 0 || GlobalMemoryStatusEx(m.as_mut_ptr()) == 0
        {
            return serde_json::Value::Null;
        }
    }
    let cpu = prev
        .replace((i, k + u))
        .map(|(a, b)| 100u64.saturating_sub((i - a) * 100 / (k + u - b).max(1)))
        .unwrap_or_default();
    serde_json::json!({"cpu":cpu,"ram":m[0]>>32,"used":(m[1]-m[2]) as f64/1073741824.,"total":m[1] as f64/1073741824.})
}

pub fn history(base: &str, quote: &str, days: usize) -> Vec<(i64, f64)> {
    use std::collections::BTreeMap;
    let from = chrono::Utc::now().date_naive() - chrono::Duration::days(days as i64);
    let series = |symbol: &str| -> BTreeMap<i64, f64> {
        if symbol == "USD" {
            return (0..=days)
                .map(|i| {
                    (
                        from.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp() + 86400 * i as i64,
                        1.,
                    )
                })
                .collect();
        }
        let crypto = matches!(
            symbol,
            "BTC"
                | "ETH"
                | "SOL"
                | "LTC"
                | "DOGE"
                | "USDT"
                | "XRP"
                | "ADA"
                | "AVAX"
                | "BCH"
                | "LINK"
        );
        let url = if crypto {
            format!(
                "https://api.exchange.coinbase.com/products/{symbol}-USD/candles?granularity=86400"
            )
        } else {
            format!("https://api.frankfurter.dev/v2/rates?from={from}&base=USD&quotes={symbol}")
        };
        let response = json(&url).unwrap_or_default();
        response
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| {
                if crypto {
                    Some((row[0].as_i64()?, 1. / row[4].as_f64()?))
                } else {
                    if row["base"] != "USD" || row["quote"] != symbol {
                        return None;
                    }
                    let date = chrono::NaiveDate::parse_from_str(row["date"].as_str()?, "%Y-%m-%d")
                        .ok()?;
                    Some((
                        date.and_hms_opt(0, 0, 0)?.and_utc().timestamp(),
                        row["rate"].as_f64()?,
                    ))
                }
            })
            .collect()
    };
    let (left, right) = std::thread::scope(|scope| {
        let task = scope.spawn(|| series(base));
        let right = series(quote);
        (task.join().unwrap_or_default(), right)
    });
    left.into_iter()
        .filter_map(|(t, x)| {
            let rate = right.get(&t)? / x;
            (rate.is_finite() && rate > 0.).then_some((t, rate))
        })
        .collect()
}
