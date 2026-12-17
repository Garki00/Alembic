use super::*;
use rmcp::{
    RoleClient,
    service::{RxJsonRpcMessage, TxJsonRpcMessage},
    transport::Transport,
};
use std::io;
use tokio::sync::mpsc;

type Incoming = RxJsonRpcMessage<RoleClient>;
type Outgoing = TxJsonRpcMessage<RoleClient>;
const LIMIT: usize = 4 * 1024 * 1024;
fn closed() -> io::Error {
    io::Error::other("MCP 服务已断开")
}
enum Sender {
    Http(reqwest::Client, reqwest::Url, reqwest::header::HeaderMap),
    #[cfg(windows)]
    Process(mpsc::Sender<Vec<u8>>),
}
pub(super) struct Channel {
    sender: Arc<Sender>,
    messages: mpsc::Receiver<Incoming>,
    worker: tokio::task::JoinHandle<()>,
}
impl Drop for Channel {
    fn drop(&mut self) {
        self.worker.abort()
    }
}
impl Transport<RoleClient> for Channel {
    type Error = io::Error;
    fn send(
        &mut self,
        item: Outgoing,
    ) -> impl std::future::Future<Output = io::Result<()>> + Send + 'static {
        let sender = self.sender.clone();
        async move {
            match &*sender {
                Sender::Http(client, url, headers) => {
                    client
                        .post(url.clone())
                        .headers(headers.clone())
                        .json(&item)
                        .send()
                        .await
                        .and_then(|r| r.error_for_status())
                        .map_err(|_| closed())?;
                    Ok(())
                }
                #[cfg(windows)]
                Sender::Process(tx) => {
                    let mut line = serde_json::to_vec(&item)?;
                    line.push(b'\n');
                    tx.send(line).await.map_err(|_| closed())
                }
            }
        }
    }
    async fn receive(&mut self) -> Option<Incoming> {
        self.messages.recv().await
    }
    async fn close(&mut self) -> io::Result<()> {
        self.worker.abort();
        let _ = (&mut self.worker).await;
        Ok(())
    }
}
struct Frames {
    response: reqwest::Response,
    buffer: Vec<u8>,
}
impl Frames {
    async fn next(&mut self) -> Option<(String, String)> {
        let mut kind = String::new();
        let mut data = vec![];
        let mut total = 0;
        loop {
            while !self.buffer.contains(&b'\n') {
                let part = self.response.chunk().await.ok()??;
                if self.buffer.len() + part.len() > LIMIT {
                    return None;
                }
                self.buffer.extend_from_slice(&part);
            }
            let end = self.buffer.iter().position(|b| *b == b'\n')?;
            let bytes = self.buffer.drain(..=end).collect::<Vec<_>>();
            total += bytes.len();
            if total > LIMIT {
                return None;
            }
            let line = std::str::from_utf8(&bytes)
                .ok()?
                .trim_end_matches(['\r', '\n']);
            if line.is_empty() {
                if !data.is_empty() {
                    return Some((kind, data.join("\n")));
                }
                kind.clear();
            } else if let Some(value) = line.strip_prefix("event:") {
                kind = value.trim().to_string()
            } else if let Some(value) = line.strip_prefix("data:") {
                data.push(value.trim_start().to_owned())
            }
        }
    }
}
pub(super) async fn sse(client: &reqwest::Client, cfg: &V) -> crate::Result<Channel> {
    let mut headers = reqwest::header::HeaderMap::new();
    for (name, value) in http_config(cfg).map_err(|_| failed())?.custom_headers {
        headers.insert(name, value);
    }
    let url = reqwest::Url::parse(string(&cfg["url"])).map_err(|_| failed())?;
    let response = client
        .get(url.clone())
        .headers(headers.clone())
        .header("accept", "text/event-stream")
        .send()
        .await
        .map_err(|_| failed())?;
    if !response.status().is_success()
        || !response
            .headers()
            .get("content-type")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|s| s.starts_with("text/event-stream"))
    {
        return Err(failed());
    }
    let mut frames = Frames {
        response,
        buffer: vec![],
    };
    let (kind, path) = frames.next().await.ok_or_else(failed)?;
    let endpoint = url.join(&path).map_err(|_| failed())?;
    // SSE 的 endpoint 来自远端，不能把认证头转发给其他来源。
    if kind != "endpoint"
        || endpoint.origin() != url.origin()
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
        || endpoint.fragment().is_some()
    {
        return Err(failed());
    }
    let (tx, messages) = mpsc::channel(32);
    let worker = tokio::spawn(async move {
        while let Some((kind, data)) = frames.next().await {
            if !matches!(kind.as_str(), "" | "message") {
                continue;
            }
            let Ok(msg) = serde_json::from_str(&data) else {
                break;
            };
            if tx.send(msg).await.is_err() {
                break;
            }
        }
    });
    Ok(Channel {
        sender: Arc::new(Sender::Http(client.clone(), endpoint, headers)),
        messages,
        worker,
    })
}
#[cfg(windows)]
pub(super) fn stdio(server: &Server, cfg: &V) -> crate::Result<Channel> {
    use crate::sandbox::{Output, Windows};
    use std::io::Write;
    let exe = PathBuf::from(string(&cfg["command"]));
    let args = list(&cfg["args"])
        .iter()
        .map(|x| string(x).to_string())
        .collect();
    let vars = cfg
        .get("env")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|_| failed())?
        .unwrap_or_default();
    let sandbox = Windows::new(server.db.home.join("sandbox-tmp"))?;
    let (mut job, mut stdin) = sandbox.service(exe, args, vars)?;
    let (output, mut outgoing) = mpsc::channel::<Vec<u8>>(8);
    std::thread::spawn(move || {
        while let Some(line) = outgoing.blocking_recv() {
            if stdin.write_all(&line).is_err() {
                break;
            }
        }
    });
    let (tx, messages) = mpsc::channel(32);
    let worker = tokio::spawn(async move {
        let mut buffer = Vec::new();
        while let Some(item) = job.rx.recv().await {
            match item {
                Output::Exit(_) => break,
                Output::Stderr(_) => continue,
                Output::Stdout(chunk) => {
                    for part in chunk.split_inclusive(|b| *b == b'\n') {
                        if buffer.len() + part.len() > LIMIT {
                            return;
                        }
                        buffer.extend_from_slice(part);
                        if buffer.ends_with(b"\n") {
                            let Ok(msg) = serde_json::from_slice(&buffer) else {
                                return;
                            };
                            if tx.send(msg).await.is_err() {
                                return;
                            }
                            buffer.clear()
                        }
                    }
                }
            }
        }
    });
    Ok(Channel {
        sender: Arc::new(Sender::Process(output)),
        messages,
        worker,
    })
}
