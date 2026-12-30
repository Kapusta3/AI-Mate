use mate_memory_api::{AfterReply, Prepared, Request, PROTOCOL};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdout, Command, Stdio};
use uuid::Uuid;

struct Client(Child, BufReader<ChildStdout>);
impl Client {
    fn new(profile: &std::path::Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_mate-memory"))
            .arg(PROTOCOL)
            .env("APPDATA", profile)
            .env("HOME", profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        Self(child, BufReader::new(out))
    }
    fn ask(&mut self, req: Request) -> Result<Value, String> {
        writeln!(
            self.0.stdin.as_mut().unwrap(),
            "{}",
            serde_json::to_string(&req).unwrap()
        )
        .unwrap();
        let mut line = String::new();
        self.1.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn read(&mut self) -> Value {
        self.ask(Request::Edit {
            action: "read".into(),
            revision: None,
            data: None,
            file: None,
        })
        .unwrap()
    }
    fn close(mut self) {
        drop(self.0.stdin.take());
        assert!(self.0.wait().unwrap().success());
    }
}

#[test]
fn isolated_graph_restarts_rejects_stale_writes_and_defers_capture() {
    let dir = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let mut client = Client::new(&dir);
    let mut view = client.read();
    view["data"]["settings"]["capture"] = true.into();
    view["data"]["settings"]["enabled"] = true.into();
    let save = || Request::Edit {
        action: "save".into(),
        revision: Some(serde_json::from_value(view["revision"].clone()).unwrap()),
        data: Some(view["data"].clone()),
        file: None,
    };
    client.ask(save()).unwrap();
    assert!(client.ask(save()).is_err());
    let prepared: Prepared = serde_json::from_value(
        client
            .ask(Request::Prepare {
                text: "Запомни: Мой город Омск".into(),
                history: true,
                fresh: true,
            })
            .unwrap(),
    )
    .unwrap();
    assert!(prepared.readable);
    let AfterReply::Capture(generation, body) = prepared.action else {
        panic!("capture was not scheduled")
    };
    assert_eq!(client.read()["data"]["nodes"].as_array().unwrap().len(), 0);
    client.ask(Request::Capture { generation, body }).unwrap();
    client.close();

    let mut restarted = Client::new(&dir);
    assert_eq!(
        restarted.read()["data"]["nodes"].as_array().unwrap().len(),
        1
    );
    let context = restarted.ask(Request::Recall("Омск".into())).unwrap();
    assert!(context.as_str().unwrap().contains("Омск"));
    restarted.close();
    std::fs::remove_dir_all(dir).unwrap();
}
