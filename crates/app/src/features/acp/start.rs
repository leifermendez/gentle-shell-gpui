//! LAYER: Application
//! BigO: O(1) score:5
//! keywords: [AcpStart, ExternalAgentLaunch, SignInCheck, SessionNew]
//! GOAL: Find, check and start an external agent, then open its session, off the UI thread.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gentle_core::acp::agents::ExternalAgent;
use gentle_core::acp::{self, Session};
use pi_rpc::acp::{AcpIncoming, AcpProcess, AcpSpec, RequestError};

/// The client name the agent sees in `initialize`.
const CLIENT_NAME: &str = "BBC Shell";
/// Diagnostic lines a failure quotes from the agent's stderr.
const LAST_WORDS: usize = 6;
/// How long a failure waits for the agent's stderr reader to catch up;
/// the reader runs on its own thread and can trail the error.
const STDERR_GRACE: Duration = Duration::from_millis(500);

/// How a start ended.
pub(super) enum Started {
    /// The program is nowhere to be found.
    NotInstalled,
    /// It runs but nobody is signed in.
    SignedOut {
        program: PathBuf,
    },
    Ready {
        process: Arc<AcpProcess>,
        incoming: async_channel::Receiver<AcpIncoming>,
        session: Session,
        program: PathBuf,
    },
    Failed(String),
}

/// Start `agent` in `cwd`: `program` when given, else wherever it is
/// installed. Blocks on its status command; run it off the UI thread.
pub(super) async fn start(agent: ExternalAgent, cwd: PathBuf, program: Option<PathBuf>) -> Started {
    let Some(program) = program.or_else(|| pi_rpc::acp::locate(&agent)) else {
        return Started::NotInstalled;
    };
    if pi_rpc::acp::signed_in(&program, &agent) == Some(false) {
        return Started::SignedOut { program };
    }
    let spec = AcpSpec::serve(&agent, program.clone(), cwd.clone());
    let (process, incoming) = match AcpProcess::spawn(&spec) {
        Ok(started) => started,
        Err(error) => return Started::Failed(format!("{error:#}")),
    };
    let init = acp::initialize_params(CLIENT_NAME, env!("CARGO_PKG_VERSION"));
    if let Err(error) = process.request("initialize", init).await {
        return failed(error, program, &incoming);
    }
    let params = acp::new_session_params(&cwd.to_string_lossy());
    match process.request("session/new", params).await {
        Ok(result) => match acp::parse_new_session(&result) {
            Some(session) => Started::Ready {
                process,
                incoming,
                session,
                program,
            },
            None => Started::Failed("the agent opened no session".into()),
        },
        Err(error) => failed(error, program, &incoming),
    }
}

/// An "authentication required" answer means signed out; anything else is
/// a failure, with what the agent printed before it.
fn failed(
    error: RequestError,
    program: PathBuf,
    incoming: &async_channel::Receiver<AcpIncoming>,
) -> Started {
    if let RequestError::Rpc(rpc) = &error
        && rpc.is_auth_required()
    {
        return Started::SignedOut { program };
    }
    let tail = stderr_until_closed(incoming, Instant::now() + STDERR_GRACE);
    if tail.is_empty() {
        Started::Failed(error.to_string())
    } else {
        Started::Failed(format!("{error}\n{}", tail.join("\n")))
    }
}

/// The agent's last stderr lines, read until both of its readers have
/// ended or `deadline` passes, whichever comes first.
pub(super) fn stderr_until_closed(
    incoming: &async_channel::Receiver<AcpIncoming>,
    deadline: Instant,
) -> Vec<String> {
    let mut said = std::collections::VecDeque::with_capacity(LAST_WORDS);
    while Instant::now() < deadline {
        match incoming.try_recv() {
            Ok(AcpIncoming::Stderr(line)) if !line.trim().is_empty() => {
                if said.len() == LAST_WORDS {
                    said.pop_front();
                }
                said.push_back(line);
            }
            Ok(_) => {}
            Err(async_channel::TryRecvError::Closed) => break,
            Err(async_channel::TryRecvError::Empty) => {
                std::thread::sleep(Duration::from_millis(10))
            }
        }
    }
    said.into()
}
