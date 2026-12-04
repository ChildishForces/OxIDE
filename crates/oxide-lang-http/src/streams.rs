//! WebSocket and GraphQL requests (S26, IntelliJ's HTTP Client):
//!
//! - `WEBSOCKET ws://…`: the connection opened with the request's
//!   headers, then its body's messages sent, separated by `===` lines;
//!   after `=== wait-for-server` the next waits for a message from the
//!   server. Messages both ways show in the Run window until the server
//!   closes the connection or Stop.
//! - `GRAPHQL http://…`: the body's query (and a JSON object of its
//!   variables after a blank line) posted as GraphQL's JSON; to a `ws://`
//!   address it's a subscription over `graphql-transport-ws` (or the
//!   older `graphql-ws`), each result shown as it comes.

use std::time::Duration;

use serde_json::{Value, json};

use oxide_workbench::console::TaskOut;

use crate::client::exec::Prepared;

/// A WebSocket body's messages: (text, wait for the server first).
pub fn messages(body: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut cur: Option<(String, bool)> = None;
    for line in body.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("===") {
            if let Some((m, w)) = cur.take()
                && !m.trim().is_empty()
            {
                out.push((m.trim_end().to_string(), w));
            }
            cur = Some((String::new(), rest.trim() == "wait-for-server"));
            continue;
        }
        let c = cur.get_or_insert_with(|| (String::new(), false));
        if !c.0.is_empty() {
            c.0.push('\n');
        }
        c.0.push_str(line);
    }
    if let Some((m, w)) = cur
        && !m.trim().is_empty()
    {
        out.push((m.trim_end().to_string(), w));
    }
    out
}

/// A GraphQL body: its query and variables.
pub fn graphql_body(body: &str) -> (String, Option<Value>) {
    // The variables: a JSON object after the last blank line.
    if let Some(i) = body.trim_end().rfind("\n\n") {
        let tail = body[i..].trim();
        if tail.starts_with('{')
            && let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(tail)
        {
            return (body[..i].trim().to_string(), Some(v));
        }
    }
    (body.trim().to_string(), None)
}

/// GraphQL over HTTP: a POST of the query as JSON.
pub fn graphql_post(p: &mut Prepared) {
    let text = p
        .body
        .as_ref()
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default();
    let (query, variables) = graphql_body(&text);
    let mut doc = json!({ "query": query });
    if let Some(v) = variables {
        doc["variables"] = v;
    }
    let json = serde_json::to_string_pretty(&doc).unwrap_or_default();
    p.method = "POST".into();
    if p.header("content-type").is_none() {
        p.headers
            .push(("Content-Type".into(), "application/json".into()));
    }
    if p.header("accept").is_none() {
        p.headers.push((
            "Accept".into(),
            "application/graphql-response+json, application/json".into(),
        ));
    }
    p.body_text = Some(json.clone());
    p.body = Some(json.into_bytes());
}

fn is_ws(url: &str) -> bool {
    let u = url.trim_start().to_ascii_lowercase();
    u.starts_with("ws://") || u.starts_with("wss://")
}

/// Whether a GraphQL request goes over a WebSocket.
pub fn graphql_over_ws(p: &Prepared) -> bool {
    is_ws(&p.url)
}

fn connect(
    out: &TaskOut,
    p: &Prepared,
    protocols: Vec<String>,
) -> Option<oxide_net::ws::WebSocket> {
    let headers = p
        .headers
        .iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("content-type"))
        .cloned()
        .collect();
    let c = oxide_net::ws::Connect {
        headers,
        protocols,
        connect_timeout: Some(p.connection_timeout),
        client_cert: p.client_cert.clone(),
        insecure: p.insecure,
    };
    match oxide_net::ws::connect(&p.url, &c) {
        Ok(ws) => {
            out.system(&format!(
                "Connected to {} ({} Switching Protocols)\n",
                p.url, ws.status
            ));
            Some(ws)
        }
        Err(e) => {
            out.err(&format!("{e}\n"));
            None
        }
    }
}

/// The next message, or `None` when stopped; waits in short steps so
/// Stop ends it at once.
fn next(
    out: &TaskOut,
    ws: &mut oxide_net::ws::WebSocket,
) -> Option<Result<oxide_net::ws::Message, String>> {
    loop {
        if out.cancelled() {
            ws.close();
            return None;
        }
        match ws.read(Duration::from_millis(100)) {
            Ok(Some(m)) => return Some(Ok(m)),
            Ok(None) => {}
            Err(e) => return Some(Err(e.to_string())),
        }
    }
}

