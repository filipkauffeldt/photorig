use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

use rustls::pki_types::PrivateKeyDer;
use rustls::{ServerConfig, ServerConnection, StreamOwned};

pub(crate) struct SelfSignedFtpsServer {
    pub(crate) port: u16,
}

impl SelfSignedFtpsServer {
    // Gets as far as the login and refuses it, which shows that the certificate was accepted.
    pub(crate) fn spawn_refusing_the_login() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let config = self_signed_config();
        std::thread::spawn(move || {
            for control in listener.incoming() {
                let Ok(control) = control else { break };
                let config = config.clone();
                std::thread::spawn(move || serve(control, config));
            }
        });
        Self { port }
    }
}

fn self_signed_config() -> Arc<ServerConfig> {
    let certified = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
    let key = PrivateKeyDer::Pkcs8(certified.signing_key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certified.cert.der().clone()], key)
        .unwrap();
    Arc::new(config)
}

fn serve(mut control: TcpStream, config: Arc<ServerConfig>) -> Option<()> {
    control.write_all(b"220 test FTPS server\r\n").ok()?;
    let mut request = String::new();
    BufReader::new(&control).read_line(&mut request).ok()?;
    control.write_all(b"234 AUTH TLS ok\r\n").ok()?;
    let connection = ServerConnection::new(config).ok()?;
    let mut secured = BufReader::new(StreamOwned::new(connection, control));
    loop {
        request.clear();
        if secured.read_line(&mut request).ok()? == 0 {
            return Some(());
        }
        let reply: &[u8] = match request.split_whitespace().next() {
            Some("USER") => b"331 password needed\r\n",
            Some("PASS") => b"530 login refused\r\n",
            _ => b"200 ok\r\n",
        };
        secured.get_mut().write_all(reply).ok()?;
        secured.get_mut().flush().ok()?;
    }
}
