use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gentle_core::acp::ToolStatus;
use gentle_core::acp::agents;
use gentle_core::acp::conversation::{Entry, Phase};

use super::render::{diff_counts, usage_percent};
use super::start::{Started, start_within, stderr_until_closed};
use super::{AcpView, Status};
use crate::shared::pane::RunInTerminal;

/// A folder of its own under the temp dir, removed by the caller.
fn temp_dir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gs-acp-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A stand-in `cursor-agent`: `status` says whether it is `signed_in`;
/// `acp` answers `initialize` and `session/new` (`mode` and `model`), streams
/// "Hola" for a prompt, asks permission for a tool call, then reports it
/// done and ends the turn. It refuses option changes while `dir/reject`
/// exists, dies on a prompt while `dir/die` exists, and answers a prompt
/// "authentication required" while `dir/expired` exists. Every line it
/// reads is logged to `dir/log`.
fn stand_in(dir: &Path, signed_in: bool) -> PathBuf {
    let script = format!(
        r#"#!/bin/sh
case "$1" in
  status) echo '{{"isAuthenticated":{signed_in}}}' ;;
  acp)
    while IFS= read -r line; do
      printf '%s\n' "$line" >> "{log}"
      id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
      case "$line" in
        *'"method":"initialize"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":1}}}}\n' "$id" ;;
        *'"method":"session/new"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"sessionId":"s1","configOptions":[{{"id":"mode","name":"Mode","type":"select","currentValue":"agent","options":[{{"value":"agent","name":"Agent"}},{{"value":"plan","name":"Plan"}}]}},{{"id":"model","name":"Model","type":"select","currentValue":"auto","options":[{{"value":"auto","name":"Auto"}},{{"value":"fast","name":"Fast"}}]}}]}}}}\n' "$id" ;;
        *'"method":"session/set_config_option"'*)
          if [ -f "{reject}" ]; then printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32602,"message":"mode unavailable"}}}}\n' "$id"
          else printf '{{"jsonrpc":"2.0","id":%s,"result":{{}}}}\n' "$id"; fi ;;
        *'"method":"session/prompt"'*)
          if [ -f "{die}" ]; then exit 1; fi
          if [ -f "{expired}" ]; then printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"Authentication required"}}}}\n' "$id"; continue; fi
          printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"Hola"}}}}}}}}\n'
          printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"tool_call","toolCallId":"t1","title":"Run tests","kind":"execute","status":"pending"}}}}}}\n'
          printf '{{"jsonrpc":"2.0","id":"p-1","method":"session/request_permission","params":{{"sessionId":"s1","toolCall":{{"toolCallId":"t1","title":"Run tests"}},"options":[{{"optionId":"allow","name":"Allow","kind":"allow_once"}},{{"optionId":"reject","name":"Reject","kind":"reject_once"}}]}}}}\n'
          IFS= read -r answer; printf '%s\n' "$answer" >> "{log}"
          printf '{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"s1","update":{{"sessionUpdate":"tool_call_update","toolCallId":"t1","status":"completed"}}}}}}\n'
          printf '{{"jsonrpc":"2.0","id":%s,"result":{{"stopReason":"end_turn"}}}}\n' "$id" ;;
      esac
    done ;;
esac
"#,
        log = dir.join("log").display(),
        reject = dir.join("reject").display(),
        die = dir.join("die").display(),
        expired = dir.join("expired").display()
    );
    let program = dir.join("cursor-agent");
    std::fs::write(&program, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    program
}

/// Run the tab until `done` holds of it; its agent answers from real
/// threads, so this waits for them, up to a deadline.
fn settle(
    view: &gpui::Entity<AcpView>,
    cx: &mut gpui_kit::VisualTestContext,
    done: impl Fn(&AcpView) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if view.read_with(cx, |view, _| done(view)) || std::time::Instant::now() > deadline {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn log(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("log")).unwrap_or_default()
}

fn tab(
    program: PathBuf,
    cwd: PathBuf,
    cx: &mut gpui::TestAppContext,
) -> (gpui::Entity<AcpView>, gpui_kit::AnyWindowHandle) {
    cx.update(gpui_kit::init);
    let opening = cx.update(|cx| {
        gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |window, cx| {
            gpui_kit::AppContext::new(cx, |cx| {
                AcpView::with_program(agents::cursor(), cwd, Some(program), window, cx)
            })
        })
    });
    let (window, view) = cx.foreground_executor().block_test(opening).unwrap();
    (view, window)
}

