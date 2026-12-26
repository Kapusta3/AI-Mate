use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn core_round_trip() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mate-desktop"))
        .arg("--core")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    for (request, expected) in [
        (json!({"method":"status"}), json!({"result":"ready"})),
        (
            json!({"method":"send","text":" Привет! "}),
            json!({"result":"accepted","text":"Привет!"}),
        ),
        (
            json!({"method":"send","text":"  "}),
            json!({"result":"invalid"}),
        ),
        (json!({"method":"bad"}), json!({"result":"invalid"})),
        (
            json!({"method":"send","text":"Два"}),
            json!({"result":"accepted","text":"Два"}),
        ),
        (
            json!({"method":"history"}),
            json!({"result":"history","messages":["Привет!","Два"]}),
        ),
    ] {
        writeln!(input, "{request}").unwrap();
        let mut line = String::new();
        output.read_line(&mut line).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), expected);
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}
