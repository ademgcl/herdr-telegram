//! Fake Fleet dashboard with its own HTTP endpoint per test.
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};

#[derive(Debug, Clone)]
pub(super) struct Request {
    pub method: String,
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Value,
}

pub(super) struct FakeDashboard {
    requests: Mutex<Vec<Request>>,
    response: Mutex<(u16, Value)>,
}

impl FakeDashboard {
    pub async fn start() -> (Arc<Self>, reqwest::Url) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap())
            .parse()
            .unwrap();
        let dashboard = Arc::new(Self {
            requests: Mutex::default(),
            response: Mutex::new((200, json!({"ok": true}))),
        });
        let served = dashboard.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let served = served.clone();
                tokio::spawn(async move {
                    served.handle(socket).await.unwrap();
                });
            }
        });
        (dashboard, url)
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    pub fn respond(&self, status: u16, body: Value) {
        *self.response.lock().unwrap() = (status, body);
    }

    async fn handle(&self, socket: TcpStream) -> std::io::Result<()> {
        let mut socket = BufReader::new(socket);
        let mut line = String::new();
        if socket.read_line(&mut line).await? == 0 {
            return Ok(());
        }
        let mut parts = line.split_whitespace();
        let method = parts.next().unwrap().to_owned();
        let path = parts.next().unwrap().to_owned();
        let mut headers = HashMap::new();
        loop {
            line.clear();
            if socket.read_line(&mut line).await? == 0 || line == "\r\n" {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
        let mut body = vec![0; headers["content-length"].parse().unwrap()];
        socket.read_exact(&mut body).await?;
        self.requests.lock().unwrap().push(Request {
            method,
            path,
            headers,
            body: serde_json::from_slice(&body).unwrap(),
        });
        let (status, body) = self.response.lock().unwrap().clone();
        let body = body.to_string();
        let response = format!(
            "HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len(),
        );
        socket.get_mut().write_all(response.as_bytes()).await
    }
}
