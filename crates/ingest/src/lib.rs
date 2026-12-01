mod capture;
mod card;
mod copy;
mod destination;
mod detect;
mod error;
mod ledger;
mod listing;
mod metadata;
mod naming;
mod session;
mod source;

pub use card::{Card, ReadLimit};
pub use detect::{CardWatcher, detect_cards, watch_cards};
pub use error::IngestError;
pub use ledger::default_ledger_path;
pub use metadata::{FileForMetadata, MetadataOutput, MetadataWriter};
pub use naming::{Layout, TemplateError};
pub use session::{
    CardOutcome, CardSummary, IngestPlan, IngestSession, MAX_CONCURRENT_CARDS, RejectedCard,
};
