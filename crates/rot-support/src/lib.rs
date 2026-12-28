//! Shared workspace utilities: strict JSON parsing and local editor IPC.

#![cfg_attr(not(windows), forbid(unsafe_code))]

pub mod agent_brief;
pub mod authoring_guides;
pub mod docs;
pub mod platform;
pub mod save_data;
mod save_format;
pub mod save_writer;
pub mod strict_json;

#[cfg(feature = "ipc")]
pub mod connection;
#[cfg(feature = "ipc")]
pub mod discovery;
#[cfg(all(feature = "ipc", target_os = "linux"))]
pub mod project_hub;
#[cfg(feature = "ipc")]
pub mod trust;
