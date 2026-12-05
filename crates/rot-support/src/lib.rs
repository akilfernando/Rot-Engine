//! Shared workspace utilities: strict JSON parsing and local editor IPC.

pub mod authoring_guides;
pub mod platform;
pub mod save_data;
pub mod strict_json;

#[cfg(feature = "ipc")]
pub mod connection;
#[cfg(feature = "ipc")]
pub mod discovery;
#[cfg(feature = "ipc")]
pub mod trust;
