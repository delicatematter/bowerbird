//! A stand-in HTTP proxy on loopback.

use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

/// Takes CONNECT, and an http request in absolute form, as an HTTP proxy does. Every host
/// it is asked for is `to`, so a host no resolver knows reaches the test's own site only
/// through it. With no `to` it refuses every request with a 403.
pub struct StandInProxy {
    /// `http://127.0.0.1:<port>`.
    pub url: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl StandInProxy {
    pub async fn start(to: Option<SocketAddr>) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}", listener.local_addr()?);
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = Arc::clone(&asked);
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                tokio::spawn(relay(client, to, Arc::clone(&seen)));
            }
        });
        Ok(Self { url, asked })
    }

    /// Each connection's first request line, without its version: `CONNECT host:443`, or
    /// `GET http://host/path`.
    pub fn asked(&self) -> Vec<String> {
        crate::lock_or_reset(&self.asked).clone()
    }
}

async fn relay(mut client: TcpStream, to: Option<SocketAddr>, asked: Arc<Mutex<Vec<String>>>) {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        if client.read(&mut byte).await.unwrap_or(0) == 0 {
            return;
        }
        head.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&head);
    let line = text.lines().next().unwrap_or_default();
    let target = line.rsplit_once(' ').map_or(line, |(target, _)| target);
    crate::lock_or_reset(&asked).push(target.to_owned());
    let Some(to) = to else {
        let refused = b"HTTP/1.1 403 Forbidden\r\ncontent-length: 0\r\n\r\n";
        let _ = client.write_all(refused).await;
        return;
    };
    let Ok(mut site) = TcpStream::connect(to).await else {
        return;
    };
    let wrote = if target.starts_with("CONNECT ") {
        client.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await
    } else {
        site.write_all(&head).await
    };
    if wrote.is_ok() {
        let _ = tokio::io::copy_bidirectional(&mut client, &mut site).await;
    }
}
