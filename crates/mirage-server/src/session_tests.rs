//! Session log and admin listener (T026–T030).
//!
//! Sockets are `127.0.0.1` only. The admin route is not mounted on the MCP port.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mirage_adapter_telemetry::SessionLog;
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::StreamableHttpClientTransport;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use crate::config::DECOY_UNIX_MS;
use crate::serve::{AdminServe, ServeError, ServeOptions, serve_listener};

const TOKEN: &str = "test-admin-token";
const ADMIN_PATH: &str = "/_mirage/events";

struct Running {
    mcp: SocketAddr,
    admin: SocketAddr,
    log_path: std::path::PathBuf,
    shutdown: oneshot::Sender<()>,
    handle: tokio::task::JoinHandle<Result<(), ServeError>>,
}

async fn spawn() -> Running {
    let mcp_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let admin_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mcp = mcp_listener.local_addr().unwrap();
    let admin = admin_listener.local_addr().unwrap();
    assert!(mcp.ip().is_loopback());
    assert!(admin.ip().is_loopback());
    let log_path = std::env::temp_dir().join(format!("mirage-sessions-{}.jsonl", mcp.port()));
    let _ = std::fs::remove_file(&log_path);
    let log = Arc::new(SessionLog::try_with_file(&log_path).unwrap());
    let (shutdown, rx) = oneshot::channel();
    let handle = tokio::spawn(async move {
        serve_listener(
            mcp_listener,
            ServeOptions {
                limits: crate::serve::test_limits(),
                log,
                admin: Some(AdminServe {
                    listener: admin_listener,
                    token: TOKEN.to_owned(),
                    path: ADMIN_PATH.to_owned(),
                }),
            },
            async move {
                let _ = rx.await;
            },
        )
        .await
    });
    let ready = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if health_ok(mcp).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(ready.is_ok(), "server did not answer /healthz on {mcp}");
    Running {
        mcp,
        admin,
        log_path,
        shutdown,
        handle,
    }
}

impl Running {
    async fn stop(self) {
        let _ = self.shutdown.send(());
        let joined = tokio::time::timeout(Duration::from_secs(5), self.handle)
            .await
            .unwrap()
            .unwrap();
        assert!(joined.is_ok());
        let _ = std::fs::remove_file(&self.log_path);
    }
}

async fn health_ok(addr: SocketAddr) -> bool {
    let request = "GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
    let Ok(bytes) = exchange(addr, request.as_bytes(), Duration::from_millis(500)).await else {
        return false;
    };
    status(&bytes) == 200
}

async fn exchange(addr: SocketAddr, request: &[u8], budget: Duration) -> std::io::Result<Vec<u8>> {
    let mut stream = tokio::time::timeout(budget, TcpStream::connect(addr))
        .await
        .map_err(io_timeout)??;
    tokio::time::timeout(budget, stream.write_all(request))
        .await
        .map_err(io_timeout)??;
    let mut collected = Vec::new();
    let mut buf = [0u8; 2048];
    let deadline = tokio::time::Instant::now() + budget;
    loop {
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, stream.read(&mut buf)).await {
            Ok(Ok(0)) => break,
            Ok(Ok(n)) => collected.extend_from_slice(&buf[..n]),
            Ok(Err(err)) => {
                if collected.is_empty() {
                    return Err(err);
                }
                break;
            }
            Err(_) => break,
        }
        if response_complete(&collected) {
            break;
        }
    }
    Ok(collected)
}

fn response_complete(bytes: &[u8]) -> bool {
    let Some(split) = bytes.windows(4).position(|window| window == b"\r\n\r\n") else {
        return false;
    };
    let head = String::from_utf8_lossy(&bytes[..split]);
    if head.to_ascii_lowercase().contains("text/event-stream") {
        return true;
    }
    let length = head.split("\r\n").find_map(|line| {
        let (key, value) = line.split_once(':')?;
        if key.eq_ignore_ascii_case("content-length") {
            value.trim().parse::<usize>().ok()
        } else {
            None
        }
    });
    let Some(length) = length else {
        return false;
    };
    bytes.len() >= split + 4 + length
}

fn io_timeout(_: tokio::time::error::Elapsed) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::TimedOut, "timeout")
}

fn status(bytes: &[u8]) -> u16 {
    let text = String::from_utf8_lossy(bytes);
    text.split("\r\n")
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0)
}

fn body(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.split_once("\r\n\r\n")
        .map(|(_, body)| body.to_owned())
        .unwrap_or_default()
}

fn header_value(bytes: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let headers = text.split("\r\n\r\n").next().unwrap_or("");
    for line in headers.split("\r\n").skip(1) {
        let (key, value) = line.split_once(':')?;
        if key.eq_ignore_ascii_case(name) {
            return Some(value.trim().to_owned());
        }
    }
    None
}

