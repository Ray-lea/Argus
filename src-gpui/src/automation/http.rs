//! Opt-in HTTP access to the existing read-only overview snapshot.
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use argus_app::automation::mcp::Backend;
use argus_app::automation::protocol::Query;
use serde_json::json;

fn authorized(actual: &str, expected: &str) -> bool {
    let a = actual.as_bytes();
    let b = expected.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |v, (x, y)| v | (x ^ y)) == 0
}

fn route(request: &str, host: &str, token: &str) -> u16 {
    let mut lines = request.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut auth = None;
    let mut found_host = None;
    for line in lines.filter(|line| !line.is_empty()) {
        let Some((name, value)) = line.split_once(':') else {
            return 400;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("origin") {
            return 403;
        }
        if name.eq_ignore_ascii_case("host") && found_host.replace(value).is_some() {
            return 400;
        }
        if name.eq_ignore_ascii_case("authorization") && auth.replace(value).is_some() {
            return 400;
        }
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return 400;
        }
        if name.eq_ignore_ascii_case("content-length") && value != "0" {
            return 400;
        }
    }
    if found_host != Some(host) {
        return 403;
    }
    if !authorized(auth.unwrap_or(""), &format!("Bearer {token}")) {
        return 401;
    }
    match first {
        "GET /api/v1/metrics HTTP/1.1" => 200,
        _ if first.starts_with("GET ") => 404,
        _ => 405,
    }
}

fn reply(stream: &mut TcpStream, code: u16, body: &serde_json::Value) -> io::Result<()> {
    let body = serde_json::to_vec(body)?;
    write!(
        stream,
        "HTTP/1.1 {code} Response\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)
}

fn handle(
    stream: &mut TcpStream,
    host: &str,
    token: &str,
    backend: &mut dyn Backend,
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        if header.len() >= 8192 || std::time::Instant::now() >= deadline {
            return reply(stream, 431, &json!({"error":"request_limit"}));
        }
        let mut byte = [0];
        if stream.read(&mut byte)? == 0 {
            return Ok(());
        }
        header.push(byte[0]);
    }
    let Ok(header) = std::str::from_utf8(&header) else {
        return reply(stream, 400, &json!({"error":"invalid_request"}));
    };
    let code = route(header, host, token);
    if code != 200 {
        return reply(stream, code, &json!({"error":"request_rejected"}));
    }
    match backend.ask(&Query::Overview) {
        Ok(value) => reply(stream, 200, &json!({"schemaVersion":1,"metrics":value})),
        Err(_) => reply(stream, 503, &json!({"error":"snapshot_unavailable"})),
    }
}

