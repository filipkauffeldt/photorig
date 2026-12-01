use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataFields {
    pub headline: Option<String>,
    pub description: Option<String>,
    pub description_writer: Option<String>,
    pub title: Option<String>,
    pub keywords: Vec<String>,
    pub creator: Option<String>,
    pub creator_job_title: Option<String>,
    pub credit_line: Option<String>,
    pub source: Option<String>,
    pub copyright_notice: Option<String>,
    pub instructions: Option<String>,
    pub job_id: Option<String>,
    pub date_created: Option<String>,
    pub sublocation: Option<String>,
    pub city: Option<String>,
    pub province_state: Option<String>,
    pub country: Option<String>,
    pub country_code: Option<String>,
    pub category: Option<String>,
    pub supplemental_categories: Vec<String>,
    pub urgency: Option<u8>,
    pub event: Option<String>,
    pub persons_shown: Vec<String>,
}
