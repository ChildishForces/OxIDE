//! What request headers are for (S26, IntelliJ's header documentation in
//! request files): a line each, in OxIDE's words, with MDN's page for
//! more. Completion shows it beside each name, and hovering a header's
//! name shows it.

/// Header names and what they say.
pub const HEADERS: &[(&str, &str)] = &[
    (
        "Accept",
        "The media types the client can read in the response, in order of preference (`q=` weights).",
    ),
    (
        "Accept-Charset",
        "The character encodings the client can read (most clients leave it out: UTF-8 is assumed).",
    ),
    (
        "Accept-Encoding",
        "The content encodings (compression) the client can decode: `gzip`, `deflate`, `br`, `zstd`.",
    ),
    (
        "Accept-Language",
        "The natural languages the client prefers, in order (`en-GB, en;q=0.8`).",
    ),
    (
        "Access-Control-Request-Headers",
        "In a CORS preflight: the headers the real request will send.",
    ),
    (
        "Access-Control-Request-Method",
        "In a CORS preflight: the method the real request will use.",
    ),
    (
        "Authorization",
        "Credentials for the server: `Basic`, `Bearer <token>`, `Digest`… (the HTTP Client encodes `Basic user password` and answers Digest challenges).",
    ),
    (
        "Cache-Control",
        "Caching directives for this request and the caches it passes: `no-cache`, `no-store`, `max-age=0`.",
    ),
    (
        "Connection",
        "Whether the connection stays open after this request (`keep-alive`, `close`). Not allowed in HTTP/2.",
    ),
    (
        "Content-Disposition",
        "In a multipart body's part: its form field name and file name (`form-data; name=\"file\"; filename=\"a.png\"`).",
    ),
    (
        "Content-Encoding",
        "The encoding (compression) applied to the body sent: `gzip`, `br`.",
    ),
    (
        "Content-Length",
        "The body's size in bytes. The HTTP Client works it out; set it only to test a server.",
    ),
    (
        "Content-Type",
        "The body's media type and charset (`application/json`, `multipart/form-data; boundary=…`).",
    ),
    (
        "Cookie",
        "Cookies sent to the server: `name=value; other=value`.",
    ),
    ("Date", "When the message was sent (an HTTP date)."),
    (
        "DNT",
        "Do Not Track: the user's tracking preference (`1`). Deprecated.",
    ),
    (
        "ETag",
        "A response header: the version of the resource. Send it back in `If-Match` or `If-None-Match`.",
    ),
    (
        "Expect",
        "Expectations the server must meet: `100-continue` waits for its go-ahead before the body.",
    ),
    (
        "Forwarded",
        "The client's and proxies' addresses, as proxies add them (`for=192.0.2.60;proto=https`).",
    ),
    (
        "From",
        "An email address for the person in charge of the client (crawlers).",
    ),
    (
        "Host",
        "The server's host and port. Taken from the URL unless set.",
    ),
    (
        "If-Match",
        "Act only if the resource's ETag is one of these (avoids lost updates).",
    ),
    (
        "If-Modified-Since",
        "Send the resource only if it changed after this date (else `304 Not Modified`).",
    ),
    (
        "If-None-Match",
        "Send the resource only if its ETag is none of these (else `304 Not Modified`).",
    ),
    (
        "If-Range",
        "With `Range`: send the range only if the resource is unchanged (this ETag or date), else all of it.",
    ),
    (
        "If-Unmodified-Since",
        "Act only if the resource hasn't changed since this date (else `412 Precondition Failed`).",
    ),
    (
        "Keep-Alive",
        "Hints for a kept-alive connection: `timeout=5, max=1000`. Not allowed in HTTP/2.",
    ),
    (
        "Max-Forwards",
        "With TRACE and OPTIONS: how many proxies may still forward the request.",
    ),
    (
        "Origin",
        "The origin (scheme, host, port) the request comes from, for CORS and CSRF checks.",
    ),
    (
        "Pragma",
        "HTTP/1.0's `no-cache`: use `Cache-Control` instead.",
    ),
    (
        "Prefer",
        "Preferences for how the server handles the request: `return=minimal`, `respond-async`, `wait=10`.",
    ),
    (
        "Proxy-Authorization",
        "Credentials for a proxy that asked with `407 Proxy Authentication Required`.",
    ),
    (
        "Range",
        "Only part of the resource: `bytes=0-499`. The server answers `206 Partial Content`.",
    ),
    (
        "Referer",
        "The address of the page the request was made from.",
    ),
    (
        "Sec-WebSocket-Protocol",
        "In a WebSocket request: the subprotocols the client speaks, in order of preference.",
    ),
    (
        "TE",
        "The transfer encodings the client accepts (`trailers`).",
    ),
    (
        "Upgrade",
        "Asks to switch protocols on this connection (`websocket`, `h2c`).",
    ),
    (
        "User-Agent",
        "The client's name and version. The HTTP Client sends OxIDE's unless set.",
    ),
    (
        "Via",
        "The proxies the request went through, as they add themselves.",
    ),
    (
        "Warning",
        "Extra information about the message's status. Deprecated.",
    ),
    (
        "X-Forwarded-For",
        "The client's address as proxies saw it (the de facto form of `Forwarded`).",
    ),
    ("X-Forwarded-Host", "The host the client asked a proxy for."),
    (
        "X-Forwarded-Proto",
        "The protocol (`http`, `https`) the client used to reach a proxy.",
    ),
    (
        "X-Requested-With",
        "`XMLHttpRequest`, as some frameworks expect from scripts' requests.",
    ),
];

/// A header's description, by its name in any case.
pub fn doc(name: &str) -> Option<&'static str> {
    HEADERS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, d)| *d)
}

/// The header's name as written in the list.
pub fn canonical(name: &str) -> Option<&'static str> {
    HEADERS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(n, _)| *n)
}

/// Its documentation as Markdown: the line and MDN's page.
pub fn markdown(name: &str) -> Option<String> {
    let n = canonical(name)?;
    Some(format!(
        "**{n}**\n\n{}\n\n[MDN: {n}](https://developer.mozilla.org/docs/Web/HTTP/Reference/Headers/{n})",
        doc(n)?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documented_headers() {
        assert!(doc("content-type").unwrap().contains("media type"));
        assert!(markdown("ACCEPT").unwrap().contains("Headers/Accept)"));
        assert_eq!(doc("X-Unknown"), None);
        // Sorted, so completion lists them in order.
        let names: Vec<&str> = HEADERS.iter().map(|(n, _)| *n).collect();
        let mut sorted = names.clone();
        sorted.sort_by_key(|n| n.to_ascii_lowercase());
        assert_eq!(names, sorted);
    }
}
