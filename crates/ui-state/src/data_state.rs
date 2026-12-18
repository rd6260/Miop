#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataState {
    Desktop,
    Stick,
    NoRoom,
    Full,
    Removed,
    Ejected,
    Failed,
    /// Started from Ventoy with no persistence file chosen.
    NoDataFile,
}

impl DataState {
    pub fn on_stick(self) -> bool {
        matches!(self, DataState::Stick | DataState::Full)
    }

    pub fn saving(self) -> bool {
        matches!(self, DataState::Desktop | DataState::Stick)
    }

    pub fn notice(self) -> &'static str {
        match self {
            DataState::Desktop | DataState::Stick => "",
            DataState::NoRoom => "No room on the stick. Nothing is saved.",
            DataState::Full => "The stick is full. Nothing new is saved.",
            DataState::Removed => "Stick removed. Nothing is saved.",
            DataState::Ejected => "Stick ejected. Nothing is saved.",
            DataState::Failed => "Could not open the saved data. Nothing is saved.",
            DataState::NoDataFile => "Started from Ventoy without a data file. Nothing is saved.",
        }
    }

    pub(super) fn summary(self) -> &'static str {
        match self {
            DataState::Desktop | DataState::Stick => "",
            DataState::NoRoom => "Not saved (no room on the stick)",
            DataState::Full => "Not saved (the stick is full)",
            DataState::Removed => "Not saved (stick removed)",
            DataState::Ejected => "Not saved (stick ejected)",
            DataState::Failed => "Not saved (could not open the data)",
            DataState::NoDataFile => "Not saved (no Ventoy data file)",
        }
    }
}
