//! The connections to `--listen`'s address. With the custom certificate on, one that opens with a TLS hello is
//! TLS and any other plain HTTP, so one port takes both. Once a
//! certificate is served, plain HTTP gets only a redirect ([`redirecting`]). Off, every connection goes
//! straight to HTTP.

use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::extract::connect_info::{ConnectInfo, Connected};
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse as _, Redirect, Response};
use axum::serve::IncomingStream;
use rustls::ServerConfig;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::custom_certificate::{Certificates, provider};

/// A TLS record's first byte: a handshake. No HTTP request starts with it.
const HANDSHAKE: u8 = 0x16;

/// How long a connection may take to send its first byte, then its TLS hello.
const HELLO_WAIT: Duration = Duration::from_secs(10);

type Accepted = (Connection, SocketAddr);

pub(crate) struct Listener {
    tcp: TcpListener,
    certificates: Arc<Certificates>,
    acceptor: TlsAcceptor,
    // Handshakes run in tasks of their own, so a slow one holds up no other connection.
    ready: (mpsc::Sender<Accepted>, mpsc::Receiver<Accepted>),
}

impl Listener {
    pub(crate) fn new(tcp: TcpListener, certificates: Arc<Certificates>) -> anyhow::Result<Self> {
        let mut config = ServerConfig::builder_with_provider(Arc::new(provider()))
            .with_safe_default_protocol_versions()?
            .with_no_client_auth()
            .with_cert_resolver(Arc::clone(&certificates) as _);
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Self {
            tcp,
            certificates,
            acceptor: TlsAcceptor::from(Arc::new(config)),
            ready: mpsc::channel(64),
        })
    }
}

impl axum::serve::Listener for Listener {
    type Io = Connection;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Connection, SocketAddr) {
        loop {
            tokio::select! {
                Some(ready) = self.ready.1.recv() => return ready,
                accepted = self.tcp.accept() => match accepted {
                    Ok((stream, from)) if !self.certificates.on() => {
                        return (Connection::Plain(stream), from);
                    }
                    Ok((stream, from)) => {
                        let (acceptor, ready) = (self.acceptor.clone(), self.ready.0.clone());
                        tokio::spawn(async move {
                            if let Some(connection) = told_apart(stream, acceptor).await {
                                let _closed = ready.send((connection, from)).await;
                            }
                        });
                    }
                    Err(error) => accept_failed(error).await,
                },
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.tcp.local_addr()
    }
}

/// Whether a request's connection is TLS.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OverTls(bool);

impl Connected<IncomingStream<'_, Listener>> for OverTls {
    fn connect_info(stream: IncomingStream<'_, Listener>) -> Self {
        Self(matches!(stream.io(), Connection::Tls(_)))
    }
}

/// `router`, whose plain connections get every request sent to HTTPS while a certificate is
/// served, asked per request, so a connection kept open from before is not let through.
pub(crate) fn redirecting(router: Router, certificates: Arc<Certificates>) -> Router {
    router.layer(middleware::from_fn_with_state(certificates, to_https))
}

/// Temporary: a browser keeps a permanent redirect, which would shut it out once the
/// certificate is off. To the DNS name, not the request's Host, since the certificate is for that name.
async fn to_https(
    State(certificates): State<Arc<Certificates>>,
    ConnectInfo(OverTls(tls)): ConnectInfo<OverTls>,
    request: Request,
    next: Next,
) -> Response {
    let Some(origin) = certificates.https_origin().filter(|_| !tls) else {
        return next.run(request).await;
    };
    let path = (request.uri().path_and_query()).map_or("/", |path| path.as_str());
    Redirect::temporary(&format!("{origin}{path}")).into_response()
}

/// As axum's own listener: a connection's own error is skipped, any other (such as too many
/// open files) waits a second.
async fn accept_failed(error: io::Error) {
    use io::ErrorKind::{ConnectionAborted, ConnectionRefused, ConnectionReset};
    if matches!(
        error.kind(),
        ConnectionRefused | ConnectionAborted | ConnectionReset
    ) {
        return;
    }
    tracing::error!(%error, "accepting a connection");
    tokio::time::sleep(Duration::from_secs(1)).await;
}

/// TLS or plain, by the first byte; none for a connection that says nothing or fails its handshake.
async fn told_apart(stream: TcpStream, acceptor: TlsAcceptor) -> Option<Connection> {
    let mut first = [0u8; 1];
    let read = tokio::time::timeout(HELLO_WAIT, stream.peek(&mut first)).await;
    if read.ok()?.ok()? == 0 {
        return None;
    }
    if first[0] != HANDSHAKE {
        return Some(Connection::Plain(stream));
    }
    let tls = tokio::time::timeout(HELLO_WAIT, acceptor.accept(stream))
        .await
        .ok()?
        .ok()?;
    Some(Connection::Tls(Box::new(tls)))
}

pub(crate) enum Connection {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for Connection {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Tls(stream) => Pin::new(stream).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Connection {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(cx, buf),
            Self::Tls(stream) => Pin::new(stream).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(cx),
            Self::Tls(stream) => Pin::new(stream).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Tls(stream) => Pin::new(stream).poll_shutdown(cx),
        }
    }
}
