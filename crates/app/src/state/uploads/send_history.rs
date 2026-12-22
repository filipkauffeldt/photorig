use photorig_transfer::UploadEvent;

#[derive(Clone, Copy, Default)]
pub(super) struct SendHistory {
    pub(super) attempts: u32,
    pub(super) has_sent_bytes: bool,
}

impl SendHistory {
    pub(super) fn note(&mut self, event: &UploadEvent) -> bool {
        let is_an_attempt = counts_as_an_attempt(event);
        let sends_the_first_bytes = !self.has_sent_bytes && sends_bytes(event);
        if is_an_attempt {
            self.attempts = self.attempts.saturating_add(1);
        }
        self.has_sent_bytes |= sends_the_first_bytes;
        is_an_attempt || sends_the_first_bytes
    }
}

fn sends_bytes(event: &UploadEvent) -> bool {
    matches!(event, UploadEvent::Progress { bytes_sent, .. } if *bytes_sent > 0)
}

fn counts_as_an_attempt(event: &UploadEvent) -> bool {
    matches!(
        event,
        UploadEvent::Started { .. } | UploadEvent::Retrying { .. }
    )
}
