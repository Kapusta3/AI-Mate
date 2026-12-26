use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::Duration,
};

pub struct Call {
    pub req: Value,
    pub reply: SyncSender<Value>,
}
pub struct Host {
    pub calls: Receiver<Call>,
    pub plugins: crate::extensions::Extensions,
    pub path: PathBuf,
    token: String,
}
fn serve(stream: TcpStream, token: &str, tx: &SyncSender<Call>) -> Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut reader = BufReader::new(&stream);
    let mut writer = &stream;
    loop {
        let mut line = Vec::new();
        let n = reader.by_ref().take(262145).read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        ensure!(line.last() == Some(&b'\n') && n <= 262144, "request limit");
        let req: Value = serde_json::from_slice(&line)?;
        ensure!(
            req["v"] == 1 && req["token"].as_str() == Some(token),
            "authentication"
        );
        let (tx_reply, rx) = mpsc::sync_channel(1);
        let id = req["requestId"].clone();
        let response = if tx
            .try_send(Call {
                req,
                reply: tx_reply,
            })
            .is_err()
        {
            json!({"error":"busy"})
        } else {
            rx.recv_timeout(Duration::from_secs(15))?
        };
        let mut line = serde_json::to_vec(
            &json!({"v":1,"requestId":id,"result":response.get("result"),"error":response.get("error")}),
        )?;
        line.push(b'\n');
        writer.write_all(&line)?;
    }
    Ok(())
}
impl Host {
    pub fn start(root: &Path) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(|e| anyhow::anyhow!("{e}"))?;
        let token = secret
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let session_path = root.join(".ai-mate-session.json");
        crate::project::save(
            &session_path,
            &json!({"v":1,"port":port,"token":token,"pid":std::process::id()}),
        )?;
        let (tx, calls) = mpsc::sync_channel(64);
        let active = Arc::new(AtomicUsize::new(0));
        let key = token.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                if active.load(Ordering::Relaxed) >= 32 {
                    continue;
                }
                active.fetch_add(1, Ordering::Relaxed);
                let active = active.clone();
                let key = key.clone();
                let tx = tx.clone();
                thread::spawn(move || {
                    let _ = serve(stream, &key, &tx);
                    active.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        let mut host = Self {
            calls,
            plugins: Default::default(),
            path: session_path,
            token,
        };
        host.plugins.sync(root, &host.path);
        Ok(host)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if crate::project::read(&self.path).is_ok_and(|v| v["token"] == self.token) {
            let _ = fs::remove_file(&self.path);
        }
    }
}
