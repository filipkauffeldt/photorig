#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusArea {
    pub center_x: f32,
    pub center_y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FocusPoints {
    pub primary: Option<FocusArea>,
    pub others: Vec<FocusArea>,
}

impl FocusPoints {
    pub fn is_known(&self) -> bool {
        self.primary.is_some()
    }
}
