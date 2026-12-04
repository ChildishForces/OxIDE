//! HTTP/2 (S26, the HTTP Client's `HTTP/2` and `HTTP/2 (Prior
//! Knowledge)`): `h2` on a small tokio runtime of the calling thread's
//! own (calls still block). Over TLS the server is asked for `h2` by ALPN
//! and, if it picks HTTP/1.1, the request goes through the HTTP/1.1 path
//! instead; prior knowledge speaks HTTP/2 at once (`h2c` for `http://`).
//! Certificates are checked as the HTTP/1.1 path checks them (the
//! platform's verifier), and a client certificate is offered when given.
//! Proxies aren't spoken through: a request a proxy would carry goes as
//! HTTP/1.1.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject};

use crate::{Error, Tls};

/// What came back.
pub(crate) struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Whether the server took HTTP/2, or the request must go as HTTP/1.1.
pub(crate) enum Outcome {
    Done(Answer),
    UseHttp1,
}

/// Headers HTTP/2 doesn't carry (RFC 9113 §8.2.2), and `Host`
/// (`:authority` instead).
fn connection_specific(name: &str) -> bool {
    [
        "connection",
        "keep-alive",
        "proxy-connection",
        "transfer-encoding",
        "upgrade",
        "host",
    ]
    .iter()
    .any(|h| name.eq_ignore_ascii_case(h))
}

/// Accepts any server certificate (`verifyHostCertificate: false`).
#[derive(Debug)]
struct NoVerify(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for NoVerify {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// A client certificate's chain and key from PEM.
pub(crate) fn client_identity(
    cert: &[u8],
    key: &[u8],
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), String> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(cert)
        .collect::<Result<_, _>>()
        .map_err(|e| format!("the client certificate can't be read: {e}"))?;
    if chain.is_empty() {
        return Err("the client certificate file holds no certificate".into());
    }
    let key = PrivateKeyDer::from_pem_slice(key)
        .map_err(|e| format!("the client certificate's key can't be read: {e}"))?;
    Ok((chain, key))
}

pub(crate) fn tls_config(tls: &Tls, alpn: Vec<Vec<u8>>) -> Result<rustls::ClientConfig, String> {
    use rustls_platform_verifier::BuilderVerifierExt;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?;
    let builder = if tls.insecure {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(NoVerify(provider)))
    } else {
        builder
            .with_platform_verifier()
            .map_err(|e| e.to_string())?
    };
    let mut config = match &tls.client_cert {
        Some((c, k)) => {
            let (chain, key) = client_identity(c, k)?;
            builder
                .with_client_auth_cert(chain, key)
                .map_err(|e| e.to_string())?
        }
        None => builder.with_no_client_auth(),
    };
    config.alpn_protocols = alpn;
    Ok(config)
}

/// The parts of a URL a connection needs.
fn target(url: &str) -> Option<(bool, String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let https = scheme.eq_ignore_ascii_case("https");
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?;
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (h, after) = v6.split_once(']')?;
        let port = after.strip_prefix(':').and_then(|p| p.parse().ok());
        (h.to_string(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().ok()),
            None => (authority.to_string(), None),
        }
    };
    Some((https, host, port.unwrap_or(if https { 443 } else { 80 })))
}

pub(crate) struct Call<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub headers: &'a [(String, String)],
    pub body: Option<&'a [u8]>,
    pub user_agent: &'a str,
    pub prior_knowledge: bool,
    pub tls: &'a Tls,
    pub connect_timeout: Duration,
    pub deadline: Option<Instant>,
    pub stall: Option<Duration>,
    pub max_bytes: u64,
}

/// One request over HTTP/2 (no redirects followed).
pub(crate) fn send(c: &Call) -> Result<Outcome, Error> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|e| Error::Network {
            url: c.url.to_string(),
            message: e.to_string(),
        })?;
    rt.block_on(send_async(c))
}

fn net(url: &str, m: impl std::fmt::Display) -> Error {
    Error::Network {
        url: url.to_string(),
        message: m.to_string(),
    }
}

