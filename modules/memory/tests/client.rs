//! Exercise the real transport without accessing the installed profile.
use mate_memory_api::{client::Service, Prepared, Request};
use std::process::Command;

#[test]
fn missing_module_and_invalid_request_do_not_poison_later_calls() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut service = Service::new();
    let mut absent = Command::new(dir.join("missing.exe"));
    let prepare = || Request::Prepare {
        history: false,
        text: String::new(),
        fresh: false,
    };
    assert!(service.ask(&mut absent, prepare()).is_err());
    let mut incompatible = Command::new(env!("CARGO_BIN_EXE_mate-memory"));
    incompatible
        .arg("--unsupported")
        .stderr(std::process::Stdio::null());
    assert!(service.ask(&mut incompatible, prepare()).is_err());
    let mut worker = Command::new(env!("CARGO_BIN_EXE_mate-memory"));
    worker.env("APPDATA", &dir).env("HOME", &dir);
    let response: Prepared =
        serde_json::from_value(service.ask(&mut worker, prepare()).unwrap()).unwrap();
    assert!(response.context.is_empty());
    assert!(!response.readable);
    assert!(!response.instruction.is_empty());
    assert!(service
        .ask(
            &mut worker,
            Request::Edit {
                action: "unknown".into(),
                revision: None,
                data: None,
                file: None
            }
        )
        .is_err());
    assert!(service.ask(&mut worker, prepare()).is_ok());
    service.shutdown();
    assert!(service.ask(&mut worker, prepare()).is_err());
    assert!(!dir.exists());
}
