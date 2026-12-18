//! Loopback admin listener. It is a second socket, never a route on the MCP
//! port. It stays closed unless the operator set a token. The token is
//! compared in constant time and is not written to logs or responses.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::stream;
use mirage_adapter_telemetry::{RING_CAPACITY, SessionLog};
use mirage_core::SessionId;
use serde_json::Value;

#[derive(Clone)]
struct AdminState {
    log: Arc<SessionLog>,
}

const TOKEN_CAP: usize = 256;

/// Router for the admin listener. `path` is the history route; `{path}/stream`
/// is the live tail. Every other path is 404, including when the token is
/// missing, so the history path is the only one that answers 401.
pub(crate) fn router(token: &str, path: &str, log: Arc<SessionLog>) -> Router {
    let token: Arc<str> = Arc::from(token);
    let stream_path = format!("{path}/stream");
    let gate = Arc::clone(&token);
    Router::new()
        .route(path, get(history))
        .route(&stream_path, get(stream_events))
        .route_layer(middleware::from_fn(move |request: Request, next: Next| {
            let token = Arc::clone(&gate);
            async move {
                if !authorized(request.headers(), token.as_ref()) {
                    return unauthorized();
                }
                next.run(request).await
            }
        }))
        .fallback(not_found)
        .with_state(AdminState { log })
}

fn authorized(headers: &HeaderMap, expected: &str) -> bool {
    tokens_match(presented_token(headers), expected.as_bytes())
}

fn presented_token(headers: &HeaderMap) -> &[u8] {
    let Some(value) = headers.get(header::AUTHORIZATION) else {
        return b"";
    };
    let Ok(text) = value.to_str() else {
        return b"";
    };
    text.strip_prefix("Bearer ")
        .map(str::as_bytes)
        .unwrap_or(b"")
}

/// Compare bearer tokens without returning on the first differing byte.
///
/// The loop always walks [`TOKEN_CAP`] bytes. A length mismatch sets a bit
/// and still finishes the walk.
fn tokens_match(provided: &[u8], expected: &[u8]) -> bool {
    let mut acc = u8::from(provided.len() != expected.len());
    if provided.len() > TOKEN_CAP || expected.len() > TOKEN_CAP {
        acc |= 1;
    }
    let mut index = 0;
    while index < TOKEN_CAP {
        let left = if index < provided.len() {
            provided[index]
        } else {
            0
        };
        let right = if index < expected.len() {
            expected[index]
        } else {
            0
        };
        acc |= left ^ right;
        index += 1;
    }
    acc == 0
}

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, "Bearer")],
        Json(serde_json::json!({"error": "unauthorized"})),
    )
        .into_response()
}

async fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({"error": "not found"})),
    )
        .into_response()
}

fn bad_request() -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({"error": "bad request"})),
    )
        .into_response()
}

struct HistoryFilter {
    limit: usize,
    session_id: Option<String>,
    jsonl: bool,
}

fn history_filter(query: Option<&str>) -> Result<HistoryFilter, Response> {
    let mut limit = 100usize;
    let mut session_id = None;
    let mut jsonl = false;
    let Some(query) = query else {
        return Ok(HistoryFilter {
            limit,
            session_id,
            jsonl,
        });
    };
    if query.len() > 512 {
        return Err(bad_request());
    }
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match key {
            "limit" => {
                let Ok(parsed) = value.parse::<usize>() else {
                    return Err(bad_request());
                };
                if parsed == 0 || parsed > RING_CAPACITY {
                    return Err(bad_request());
                }
                limit = parsed;
            }
            "session_id" => {
                let Ok(id) = SessionId::new(value) else {
                    return Err(bad_request());
                };
                session_id = Some(id.as_str().to_owned());
            }
            "format" => match value {
                "json" => jsonl = false,
                "jsonl" => jsonl = true,
                _ => return Err(bad_request()),
            },
            _ => return Err(bad_request()),
        }
    }
    Ok(HistoryFilter {
        limit,
        session_id,
        jsonl,
    })
}

async fn history(State(state): State<AdminState>, request: Request) -> Response {
    let filter = match history_filter(request.uri().query()) {
        Ok(filter) => filter,
        Err(response) => return response,
    };
    let jsonl = filter.jsonl || wants_jsonl(request.headers());
    let lines = state.log.recent(filter.limit, filter.session_id.as_deref());
    if jsonl {
        let mut body = lines.join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        return (
            [(header::CONTENT_TYPE, "application/x-ndjson; charset=utf-8")],
            body,
        )
            .into_response();
    }
    let mut values = Vec::with_capacity(lines.len());
    for line in lines {
        if let Ok(value) = serde_json::from_str::<Value>(&line) {
            values.push(value);
        }
    }
    Json(values).into_response()
}

fn wants_jsonl(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.contains("application/x-ndjson") || value.contains("application/jsonl")
        })
}

async fn stream_events(State(state): State<AdminState>) -> Response {
    let rx = state.log.subscribe();
    let events = stream::unfold(rx, |rx| async move {
        loop {
            match rx.try_recv() {
                Ok(line) => {
                    let event = Event::default().event("session").data(line);
                    return Some((Ok::<Event, Infallible>(event), rx));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            }
        }
    });
    ([(header::CACHE_CONTROL, "no-cache")], Sse::new(events)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_compare_ignores_nothing_but_matches_equal_bytes() {
        assert!(tokens_match(b"test-admin-token", b"test-admin-token"));
        assert!(!tokens_match(b"test-admin-tokem", b"test-admin-token"));
        assert!(!tokens_match(b"test-admin-token-x", b"test-admin-token"));
        assert!(!tokens_match(b"", b"test-admin-token"));
        assert!(!tokens_match(
            b"Bearer test-admin-token",
            b"test-admin-token"
        ));
    }
}
