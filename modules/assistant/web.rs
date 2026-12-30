use super::*;
use scraper::{Html, Selector};
use std::{
    io::Write,
    net::{Ipv4Addr, ToSocketAddrs},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};
use url::Url;
fn curl() -> Command {
    let mut cmd = Command::new("curl.exe");
    cmd.creation_flags(0x08000000).args([
        "-q",
        "--globoff",
        "--noproxy",
        "*",
        "-fsS",
        "--max-filesize",
        "2097152",
        "--max-time",
        "15",
        "--connect-timeout",
        "5",
    ]);
    cmd
}
fn public(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_documentation()
        || ip.is_link_local()
        || a == 0
        || a >= 224
        || (a == 100 && (64..128).contains(&b))
        || (a == 198 && (18..20).contains(&b))
        || (a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99))))
}
fn validate(url: &Url) -> Result<&str> {
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Нужна публичная страница HTTPS".into());
    }
    url.host_str()
        .filter(|h| {
            h.contains('.')
                && h.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        })
        .ok_or("Недопустимый адрес сайта".into())
}
fn fetch(url: Url) -> Result<(Url, Html)> {
    fetch_with_timeout(url, "15")
}
fn fetch_with_timeout(mut url: Url, timeout: &str) -> Result<(Url, Html)> {
    for _ in 0..4 {
        let host = validate(&url)?;
        let ip = (host, 443)
            .to_socket_addrs()
            .map_err(err)?
            .find_map(|s| match s.ip() {
                std::net::IpAddr::V4(ip) if public(ip) => Some(ip),
                _ => None,
            })
            .ok_or("Нет публичного IPv4-адреса")?;
        // Pin the checked destination, including on each redirect.
        let response = curl()
            .args([
                "--max-time",
                timeout,
                "--proto",
                "=https",
                "--resolve",
                &format!("{host}:443:{ip}"),
                "-A",
                "Mozilla/5.0 (compatible; AIMate/1.0)",
                "--write-out",
                "\n%{http_code}\n%{redirect_url}",
                "--url",
                url.as_str(),
            ])
            .output()
            .map_err(err)?;
        if !response.status.success() {
            return Err(match response.status.code() {
                Some(28) => "истекло время ожидания",
                Some(6) => "ошибка DNS",
                Some(22) => "ошибка HTTP",
                _ => "не удалось загрузить страницу",
            }
            .into());
        }
        let raw = String::from_utf8_lossy(&response.stdout);
        let (body, next) = raw.rsplit_once('\n').ok_or("Пустой ответ")?;
        let (html, status) = body.rsplit_once('\n').ok_or("Нет HTTP-статуса")?;
        if status.starts_with('3') && !next.is_empty() {
            url = Url::parse(next).map_err(err)?;
            continue;
        }
        if !status.starts_with('2') || html.contains('\0') {
            return Err("Страница недоступна".into());
        }
        return Ok((url, Html::parse_document(html)));
    }
    Err("Слишком много перенаправлений".into())
}
fn clean(text: &str, n: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(n)
        .collect()
}
pub fn read(arg: &str, sources: &mut Vec<(String, String)>) -> Result<String> {
    let (url, doc) = fetch(Url::parse(arg).map_err(err)?)?;
    let selector = Selector::parse("h1,h2,h3,p,li,pre,tr").unwrap();
    let mut text = String::new();
    for el in doc.select(&selector) {
        let line = clean(&el.text().collect::<Vec<_>>().join(" "), 2000);
        if !line.is_empty() {
            text.push_str(&line);
            text.push('\n');
        }
        if text.len() > 32000 {
            break;
        }
    }
    if text.is_empty() {
        return Err("Нет читаемого текста. Возможно, нужен JavaScript".into());
    }
    let title = doc
        .select(&Selector::parse("title").unwrap())
        .next()
        .map(|t| clean(&t.text().collect::<String>(), 120))
        .unwrap_or_else(|| url.to_string());
    let result = format!("{url}\n{title}\n{text}");
    sources.push((title, url.to_string()));
    Ok(result)
}
#[cfg(feature = "windows")]
pub fn open_page(g: &General, arg: &str) -> Result<String> {
    let url = Url::parse(arg).map_err(err)?;
    let host = validate(&url)?;
    if !(host, 443)
        .to_socket_addrs()
        .map_err(err)?
        .any(|addr| matches!(addr.ip(),std::net::IpAddr::V4(v) if public(v)))
    {
        return Err("Нужен публичный адрес сайта".into());
    }
    mate_windows::general::open(g, url.as_str())?;
    Ok("Ссылка передана браузеру. Содержимое страницы не проверялось.".into())
}

