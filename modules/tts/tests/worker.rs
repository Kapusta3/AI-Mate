use mate_contracts::{speech::SpeechCommand, Voice};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn silent_session_stops_on_disconnect() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mate-tts"))
        .arg("--serve")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    let voice = Voice {
        enabled: false,
        ..Default::default()
    };
    for cmd in [
        SpeechCommand::Configure(voice.clone()),
        SpeechCommand::Start(voice, None),
        SpeechCommand::Push("раз\nдва".into()),
        SpeechCommand::Finish("ответ".into()),
        SpeechCommand::Cancel,
    ] {
        writeln!(pipe, "{}", serde_json::to_string(&cmd).unwrap()).unwrap();
    }
    drop(pipe);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
}
