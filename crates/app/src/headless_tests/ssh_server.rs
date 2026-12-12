use std::sync::{Arc, mpsc};

use russh::keys::{Algorithm, PrivateKey};
use russh::server::{Config, Handler, Server};

pub(crate) struct HostKeyOnlySshServer {
    pub(crate) port: u16,
    pub(crate) host_key_in_openssh_form: String,
}

struct RefusingSession;

impl Handler for RefusingSession {
    type Error = russh::Error;
}

struct RefusingServer;

impl Server for RefusingServer {
    type Handler = RefusingSession;

    fn new_client(&mut self, _peer_address: Option<std::net::SocketAddr>) -> RefusingSession {
        RefusingSession
    }
}

impl HostKeyOnlySshServer {
    pub(crate) fn spawn() -> Self {
        let (announced, announcements) = mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().expect("starting the SSH test runtime");
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .expect("binding the SSH test listener");
                let port = listener.local_addr().expect("reading the port").port();
                let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519)
                    .expect("generating a host key");
                let public_key = host_key
                    .public_key()
                    .to_openssh()
                    .expect("writing the host key");
                let _ = announced.send((port, public_key));
                let config = Config {
                    keys: vec![host_key],
                    ..Default::default()
                };
                RefusingServer
                    .run_on_socket(Arc::new(config), &listener)
                    .await
                    .expect("running the SSH test server");
            });
        });
        let (port, host_key_in_openssh_form) = announcements
            .recv()
            .expect("the SSH test server announces its port");
        Self {
            port,
            host_key_in_openssh_form,
        }
    }
}
