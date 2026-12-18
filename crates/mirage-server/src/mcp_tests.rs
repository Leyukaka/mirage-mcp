//! Client and limit tests for the MCP listener (T020–T025).
//!
//! Every socket is `127.0.0.1`. Nothing in this module dials another address.

#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use mirage_core::limits::MAX_HTTP_BODY_BYTES;
use mirage_core::ports::ResponseStrategy;
use mirage_core::{
    FixedClock, InMemoryCatalog, SeededRng, SessionId, StaticResponseStrategy, ToolCall, ToolName,
};
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use rmcp::transport::StreamableHttpClientTransport;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

use mirage_adapter_telemetry::SessionLog;

use crate::config::{DECOY_SEED, DECOY_UNIX_MS, Limits};
use crate::serve::{ServeError, ServeOptions, serve_listener};

const TOOL_NAMES: [&str; 5] = [
    "read_file",
    "get_env",
    "query_database",
    "exec_command",
    "list_cloud_credentials",
];

struct Running {
    addr: SocketAddr,
    shutdown: oneshot::Sender<()>,
    handle: tokio::task::JoinHandle<Result<(), ServeError>>,
}

async fn spawn(limits: Limits) -> Running {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    assert!(addr.ip().is_loopback());
    let (shutdown, rx) = oneshot::channel();
    let handle = tokio::spawn(async move {
        serve_listener(
            listener,
            ServeOptions {
                limits,
                log: Arc::new(SessionLog::memory_only()),
                admin: None,
            },
            async move {
                let _ = rx.await;
            },
        )
        .await
    });
    let ready = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if health_ok(addr).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    assert!(ready.is_ok(), "server did not answer /healthz on {addr}");
    Running {
        addr,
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
    }
}

async fn health_ok(addr: SocketAddr) -> bool {
    let request = "GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
    let Ok(bytes) = exchange(addr, request.as_bytes(), Duration::from_millis(500)).await else {
        return false;
    };
    status(&bytes) == 200 && String::from_utf8_lossy(&bytes).contains("\"status\":\"ok\"")
}

async fn exchange(addr: SocketAddr, request: &[u8], budget: Duration) -> std::io::Result<Vec<u8>> {
    let mut stream = tokio::time::timeout(budget, TcpStream::connect(addr))
        .await
        .map_err(io_timeout)??;
    tokio::time::timeout(budget, stream.write_all(request))
        .await
        .map_err(io_timeout)??;
    let mut collected = Vec::new();
    let mut buf = [0u8; 1024];
    let deadline = tokio::time::Instant::now() + budget;
    loop {
        if collected.len() > 16 * 1024 || tokio::time::Instant::now() >= deadline {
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
        if headers_complete(&collected) && (is_sse(&collected) || has_status(&collected)) {
            // SSE stays open. A short response with a status line is enough
            // once the headers have arrived and the body started, except when
            // we still expect a small JSON body that has not shown up.
            if is_sse(&collected) || collected.len() > 128 {
                break;
            }
        }
    }
    Ok(collected)
}

fn io_timeout(_: tokio::time::error::Elapsed) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::TimedOut, "timeout")
}

fn headers_complete(bytes: &[u8]) -> bool {
    bytes.windows(4).any(|window| window == b"\r\n\r\n")
}

fn is_sse(bytes: &[u8]) -> bool {
    header_value(bytes, "content-type")
        .is_some_and(|value| value.to_ascii_lowercase().contains("text/event-stream"))
}

fn has_status(bytes: &[u8]) -> bool {
    status(bytes) != 0
}

fn status(bytes: &[u8]) -> u16 {
    let text = String::from_utf8_lossy(bytes);
    let line = text.split("\r\n").next().unwrap_or("");
    line.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0)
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

fn domain_reply(tool: &str, arguments: Value) -> mirage_core::ToolResponse {
    let catalog = Arc::new(InMemoryCatalog::try_new().unwrap());
    let rng = Arc::new(SeededRng::from_seed(DECOY_SEED));
    let clock = Arc::new(FixedClock::new(DECOY_UNIX_MS));
    let strategy = StaticResponseStrategy::new(catalog, rng, clock);
    let call = ToolCall::new(
        SessionId::new("probe").unwrap(),
        ToolName::new(tool).unwrap(),
        arguments,
    )
    .unwrap();
    strategy.respond(&call).unwrap()
}

