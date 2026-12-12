//! LAYER: Infrastructure
//! BigO: O(n) score:3
//! keywords: [AcpProcess, AcpIncoming, RequestError, ExternalAgent]
//! GOAL: Run an external ACP agent as a child process and carry its JSON-RPC lines.
//! The transport of an external agent tab (`odd/tasks/cursor-agent-acp.md`):
//! `cursor-agent acp` and its kind, JSON-RPC 2.0 over stdin/stdout, one
//! message per LF-terminated line. Framing and classification are
//! `gentle_core::acp`'s; this file owns the process, the reader threads and
//! the correlation of the client's numbered requests with their answers.
//!
//! Requests the agent sends that the client does not serve
//! (`gentle_core::acp::served_by_client`) are answered "method not found"
//! here, so nothing upstream can leave the agent waiting on them.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use gentle_core::acp::{self, Message, RpcError};
use serde_json::Value;

/// How to start an agent.
#[derive(Debug, Clone)]
pub struct AcpSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: Vec<(String, OsString)>,
}

/// What the agent sends that is not the answer to a client request.
#[derive(Debug, Clone)]
pub enum AcpIncoming {
    /// `session/update` and any other notification.
    Notification { method: String, params: Value },
    /// A request the client serves (`session/request_permission`); answer it
    /// with [`AcpProcess::respond`].
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    /// One diagnostic line from stderr, or a stdout line that is not JSON-RPC.
    Stderr(String),
    /// The agent exited; `None` when a signal ended it.
    Exited(Option<i32>),
}

/// Why a request got no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestError {
    /// The agent answered with an error.
    Rpc(RpcError),
    /// The agent exited, or was stopped, before answering.
    Closed,
    /// The request could not be written.
    Write(String),
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RequestError::Rpc(error) => write!(f, "{} ({})", error.message, error.code),
            RequestError::Closed => f.write_str("the agent exited before answering"),
            RequestError::Write(error) => write!(f, "could not write to the agent: {error}"),
        }
    }
}

impl std::error::Error for RequestError {}

type Answer = std::result::Result<Value, RpcError>;
type Pending = Arc<Mutex<HashMap<u64, async_channel::Sender<Answer>>>>;
type Stdin = Arc<Mutex<Option<ChildStdin>>>;

/// A running external agent.
pub struct AcpProcess {
    stdin: Stdin,
    child: Arc<Mutex<Child>>,
    pending: Pending,
    next_id: AtomicU64,
    ended: Arc<AtomicBool>,
    stopping: AtomicBool,
}

impl AcpProcess {
    /// Start the agent and its reader threads. `incoming` receives every
    /// notification, served request and stderr line, and finally `Exited`.
    pub fn spawn(spec: &AcpSpec) -> Result<(Arc<Self>, async_channel::Receiver<AcpIncoming>)> {
        let mut command = crate::command(&spec.program);
        command
            .args(&spec.args)
            .current_dir(&spec.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Its own process group, so stopping it also ends the tools it started.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        for (key, value) in &spec.env {
            command.env(key, value);
        }
        let mut child = command
            .spawn()
            .with_context(|| format!("failed to start {}", spec.program.display()))?;
        crate::job::contain(&child);
        let stdin = child.stdin.take().context("agent stdin unavailable")?;
        let stdout = child.stdout.take().context("agent stdout unavailable")?;
        let stderr = child.stderr.take().context("agent stderr unavailable")?;

        let (tx, rx) = async_channel::unbounded();
        let pending: Pending = Arc::default();
        let stdin: Stdin = Arc::new(Mutex::new(Some(stdin)));
        let child = Arc::new(Mutex::new(child));
        let ended = Arc::new(AtomicBool::new(false));
        {
            let tx = tx.clone();
            std::thread::Builder::new()
                .name("acp-stderr".into())
                .spawn(move || read_stderr(stderr, &tx))?;
        }
        {
            let (pending, stdin, child, ended) =
                (pending.clone(), stdin.clone(), child.clone(), ended.clone());
            std::thread::Builder::new()
                .name("acp-stdout".into())
                .spawn(move || {
                    read_messages(stdout, &pending, &stdin, &tx);
                    ended.store(true, Ordering::Release);
                    // Every caller still waiting gets `Closed`.
                    pending.lock().unwrap().clear();
                    let code = child.lock().unwrap().wait().ok().and_then(|s| s.code());
                    let _ = tx.send_blocking(AcpIncoming::Exited(code));
                })?;
        }
        Ok((
            Arc::new(Self {
                stdin,
                child,
                pending,
                next_id: AtomicU64::new(1),
                ended,
                stopping: AtomicBool::new(false),
            }),
            rx,
        ))
    }

    /// Send `method`; the future resolves to its result. The line is written
    /// now; the future only holds the answer's channel.
    pub fn request(
        &self,
        method: &str,
        params: Value,
    ) -> impl Future<Output = std::result::Result<Value, RequestError>> + use<> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = async_channel::bounded(1);
        self.pending.lock().unwrap().insert(id, tx);
        let written = write_line(&self.stdin, &acp::request(id, method, params));
        if written.is_err() {
            self.pending.lock().unwrap().remove(&id);
        }
        async move {
            written.map_err(|e| RequestError::Write(e.to_string()))?;
            match rx.recv().await {
                Ok(Ok(result)) => Ok(result),
                Ok(Err(error)) => Err(RequestError::Rpc(error)),
                Err(_) => Err(RequestError::Closed),
            }
        }
    }

