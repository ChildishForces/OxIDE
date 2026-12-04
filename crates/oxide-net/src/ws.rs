//! WebSocket connections (S26, the HTTP Client's `WEBSOCKET` requests and
//! GraphQL subscriptions): `tungstenite` over a TCP stream, TLS for
//! `wss://` from rustls with the platform's verifier (as every request),
//! a client certificate when given. Blocking, for a worker thread; reads
//! wait at most a given time so a caller can stop. Proxies aren't spoken
//! through.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::ServerName;
use tungstenite::protocol::Message as Frame;

use crate::{Error, Tls};

enum Stream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Stream {
    fn tcp(&self) -> &TcpStream {
        match self {
            Stream::Plain(s) => s,
            Stream::Tls(s) => &s.sock,
        }
    }
}

impl Read for Stream {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.read(b),
            Stream::Tls(s) => s.read(b),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(b),
            Stream::Tls(s) => s.write(b),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            Stream::Tls(s) => s.flush(),
        }
    }
}

/// A message received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Text(String),
    Binary(Vec<u8>),
    /// The server closed the connection (its code and reason, if any).
    Closed(Option<(u16, String)>),
}

/// An open connection.
pub struct WebSocket {
    inner: tungstenite::WebSocket<Stream>,
    url: String,
    /// The handshake's answer: status and headers.
    pub status: u16,
    pub headers: Vec<(String, String)>,
}

/// How to open one.
#[derive(Clone, Debug, Default)]
pub struct Connect {
    pub headers: Vec<(String, String)>,
    /// `Sec-WebSocket-Protocol`s offered (GraphQL's `graphql-transport-ws`).
    pub protocols: Vec<String>,
    pub connect_timeout: Option<Duration>,
    pub client_cert: Option<(Vec<u8>, Vec<u8>)>,
    pub insecure: bool,
}

fn net(url: &str, m: impl std::fmt::Display) -> Error {
    Error::Network {
        url: url.to_string(),
        message: m.to_string(),
    }
}

/// Open a WebSocket to a `ws://` or `wss://` URL (`http`/`https` taken as
/// them).
pub fn connect(url: &str, c: &Connect) -> Result<WebSocket, Error> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://").ok_or_else(|| Error::BadUrl {
        url: url.to_string(),
        why: "it has no scheme (ws://…)".into(),
    })?;
    let secure = match scheme.to_ascii_lowercase().as_str() {
        "wss" | "https" => true,
        "ws" | "http" => false,
        other => {
            return Err(Error::Refused {
                url: url.to_string(),
                why: format!("{other}:// isn't a WebSocket's"),
            });
        }
    };
    let ws_url = format!("{}://{rest}", if secure { "wss" } else { "ws" });
    let (https, host, port) = {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let authority = authority.rsplit('@').next().unwrap_or("");
        let (h, p) = if let Some(v6) = authority.strip_prefix('[') {
            let (h, after) = v6.split_once(']').unwrap_or((v6, ""));
            (
                h.to_string(),
                after.strip_prefix(':').and_then(|p| p.parse().ok()),
            )
        } else {
            match authority.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), p.parse().ok()),
                None => (authority.to_string(), None),
            }
        };
        (secure, h, p.unwrap_or(if secure { 443 } else { 80 }))
    };
    let timeout = c.connect_timeout.unwrap_or(Duration::from_secs(30));
    let addr = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| net(url, format!("couldn't resolve {host}: {e}")))?
        .next()
        .ok_or_else(|| net(url, format!("couldn't resolve {host}")))?;
    let tcp = TcpStream::connect_timeout(&addr, timeout)
        .map_err(|e| net(url, format!("couldn't connect: {e}")))?;
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(timeout));
    let stream = if https {
        let tls = Tls {
            client_cert: c.client_cert.clone(),
            insecure: c.insecure,
        };
        let config =
            crate::h2::tls_config(&tls, vec![b"http/1.1".to_vec()]).map_err(|e| net(url, e))?;
        let name = ServerName::try_from(host.clone()).map_err(|e| Error::BadUrl {
            url: url.to_string(),
            why: e.to_string(),
        })?;
        let conn = rustls::ClientConnection::new(Arc::new(config), name)
            .map_err(|e| net(url, format!("TLS: {e}")))?;
        Stream::Tls(Box::new(rustls::StreamOwned::new(conn, tcp)))
    } else {
        Stream::Plain(tcp)
    };
    let mut req = tungstenite::client::IntoClientRequest::into_client_request(ws_url.as_str())
        .map_err(|e| Error::BadUrl {
            url: url.to_string(),
            why: e.to_string(),
        })?;
    {
        let h = req.headers_mut();
        let has_ua = c
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("user-agent"));
        for (k, v) in &c.headers {
            if let (Ok(k), Ok(v)) = (
                tungstenite::http::HeaderName::from_bytes(k.as_bytes()),
                tungstenite::http::HeaderValue::from_str(v),
            ) {
                h.append(k, v);
            }
        }
        if !has_ua && let Ok(v) = tungstenite::http::HeaderValue::from_str(crate::user_agent()) {
            h.insert("user-agent", v);
        }
        if !c.protocols.is_empty()
            && let Ok(v) = tungstenite::http::HeaderValue::from_str(&c.protocols.join(", "))
        {
            h.insert("sec-websocket-protocol", v);
        }
    }
    let (inner, resp) = tungstenite::client::client(req, stream).map_err(|e| match e {
        tungstenite::HandshakeError::Failure(tungstenite::Error::Http(r)) => net(
            url,
            format!(
                "the server answered {} {} instead of switching to WebSocket",
                r.status().as_u16(),
                r.status().canonical_reason().unwrap_or("")
            ),
        ),
        other => net(url, other),
    })?;
    let headers = resp
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                crate::header_case(k.as_str()),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();
    Ok(WebSocket {
        status: resp.status().as_u16(),
        headers,
        inner,
        url: url.to_string(),
    })
}

