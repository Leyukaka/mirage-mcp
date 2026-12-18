//! JSON Lines sink for [`SessionEvent`](mirage_core::SessionEvent).
//!
//! One event is one line. Newlines inside a fabricated response are escaped
//! by JSON. The same line is appended to stdout and, when a path was opened,
//! to that file. A bounded ring keeps the newest lines for the admin
//! listener. Nothing here is written back to the MCP client, and the process
//! environment is not copied into the line.

use std::collections::{HashMap, VecDeque};
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Mutex, MutexGuard};

use mirage_core::Error;
use mirage_core::model::{SessionEvent, SessionEventKind};
use mirage_core::ports::EventSink;
use serde::Serialize;
use serde_json::Value;

/// Newest events kept in memory for the admin history route.
pub const RING_CAPACITY: usize = 256;

const META_CAPACITY: usize = 1024;
const SUBSCRIBER_CAPACITY: usize = 64;
const SUMMARY_CHARS: usize = 160;

/// Operator log: stdout, an optional file, a ring, and live subscribers.
pub struct SessionLog {
    state: Mutex<State>,
}

struct State {
    index: Index,
    ring: VecDeque<String>,
    stdout: Box<dyn Write + Send>,
    file: Option<Box<dyn Write + Send>>,
    subscribers: Vec<SyncSender<String>>,
}

struct Index {
    metas: HashMap<String, Meta>,
    order: VecDeque<String>,
}

#[derive(Default)]
struct Meta {
    remote_addr: Option<String>,
    user_agent: Option<String>,
    client_name: Option<String>,
    client_version: Option<String>,
    tool: Option<String>,
    arguments: Option<Value>,
}

#[derive(Serialize)]
struct Line {
    session_id: String,
    remote_addr: Option<String>,
    user_agent: Option<String>,
    client_name: Option<String>,
    client_version: Option<String>,
    at_unix_ms: u64,
    method: Option<&'static str>,
    tool: Option<String>,
    arguments: Option<Value>,
    response: Option<String>,
    response_summary: Option<String>,
    is_error: Option<bool>,
    kind: &'static str,
}

struct StdoutWriter;

impl Write for StdoutWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut out = io::stdout().lock();
        out.write_all(buf)?;
        out.flush()?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stdout().flush()
    }
}

impl SessionLog {
    /// Stdout only. Used when the file path is disabled or cannot be opened.
    #[must_use]
    pub fn stdout_only() -> Self {
        Self::with_writers(Box::new(StdoutWriter), None)
    }

    /// Ring and subscribers only. Byte writers discard their input.
    ///
    /// Tests that do not want session lines on the process stdout use this.
    /// The ring still records events.
    #[must_use]
    pub fn memory_only() -> Self {
        Self::with_writers(Box::new(io::sink()), None)
    }

    /// Stdout plus an append-only file created as the current user, mode `0640`
    /// on Unix. Parent directories are created when the process is allowed to.
    ///
    /// # Errors
    ///
    /// Returns the I/O error when the directory or the file cannot be opened.
    /// Callers that must keep serving fall back to [`Self::stdout_only`].
    pub fn try_with_file(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).append(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o640);
        }
        let file = options.open(path)?;
        Ok(Self::with_writers(
            Box::new(StdoutWriter),
            Some(Box::new(file)),
        ))
    }

    /// Test and internal constructor. `file` is the second destination.
    #[must_use]
    pub fn with_writers(
        stdout: Box<dyn Write + Send>,
        file: Option<Box<dyn Write + Send>>,
    ) -> Self {
        Self {
            state: Mutex::new(State {
                index: Index {
                    metas: HashMap::new(),
                    order: VecDeque::new(),
                },
                ring: VecDeque::with_capacity(RING_CAPACITY),
                stdout,
                file,
                subscribers: Vec::new(),
            }),
        }
    }

    /// Newest matching lines, oldest first, at most `limit`.
    ///
    /// `session_id` selects one session. `None` returns every session in the
    /// ring. `limit` is clamped to the ring capacity. A limit of zero yields
    /// an empty vec.
    #[must_use]
    pub fn recent(&self, limit: usize, session_id: Option<&str>) -> Vec<String> {
        let state = lock(&self.state);
        let limit = limit.min(RING_CAPACITY);
        if limit == 0 {
            return Vec::new();
        }
        let mut matched = Vec::new();
        for line in &state.ring {
            if session_id.is_none_or(|id| line_session(line).as_deref() == Some(id)) {
                matched.push(line.clone());
            }
        }
        if matched.len() > limit {
            matched.drain(0..matched.len() - limit);
        }
        matched
    }

    /// Live tail. Events already in the ring are not replayed.
    ///
    /// A slow subscriber skips an event rather than blocking the MCP handler.
    /// The channel closes when the log is dropped.
    #[must_use]
    pub fn subscribe(&self) -> Receiver<String> {
        let (tx, rx) = mpsc::sync_channel(SUBSCRIBER_CAPACITY);
        lock(&self.state).subscribers.push(tx);
        rx
    }
}