const PROVIDERS: [(&str, &str); 3] = [
    ("DuckDuckGo Lite", "https://lite.duckduckgo.com/lite/"),
    ("Brave", "https://search.brave.com/search"),
    ("DuckDuckGo", "https://html.duckduckgo.com/html/"),
];

pub fn search(arg: &str, preferred: &str, sources: &mut Vec<(String, String)>) -> Result<String> {
    let mut providers = PROVIDERS;
    providers.sort_by_key(|(name, _)| *name != preferred);
    let mut failures = vec![];
    for (name, base) in providers {
        let mut url = Url::parse(base).unwrap();
        url.query_pairs_mut().append_pair("q", arg);
        match fetch_with_timeout(url, "7").and_then(|(base, doc)| results(&base, &doc, sources)) {
            Ok(hits) => return Ok(format!("{name}\n{hits}")),
            Err(error) => failures.push(format!("{name} — {error}")),
        }
    }
    Err(failures.join("\n"))
}
fn results(base: &Url, doc: &Html, sources: &mut Vec<(String, String)>) -> Result<String> {
    let mut hits = vec![];
    let mut add = |title: &str, href: &str, desc: &str| {
        let Ok(url) = base.join(href) else { return };
        let dest = if url
            .host_str()
            .is_some_and(|h| h == "duckduckgo.com" || h.ends_with(".duckduckgo.com"))
        {
            let Some(dest) = url
                .query_pairs()
                .find(|(k, _)| k == "uddg")
                .and_then(|(_, v)| Url::parse(&v).ok())
            else {
                return;
            };
            dest
        } else {
            url
        };
        if hits.len() >= 6
            || (dest.host_str() == base.host_str() && !dest.path().starts_with("/go/"))
            || validate(&dest).is_err()
            || sources.iter().any(|(_, v)| v == dest.as_str())
        {
            return;
        }
        let title = clean(title, 160);
        if title.is_empty() {
            return;
        }
        hits.push(json!({"title":title,"url":dest.as_str(),"text":clean(desc,450)}));
        sources.push((title, dest.to_string()));
    };
    let select = |s| Selector::parse(s).unwrap();
    let text = |e: scraper::ElementRef<'_>| e.text().collect::<Vec<_>>().join(" ");
    let mut pending: Option<(String, &str)> = None;
    for el in doc.select(&select(
        "a.result-link,.result-snippet,.result,div[data-type=web]",
    )) {
        if el.value().name() == "a" {
            if let Some((title, url)) = pending.take() {
                add(&title, url, "")
            }
            pending = Some((text(el), el.attr("href").unwrap_or("")));
        } else if el.attr("data-type") == Some("web") {
            let Some(link) = el.select(&select("a.l1,a[href^='https://']")).next() else {
                continue;
            };
            let Some(title) = link.select(&select(".title")).next() else {
                continue;
            };
            let href = link.attr("href").unwrap_or("");
            let url = if href.starts_with("/go/") {
                let Some(cite) = link.select(&select("cite")).next() else {
                    continue;
                };
                let shown = cite.text().collect::<String>();
                // Breadcrumbs omit URL segments. Keep the actual result link.
                if shown.trim().contains(['›', '…', ' ']) {
                    base.join(href).unwrap().to_string()
                } else {
                    shown.trim().to_owned()
                }
            } else {
                href.into()
            };
            if !url.contains('…') && url.starts_with("https://") {
                add(
                    &text(title),
                    &url,
                    &el.select(&select(".generic-snippet .content"))
                        .next()
                        .map(text)
                        .unwrap_or_default(),
                )
            }
        } else if let Some(a) = el.select(&select("a.result__a")).next() {
            add(
                &text(a),
                a.attr("href").unwrap_or(""),
                &el.select(&select(".result__snippet"))
                    .next()
                    .map(text)
                    .unwrap_or_default(),
            )
        } else if let Some((title, url)) = pending.take() {
            add(&title, url, &text(el))
        }
    }
    if let Some((title, url)) = pending {
        add(&title, url, "")
    }
    if hits.is_empty() {
        return Err("нет результатов или сервис ограничил запрос".into());
    }
    Ok(json!(hits).to_string())
}

