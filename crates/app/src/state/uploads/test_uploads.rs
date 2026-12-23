use std::path::PathBuf;
use std::sync::Arc;

use photorig_meta::CodeReplacementSet;
use photorig_transfer::UploadJob;

use super::QueuedUpload;
use crate::upload::queue_file::SentRecord;

pub(super) fn sent_record(number: usize) -> SentRecord {
    SentRecord {
        destination: "agency".into(),
        photo: PathBuf::from(format!("/photos/{number}.NEF")),
    }
}

pub(super) fn no_codes() -> Arc<CodeReplacementSet> {
    Arc::new(CodeReplacementSet::empty(None))
}

pub(super) fn queued_render_of(photo: &str, destination_name: &str) -> QueuedUpload {
    let mut upload = queued_send_of(photo, destination_name);
    upload.planned.content = crate::send::Content::Rendered {
        spec: crate::send::RenderSpec {
            quality: 90,
            size_limit_bytes: None,
            crop: None,
            long_edge: None,
            convert_to_srgb: false,
            watermark: None,
            orientation: photorig_core::Orientation::Normal,
        },
        template: None,
    };
    upload
}

pub(super) fn queued_send_of(photo: &str, destination_name: &str) -> QueuedUpload {
    QueuedUpload::an_untouched_file(
        PathBuf::from(photo),
        UploadJob {
            local_path: PathBuf::from(photo),
            destination: photorig_transfer::ResolvedDestination {
                protocol: photorig_transfer::Protocol::Ftp,
                host: "127.0.0.1".into(),
                port: 1,
                username: "photographer".into(),
                remote_directory: String::new(),
                passive_mode: true,
                credential: photorig_transfer::Credential::Keychain {
                    account: "agency-id".into(),
                },
                pinned_certificate: None,
            },
            remote_file_name: None,
            if_exists: Default::default(),
        },
        "1.NEF",
        destination_name,
    )
}
