use chrono::{NaiveDate, NaiveTime};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GpsFix {
    pub latitude_degrees: f64,
    pub longitude_degrees: f64,
    pub altitude_metres: Option<f64>,
    pub utc_date: Option<NaiveDate>,
    pub utc_time: Option<NaiveTime>,
}