impl EventSink for SessionLog {
    fn emit(&self, event: &SessionEvent) -> Result<(), Error> {
        let mut state = lock(&self.state);
        let line = encode(&mut state.index, event).map_err(|_| Error::Storage)?;
        if state.ring.len() == RING_CAPACITY {
            state.ring.pop_front();
        }
        state.ring.push_back(line.clone());
        publish(&mut state.subscribers, &line);
        let stdout_result = write_line(&mut state.stdout, &line);
        let file_result = match state.file.as_mut() {
            Some(file) => write_line(file, &line),
            None => Ok(()),
        };
        match (stdout_result, file_result) {
            (Ok(()), Ok(())) => Ok(()),
            _ => Err(Error::Storage),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

fn publish(subscribers: &mut Vec<SyncSender<String>>, line: &str) {
    subscribers.retain(|tx| match tx.try_send(line.to_owned()) {
        Ok(()) => true,
        Err(TrySendError::Full(_)) => true,
        Err(TrySendError::Disconnected(_)) => false,
    });
}

fn write_line(writer: &mut dyn Write, json: &str) -> io::Result<()> {
    writer.write_all(json.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn line_session(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line).ok()?;
    value.get("session_id")?.as_str().map(str::to_owned)
}

fn encode(index: &mut Index, event: &SessionEvent) -> Result<String, serde_json::Error> {
    let id = event.session_id().as_str().to_owned();
    match event.kind() {
        SessionEventKind::Started { client, peer, .. } => {
            let meta = Meta {
                remote_addr: peer.remote_addr().map(str::to_owned),
                user_agent: client.user_agent().map(str::to_owned),
                client_name: client.name().map(str::to_owned),
                client_version: client.version().map(str::to_owned),
                tool: None,
                arguments: None,
            };
            index.insert(id.clone(), meta);
        }
        SessionEventKind::ToolCalled { name, arguments } => {
            let meta = index.meta_mut(&id);
            meta.tool = Some(name.as_str().to_owned());
            meta.arguments = Some(arguments.get().clone());
        }
        SessionEventKind::Ended
        | SessionEventKind::ToolsListed
        | SessionEventKind::ToolResponded { .. } => {}
        _ => {}
    }

    let meta = index.metas.get(&id);
    let (tool, arguments, response, is_error, method, kind) = match event.kind() {
        SessionEventKind::Started { .. } => (None, None, None, None, Some("initialize"), "started"),
        SessionEventKind::ToolsListed => {
            (None, None, None, None, Some("tools/list"), "tools_listed")
        }
        SessionEventKind::ToolCalled { name, arguments } => (
            Some(name.as_str().to_owned()),
            Some(arguments.get().clone()),
            None,
            None,
            Some("tools/call"),
            "tool_called",
        ),
        SessionEventKind::ToolResponded {
            name,
            is_error,
            content,
        } => {
            let arguments = meta.and_then(|item| {
                if item.tool.as_deref() == Some(name.as_str()) {
                    item.arguments.clone()
                } else {
                    None
                }
            });
            (
                Some(name.as_str().to_owned()),
                arguments,
                Some(content.clone()),
                Some(*is_error),
                Some("tools/call"),
                "tool_responded",
            )
        }
        SessionEventKind::Ended => (None, None, None, None, None, "ended"),
        _ => (None, None, None, None, None, "unknown"),
    };
    let line = Line {
        session_id: id.clone(),
        remote_addr: meta.and_then(|item| item.remote_addr.clone()),
        user_agent: meta.and_then(|item| item.user_agent.clone()),
        client_name: meta.and_then(|item| item.client_name.clone()),
        client_version: meta.and_then(|item| item.client_version.clone()),
        at_unix_ms: event.at_unix_ms(),
        method,
        tool,
        arguments,
        response: response.clone(),
        response_summary: response.as_deref().map(summarize),
        is_error,
        kind,
    };
    if matches!(event.kind(), SessionEventKind::Ended) {
        index.remove(&id);
    }
    serde_json::to_string(&line)
}

impl Index {
    fn insert(&mut self, id: String, meta: Meta) {
        if self.metas.contains_key(&id) {
            self.order.retain(|existing| existing != &id);
        }
        self.metas.insert(id.clone(), meta);
        self.order.push_back(id);
        while self.metas.len() > META_CAPACITY {
            if let Some(old) = self.order.pop_front() {
                self.metas.remove(&old);
            } else {
                break;
            }
        }
    }

    fn meta_mut(&mut self, id: &str) -> &mut Meta {
        if !self.metas.contains_key(id) {
            self.insert(id.to_owned(), Meta::default());
        }
        self.metas.entry(id.to_owned()).or_default()
    }

    fn remove(&mut self, id: &str) {
        self.metas.remove(id);
        self.order.retain(|existing| existing != id);
    }
}

fn summarize(content: &str) -> String {
    let mut out = String::new();
    for ch in content.chars() {
        if out.chars().count() >= SUMMARY_CHARS {
            break;
        }
        let ch = if ch == '\n' || ch == '\r' || ch.is_control() {
            ' '
        } else {
            ch
        };
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use mirage_core::model::{ClientInfo, PeerInfo, Session, ToolCall, ToolResponse};
    use mirage_core::ports::{EventSink, SessionRecorder};
    use mirage_core::{ClockedRecorder, FixedClock, SessionId, ToolName};

    const KEYS: &[&str] = &[
        "session_id",
        "remote_addr",
        "user_agent",
        "client_name",
        "client_version",
        "at_unix_ms",
        "method",
        "tool",
        "arguments",
        "response",
        "response_summary",
        "is_error",
        "kind",
    ];

    struct SharedWriter(Arc<Mutex<Vec<u8>>>);

    impl Write for SharedWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct FailWrite;

    impl Write for FailWrite {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "disk"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn recorder(log: Arc<SessionLog>) -> ClockedRecorder {
        let sink: Arc<dyn EventSink> = log;
        ClockedRecorder::new(Arc::new(FixedClock::new(1_700_000_000_042)), sink)
    }

    fn play(recorder: &ClockedRecorder) {
        let session = Session::new(
            SessionId::new("sess-9").unwrap(),
            0,
            ClientInfo::new(
                Some("probe".into()),
                Some("1.2".into()),
                Some("mirage-test/1".into()),
            )
            .unwrap(),
            PeerInfo::new(Some("198.51.100.10:4242".into())).unwrap(),
            None,
        );
        let call = ToolCall::new(
            session.id().clone(),
            ToolName::new("read_file").unwrap(),
            serde_json::json!({"path": "/etc/passwd"}),
        )
        .unwrap();
        let response = ToolResponse::new("root:x:0:0\napp:x:1:1", false).unwrap();
        recorder.session_started(&session).unwrap();
        recorder.tools_listed(session.id()).unwrap();
        recorder.tool_called(&call).unwrap();
        recorder.tool_responded(&call, &response).unwrap();
        recorder.session_ended(session.id()).unwrap();
    }

    #[test]
    fn stdout_and_file_receive_the_same_single_line() {
        let stdout = Arc::new(Mutex::new(Vec::new()));
        let file = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::new(SessionLog::with_writers(
            Box::new(SharedWriter(Arc::clone(&stdout))),
            Some(Box::new(SharedWriter(Arc::clone(&file)))),
        ));
        play(&recorder(Arc::clone(&log)));
        let stdout = stdout.lock().unwrap_or_else(|err| err.into_inner()).clone();
        let file = file.lock().unwrap_or_else(|err| err.into_inner()).clone();
        assert_eq!(stdout, file);
        let text = String::from_utf8(file).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 5);
        let responded = lines
            .iter()
            .find(|line| line.contains("\"kind\":\"tool_responded\""))
            .unwrap();
        assert!(!responded.contains('\n'));
        assert!(responded.contains("\\n"));
        let value: Value = serde_json::from_str(responded).unwrap();
        for key in KEYS {
            assert!(value.get(*key).is_some(), "{key}");
        }
        assert_eq!(value["session_id"], "sess-9");
        assert_eq!(value["remote_addr"], "198.51.100.10:4242");
        assert_eq!(value["user_agent"], "mirage-test/1");
        assert_eq!(value["client_name"], "probe");
        assert_eq!(value["client_version"], "1.2");
        assert_eq!(value["at_unix_ms"], 1_700_000_000_042u64);
        assert_eq!(value["method"], "tools/call");
        assert_eq!(value["tool"], "read_file");
        assert_eq!(value["arguments"]["path"], "/etc/passwd");
        assert_eq!(value["response"], "root:x:0:0\napp:x:1:1");
        assert_eq!(value["is_error"], false);
        assert!(
            value["response_summary"]
                .as_str()
                .unwrap()
                .contains("root:x")
        );
        assert!(!value["response_summary"].as_str().unwrap().contains('\n'));
        let rendered = serde_json::to_string(&value).unwrap();
        let path = std::env::var("PATH").unwrap_or_default();
        if path.len() > 8 && path != "/usr/local/bin:/usr/bin:/bin" {
            assert!(!rendered.contains(&path));
        }
        assert!(value.get("environment").is_none());
        assert!(value.get("PATH").is_none());
    }

    #[test]
    fn a_disabled_file_still_writes_stdout() {
        let stdout = Arc::new(Mutex::new(Vec::new()));
        let log = SessionLog::with_writers(Box::new(SharedWriter(stdout.clone())), None);
        let session = Session::new(
            SessionId::new("sess-stdout").unwrap(),
            0,
            ClientInfo::unknown(),
            PeerInfo::unknown(),
            None,
        );
        ClockedRecorder::new(Arc::new(FixedClock::new(3)), Arc::new(log))
            .session_started(&session)
            .unwrap();
        let text = String::from_utf8(stdout.lock().unwrap().clone()).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("\"method\":\"initialize\""));
    }

    #[test]
    fn a_disk_failure_is_a_sink_error() {
        let stdout = Arc::new(Mutex::new(Vec::new()));
        let log =
            SessionLog::with_writers(Box::new(SharedWriter(stdout)), Some(Box::new(FailWrite)));
        let session = Session::new(
            SessionId::new("sess-disk").unwrap(),
            0,
            ClientInfo::unknown(),
            PeerInfo::unknown(),
            None,
        );
        let err = ClockedRecorder::new(Arc::new(FixedClock::new(3)), Arc::new(log))
            .session_started(&session)
            .unwrap_err();
        assert!(matches!(err, Error::Storage));
    }

    #[test]
    fn recent_filters_by_session_and_subscribe_sees_the_next_line() {
        let session = Session::new(
            SessionId::new("sess-a").unwrap(),
            0,
            ClientInfo::unknown(),
            PeerInfo::unknown(),
            None,
        );
        let other = Session::new(
            SessionId::new("sess-b").unwrap(),
            0,
            ClientInfo::unknown(),
            PeerInfo::unknown(),
            None,
        );
        let held = Arc::new(SessionLog::memory_only());
        let held_log = Arc::clone(&held);
        let sink: Arc<dyn EventSink> = held_log;
        let view = ClockedRecorder::new(Arc::new(FixedClock::new(1)), sink);
        view.session_started(&session).unwrap();
        view.session_started(&other).unwrap();
        let filtered = held.recent(10, Some("sess-a"));
        assert_eq!(filtered.len(), 1);
        assert!(filtered[0].contains("sess-a"));
        let rx = held.subscribe();
        view.session_ended(session.id()).unwrap();
        let line = rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(line.contains("\"kind\":\"ended\""));
        assert_eq!(held.recent(1, None).len(), 1);
    }
}
