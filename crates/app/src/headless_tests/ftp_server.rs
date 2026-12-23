use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
pub(crate) struct ServerBehavior {
    pub(crate) refuse_login: bool,
    pub(crate) expected_password: Option<String>,
    pub(crate) read_delay: Duration,
    // A connection is accepted at once and greeted only once this can be locked.
    pub(crate) greeting_gate: Option<Arc<Mutex<()>>>,
}

pub(crate) struct ScriptedFtpServer {
    pub(crate) address: SocketAddr,
    pub(crate) passwords_offered: Arc<Mutex<Vec<String>>>,
    pub(crate) connections: Arc<AtomicUsize>,
}

impl ScriptedFtpServer {
    pub(crate) fn spawn(root: &Path, behavior: ServerBehavior) -> Self {
        Self::spawn_on("127.0.0.1:0".parse().unwrap(), root, behavior)
    }

    pub(crate) fn spawn_on(address: SocketAddr, root: &Path, behavior: ServerBehavior) -> Self {
        let listener = TcpListener::bind(address).unwrap();
        let address = listener.local_addr().unwrap();
        let server = Self {
            address,
            passwords_offered: Arc::default(),
            connections: Arc::default(),
        };
        let passwords_offered = server.passwords_offered.clone();
        let connections = server.connections.clone();
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            for control in listener.incoming() {
                let Ok(control) = control else { break };
                connections.fetch_add(1, Ordering::SeqCst);
                let connection = Connection {
                    root: root.clone(),
                    behavior: behavior.clone(),
                    passwords_offered: passwords_offered.clone(),
                };
                std::thread::spawn(move || connection.serve(control));
            }
        });
        server
    }
}

struct Connection {
    root: PathBuf,
    behavior: ServerBehavior,
    passwords_offered: Arc<Mutex<Vec<String>>>,
}

