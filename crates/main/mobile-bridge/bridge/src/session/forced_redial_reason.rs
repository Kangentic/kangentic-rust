//! Why a session dials the relay again although the socket looks open.

/// The names go into the diagnostics, and the descriptions into the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForcedRedialReason {
    PairedSilent,
    ParkedStale,
    ParkedPingSilent,
}

impl ForcedRedialReason {
    pub const ALL: [Self; 3] = [
        Self::PairedSilent,
        Self::ParkedStale,
        Self::ParkedPingSilent,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PairedSilent => "paired-silent",
            Self::ParkedStale => "parked-stale",
            Self::ParkedPingSilent => "parked-ping-silent",
        }
    }

    /// `FORCED_REDIAL_DESCRIPTIONS`
    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::PairedSilent => "peer went silent on a paired socket",
            Self::ParkedStale => "rekey unanswered on a parked socket with no relay ping to read",
            Self::ParkedPingSilent => "no relay ping on a parked socket",
        }
    }
}
