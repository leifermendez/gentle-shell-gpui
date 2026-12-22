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
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, anyhow};
use gentle_core::acp::agents::{self, ExternalAgent, newest_build};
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

impl AcpSpec {
    /// `agent` at `program` as an ACP server working in `cwd`, finding the
    /// tools its own shell would.
    pub fn serve(agent: &ExternalAgent, program: PathBuf, cwd: PathBuf) -> Self {
        Self {
            program,
            args: agent.acp_args.iter().map(|arg| arg.to_string()).collect(),
            cwd,
            env: vec![("PATH".into(), crate::child_path())],
        }
    }
}

/// Where `agent` is installed: on the PATH, else in its known folders. A
/// program another tool put under its name is passed over
/// ([`ExternalAgent::is_own_program`]).
pub fn locate(agent: &ExternalAgent) -> Option<PathBuf> {
    crate::find_program_where(agent.program, |program| is_own(agent, program))
        .or_else(|| locate_in(agent, &crate::home::home_dir(), std::env::consts::OS))
}

/// Whether `program`, with its links followed, is `agent`'s own.
fn is_own(agent: &ExternalAgent, program: &Path) -> bool {
    std::fs::canonicalize(program).is_ok_and(|resolved| agent.is_own_program(&resolved))
}

/// [`locate`] off the PATH: each of `agent`'s install folders under `home`;
/// a folder of builds gives its newest.
pub fn locate_in(agent: &ExternalAgent, home: &Path, os: &str) -> Option<PathBuf> {
    agent
        .install_candidates(home, os)
        .into_iter()
        .find_map(|candidate| {
            if candidate.is_file() {
                return is_own(agent, &candidate).then_some(candidate);
            }
            // Zed keeps a `<build>.lease` file beside each build folder.
            let mut builds: Vec<String> = std::fs::read_dir(&candidate)
                .ok()?
                .filter_map(|entry| {
                    let entry = entry.ok()?;
                    entry.path().is_dir().then_some(())?;
                    entry.file_name().into_string().ok()
                })
                .collect();
            let program = candidate
                .join(newest_build(&mut builds)?)
                .join("dist-package")
                .join(agent.program);
            program.is_file().then_some(program)
        })
}

