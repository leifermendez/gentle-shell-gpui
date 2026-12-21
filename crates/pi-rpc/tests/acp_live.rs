//! Live probe of the external-agent transport against the real
//! `cursor-agent acp`: `initialize`, then `session/new` in an empty temporary
//! folder. It sends no prompt, so it spends nothing.
//!
//! `#[ignore]` by default: it needs Cursor Agent installed and signed in.
//!
//! ```text
//! cargo test -p pi-rpc --test acp_live -- --ignored --nocapture
//! ```
//!
//! `CURSOR_AGENT_BIN` picks the binary; otherwise `cursor-agent` on the PATH.

use std::time::Duration;

use gentle_core::acp;
use pi_rpc::acp::{AcpProcess, AcpSpec, RequestError};

#[test]
#[ignore = "needs a signed-in cursor-agent"]
fn cursor_agent_opens_a_session_with_mode_and_model_pickers() {
    let program = std::env::var_os("CURSOR_AGENT_BIN")
        .map(Into::into)
        .or_else(|| pi_rpc::find_program("cursor-agent"))
        .expect("cursor-agent on the PATH or CURSOR_AGENT_BIN");
    let folder = std::env::temp_dir().join(format!("acp-live-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (agent, _incoming) = AcpProcess::spawn(&AcpSpec {
        program,
        args: vec!["--trust".into(), "acp".into()],
        cwd: folder.clone(),
        env: Vec::new(),
    })
    .unwrap();

    let init = pollster::block_on(agent.request(
        "initialize",
        acp::initialize_params("BBC Shell probe", env!("CARGO_PKG_VERSION")),
    ))
    .expect("initialize");
    let info = acp::parse_initialize(&init);
    eprintln!("auth methods: {:?}", info.auth_methods);
    assert!(info.auth_methods.iter().any(|m| m.id == "cursor_login"));

    let opened = pollster::block_on(agent.request(
        "session/new",
        acp::new_session_params(&folder.to_string_lossy()),
    ));
    let session = match opened {
        Ok(result) => acp::parse_new_session(&result).expect("a session id"),
        Err(RequestError::Rpc(error)) if error.is_auth_required() => {
            panic!("cursor-agent is not signed in: run `cursor-agent login`")
        }
        Err(error) => panic!("session/new failed: {error}"),
    };
    let mode = session.option("mode").expect("a mode picker");
    let model = session.option("model").expect("a model picker");
    eprintln!(
        "session {} · mode {} · model {:?} of {}",
        session.id,
        mode.current,
        model.current_name(),
        model.choices.len()
    );
    assert!(mode.choices.iter().any(|c| c.value == "plan"));

    let set = pollster::block_on(agent.request(
        "session/set_config_option",
        acp::set_config_params(&session.id, "mode", "plan"),
    ))
    .expect("set_config_option");
    let options = acp::parse_config_options(&set);
    eprintln!(
        "after set: {:?}",
        options
            .iter()
            .map(|o| (&o.id, &o.current))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        options
            .iter()
            .find(|o| o.id == "mode")
            .map(|o| o.current.as_str()),
        Some("plan")
    );

    agent.shutdown(Duration::from_millis(500));
    let _ = std::fs::remove_dir_all(&folder);
}
