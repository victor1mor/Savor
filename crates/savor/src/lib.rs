#![deny(unsafe_code)]

//! Biblioteca pública do Savor Engine.
//!
//! Esta crate fornece a fachada de alto nível para instanciar e interagir com o Savor.

pub mod builder;
pub mod client;
pub mod handle;

pub use builder::SavorBuilder;
pub use client::Savor;
pub use handle::JobHandle;

// Re-exports úteis do domínio para os consumidores
pub use savor_api_types as api;
pub use savor_config::Config as SavorConfig;
pub use savor_domain::errors::{SavorError, SavorResult};
pub use savor_domain::events::SavorEvent;
pub use savor_domain::ids::JobId;
pub use savor_domain::job::JobState;
pub use savor_domain::request::DownloadRequest;