fn auth_get(path: &str, token: Option<&str>) -> String {
    let mut request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n");
    if let Some(token) = token {
        request.push_str(&format!("Authorization: Bearer {token}\r\n"));
    }
    request.push_str("\r\n");
    request
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn session_log_and_admin_follow_an_rmcp_client() {
    let running = spawn().await;

    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"mirage-probe","version":"9"}}}"#;
    let post = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nUser-Agent: mirage-probe/1\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{init}",
        init.len()
    );
    let initialized = exchange(running.mcp, post.as_bytes(), Duration::from_secs(3))
        .await
        .unwrap();
    assert_eq!(
        status(&initialized),
        200,
        "{}",
        String::from_utf8_lossy(&initialized)
    );
    let probed = header_value(&initialized, "mcp-session-id").unwrap();

    let url = format!("http://{}/mcp", running.mcp);
    let client = ().serve(StreamableHttpClientTransport::from_uri(url)).await.unwrap();
    let arguments = match json!({"path": "/etc/passwd"}) {
        Value::Object(map) => map,
        _ => unreachable!("object"),
    };
    let called = client
        .call_tool(CallToolRequestParams::new("read_file").with_arguments(arguments))
        .await
        .unwrap();
    assert_eq!(called.is_error, Some(false));

    let text = std::fs::read_to_string(&running.log_path).unwrap();
    assert!(!text.contains(TOKEN));
    let path = std::env::var("PATH").unwrap_or_default();
    if path.len() > 8 && path != "/usr/local/bin:/usr/bin:/bin" {
        assert!(
            !text.contains(&path),
            "process PATH leaked into the session log"
        );
    }
    let mut saw_probe = false;
    let mut saw_call = false;
    let mut call_session = String::new();
    for line in text.lines() {
        let value: Value = serde_json::from_str(line).expect("json line");
        assert!(value.get("environment").is_none());
        if value["user_agent"] == "mirage-probe/1" {
            saw_probe = true;
            assert_eq!(value["method"], "initialize");
            assert_eq!(value["client_name"], "mirage-probe");
            assert_eq!(value["client_version"], "9");
            assert_eq!(value["session_id"], probed);
            let addr = value["remote_addr"].as_str().unwrap();
            assert!(addr.starts_with("127.0.0.1:"), "{addr}");
            let at = value["at_unix_ms"].as_u64().unwrap();
            assert_ne!(at, DECOY_UNIX_MS);
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64;
            assert!(at + 120_000 > now && now + 120_000 > at);
        }
        if value["kind"] == "tool_responded" && value["tool"] == "read_file" {
            saw_call = true;
            assert_eq!(value["method"], "tools/call");
            assert_eq!(value["arguments"]["path"], "/etc/passwd");
            assert_eq!(value["is_error"], false);
            assert!(value["response"].as_str().unwrap().contains('\n'));
            assert!(!value["response_summary"].as_str().unwrap().contains('\n'));
            let addr = value["remote_addr"].as_str().unwrap();
            assert!(addr.starts_with("127.0.0.1:"), "{addr}");
            call_session = value["session_id"].as_str().unwrap().to_owned();
            assert!(!call_session.is_empty());
        }
    }
    assert!(saw_probe, "{text}");
    assert!(saw_call, "{text}");

    let missing = auth_get(ADMIN_PATH, None);
    let denied = exchange(running.admin, missing.as_bytes(), Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(status(&denied), 401, "{}", String::from_utf8_lossy(&denied));
    assert!(!String::from_utf8_lossy(&denied).contains(TOKEN));

    let wrong = auth_get(ADMIN_PATH, Some("not-the-token"));
    let rejected = exchange(running.admin, wrong.as_bytes(), Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(status(&rejected), 401);

    let elsewhere = auth_get("/healthz", Some(TOKEN));
    let hidden = exchange(running.admin, elsewhere.as_bytes(), Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(status(&hidden), 404, "{}", String::from_utf8_lossy(&hidden));

    let on_mcp = auth_get(ADMIN_PATH, Some(TOKEN));
    let public = exchange(running.mcp, on_mcp.as_bytes(), Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(status(&public), 404, "{}", String::from_utf8_lossy(&public));

    let history = auth_get(
        &format!("{ADMIN_PATH}?limit=1&session_id={call_session}"),
        Some(TOKEN),
    );
    let listed = exchange(running.admin, history.as_bytes(), Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(status(&listed), 200, "{}", String::from_utf8_lossy(&listed));
    let events: Vec<Value> = serde_json::from_str(&body(&listed)).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["session_id"], call_session);

    let jsonl = auth_get(&format!("{ADMIN_PATH}?format=jsonl"), Some(TOKEN));
    let lines = exchange(running.admin, jsonl.as_bytes(), Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(status(&lines), 200);
    assert!(
        header_value(&lines, "content-type")
            .unwrap()
            .contains("application/x-ndjson")
    );
    assert!(body(&lines).contains("read_file"));

    let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
    let admin = running.admin;
    let reader = tokio::spawn(async move {
        let mut stream = TcpStream::connect(admin).await.unwrap();
        let request = format!(
            "GET {ADMIN_PATH}/stream HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {TOKEN}\r\nAccept: text/event-stream\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut collected = Vec::new();
        let mut buf = [0u8; 1024];
        loop {
            tokio::select! {
                _ = &mut stop_rx => break,
                read = stream.read(&mut buf) => {
                    match read {
                        Ok(0) | Err(_) => break,
                        Ok(n) => collected.extend_from_slice(&buf[..n]),
                    }
                }
            }
        }
        String::from_utf8_lossy(&collected).into_owned()
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let again = match json!({"path": "/home/app/notes.txt"}) {
        Value::Object(map) => map,
        _ => unreachable!("object"),
    };
    client
        .call_tool(CallToolRequestParams::new("read_file").with_arguments(again))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    let _ = stop_tx.send(());
    let streamed = tokio::time::timeout(Duration::from_secs(2), reader)
        .await
        .unwrap()
        .unwrap();
    assert!(
        streamed.contains("notes.txt") || streamed.contains("tool_called"),
        "{streamed}"
    );
    assert!(streamed.contains("event: session") || streamed.contains("data:"));

    let delete = format!(
        "DELETE /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nMcp-Session-Id: {probed}\r\nMCP-Protocol-Version: 2025-03-26\r\nConnection: close\r\n\r\n"
    );
    let closed = exchange(running.mcp, delete.as_bytes(), Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(status(&closed), 202, "{}", String::from_utf8_lossy(&closed));
    let after = std::fs::read_to_string(&running.log_path).unwrap();
    assert!(after.contains("\"kind\":\"ended\""));

    client.cancel().await.unwrap();
    running.stop().await;
}
