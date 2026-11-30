//! Per-OS desktop shell launch, native file dialogs, and project asset watching.

#[cfg(any(target_os = "linux", windows))]
pub(crate) mod build;
pub mod dialogs;
pub(crate) mod file_identity;
pub mod shell;
#[cfg(any(target_os = "linux", windows))]
pub mod watcher;