pub(super) fn serve(backend: &mut dyn Backend) -> io::Result<()> {
    let token = std::env::var("ARGUS_HTTP_TOKEN")
        .map_err(|_| io::Error::other("ARGUS_HTTP_TOKEN is required"))?;
    if token.len() < 32 || !token.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(io::Error::other(
            "token must contain at least 32 ASCII letters/digits",
        ));
    }
    let address: SocketAddr = std::env::var("ARGUS_HTTP_BIND")
        .unwrap_or_else(|_| "127.0.0.1:17831".into())
        .parse()
        .map_err(|_| io::Error::other("invalid bind address"))?;
    // Plain HTTP is deliberately loopback-only. LAN access belongs behind TLS.
    if !address.ip().is_loopback() || address.port() == 0 {
        return Err(io::Error::other("a fixed loopback address is required"));
    }
    let listener = TcpListener::bind(address)?;
    let host = address.to_string();
    for stream in listener.incoming() {
        let mut stream = stream?;
        let _ = handle(&mut stream, &host, &token, backend);
        // Bound snapshot polling; no extra sampler, queue or worker threads.
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{handle, route};
    use argus_app::automation::{mcp::Backend, protocol::Query};
    use serde_json::{Value, json};
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::time::Duration;

    struct Snapshot {
        available: bool,
        calls: usize,
    }

    impl Backend for Snapshot {
        fn ask(&mut self, query: &Query) -> Result<Value, String> {
            assert!(matches!(query, Query::Overview));
            self.calls += 1;
            if self.available {
                Ok(json!({"cpu":{"usagePercent":12.5,"celsius":null}}))
            } else {
                Err("private backend error".into())
            }
        }
        fn now(&self) -> i64 {
            0
        }
        fn offset_at(&self, _: i64) -> i32 {
            0
        }
    }

    fn exchange(request: String, available: bool) -> (String, usize) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut backend = Snapshot {
                available,
                calls: 0,
            };
            handle(&mut stream, "127.0.0.1:17831", "secret", &mut backend).unwrap();
            backend.calls
        });
        let mut client = TcpStream::connect(address).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        client.write_all(request.as_bytes()).unwrap();
        client.shutdown(Shutdown::Write).unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).unwrap();
        (response, server.join().unwrap())
    }

    #[test]
    fn serves_snapshot_over_tcp_and_preserves_unknown_values() {
        let (response, calls) = exchange(request("Authorization: Bearer secret\r\n"), true);
        assert!(response.starts_with("HTTP/1.1 200 "));
        let body: Value = serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["schemaVersion"], 1);
        assert_eq!(body["metrics"]["cpu"]["usagePercent"], 12.5);
        assert!(body["metrics"]["cpu"]["celsius"].is_null());
        assert_eq!(calls, 1);
    }

    #[test]
    fn refuses_unauthenticated_reads_without_querying_backend() {
        let (response, calls) = exchange(request(""), true);
        assert!(response.starts_with("HTTP/1.1 401 "));
        assert_eq!(calls, 0);
    }

    #[test]
    fn unavailable_snapshot_is_not_reported_as_success() {
        let (response, calls) = exchange(request("Authorization: Bearer secret\r\n"), false);
        assert!(response.starts_with("HTTP/1.1 503 "));
        assert!(!response.contains("private backend error"));
        assert_eq!(calls, 1);
    }

    #[test]
    fn rejects_ambiguous_headers_and_request_bodies() {
        for extra in [
            "Authorization: Bearer secret\r\nAuthorization: Bearer secret\r\n",
            "Authorization: Bearer secret\r\nHost: 127.0.0.1:17831\r\n",
            "Authorization: Bearer secret\r\nContent-Length: 1\r\n",
            "Authorization: Bearer secret\r\nTransfer-Encoding: chunked\r\n",
        ] {
            assert_eq!(route(&request(extra), "127.0.0.1:17831", "secret"), 400);
        }
    }
    fn request(extra: &str) -> String {
        format!("GET /api/v1/metrics HTTP/1.1\r\nHost: 127.0.0.1:17831\r\n{extra}\r\n")
    }
    #[test]
    fn rejects_missing_auth_and_cross_origin() {
        assert_eq!(route(&request(""), "127.0.0.1:17831", "secret"), 401);
        assert_eq!(
            route(
                &request("Authorization: Bearer secret\r\nOrigin: https://example.com\r\n"),
                "127.0.0.1:17831",
                "secret"
            ),
            403
        );
    }
    #[test]
    fn accepts_only_the_fixed_read_endpoint() {
        let good = request("Authorization: Bearer secret\r\n");
        assert_eq!(route(&good, "127.0.0.1:17831", "secret"), 200);
        assert_eq!(
            route(&good.replace("GET ", "POST "), "127.0.0.1:17831", "secret"),
            405
        );
        assert_eq!(
            route(
                &good.replace("/api/v1/metrics", "/commands"),
                "127.0.0.1:17831",
                "secret"
            ),
            404
        );
        assert_eq!(
            route(
                &good.replace("127.0.0.1", "example.com"),
                "127.0.0.1:17831",
                "secret"
            ),
            403
        );
    }
}
