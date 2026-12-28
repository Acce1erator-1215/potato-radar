//! Local HTTP fixture. Only the empty setup request may be retried. A test never
//! replays a failed operation, and the application still parses real HTTP responses.
use std::{net::SocketAddr, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

pub struct Server {
    pub addr: SocketAddr,
    requests: mpsc::Receiver<Request>,
    task: tokio::task::JoinHandle<()>,
}

pub struct Request {
    pub head: String,
    pub body: Vec<u8>,
    reply: oneshot::Sender<(&'static str, Vec<u8>)>,
}

impl Request {
    pub fn path(&self) -> &str {
        self.head.split_ascii_whitespace().nth(1).unwrap()
    }

    pub fn respond(self, status: &'static str, body: impl Into<Vec<u8>>) {
        self.reply
            .send((status, body.into()))
            .expect("client disconnected before the reply");
    }
}

async fn read_request<R: tokio::io::AsyncBufRead + Unpin>(
    input: &mut R,
) -> Option<(String, Vec<u8>)> {
    let mut head = String::new();
    loop {
        let n = input.read_line(&mut head).await.ok()?;
        if n == 0 {
            return None;
        }
        if head.ends_with("\r\n\r\n") {
            break;
        }
    }
    let size = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .map_or(0, |(_, v)| v.trim().parse().unwrap());
    let mut body = vec![0; size];
    input.read_exact(&mut body).await.ok()?;
    Some((head, body))
}

async fn connection(
    stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    tx: mpsc::Sender<Request>,
) {
    let mut input = BufReader::new(stream);
    while let Some((head, body)) = read_request(&mut input).await {
        let (status, data) = if head.starts_with("GET /ready ") {
            ("204 No Content", Vec::new())
        } else {
            let (reply, rx) = oneshot::channel();
            if tx.send(Request { head, body, reply }).await.is_err() {
                break;
            }
            let Ok(answer) = rx.await else { break };
            answer
        };
        let header = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            data.len()
        );
        let stream = input.get_mut();
        if stream.write_all(header.as_bytes()).await.is_err()
            || stream.write_all(&data).await.is_err()
        {
            break;
        }
    }
}

impl Server {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, requests) = mpsc::channel(8);
        let task = tokio::spawn(async move {
            let mut clients = tokio::task::JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                stream.set_nodelay(true).unwrap();
                clients.spawn(connection(stream, tx.clone()));
            }
        });
        Self {
            addr,
            requests,
            task,
        }
    }

    /// Establish a reusable connection before starting a timed scenario. No auth or scenario state.
    pub async fn ready(&self, client: &reqwest::Client) {
        let url = format!("http://{}/ready", self.addr);
        for _ in 0..4 {
            if let Ok(reply) = client
                .get(&url)
                .timeout(Duration::from_secs(10))
                .send()
                .await
            {
                assert_eq!(reply.status(), 204);
                reply.bytes().await.unwrap();
                return;
            }
        }
        panic!("loopback setup failed before starting the scenario");
    }

    pub async fn next(&mut self) -> Request {
        tokio::time::timeout(Duration::from_secs(15), self.requests.recv())
            .await
            .expect("missing complete HTTP request")
            .expect("test listener stopped")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn split_requests_are_framed_and_partial_bodies_do_not_advance_the_script() {
        let data = b"POST /one HTTP/1.1\r\nContent-Length: 3\r\n\r\na\0bGET /two HTTP/1.1\r\n\r\nPOST /three HTTP/1.1\r\nContent-Length: 2\r\n\r\nx";
        let mut stream = BufReader::with_capacity(1, &data[..]);
        assert_eq!(read_request(&mut stream).await.unwrap().1, b"a\0b");
        assert!(
            read_request(&mut stream)
                .await
                .unwrap()
                .0
                .starts_with("GET /two ")
        );
        assert!(read_request(&mut stream).await.is_none());
    }
}