impl Connection {
    fn serve(&self, mut control: TcpStream) {
        if let Some(gate) = &self.behavior.greeting_gate {
            drop(gate.lock());
        }
        let _ = control.write_all(b"220 scripted FTP server\r\n");
        let reader = BufReader::new(control.try_clone().unwrap());
        let mut data_listener: Option<TcpListener> = None;
        let mut rest_offset: u64 = 0;
        let mut rename_source: Option<String> = None;
        for line in reader.lines() {
            let Ok(line) = line else { break };
            let (command, argument) = match line.split_once(' ') {
                Some((command, argument)) => (command, argument),
                None => (line.as_str(), ""),
            };
            match command {
                "USER" => {
                    let _ = self.reply(&mut control, "331 password needed");
                }
                "PASS" => {
                    self.passwords_offered.lock().unwrap().push(argument.into());
                    let wrong_password = (self.behavior.expected_password.as_deref())
                        .is_some_and(|expected| expected != argument);
                    if self.behavior.refuse_login || wrong_password {
                        let _ = self.reply(&mut control, "530 login refused");
                    } else {
                        let _ = self.reply(&mut control, "230 logged in");
                    }
                }
                "TYPE" => {
                    let _ = self.reply(&mut control, "200 type set");
                }
                "SYST" => {
                    let _ = self.reply(&mut control, "215 UNIX Type: L8");
                }
                "PWD" => {
                    let _ = self.reply(&mut control, "257 \"/\"");
                }
                "PASV" => {
                    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                    let address = listener.local_addr().unwrap();
                    data_listener = Some(listener);
                    let _ = self.reply(
                        &mut control,
                        &format!(
                            "227 Entering Passive Mode ({})",
                            passive_reply_tail(address)
                        ),
                    );
                }
                "EPSV" => {
                    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
                    let address = listener.local_addr().unwrap();
                    data_listener = Some(listener);
                    let _ = self.reply(
                        &mut control,
                        &format!(
                            "229 Entering Extended Passive Mode (|||{}|)",
                            address.port()
                        ),
                    );
                }
                "CWD" => {
                    let _ = match std::fs::metadata(self.root.join(relative(argument)))
                        .ok()
                        .filter(|metadata| metadata.is_dir())
                    {
                        Some(_) => self.reply(&mut control, "250 directory changed"),
                        None => self.reply(&mut control, "550 no such directory"),
                    };
                }
                "MKD" => {
                    let _ = match std::fs::create_dir(self.root.join(relative(argument))) {
                        Ok(()) => self.reply(&mut control, "257 directory created"),
                        Err(_) => self.reply(&mut control, "550 cannot create"),
                    };
                }
                "SIZE" => {
                    let size = std::fs::metadata(self.root.join(relative(argument)))
                        .ok()
                        .filter(|metadata| metadata.is_file())
                        .map(|metadata| metadata.len());
                    match size {
                        Some(size) => {
                            let _ = self.reply(&mut control, &format!("213 {size}"));
                        }
                        None => {
                            let _ = self.reply(&mut control, "550 no such file");
                        }
                    }
                }
                "REST" => {
                    rest_offset = argument.parse().unwrap_or(0);
                    let _ = self.reply(&mut control, &format!("350 restart at {rest_offset}"));
                }
                "STOR" => {
                    let Some(listener) = data_listener.take() else {
                        let _ = self.reply(&mut control, "425 no data connection");
                        continue;
                    };
                    let _ = self.reply(&mut control, "150 opening data connection");
                    let Ok((data, _)) = listener.accept() else {
                        let _ = self.reply(&mut control, "425 no data connection");
                        continue;
                    };
                    self.receive_file_data(data, argument, rest_offset);
                    rest_offset = 0;
                    let _ = self.reply(&mut control, "226 transfer complete");
                }
                "LIST" => {
                    let Some(listener) = data_listener.take() else {
                        let _ = self.reply(&mut control, "425 no data connection");
                        continue;
                    };
                    let _ = self.reply(&mut control, "150 opening data connection");
                    let _ = match listener.accept() {
                        Ok(_) => self.reply(&mut control, "226 transfer complete"),
                        Err(_) => self.reply(&mut control, "425 no data connection"),
                    };
                }
                "RNFR" => {
                    rename_source = Some(argument.into());
                    let _ = self.reply(&mut control, "350 ready for destination");
                }
                "RNTO" => {
                    let from = rename_source.take().unwrap_or_default();
                    let renamed = std::fs::rename(
                        self.root.join(relative(&from)),
                        self.root.join(relative(argument)),
                    );
                    let _ = match renamed {
                        Ok(()) => self.reply(&mut control, "250 renamed"),
                        Err(_) => self.reply(&mut control, "550 cannot rename"),
                    };
                }
                "QUIT" => {
                    let _ = self.reply(&mut control, "221 bye");
                    break;
                }
                _ => {
                    let _ = self.reply(&mut control, "502 not implemented");
                }
            }
        }
        let _ = control.shutdown(Shutdown::Both);
    }

    fn receive_file_data(&self, mut data: TcpStream, remote_path: &str, offset: u64) {
        let target = self.root.join(relative(remote_path));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(offset == 0)
            .open(&target)
            .unwrap();
        use std::io::{Seek, SeekFrom};
        if offset > 0 {
            file.seek(SeekFrom::Start(offset)).unwrap();
        }
        let mut buffer = [0u8; 8192];
        loop {
            std::thread::sleep(self.behavior.read_delay);
            match data.read(&mut buffer) {
                Ok(0) => return,
                Ok(read) => {
                    file.write_all(&buffer[..read]).unwrap();
                }
                Err(_) => return,
            }
        }
    }

    fn reply(&self, control: &mut TcpStream, text: &str) -> std::io::Result<()> {
        control.write_all(text.as_bytes())?;
        control.write_all(b"\r\n")
    }
}

fn passive_reply_tail(address: SocketAddr) -> String {
    let octets = match address.ip() {
        std::net::IpAddr::V4(ip) => ip.octets(),
        std::net::IpAddr::V6(_) => [127, 0, 0, 1],
    };
    let port = address.port();
    format!(
        "{},{},{},{},{},{}",
        octets[0],
        octets[1],
        octets[2],
        octets[3],
        port / 256,
        port % 256
    )
}

fn relative(remote_path: &str) -> PathBuf {
    PathBuf::from(remote_path.trim_start_matches('/'))
}