async fn send_async(c: &Call<'_>) -> Result<Outcome, Error> {
    let url = c.url;
    let (https, host, port) = target(url).ok_or_else(|| Error::BadUrl {
        url: url.to_string(),
        why: "it has no host".into(),
    })?;
    // Plain HTTP without prior knowledge: HTTP/1.1 (an upgrade to h2c is
    // what curl does; servers that speak h2c take prior knowledge).
    if !https && !c.prior_knowledge {
        return Ok(Outcome::UseHttp1);
    }
    let left = |d: Option<Instant>| d.map(|d| d.saturating_duration_since(Instant::now()));
    let timed = |d: Option<Duration>| d.unwrap_or(Duration::from_secs(24 * 3600));
    let tcp = tokio::time::timeout(
        c.connect_timeout,
        tokio::net::TcpStream::connect((host.as_str(), port)),
    )
    .await
    .map_err(|_| Error::TimedOut {
        url: url.to_string(),
    })?
    .map_err(|e| net(url, format!("couldn't connect: {e}")))?;
    let _ = tcp.set_nodelay(true);
    let request = {
        let mut b = http::Request::builder().method(c.method).uri(url);
        for (k, v) in c.headers {
            if !connection_specific(k) && !k.eq_ignore_ascii_case("user-agent") {
                b = b.header(k.to_ascii_lowercase(), v.as_str());
            }
        }
        b = b.header("user-agent", c.user_agent);
        b.body(()).map_err(|e| Error::BadUrl {
            url: url.to_string(),
            why: e.to_string(),
        })?
    };
    if https {
        let alpn = if c.prior_knowledge {
            vec![b"h2".to_vec()]
        } else {
            vec![b"h2".to_vec(), b"http/1.1".to_vec()]
        };
        let config = tls_config(c.tls, alpn).map_err(|e| net(url, e))?;
        let name = ServerName::try_from(host.clone()).map_err(|e| Error::BadUrl {
            url: url.to_string(),
            why: e.to_string(),
        })?;
        let tls = tokio::time::timeout(
            c.connect_timeout,
            tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, tcp),
        )
        .await
        .map_err(|_| Error::TimedOut {
            url: url.to_string(),
        })?
        .map_err(|e| net(url, format!("TLS: {e}")))?;
        if tls.get_ref().1.alpn_protocol() != Some(b"h2") {
            if c.prior_knowledge {
                return Err(net(url, "the server doesn't speak HTTP/2"));
            }
            return Ok(Outcome::UseHttp1);
        }
        exchange(tls, request, c, left, timed).await
    } else {
        exchange(tcp, request, c, left, timed).await
    }
}

