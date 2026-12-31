use base64::{engine::general_purpose::STANDARD, Engine};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    sync::Arc,
    time::{Duration, Instant},
};
use tungstenite::{client::IntoClientRequest, Message, WebSocket};

const CERT: &[u8] = include_bytes!("alma.der");
const ADDRESS: &str = "193.164.17.36:443";
const OFFLINE: &str = "Нет связи с Alma AI. Проверьте подключение к серверу.";

type Tls = StreamOwned<ClientConnection, TcpStream>;
pub struct Connection(WebSocket<Tls>);

#[cfg(windows)]
mod route;

fn source_ip(address: SocketAddr) -> Result<Option<std::net::Ipv4Addr>, String> {
    if let Ok(bind) = std::env::var("AI_MATE_ALMA_BIND") {
        return bind
            .parse()
            .map(Some)
            .map_err(|_| "Укажите IPv4 в AI_MATE_ALMA_BIND.".into());
    }
    #[cfg(windows)]
    if let SocketAddr::V4(v4) = address {
        return Ok(route::fallback_for_happ(*v4.ip()));
    }
    Ok(None)
}

fn connect(password: &str) -> Result<(Tls, String), String> {
    if password.is_empty() {
        return Err("Введите пароль Alma AI в настройках ИИ.".into());
    }
    if password.len() > 256 {
        return Err("Пароль Alma AI слишком длинный.".into());
    }
    let address: SocketAddr = ADDRESS.parse().unwrap();
    let timeout = Duration::from_secs(12);
    let mut roots = RootCertStore::empty();
    roots
        .add(CERT.into())
        .map_err(|_| "Ошибка сертификата Alma AI")?;
    let mut config =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| "Ошибка настройки TLS")?
            .with_root_certificates(roots)
            .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let config = Arc::new(config);
    let bind = source_ip(address)?;
    let automatic = bind.is_some() && std::env::var_os("AI_MATE_ALMA_BIND").is_none();
    let handshake = |mut tcp: TcpStream, limit: Duration| -> std::io::Result<Tls> {
        tcp.set_read_timeout(Some(limit))?;
        tcp.set_write_timeout(Some(limit))?;
        let mut tls = ClientConnection::new(config.clone(), address.ip().into())
            .map_err(std::io::Error::other)?;
        tls.complete_io(&mut tcp)?;
        tcp.set_read_timeout(Some(timeout))?;
        tcp.set_write_timeout(Some(timeout))?;
        Ok(StreamOwned::new(tls, tcp))
    };
    let direct = |ip: std::net::Ipv4Addr| -> Result<Tls, String> {
        use socket2::{Domain, Socket, Type};
        let socket = Socket::new(Domain::IPV4, Type::STREAM, None).map_err(|_| OFFLINE)?;
        socket
            .bind(&SocketAddr::from((ip, 0)).into())
            .map_err(|_| "Сетевой адрес для Alma AI недоступен. Повторите подключение.")?;
        socket
            .connect_timeout(&address.into(), timeout)
            .map_err(|_| OFFLINE)?;
        handshake(socket.into(), timeout)
            .map_err(|_| "Не удалось проверить TLS-соединение с Alma AI.".into())
    };
    let limit = if automatic {
        Duration::from_secs(3)
    } else {
        timeout
    };
    let stream = match bind {
        Some(ip) if !automatic => direct(ip)?,
        _ => {
            match TcpStream::connect_timeout(&address, limit).and_then(|tcp| handshake(tcp, limit))
            {
                Ok(stream) => stream,
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                    return Err("Ошибка проверки сертификата Alma AI.".into())
                }
                Err(_) => direct(bind.ok_or(OFFLINE)?)?,
            }
        }
    };
    if stream
        .conn
        .peer_certificates()
        .and_then(|v| v.first())
        .map(|v| v.as_ref())
        != Some(CERT)
    {
        return Err("Сертификат Alma AI изменился. Пароль не отправлен.".into());
    }

    Ok((
        stream,
        format!("Basic {}", STANDARD.encode(format!("alma:{password}"))),
    ))
}

fn status(code: u16) -> String {
    match code {
        401 => "Неверный пароль Alma AI.".into(),
        429 => "Слишком много подключений к Alma AI. Повторите через минуту.".into(),
        _ => format!("Сервер Alma AI вернул HTTP {code}."),
    }
}

pub fn models(password: &str) -> Result<Value, String> {
    let (mut stream, auth) = connect(password)?;
    stream
        .sock
        .set_read_timeout(Some(Duration::from_secs(22)))
        .map_err(|_| OFFLINE)?;
    write!(stream,"GET /v1/models HTTP/1.1\r\nHost: {ADDRESS}\r\nAuthorization: {auth}\r\nConnection: close\r\n\r\n").and_then(|_|stream.flush()).map_err(|_|OFFLINE)?;
    let mut bytes = Vec::new();
    stream
        .take(256 * 1024)
        .read_to_end(&mut bytes)
        .map_err(|_| OFFLINE)?;
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut response = httparse::Response::new(&mut headers);
    let httparse::Status::Complete(n) = response.parse(&bytes).map_err(|_| OFFLINE)? else {
        return Err(OFFLINE.into());
    };
    let code = response.code.ok_or(OFFLINE)?;
    if code != 200 {
        return Err(status(code));
    }
    serde_json::from_slice(&bytes[n..]).map_err(|_| "Некорректный каталог Alma AI.".into())
}

impl Connection {
    pub fn open(password: &str, action: &str) -> Result<Self, String> {
        let (stream, auth) = connect(password)?;
        let mut request = format!("wss://{ADDRESS}/v1/{action}")
            .into_client_request()
            .map_err(|_| OFFLINE)?;
        request
            .headers_mut()
            .insert("Authorization", auth.parse().map_err(|_| OFFLINE)?);
        let config = tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(Some(32 * 1024 * 1024))
            .max_frame_size(Some(32 * 1024 * 1024));
        tungstenite::client::client_with_config(request, stream, Some(config))
            .map(|(ws, _)| Self(ws))
            .map_err(|error| match error {
                tungstenite::HandshakeError::Failure(tungstenite::Error::Http(res)) => {
                    status(res.status().as_u16())
                }
                _ => "Не удалось открыть WebSocket Alma AI.".into(),
            })
    }

    pub fn write(&mut self, value: &Value) -> Result<(), String> {
        self.0
            .send(Message::text(value.to_string()))
            .map_err(|_| OFFLINE.into())
    }

    pub fn next(&mut self, end: Instant) -> Result<Value, String> {
        loop {
            let timeout = end
                .checked_duration_since(Instant::now())
                .ok_or("Время ожидания Alma AI истекло.")?;
            self.0
                .get_mut()
                .sock
                .set_read_timeout(Some(timeout))
                .map_err(|_| OFFLINE)?;
            match self.0.read() {
                Ok(Message::Text(line)) => {
                    return serde_json::from_str(&line)
                        .map_err(|_| "Некорректный ответ Alma AI.".into())
                }
                Ok(Message::Ping(_) | Message::Pong(_)) => continue,
                _ => {
                    return Err(
                        "Сеанс Alma AI закрыт. Повторите запрос или обновите пароль.".into(),
                    )
                }
            }
        }
    }
}
