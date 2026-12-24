//! Shared error/result surface for the leaflegacy engine crates.
//!
//! Extracted from the ethornell-rs workspace where these crates consumed
//! `ethornell_core::Result` / `ethornell_core::EthornellError`. The type name
//! is retained byte-exact for the extraction commit; a cosmetic rename to
//! `LeafError` is tracked as follow-up work inside this repository.

pub type Result<T> = std::result::Result<T, EthornellError>;

#[derive(Debug, thiserror::Error)]
pub enum EthornellError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("{0}")]
    Other(String),
}
