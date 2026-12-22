// An SSH agent on a socket of its own, so that no test reaches the user's agent. It answers in a
// fixed order and can be told to misbehave, which russh's agent server cannot.
use std::io::{Read as _, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use russh::keys::signature::Signer as _;
use russh::keys::ssh_encoding::Encode as _;
use russh::keys::ssh_key::{PrivateKey, Signature};

// Message numbers of the agent protocol (draft-miller-ssh-agent, section 6.1).
const FAILURE: u8 = 5;
const REQUEST_IDENTITIES: u8 = 11;
const IDENTITIES_ANSWER: u8 = 12;
const SIGN_REQUEST: u8 = 13;
const SIGN_RESPONSE: u8 = 14;

#[derive(Default)]
pub struct FakeAgent {
    pub keys: Vec<PrivateKey>,
    pub never_answers: bool,
    pub never_signs: bool,
    // The first keys it holds are ones it will not sign with.
    pub keys_it_will_not_sign_with: usize,
}

impl FakeAgent {
    pub fn listen_in(self, folder: &Path) -> PathBuf {
        let socket = folder.join("agent.socket");
        let listener = UnixListener::bind(&socket).expect("binding the agent socket");
        let agent = Arc::new(self);
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                let (agent, connection) = (agent.clone(), connection.expect("an agent client"));
                std::thread::spawn(move || agent.serve(connection));
            }
        });
        socket
    }

    fn serve(&self, mut connection: UnixStream) {
        while let Some(request) = read_message(&mut connection) {
            let Some(reply) = self.reply_to(&request) else {
                continue;
            };
            let length = u32::try_from(reply.len()).expect("a short reply");
            connection.write_all(&length.to_be_bytes()).ok();
            connection.write_all(&reply).ok();
        }
    }

    fn reply_to(&self, request: &[u8]) -> Option<Vec<u8>> {
        match request.first() {
            _ if self.never_answers => None,
            Some(&REQUEST_IDENTITIES) => Some(self.identities()),
            Some(&SIGN_REQUEST) if self.never_signs => None,
            Some(&SIGN_REQUEST) => Some(self.signature_for(&request[1..])),
            _ => Some(vec![FAILURE]),
        }
    }

    fn identities(&self) -> Vec<u8> {
        let mut reply = vec![IDENTITIES_ANSWER];
        let count = u32::try_from(self.keys.len()).expect("a few keys");
        reply.extend(count.to_be_bytes());
        for key in &self.keys {
            push_string(&mut reply, &public_blob(key));
            push_string(&mut reply, b"a test key");
        }
        reply
    }

    fn signature_for(&self, mut request: &[u8]) -> Vec<u8> {
        let wanted_key = take_string(&mut request);
        let data = take_string(&mut request);
        let Some(key) = (self.keys.iter().skip(self.keys_it_will_not_sign_with))
            .find(|key| public_blob(key) == wanted_key)
        else {
            return vec![FAILURE];
        };
        let signature: Signature = key.try_sign(data).expect("signing");
        let mut signature_blob = Vec::new();
        signature.encode(&mut signature_blob).expect("encoding");
        let mut reply = vec![SIGN_RESPONSE];
        push_string(&mut reply, &signature_blob);
        reply
    }
}

fn public_blob(key: &PrivateKey) -> Vec<u8> {
    key.public_key().to_bytes().expect("encoding a public key")
}

fn read_message(connection: &mut UnixStream) -> Option<Vec<u8>> {
    let mut length = [0; 4];
    connection.read_exact(&mut length).ok()?;
    let mut message = vec![0; u32::from_be_bytes(length) as usize];
    connection.read_exact(&mut message).ok()?;
    Some(message)
}

fn push_string(message: &mut Vec<u8>, string: &[u8]) {
    let length = u32::try_from(string.len()).expect("a short string");
    message.extend(length.to_be_bytes());
    message.extend(string);
}

fn take_string<'a>(message: &mut &'a [u8]) -> &'a [u8] {
    let (length, rest) = message.split_at(4);
    let length = u32::from_be_bytes(length.try_into().expect("four bytes")) as usize;
    let (string, rest) = rest.split_at(length);
    *message = rest;
    string
}
