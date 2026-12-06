use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};

use rune::Waker;

pub(crate) struct Post<Message> {
    messages: Sender<Message>,
    waker: Arc<OnceLock<Waker>>,
}

impl<Message> Clone for Post<Message> {
    fn clone(&self) -> Self {
        Self {
            messages: self.messages.clone(),
            waker: self.waker.clone(),
        }
    }
}

impl<Message> Post<Message> {
    pub(crate) fn send(&self, message: Message) {
        self.delivers(message);
    }

    pub(crate) fn delivers(&self, message: Message) -> bool {
        if self.messages.send(message).is_err() {
            return false;
        }
        if let Some(wake) = self.waker.get() {
            wake();
        }
        true
    }
}

pub(crate) struct Inbox<Message> {
    post: Post<Message>,
    messages: Receiver<Message>,
}

impl<Message> Default for Inbox<Message> {
    fn default() -> Self {
        let (sender, messages) = mpsc::channel();
        Self {
            post: Post {
                messages: sender,
                waker: Arc::default(),
            },
            messages,
        }
    }
}

impl<Message> Inbox<Message> {
    pub(crate) fn post(&self) -> Post<Message> {
        self.post.clone()
    }

    pub(crate) fn wake_through(&self, waker: Waker) {
        self.post.waker.set(waker).ok();
    }

    pub(crate) fn take(&self) -> Vec<Message> {
        self.messages.try_iter().collect()
    }
}
