//! Pure, typed error domain exported across UniFFI for `chairside-core`.

use core::fmt;

/// Synchronous client domain error exported across `UniFFI`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum ChairsideCoreError {
    /// Release builds must fail fast when `SUPABASE_URL` (`https://`) or `SUPABASE_ANON_KEY` is missing or invalid.
    InvalidReleaseConfig { detail: String },
    /// Top-level PostgREST or offline cache JSON payload could not be decoded.
    InvalidFeedJson { detail: String },
    /// JSON serialization failed unexpectedly.
    SerializationFailure { detail: String },
}

impl fmt::Display for ChairsideCoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidReleaseConfig { detail }
            | Self::InvalidFeedJson { detail }
            | Self::SerializationFailure { detail } => f.write_str(detail),
        }
    }
}

impl std::error::Error for ChairsideCoreError {}
