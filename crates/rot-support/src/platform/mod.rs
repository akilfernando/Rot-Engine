//! Platform-specific directories and optional local IPC primitives.

pub mod dirs;
#[cfg(feature = "ipc")]
pub mod ipc;
pub(crate) mod save_files;

#[cfg(feature = "audio-device")]
pub mod audio;