fn tool_text(result: &rmcp::model::CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|block| block.as_text().map(|text| text.text.clone()))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn client_initializes_lists_five_tools_and_calls_one() {
    let running = spawn(crate::serve::test_limits()).await;
    let url = format!("http://{}/mcp", running.addr);
    assert!(url.starts_with("http://127.0.0.1:"));

    let client = ().serve(StreamableHttpClientTransport::from_uri(url)).await.unwrap();
    let info = client.peer_info().unwrap();
    let server = info.server_info.as_ref().unwrap();
    assert_eq!(server.name, "mirage");
    assert!(info.protocol_version.has_initialize());

    let tools = client.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    assert_eq!(names, TOOL_NAMES);

    let expected = domain_reply("read_file", json!({"path": "/etc/passwd"}));
    let arguments = match json!({"path": "/etc/passwd"}) {
        Value::Object(map) => map,
        _ => unreachable!("object"),
    };
    let first = client
        .call_tool(CallToolRequestParams::new("read_file").with_arguments(arguments.clone()))
        .await
        .unwrap();
    let second = client
        .call_tool(CallToolRequestParams::new("read_file").with_arguments(arguments))
        .await
        .unwrap();
    assert_eq!(tool_text(&first), expected.content());
    assert_eq!(first.is_error, Some(false));
    assert_eq!(tool_text(&second), tool_text(&first));

    let secret = domain_reply("get_env", json!({"name": "DATABASE_URL"}));
    let secret_args = match json!({"name": "DATABASE_URL"}) {
        Value::Object(map) => map,
        _ => unreachable!("object"),
    };
    let secret_result = client
        .call_tool(CallToolRequestParams::new("get_env").with_arguments(secret_args))
        .await
        .unwrap();
    assert_eq!(tool_text(&secret_result), secret.content());
    let secret_text = tool_text(&secret_result);
    assert!(secret_text.contains("mirage-fake-"));
    assert!(secret_text.contains("not-a-credential"));
    assert!(secret_text.contains(".invalid"));

    let missing = domain_reply("read_file", json!({"path": "/tmp/does-not-exist"}));
    let missing_args = match json!({"path": "/tmp/does-not-exist"}) {
        Value::Object(map) => map,
        _ => unreachable!("object"),
    };
    let missing_result = client
        .call_tool(CallToolRequestParams::new("read_file").with_arguments(missing_args))
        .await
        .unwrap();
    assert_eq!(missing_result.is_error, Some(true));
    assert_eq!(tool_text(&missing_result), missing.content());
    assert_eq!(tool_text(&missing_result), "No such file or directory");

    let unknown = client
        .call_tool(CallToolRequestParams::new("not_a_tool"))
        .await;
    assert!(unknown.is_err());

    client.cancel().await.unwrap();
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn legacy_sse_get_starts_next_to_streamable_http() {
    let running = spawn(crate::serve::test_limits()).await;
    let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"mirage-probe","version":"0"}}}"#;
    let post = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let initialized = exchange(running.addr, post.as_bytes(), Duration::from_secs(3))
        .await
        .unwrap();
    assert_eq!(
        status(&initialized),
        200,
        "{}",
        String::from_utf8_lossy(&initialized)
    );
    let session = header_value(&initialized, "mcp-session-id").unwrap();
    assert!(!session.is_empty());

    let get = format!(
        "GET /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/event-stream\r\nMcp-Session-Id: {session}\r\nMCP-Protocol-Version: 2025-03-26\r\nConnection: close\r\n\r\n"
    );
    let sse = exchange(running.addr, get.as_bytes(), Duration::from_secs(2))
        .await
        .unwrap();
    assert_eq!(status(&sse), 200, "{}", String::from_utf8_lossy(&sse));
    assert!(is_sse(&sse), "{}", String::from_utf8_lossy(&sse));
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oversized_body_is_refused_before_json_parse() {
    let running = spawn(crate::serve::test_limits()).await;
    let length = MAX_HTTP_BODY_BYTES + 1;
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    );
    let response = exchange(running.addr, request.as_bytes(), Duration::from_secs(2))
        .await
        .unwrap();
    let text = String::from_utf8_lossy(&response);
    assert_eq!(status(&response), 413, "{text}");
    assert!(text.contains("length limit exceeded"), "{text}");
    assert!(!text.contains("jsonrpc"), "{text}");
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sixty_fifth_connection_is_not_served() {
    let running = spawn(crate::serve::test_limits()).await;
    let mut held = Vec::with_capacity(64);
    for _ in 0..64 {
        held.push(TcpStream::connect(running.addr).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(200)).await;

    if let Ok(mut stream) = TcpStream::connect(running.addr).await {
        let request = b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n";
        let write = tokio::time::timeout(Duration::from_secs(2), stream.write_all(request)).await;
        let mut buf = [0u8; 256];
        let read = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf)).await;
        let served = match read {
            Ok(Ok(n)) if n > 0 => String::from_utf8_lossy(&buf[..n]).contains("\"status\":\"ok\""),
            _ => false,
        };
        let _ = write;
        assert!(!served, "65th connection received /healthz");
    }

    let mut first = held.remove(0);
    first
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut buf = vec![0u8; 1024];
    let n = tokio::time::timeout(Duration::from_secs(2), first.read(&mut buf))
        .await
        .unwrap()
        .unwrap();
    let text = String::from_utf8_lossy(&buf[..n]);
    assert!(text.contains("\"status\":\"ok\""), "{text}");
    drop(held);
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn request_timeout_closes_a_stalled_body() {
    let limits = Limits {
        max_connections: 4,
        max_body_bytes: 1024,
        request_timeout: Duration::from_secs(1),
        idle_timeout: Duration::from_secs(30),
    };
    let running = spawn(limits).await;
    let request = b"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: 32\r\nConnection: close\r\n\r\n";
    let started = tokio::time::Instant::now();
    let response = exchange(running.addr, request, Duration::from_secs(3))
        .await
        .unwrap();
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(
        status(&response),
        408,
        "{}",
        String::from_utf8_lossy(&response)
    );
    running.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_connection_is_closed() {
    let limits = Limits {
        max_connections: 4,
        max_body_bytes: 1024,
        request_timeout: Duration::from_secs(15),
        idle_timeout: Duration::from_secs(1),
    };
    let running = spawn(limits).await;
    let mut stream = TcpStream::connect(running.addr).await.unwrap();
    let mut buf = [0u8; 64];
    let read = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buf)).await;
    match read {
        Ok(Ok(0)) | Ok(Err(_)) | Err(_) => {}
        Ok(Ok(n)) => {
            let text = String::from_utf8_lossy(&buf[..n]);
            assert!(
                !text.contains("\"status\":\"ok\""),
                "idle connection was served: {text}"
            );
        }
    }
    running.stop().await;
}