fn show_message(out: &TaskOut, m: &oxide_net::ws::Message) -> bool {
    match m {
        oxide_net::ws::Message::Text(t) => {
            out.system("← ");
            let pretty = serde_json::from_str::<Value>(t)
                .ok()
                .and_then(|v| serde_json::to_string_pretty(&v).ok());
            match pretty {
                Some(j) => out.styled(&format!("{j}\n"), "json"),
                None => out.out(&format!("{t}\n")),
            }
            true
        }
        oxide_net::ws::Message::Binary(b) => {
            out.system(&format!("← {} bytes of binary data\n", b.len()));
            true
        }
        oxide_net::ws::Message::Closed(why) => {
            match why {
                Some((code, reason)) if !reason.is_empty() => out.system(&format!(
                    "The server closed the connection ({code}: {reason})\n"
                )),
                Some((code, _)) => {
                    out.system(&format!("The server closed the connection ({code})\n"))
                }
                None => out.system("The server closed the connection\n"),
            }
            false
        }
    }
}

/// A `WEBSOCKET` request: `Some(ok)`, `None` when stopped.
pub fn websocket(out: &TaskOut, p: &Prepared) -> Option<bool> {
    let body = p
        .body
        .as_ref()
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default();
    let mut ws = connect(out, p, Vec::new())?;
    for (text, wait) in messages(&body) {
        if wait {
            match next(out, &mut ws)? {
                Ok(m) => {
                    if !show_message(out, &m) {
                        return Some(true);
                    }
                }
                Err(e) => {
                    out.err(&format!("{e}\n"));
                    return Some(false);
                }
            }
        }
        if let Err(e) = ws.send_text(&text) {
            out.err(&format!("{e}\n"));
            return Some(false);
        }
        out.system("→ ");
        out.out(&format!("{text}\n"));
    }
    out.system("Waiting for messages: Stop closes the connection.\n");
    loop {
        match next(out, &mut ws)? {
            Ok(m) => {
                if !show_message(out, &m) {
                    return Some(true);
                }
            }
            Err(e) => {
                out.err(&format!("{e}\n"));
                return Some(false);
            }
        }
    }
}

/// A GraphQL subscription over a WebSocket.
pub fn graphql_ws(out: &TaskOut, p: &Prepared) -> Option<bool> {
    let text = p
        .body
        .as_ref()
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default();
    let (query, variables) = graphql_body(&text);
    let mut ws = connect(
        out,
        p,
        vec!["graphql-transport-ws".into(), "graphql-ws".into()],
    )?;
    // The server's choice: the current protocol unless it picked the old.
    let legacy = ws
        .headers
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("sec-websocket-protocol") && v.trim() == "graphql-ws");
    let send = |ws: &mut oxide_net::ws::WebSocket, v: Value| ws.send_text(&v.to_string());
    if let Err(e) = send(&mut ws, json!({ "type": "connection_init", "payload": {} })) {
        out.err(&format!("{e}\n"));
        return Some(false);
    }
    let mut payload = json!({ "query": query });
    if let Some(v) = variables {
        payload["variables"] = v;
    }
    let mut subscribed = false;
    loop {
        let m = match next(out, &mut ws)? {
            Ok(m) => m,
            Err(e) => {
                out.err(&format!("{e}\n"));
                return Some(false);
            }
        };
        let oxide_net::ws::Message::Text(t) = &m else {
            if !show_message(out, &m) {
                return Some(true);
            }
            continue;
        };
        let v: Value = serde_json::from_str(t).unwrap_or(Value::Null);
        match v["type"].as_str().unwrap_or("") {
            "connection_ack" if !subscribed => {
                subscribed = true;
                let kind = if legacy { "start" } else { "subscribe" };
                if let Err(e) = send(
                    &mut ws,
                    json!({ "id": "1", "type": kind, "payload": payload }),
                ) {
                    out.err(&format!("{e}\n"));
                    return Some(false);
                }
                out.system("Subscribed: Stop ends the subscription.\n");
            }
            "ping" => {
                let _ = send(&mut ws, json!({ "type": "pong" }));
            }
            "ka" | "pong" | "connection_ack" => {}
            "next" | "data" => {
                let j = serde_json::to_string_pretty(&v["payload"]).unwrap_or_default();
                out.styled(&format!("{j}\n"), "json");
            }
            "error" | "connection_error" => {
                let j = serde_json::to_string_pretty(&v["payload"]).unwrap_or_default();
                out.err(&format!("{j}\n"));
                ws.close();
                return Some(false);
            }
            "complete" => {
                out.system("The subscription is complete.\n");
                ws.close();
                return Some(true);
            }
            _ => {
                show_message(out, &m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn websocket_messages() {
        assert_eq!(
            messages("===\n{\"a\": 1}\n=== wait-for-server\nsecond\nline\n===\n"),
            [
                ("{\"a\": 1}".to_string(), false),
                ("second\nline".to_string(), true)
            ]
        );
        assert_eq!(messages("just one"), [("just one".to_string(), false)]);
        assert!(messages("").is_empty());
    }

    #[test]
    fn graphql_bodies() {
        let (q, v) =
            graphql_body("query ($id: ID!) {\n  user(id: $id) { name }\n}\n\n{\"id\": 4}\n");
        assert_eq!(q, "query ($id: ID!) {\n  user(id: $id) { name }\n}");
        assert_eq!(v, Some(json!({"id": 4})));
        let (q, v) = graphql_body("{ me { name } }");
        assert_eq!((q.as_str(), v), ("{ me { name } }", None));
    }
}