    /// Send a notification (`session/cancel`).
    pub fn notify(&self, method: &str, params: Value) -> Result<()> {
        write_line(&self.stdin, &acp::notification(method, params))
    }

    /// Answer the agent's request `id`.
    pub fn respond(&self, id: &Value, result: Value) -> Result<()> {
        write_line(&self.stdin, &acp::response(id, result))
    }

    /// Whether the agent's stdout closed: nothing more comes.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// Close stdin (an ACP agent's request to stop), give it `grace` to exit,
    /// then end what is left of its process group. Returns at once; only the
    /// first call acts.
    pub fn shutdown(&self, grace: Duration) {
        if self.stopping.swap(true, Ordering::AcqRel) {
            return;
        }
        drop(self.stdin.lock().unwrap().take());
        let child = self.child.clone();
        let _ = std::thread::Builder::new()
            .name("acp-shutdown".into())
            .spawn(move || {
                let deadline = Instant::now() + grace;
                while Instant::now() < deadline
                    && matches!(child.lock().unwrap().try_wait(), Ok(None))
                {
                    std::thread::sleep(Duration::from_millis(20));
                }
                crate::kill_tree(&mut child.lock().unwrap());
            });
    }
}

impl Drop for AcpProcess {
    fn drop(&mut self) {
        self.shutdown(Duration::from_secs(2));
    }
}

fn write_line(stdin: &Stdin, line: &str) -> Result<()> {
    let mut guard = stdin.lock().unwrap();
    let stdin = guard
        .as_mut()
        .ok_or_else(|| anyhow!("the agent is shutting down"))?;
    stdin.write_all(line.as_bytes())?;
    stdin.write_all(b"\n")?;
    stdin.flush()?;
    Ok(())
}

/// Every stdout line until it closes: answers go to their callers, served
/// requests and notifications to the tab, other requests are refused at
/// once, and a line that is not JSON-RPC is passed on as a diagnostic.
fn read_messages(
    stdout: impl Read,
    pending: &Pending,
    stdin: &Stdin,
    tx: &async_channel::Sender<AcpIncoming>,
) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line);
        let incoming = match acp::parse_message(&text) {
            Some(Message::Response { id, result }) => {
                if let Some(waiting) = pending.lock().unwrap().remove(&id) {
                    let _ = waiting.try_send(result);
                }
                continue;
            }
            Some(Message::Request { id, method, .. }) if !acp::served_by_client(&method) => {
                let refusal = acp::error_response(&id, acp::METHOD_NOT_FOUND, "Method not found");
                let _ = write_line(stdin, &refusal);
                continue;
            }
            Some(Message::Request { id, method, params }) => {
                AcpIncoming::Request { id, method, params }
            }
            Some(Message::Notification { method, params }) => {
                AcpIncoming::Notification { method, params }
            }
            None => {
                let text = text.trim_end();
                if text.is_empty() {
                    continue;
                }
                AcpIncoming::Stderr(text.to_string())
            }
        };
        if tx.send_blocking(incoming).is_err() {
            return;
        }
    }
}

fn read_stderr(stderr: impl Read, tx: &async_channel::Sender<AcpIncoming>) {
    let mut reader = BufReader::new(stderr);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line).trim_end().to_string();
        if tx.send_blocking(AcpIncoming::Stderr(text)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A stand-in agent: `initialize` gets a result, `session/new` the
    /// auth-required error; `session/prompt` raises an update, an `fs` request
    /// and a permission request, then echoes the two answers it gets back as
    /// `echo` notifications before ending the turn; `quit` exits with 3.
    #[cfg(unix)]
    fn stand_in() -> (Arc<AcpProcess>, async_channel::Receiver<AcpIncoming>) {
        let script = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1}}\n' "$id" ;;
    *'"method":"session/new"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"Authentication required"}}\n' "$id" ;;
    *'"method":"session/prompt"'*)
      echo "agent log line on stdout"
      printf '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hi"}}}}\n'
      printf '{"jsonrpc":"2.0","id":"fs-1","method":"fs/read_text_file","params":{"sessionId":"s1","path":"/x"}}\n'
      IFS= read -r answer; printf '{"jsonrpc":"2.0","method":"echo","params":%s}\n' "$answer"
      printf '{"jsonrpc":"2.0","id":"p-1","method":"session/request_permission","params":{"sessionId":"s1","options":[]}}\n'
      IFS= read -r answer; printf '{"jsonrpc":"2.0","method":"echo","params":%s}\n' "$answer"
      printf '{"jsonrpc":"2.0","id":%s,"result":{"stopReason":"end_turn"}}\n' "$id" ;;
    *'"method":"quit"'*) echo "bye" >&2; exit 3 ;;
  esac