impl WebSocket {
    pub fn send_text(&mut self, text: &str) -> Result<(), Error> {
        self.inner
            .send(Frame::text(text))
            .map_err(|e| net(&self.url, e))
    }

    pub fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), Error> {
        self.inner
            .send(Frame::binary(bytes))
            .map_err(|e| net(&self.url, e))
    }

    /// The next message, waiting at most `wait` (`None`: nothing came).
    pub fn read(&mut self, wait: Duration) -> Result<Option<Message>, Error> {
        let _ = self
            .inner
            .get_ref()
            .tcp()
            .set_read_timeout(Some(wait.max(Duration::from_millis(1))));
        loop {
            match self.inner.read() {
                Ok(Frame::Text(t)) => return Ok(Some(Message::Text(t.to_string()))),
                Ok(Frame::Binary(b)) => return Ok(Some(Message::Binary(b.to_vec()))),
                Ok(Frame::Close(f)) => {
                    return Ok(Some(Message::Closed(
                        f.map(|f| (u16::from(f.code), f.reason.to_string())),
                    )));
                }
                Ok(_) => continue,
                Err(tungstenite::Error::Io(e))
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None);
                }
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    return Ok(Some(Message::Closed(None)));
                }
                Err(e) => return Err(net(&self.url, e)),
            }
        }
    }

    /// Close it (politely; errors don't matter any more).
    pub fn close(&mut self) {
        let _ = self.inner.close(None);
        let _ = self.inner.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An echo server: each text back as `echo: …`, closing after "bye".
    // tungstenite's handshake callback returns its own large error type.
    #[allow(clippy::result_large_err)]
    fn echo() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut ws = tungstenite::accept_hdr(
                s,
                |req: &tungstenite::handshake::server::Request,
                 mut resp: tungstenite::handshake::server::Response| {
                    if let Some(p) = req.headers().get("sec-websocket-protocol") {
                        resp.headers_mut()
                            .insert("sec-websocket-protocol", p.clone());
                    }
                    Ok(resp)
                },
            )
            .unwrap();
            ws.send(Frame::text("hello")).unwrap();
            while let Ok(m) = ws.read() {
                if let Frame::Text(t) = m {
                    if t.as_str() == "bye" {
                        let _ = ws.close(None);
                        let _ = ws.flush();
                        break;
                    }
                    ws.send(Frame::text(format!("echo: {t}"))).unwrap();
                }
            }
        });
        format!("ws://{addr}/socket")
    }

    #[test]
    fn talks_and_closes() {
        let url = echo();
        let mut ws = connect(
            &url,
            &Connect {
                protocols: vec!["graphql-transport-ws".into()],
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(ws.status, 101);
        assert!(
            ws.headers
                .iter()
                .any(|(k, v)| k == "Sec-Websocket-Protocol" && v == "graphql-transport-ws"),
            "{:?}",
            ws.headers
        );
        let w = Duration::from_secs(5);
        assert_eq!(ws.read(w).unwrap(), Some(Message::Text("hello".into())));
        ws.send_text("one").unwrap();
        assert_eq!(ws.read(w).unwrap(), Some(Message::Text("echo: one".into())));
        assert_eq!(ws.read(Duration::from_millis(50)).unwrap(), None);
        ws.send_text("bye").unwrap();
        assert!(matches!(ws.read(w).unwrap(), Some(Message::Closed(_))));
    }

    #[test]
    fn refused_schemes() {
        assert!(matches!(
            connect("ftp://x/", &Connect::default()),
            Err(Error::Refused { .. })
        ));
    }
}