#[test]
fn alternate_search_layouts() {
    for h in [
        r#"<a class="result-link" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2Fa">Rust</a><p class="result-snippet">Demo</p>"#,
        r#"<div data-type="web"><a class="l1" href="/go/abc"><cite>https://example.org/a</cite><div class="title">Rust</div></a><div class="generic-snippet"><div class="content">Demo</div></div></div>"#,
    ] {
        let mut sources = vec![];
        let r = results(
            &Url::parse("https://search.brave.com/").unwrap(),
            &Html::parse_document(h),
            &mut sources,
        )
        .unwrap();
        assert!(r.contains("Demo"));
        assert_eq!(sources[0].1, "https://example.org/a");
    }
}
#[test]
#[ignore = "uses live search providers"]
fn real_search() {
    for (name, base) in PROVIDERS.iter().take(2) {
        let mut url = Url::parse(base).unwrap();
        url.query_pairs_mut()
            .append_pair("q", "Rust programming language");
        let (base, doc) = fetch(url).unwrap();
        let mut sources = vec![];
        results(&base, &doc, &mut sources).unwrap();
        println!("{name}: {sources:?}");
        assert!(sources.iter().any(|(_, url)| url.contains("rust-lang.org")));
    }
}

// Streamable HTTP. A fresh, short-lived session per approved request.
pub fn mcp(endpoint: &str, arg: &str) -> Result<String> {
    let url = Url::parse(endpoint.trim()).map_err(err)?;
    if url.scheme() != "http"
        || url.host_str() != Some("127.0.0.1")
        || url.port().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
    {
        return Err("Для MCP укажите http://127.0.0.1:порт/mcp".into());
    }
    let (method, params) = if arg == "list" {
        ("tools/list", json!({}))
    } else {
        let obj: Value = serde_json::from_str(arg).map_err(err)?;
        if !obj["name"].is_string() || !obj["arguments"].is_object() {
            return Err("Нужны name и arguments".into());
        }
        (
            "tools/call",
            json!({"name":obj["name"],"arguments":obj["arguments"]}),
        )
    };
    let mut session = String::new();
    let mut post = |data: Value| -> Result<Value> {
        let mut cmd = curl();
        cmd.args([
            "-i",
            "-H",
            "Content-Type: application/json",
            "-H",
            "Accept: application/json, text/event-stream",
            "-H",
            "MCP-Protocol-Version: 2025-06-18",
            "--data-binary",
            "@-",
            "--url",
            url.as_str(),
        ]);
        if !session.is_empty() {
            cmd.arg("-H").arg(format!("Mcp-Session-Id: {session}"));
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(err)?;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(data.to_string().as_bytes())
            .map_err(err)?;
        let out = child.wait_with_output().map_err(err)?;
        if !out.status.success() {
            return Err("Сервер MCP недоступен".into());
        }
        let raw = String::from_utf8_lossy(&out.stdout);
        let (headers, body) = raw.split_once("\r\n\r\n").ok_or("Нет ответа MCP")?;
        for line in headers.lines() {
            if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("Mcp-Session-Id")
                    && v.trim().bytes().all(|b| b.is_ascii_graphic())
                {
                    session = v.trim().into()
                }
            }
        }
        if data.get("id").is_none() {
            return Ok(Value::Null);
        }
        let response: Value = serde_json::from_str(body)
            .ok()
            .or_else(|| {
                body.lines()
                    .filter_map(|s| serde_json::from_str::<Value>(s.strip_prefix("data:")?).ok())
                    .find(|v| v["id"] == data["id"])
            })
            .ok_or("Неверный ответ MCP")?;
        if response["id"] != data["id"]
            || response["result"].is_null()
            || response["result"]["isError"] == true
        {
            return Err("MCP отклонил запрос".into());
        }
        Ok(response["result"].clone())
    };
    let init = post(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"ai-mate","version":env!("CARGO_PKG_VERSION")}}}),
    )?;
    if init["protocolVersion"] != "2025-06-18" {
        return Err("Требуется MCP 2025-06-18".into());
    }
    post(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
    let result = post(json!({"jsonrpc":"2.0","id":2,"method":method,"params":params}));
    if !session.is_empty() {
        let _ = curl()
            .args([
                "-X",
                "DELETE",
                "-H",
                &format!("Mcp-Session-Id: {session}"),
                "-H",
                "MCP-Protocol-Version: 2025-06-18",
                "--url",
                url.as_str(),
            ])
            .output();
    }
    result.map(|v| v.to_string())
}

