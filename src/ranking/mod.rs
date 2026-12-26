//! The two independent rankings computed from the same vote history: a strict, deterministic
//! binary-insertion order (which also decides what to ask next) and an Elo rating order.

pub mod elo;
pub mod strict;
pub mod transfer;

/// "Is `filename1` better than `filename2`?" — stored in whichever direction it was asked.
#[derive(Clone, Debug, PartialEq)]
pub struct Vote {
    pub filename1: String,
    pub filename2: String,
    pub is_greater: bool,
    /// Brought in from another folder rather than cast here, so it yields to votes cast here.
    pub is_imported: bool,
}

impl Vote {
    pub fn new(filename1: impl Into<String>, filename2: impl Into<String>, is_greater: bool) -> Self {
        Self {
            filename1: filename1.into(),
            filename2: filename2.into(),
            is_greater,
            is_imported: false,
        }
    }

    pub fn imported(self) -> Self {
        Self {
            is_imported: true,
            ..self
        }
    }
}
