//! Chzzk REST client (blocking, ureq). Owned by the API agent.
//! UNOFFICIAL API: every struct is tolerant (missing/null fields become defaults).
//! Endpoint list and login requirements: docs/features/api.md.

mod client;
mod play;
mod types;

pub use client::{parse_envelope, Client, Error, Params};
pub use play::{LivePlayback, LiveVariant, VodHls, VodPlayback, VodProgressive};
pub use types::*;

pub type Result<T> = std::result::Result<T, Error>;