#[cfg(unix)]
#[gpui::test]
fn a_turn_streams_asks_permission_and_ends(cx: &mut gpui::TestAppContext) {
    let dir = temp_dir("turn");
    let program = stand_in(&dir, true);
    cx.executor().allow_parking();
    let (view, window) = tab(program, dir.clone(), cx);
    let cx = &mut gpui_kit::VisualTestContext::from_window(window, cx);
    settle(&view, cx, |view| view.status != Status::Starting);
    view.read_with(cx, |view, _| {
        assert_eq!(view.status, Status::Ready);
        assert_eq!(
            view.title().as_ref(),
            format!("Cursor · {}", dir.file_name().unwrap().to_string_lossy())
        );
        assert_eq!(
            view.chat.option("mode").map(|o| o.current.as_str()),
            Some("agent")
        );
    });
    assert!(log(&dir).contains(r#""method":"session/new""#));

    view.update_in(cx, |view, window, cx| {
        view.choose("mode", "plan", cx);
        view.composer.update(cx, |input, cx| {
            input.set_value("corre los tests", window, cx)
        });
        view.submit(window, cx);
    });
    settle(&view, cx, |view| view.chat.phase == Phase::Asking);
    view.read_with(cx, |view, _| {
        assert_eq!(view.chat.phase, Phase::Asking);
        assert_eq!(
            view.chat.permission().map(|p| p.title.as_str()),
            Some("Run tests")
        );
        assert_eq!(
            view.chat.option("mode").map(|o| o.current.as_str()),
            Some("plan")
        );
    });
    assert!(log(&dir).contains(r#""configId":"mode""#));
    assert!(log(&dir).contains(r#""text":"corre los tests""#));

    view.update(cx, |view, cx| view.allow("allow", cx));
    settle(&view, cx, |view| view.chat.phase == Phase::Idle);
    view.read_with(cx, |view, _| {
        assert_eq!(view.chat.phase, Phase::Idle);
        assert_eq!(view.chat.entries[0], Entry::User("corre los tests".into()));
        assert_eq!(view.chat.entries[1], Entry::Agent("Hola".into()));
        let Entry::Tool(call) = &view.chat.entries[2] else {
            panic!("{:?}", view.chat.entries)
        };
        assert_eq!(call.status, ToolStatus::Completed);
        assert_eq!(view.chat.entries.len(), 3);
        assert!(view.markdown[1].is_some(), "the answer renders as Markdown");
    });
    assert!(
        log(&dir).contains(r#"{"outcome":{"optionId":"allow","outcome":"selected"}}"#)
            || log(&dir).contains(r#"{"outcome":{"outcome":"selected","optionId":"allow"}}"#)
    );

    view.update(cx, |view, _| view.process = None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[gpui::test]
fn an_agent_that_dies_on_start_shows_what_it_printed(cx: &mut gpui::TestAppContext) {
    let dir = temp_dir("dies");
    let program = dir.join("cursor-agent");
    std::fs::write(
        &program,
        "#!/bin/sh\ncase \"$1\" in\n  status) echo '{\"isAuthenticated\":true}' ;;\n  acp) echo 'fatal: config file is broken' >&2; exit 3 ;;\nesac\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    cx.executor().allow_parking();
    for _ in 0..5 {
        let (view, window) = tab(program.clone(), dir.clone(), cx);
        let cx = &mut gpui_kit::VisualTestContext::from_window(window, cx);
        settle(&view, cx, |view| view.status != Status::Starting);
        view.read_with(cx, |view, _| {
            let Status::Failed(message) = &view.status else {
                panic!("{:?}", view.status)
            };
            assert!(
                message.contains("fatal: config file is broken"),
                "{message}"
            );
        });
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// An agent that runs but never answers fails the start instead of leaving
/// the tab on "Starting": at `initialize`, and at `session/new`.
#[cfg(unix)]
#[test]
fn an_agent_that_never_answers_fails_the_start() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = temp_dir("silent");
    let program = dir.join("cursor-agent");
    let initialized = r#"IFS= read -r line; printf '{"jsonrpc":"2.0","id":1,"result":{}}\n';"#;
    for before in ["", initialized] {
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\ncase \"$1\" in\n  status) echo '{{\"isAuthenticated\":true}}' ;;\n  acp) {before} echo 'waiting for the network' >&2; cat >/dev/null ;;\nesac\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let begun = std::time::Instant::now();
        let started = smol::block_on(start_within(
            agents::cursor(),
            dir.clone(),
            Some(program.clone()),
            std::time::Duration::from_secs(1),
        ));
        assert!(begun.elapsed() < std::time::Duration::from_secs(10));
        let Started::Failed(message) = started else {
            panic!("the start did not fail");
        };
        assert!(message.contains("did not answer within 1 s"), "{message}");
        assert!(message.contains("waiting for the network"), "{message}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[gpui::test]
fn signing_in_types_the_agents_login_in_a_terminal(cx: &mut gpui::TestAppContext) {
    let dir = temp_dir("sign-in");
    let program = stand_in(&dir, false);
    let asked: Rc<RefCell<Vec<RunInTerminal>>> = Rc::default();
    let seen = asked.clone();
    cx.update(|cx| {
        cx.on_action(move |action: &RunInTerminal, _| seen.borrow_mut().push(action.clone()));
    });
    cx.executor().allow_parking();
    let (view, window) = tab(program.clone(), dir.clone(), cx);
    let cx = &mut gpui_kit::VisualTestContext::from_window(window, cx);
    settle(&view, cx, |view| view.status != Status::Starting);
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.status,
            Status::SignedOut {
                program: program.clone()
            }
        );
        assert!(view.process.is_none(), "nothing runs until signed in");
    });
    assert_eq!(log(&dir), "", "never started as a server");
    view.update_in(cx, |view, window, cx| view.sign_in(window, cx));
    cx.run_until_parked();
    assert_eq!(
        *asked.borrow(),
        [RunInTerminal {
            cwd: dir.clone(),
            command: format!("{} login", program.display()),
        }]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[gpui::test]
fn a_refused_option_change_goes_back(cx: &mut gpui::TestAppContext) {
    let dir = temp_dir("refused");
    let program = stand_in(&dir, true);
    std::fs::write(dir.join("reject"), "").unwrap();
    cx.executor().allow_parking();
    let (view, window) = tab(program, dir.clone(), cx);
    let cx = &mut gpui_kit::VisualTestContext::from_window(window, cx);
    settle(&view, cx, |view| view.status != Status::Starting);
    view.update(cx, |view, cx| {
        view.choose("mode", "plan", cx);
        view.choose("model", "fast", cx);
    });
    settle(&view, cx, |view| {
        view.chat.option("mode").map(|o| o.current.as_str()) == Some("agent")
            && view.chat.option("model").map(|o| o.current.as_str()) == Some("auto")
    });
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.chat.option("mode").map(|o| o.current.as_str()),
            Some("agent")
        );
        assert_eq!(
            view.chat.option("model").map(|o| o.current.as_str()),
            Some("auto")
        );
        assert!(
            matches!(view.chat.entries.last(), Some(Entry::Notice(n)) if n.contains("mode unavailable")),
            "{:?}",
            view.chat.entries
        );
    });
    view.update(cx, |view, _| view.process = None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn usage_reads_as_a_percent_even_for_huge_counts() {
    assert_eq!(usage_percent(50, 200), 25);
    assert_eq!(usage_percent(u64::MAX, u64::MAX), 100);
    assert_eq!(usage_percent(10, 0), 100);
}

#[test]
fn diff_counts_count_repeated_lines() {
    assert_eq!(diff_counts(Some("a\n}\n"), "a\n}\n}\n"), (0, 1));
    assert_eq!(diff_counts(None, "x\nx\n"), (0, 2));
    assert_eq!(diff_counts(Some("a\nb\n"), "a\nc\n"), (1, 1));
}

#[cfg(unix)]
#[gpui::test]
fn an_agent_that_dies_mid_turn_ends_the_turn(cx: &mut gpui::TestAppContext) {
    let dir = temp_dir("mid-turn");
    let program = stand_in(&dir, true);
    std::fs::write(dir.join("die"), "").unwrap();
    cx.executor().allow_parking();
    let (view, window) = tab(program, dir.clone(), cx);
    let cx = &mut gpui_kit::VisualTestContext::from_window(window, cx);
    settle(&view, cx, |view| view.status != Status::Starting);
    view.update_in(cx, |view, window, cx| {
        view.composer
            .update(cx, |input, cx| input.set_value("hola", window, cx));
        view.submit(window, cx);
    });
    settle(&view, cx, |view| {
        view.chat.phase == Phase::Idle && matches!(view.status, Status::Exited(_))
    });
    view.read_with(cx, |view, _| {
        assert_eq!(view.status, Status::Exited(Some(1)));
        assert_eq!(view.chat.phase, Phase::Idle, "no spinner for a dead agent");
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[gpui::test]
fn a_session_that_expires_mid_use_asks_to_sign_in_again(cx: &mut gpui::TestAppContext) {
    let dir = temp_dir("expired");
    let program = stand_in(&dir, true);
    std::fs::write(dir.join("expired"), "").unwrap();
    cx.executor().allow_parking();
    let (view, window) = tab(program.clone(), dir.clone(), cx);
    let cx = &mut gpui_kit::VisualTestContext::from_window(window, cx);
    settle(&view, cx, |view| view.status != Status::Starting);
    view.update_in(cx, |view, window, cx| {
        view.composer
            .update(cx, |input, cx| input.set_value("hola", window, cx));
        view.submit(window, cx);
    });
    settle(&view, cx, |view| view.status != Status::Ready);
    // The agent's exit, which follows, must not replace the sign-in card.
    for _ in 0..50 {
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.status,
            Status::SignedOut {
                program: program.clone()
            }
        );
        assert_eq!(view.chat.phase, Phase::Idle);
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_flood_of_stderr_stops_at_the_deadline_with_the_last_lines() {
    let (tx, rx) = async_channel::unbounded();
    let flooding = std::thread::spawn(move || {
        for n in 0.. {
            let line = pi_rpc::acp::AcpIncoming::Stderr(format!("line {n}"));
            if tx.send_blocking(line).is_err() {
                return;
            }
        }
    });
    let started = std::time::Instant::now();
    let said = stderr_until_closed(&rx, started + std::time::Duration::from_millis(100));
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(said.len(), 6, "{said:?}");
    drop(rx);
    flooding.join().unwrap();
}