/// Whether `agent` at `program` is signed in, from its status command;
/// `None` when it can't tell (an error, an older build, no answer in time).
pub fn signed_in(program: &Path, agent: &ExternalAgent) -> Option<bool> {
    let mut command = crate::command(program);
    command
        .args(agent.status_args)
        .env("PATH", crate::child_path())
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    let (ok, stdout) = crate::output_within(&mut command, Duration::from_secs(15))?;
    if !ok {
        return None;
    }
    agents::signed_in(&stdout)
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
    /// No answer came within this long.
    TimedOut(Duration),
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RequestError::Rpc(error) => write!(f, "{} ({})", error.message, error.code),
            RequestError::Closed => f.write_str("the agent exited before answering"),
            RequestError::Write(error) => write!(f, "could not write to the agent: {error}"),
            RequestError::TimedOut(limit) => {
                write!(f, "the agent did not answer within {} s", limit.as_secs())
            }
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
    #[cfg(unix)]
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

    #[test]
    fn zeds_lease_files_beside_its_builds_are_not_builds() {
        let agent = gentle_core::acp::agents::cursor();
        let home = scratch("lease");
        let registry = home.join("Library/Application Support/Zed/external_agents/registry/cursor");
        let build = "v_2026.12.10_6b6aec9c336763bd_6f844ffac613062f";
        let dist = registry.join(build).join("dist-package");
        std::fs::create_dir_all(&dist).unwrap();
        std::fs::write(dist.join("cursor-agent"), "").unwrap();
        std::fs::create_dir_all(registry.join(".tmp-github-download-Kba1jg")).unwrap();
        for file in [
            format!("{build}.lease"),
            "install.lock".into(),
            "leases.lock".into(),
        ] {
            std::fs::write(registry.join(file), "").unwrap();
        }
        assert_eq!(
            locate_in(&agent, &home, "macos"),
            Some(dist.join("cursor-agent"))
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[test]
    fn a_build_folder_reached_through_a_link_still_counts() {
        let agent = gentle_core::acp::agents::cursor();
        let home = scratch("linked-build");
        let real = home.join("builds/v_2026.12.10_ccc/dist-package");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("cursor-agent"), "").unwrap();
        let registry = home.join(".local/share/zed/external_agents/registry/cursor");
        std::fs::create_dir_all(&registry).unwrap();
        std::os::unix::fs::symlink(
            home.join("builds/v_2026.12.10_ccc"),
            registry.join("v_2026.12.10_ccc"),
        )
        .unwrap();
        assert_eq!(
            locate_in(&agent, &home, "linux"),
            Some(registry.join("v_2026.12.10_ccc/dist-package/cursor-agent"))
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn an_agent_is_found_in_its_installer_folder_then_in_zeds_newest_build() {
        let agent = gentle_core::acp::agents::cursor();
        let home = scratch("locate");
        assert_eq!(locate_in(&agent, &home, "linux"), None);

        let registry = home.join(".local/share/zed/external_agents/registry/cursor");
        for build in ["v_2026.11.01_aaa", "v_2026.12.10_bbb"] {
            let dist = registry.join(build).join("dist-package");
            std::fs::create_dir_all(&dist).unwrap();
            std::fs::write(dist.join("cursor-agent"), "").unwrap();
        }
        std::fs::create_dir_all(registry.join("tmp")).unwrap();
        assert_eq!(
            locate_in(&agent, &home, "linux"),
            Some(registry.join("v_2026.12.10_bbb/dist-package/cursor-agent"))
        );

        let own = home.join(".local/bin");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("cursor-agent"), "").unwrap();
        assert_eq!(
            locate_in(&agent, &home, "linux"),
            Some(own.join("cursor-agent")),
            "its own installer wins"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Grok Build links its own program as `~/.local/bin/cursor-agent`.
    #[cfg(unix)]
    #[test]
    fn another_tools_link_under_the_agents_name_is_passed_over() {
        let agent = gentle_core::acp::agents::cursor();
        let home = scratch("impostor");
        let other = home.join("agent-host-2.0.25");
        std::fs::write(&other, "").unwrap();
        let link = home.join(".local/bin/cursor-agent");
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&other, &link).unwrap();
        assert_eq!(locate_in(&agent, &home, "linux"), None);

        let dist = home
            .join(".local/share/zed/external_agents/registry/cursor/v_2026.12.15_aaa/dist-package");
        std::fs::create_dir_all(&dist).unwrap();
        std::fs::write(dist.join("cursor-agent"), "").unwrap();
        assert_eq!(
            locate_in(&agent, &home, "linux"),
            Some(dist.join("cursor-agent"))
        );

        // Cursor's own installer links its versioned build.
        let build = home.join(".local/share/cursor-agent/versions/2026.12.15-99da7c2");
        std::fs::create_dir_all(&build).unwrap();
        std::fs::write(build.join("cursor-agent"), "").unwrap();
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(build.join("cursor-agent"), &link).unwrap();
        assert_eq!(locate_in(&agent, &home, "linux"), Some(link));
        let _ = std::fs::remove_dir_all(&home);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pi-rpc-acp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_agent_starts_as_an_acp_server_with_the_merged_path() {
        let agent = gentle_core::acp::agents::cursor();
        let spec = AcpSpec::serve(&agent, "/opt/cursor-agent".into(), "/work".into());
        assert_eq!(spec.program, PathBuf::from("/opt/cursor-agent"));
        assert_eq!(spec.args, ["acp"]);
        assert_eq!(spec.cwd, PathBuf::from("/work"));
        assert_eq!(
            spec.env,
            [("PATH".to_string(), crate::child_path())],
            "it finds the tools its own shell would"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_sign_in_state_comes_from_the_status_command() {
        let dir = scratch("status");
        let program = dir.join("agent");
        let write = |body: &str| {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::write(&program, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        let agent = gentle_core::acp::agents::cursor();
        write(r#"[ "$1 $2 $3" = "status --format json" ] && echo '{"isAuthenticated":true}'"#);
        assert_eq!(signed_in(&program, &agent), Some(true));
        write(r#"echo '{"isAuthenticated":false}'"#);
        assert_eq!(signed_in(&program, &agent), Some(false));
        write("echo 'Not logged in'; exit 1");
        assert_eq!(signed_in(&program, &agent), None, "it can't tell");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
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