done"#;
        AcpProcess::spawn(&AcpSpec {
            program: "/bin/sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: std::env::temp_dir(),
            env: Vec::new(),
        })
        .unwrap()
    }

    fn next_notification(rx: &async_channel::Receiver<AcpIncoming>) -> (String, Value) {
        loop {
            match rx.recv_blocking().expect("agent still running") {
                AcpIncoming::Notification { method, params } => return (method, params),
                AcpIncoming::Stderr(_) => continue,
                other => panic!("expected a notification, got {other:?}"),
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_request_resolves_to_its_answer_and_an_error_to_its_code() {
        let (agent, _rx) = stand_in();
        let init = pollster::block_on(agent.request("initialize", json!({"protocolVersion": 1})));
        assert_eq!(init.unwrap(), json!({"protocolVersion": 1}));
        let refused = pollster::block_on(agent.request("session/new", json!({"cwd": "/"})));
        match refused {
            Err(RequestError::Rpc(error)) => assert!(error.is_auth_required(), "{error:?}"),
            other => panic!("{other:?}"),
        }
        agent.shutdown(Duration::ZERO);
    }

    #[cfg(unix)]
    #[test]
    fn updates_reach_the_tab_and_only_permission_requests_wait_for_it() {
        let (agent, rx) = stand_in();
        let turn = agent.request("session/prompt", json!({"sessionId": "s1", "prompt": []}));
        let (method, params) = next_notification(&rx);
        assert_eq!(method, "session/update");
        assert_eq!(params["update"]["content"]["text"], "Hi");
        // The `fs` request was answered by the transport, never shown.
        let (method, echoed) = next_notification(&rx);
        assert_eq!(method, "echo");
        assert_eq!(echoed["id"], "fs-1");
        assert_eq!(echoed["error"]["code"], gentle_core::acp::METHOD_NOT_FOUND);
        // The permission request waits for the tab's answer.
        let request = loop {
            match rx.recv_blocking().unwrap() {
                AcpIncoming::Request { id, method, .. } => break (id, method),
                AcpIncoming::Stderr(_) => continue,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            request,
            (json!("p-1"), "session/request_permission".to_string())
        );
        agent
            .respond(&request.0, gentle_core::acp::permission_selected("allow"))
            .unwrap();
        let (_, echoed) = next_notification(&rx);
        assert_eq!(echoed["id"], "p-1");
        assert_eq!(echoed["result"]["outcome"]["optionId"], "allow");
        assert_eq!(
            pollster::block_on(turn).unwrap(),
            json!({"stopReason": "end_turn"})
        );
        agent.shutdown(Duration::ZERO);
    }

    #[cfg(unix)]
    #[test]
    fn an_exit_ends_the_waiting_requests_and_is_reported() {
        let (agent, rx) = stand_in();
        let waiting = agent.request("quit", json!({}));
        assert!(matches!(
            pollster::block_on(waiting),
            Err(RequestError::Closed)
        ));
        let mut stderr = Vec::new();
        let code = loop {
            match rx.recv_blocking().unwrap() {
                AcpIncoming::Stderr(line) => stderr.push(line),
                AcpIncoming::Exited(code) => break code,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(code, Some(3));
        assert!(agent.ended());
        // stderr has its own reader: its last line may land after `Exited`.
        let deadline = Instant::now() + Duration::from_secs(2);
        while stderr.is_empty() && Instant::now() < deadline {
            if let Ok(AcpIncoming::Stderr(line)) = rx.try_recv() {
                stderr.push(line);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(stderr, ["bye"]);
        agent.shutdown(Duration::ZERO);
    }

    #[test]
    fn a_missing_program_is_an_error_not_a_panic() {
        let spawned = AcpProcess::spawn(&AcpSpec {
            program: "/nonexistent/cursor-agent".into(),
            args: vec!["acp".into()],
            cwd: std::env::temp_dir(),
            env: Vec::new(),
        });
        assert!(spawned.is_err());
    }
}