async fn exchange<T>(
    io: T,
    request: http::Request<()>,
    c: &Call<'_>,
    left: impl Fn(Option<Instant>) -> Option<Duration>,
    timed: impl Fn(Option<Duration>) -> Duration,
) -> Result<Outcome, Error>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let url = c.url;
    let (client, connection) = h2::client::handshake(io)
        .await
        .map_err(|e| net(url, format!("HTTP/2: {e}")))?;
    let conn = tokio::spawn(async move {
        let _ = connection.await;
    });
    let work = async {
        let mut client = client
            .ready()
            .await
            .map_err(|e| net(url, format!("HTTP/2: {e}")))?;
        let (response, mut stream) = client
            .send_request(request, c.body.is_none())
            .map_err(|e| net(url, format!("HTTP/2: {e}")))?;
        if let Some(b) = c.body {
            stream
                .send_data(Bytes::copy_from_slice(b), true)
                .map_err(|e| net(url, format!("HTTP/2: {e}")))?;
        }
        let response = response
            .await
            .map_err(|e| net(url, format!("HTTP/2: {e}")))?;
        let (parts, mut body) = response.into_parts();
        let headers = parts
            .headers
            .iter()
            .map(|(k, v)| {
                (
                    crate::header_case(k.as_str()),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();
        let mut out = Vec::new();
        loop {
            let next = tokio::time::timeout(timed(c.stall), body.data())
                .await
                .map_err(|_| Error::TimedOut {
                    url: url.to_string(),
                })?;
            let Some(chunk) = next else { break };
            let chunk = chunk.map_err(|e| net(url, format!("HTTP/2: {e}")))?;
            let _ = body.flow_control().release_capacity(chunk.len());
            out.extend_from_slice(&chunk);
            if out.len() as u64 > c.max_bytes {
                return Err(Error::TooLarge {
                    url: url.to_string(),
                    limit: c.max_bytes,
                });
            }
        }
        Ok(Outcome::Done(Answer {
            status: parts.status.as_u16(),
            headers,
            body: out,
        }))
    };
    let r = tokio::time::timeout(timed(left(c.deadline)), work)
        .await
        .map_err(|_| Error::TimedOut {
            url: url.to_string(),
        })?;
    conn.abort();
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        assert_eq!(target("https://a.org/x"), Some((true, "a.org".into(), 443)));
        assert_eq!(
            target("http://u:p@127.0.0.1:8080/x?y"),
            Some((false, "127.0.0.1".into(), 8080))
        );
        assert_eq!(target("https://[::1]:9/"), Some((true, "::1".into(), 9)));
        assert!(connection_specific("Connection") && connection_specific("host"));
        assert!(!connection_specific("accept"));
    }

    /// An h2c server (prior knowledge) answering with the request's
    /// method, path, a header and its body.
    fn h2c_server() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        l.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let l = tokio::net::TcpListener::from_std(l).unwrap();
                loop {
                    let Ok((s, _)) = l.accept().await else { return };
                    tokio::spawn(async move {
                        let mut conn = ::h2::server::handshake(s).await.unwrap();
                        while let Some(Ok((req, mut respond))) = conn.accept().await {
                            let (parts, mut body) = req.into_parts();
                            let mut got = Vec::new();
                            while let Some(Ok(c)) = body.data().await {
                                let _ = body.flow_control().release_capacity(c.len());
                                got.extend_from_slice(&c);
                            }
                            let text = format!(
                                "{} {} {} {}",
                                parts.method,
                                parts.uri.path(),
                                parts.headers.get("x-a").map_or("", |v| v.to_str().unwrap()),
                                String::from_utf8_lossy(&got)
                            );
                            let resp = http::Response::builder()
                                .status(201)
                                .header("content-type", "text/plain")
                                .body(())
                                .unwrap();
                            let mut send = respond.send_response(resp, false).unwrap();
                            send.send_data(Bytes::from(text), true).unwrap();
                        }
                    });
                }
            });
        });
        format!("http://{addr}")
    }

    #[test]
    fn prior_knowledge_speaks_http2() {
        let base = h2c_server();
        let r = crate::Request::new("POST", format!("{base}/p"))
            .http_version(crate::HttpVersion::Http2PriorKnowledge)
            .proxy(crate::Proxy::Direct)
            .header("X-A", "1")
            .header("Connection", "keep-alive")
            .body(b"hi".to_vec())
            .send()
            .unwrap();
        assert_eq!(r.status, 201);
        assert_eq!(r.version, "HTTP/2.0");
        assert_eq!(String::from_utf8_lossy(&r.body), "POST /p 1 hi");
        assert_eq!(r.content_type.as_deref(), Some("text/plain"));
    }

    /// Plain HTTP without prior knowledge: HTTP/1.1 (a server that only
    /// speaks it still answers).
    #[test]
    fn http2_over_plain_http_is_http1() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 1024];
            let _ = s.read(&mut b);
            let _ =
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        });
        let r = crate::Request::get(format!("http://{addr}/"))
            .http_version(crate::HttpVersion::Http2)
            .proxy(crate::Proxy::Direct)
            .send()
            .unwrap();
        assert_eq!(r.body, b"ok");
        assert_eq!(r.version, "HTTP/1.1");
    }
}