#[test]
fn public_addresses_and_search_links() {
    for ip in [
        "127.0.0.1",
        "169.254.169.254",
        "10.0.0.1",
        "100.64.0.2",
        "192.168.1.1",
        "0.0.0.0",
    ] {
        assert!(!public(ip.parse().unwrap()));
    }
    assert!(public("1.1.1.1".parse().unwrap()));
    for url in [
        "file:///C:/test",
        "https://user:pass@example.org",
        "http://example.org",
        "https://example.org:8080/",
    ] {
        assert!(validate(&Url::parse(url).unwrap()).is_err())
    }
    let html = Html::parse_document(
        r#"<div class="result"><a class="result__a" href="/l/?uddg=https%3A%2F%2Fexample.org%2Fa">Example</a><p class="result__snippet">Text</p></div>"#,
    );
    let mut sources = vec![];
    let result = results(
        &Url::parse("https://html.duckduckgo.com").unwrap(),
        &html,
        &mut sources,
    )
    .unwrap();
    assert!(result.contains("Text"));
    assert_eq!(sources[0].1, "https://example.org/a");
}

#[test]
fn local_mcp_session() {
    use std::{
        io::{BufRead, BufReader, Read},
        net::TcpListener,
    };
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/mcp", server.local_addr().unwrap());
    let fixture = std::thread::spawn(move || {
        for expected in [
            "initialize",
            "notifications/initialized",
            "tools/call",
            "DELETE",
        ] {
            let (mut socket, _) = server.accept().unwrap();
            let mut reader = BufReader::new(&socket);
            let mut head = String::new();
            while !head.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut head).unwrap(), 0)
            }
            if expected != "initialize" {
                assert!(head.contains("Mcp-Session-Id: abc"))
            }
            if expected == "DELETE" {
                assert!(head.starts_with("DELETE "));
                write!(
                    socket,
                    "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
                continue;
            }
            let len = head
                .lines()
                .find_map(|s| s.strip_prefix("Content-Length: "))
                .unwrap();
            let mut bytes = vec![0; len.parse().unwrap()];
            reader.read_exact(&mut bytes).unwrap();
            let req: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(req["method"], expected);
            if expected == "notifications/initialized" {
                write!(socket, "HTTP/1.1 202 Accepted\r\nConnection: close\r\n\r\n").unwrap();
                continue;
            }
            let result = if expected == "initialize" {
                json!({"protocolVersion":"2025-06-18"})
            } else {
                assert_eq!(req["params"]["name"], "test");
                json!({"content":[{"type":"text","text":"passed"}]})
            };
            let body = json!({"id":req["id"],"result":result,"jsonrpc":"2.0"});
            write!(socket,"HTTP/1.1 200 OK\r\nMcp-Session-Id: abc\r\nConnection: close\r\nContent-Type: application/json\r\n\r\n{body}").unwrap();
        }
    });
    let args = json!({"name":"test","arguments":{}});
    assert!(mcp(&endpoint, &args.to_string())
        .unwrap()
        .contains("passed"));
    fixture.join().unwrap();
}
