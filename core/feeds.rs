pub fn json(url: &str) -> Option<serde_json::Value> {
    use std::os::windows::process::CommandExt;
    let res = std::process::Command::new("curl.exe")
        .creation_flags(0x08000000)
        .args([
            "-q",
            "-fsS",
            "--max-time",
            if url.contains("api.bigdatacloud.net/") {"2"} else {"7"},
            "--max-filesize",
            "524288",
            url,
        ])
        .output()
        .ok()?;
    serde_json::from_slice(&res.stdout).ok()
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
pub fn weather(city: &str) -> Option<serde_json::Value> {
    let (x, y) = if city.is_empty() {
        system_location()?
    } else {
        let q = city
            .bytes()
            .map(|b| format!("%{b:02X}"))
            .collect::<String>();
        let j = json(&format!(
            "https://geocoding-api.open-meteo.com/v1/search?name={q}&count=1&language=ru"
        ))?;
        let loc = &j["results"][0];
        (loc["latitude"].as_f64()?, loc["longitude"].as_f64()?)
    };
    let location=city.is_empty().then(||std::thread::spawn(move||{
        json(&format!("https://api.bigdatacloud.net/data/reverse-geocode-client?latitude={x}&longitude={y}&localityLanguage=ru"))
            .and_then(|v| ["city","locality","principalSubdivision"].iter().find_map(|k|v[*k].as_str().filter(|s|!s.is_empty()).map(str::to_owned)))
    }));
    let mut forecast=json(&format!("https://api.open-meteo.com/v1/forecast?latitude={x}&longitude={y}&current=temperature_2m,wind_speed_10m,wind_direction_10m,relative_humidity_2m,apparent_temperature,precipitation,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min,precipitation_sum,weather_code,sunrise,sunset&hourly=temperature_2m,weather_code,precipitation,is_day,wind_speed_10m,wind_direction_10m,relative_humidity_2m,apparent_temperature&forecast_days=8&timezone=auto"))?;
    forecast["current"]["temperature_2m"].as_f64()?;
    let label = if let Some(handle)=location {
        handle.join().ok().flatten().unwrap_or_else(||"Моё местоположение".into())
    } else {
        city.to_owned()
    };
    if let Some(obj)=forecast.as_object_mut(){obj.remove("latitude");obj.remove("longitude");}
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
