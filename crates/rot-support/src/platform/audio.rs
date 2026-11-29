//! Explicit PulseAudio sink selection for isolated runs. Normal launches use CPAL's default host.
#[cfg(target_os = "linux")]
use cpal::traits::{DeviceTrait, HostTrait};

#[cfg(target_os = "linux")]
pub fn requested_output() -> Result<Option<cpal::Device>, String> {
    let Some(name) = std::env::var_os("ROT_AUDIO_DEVICE") else {
        return Ok(None);
    };
    let name = name
        .into_string()
        .map_err(|_| "invalid audio device name")?;
    let host = cpal::host_from_id(cpal::HostId::PulseAudio).map_err(|e| e.to_string())?;
    host.output_devices()
        .map_err(|e| e.to_string())?
        .find(|device| device.description().is_ok_and(|info| info.name() == name))
        .map(Some)
        .ok_or_else(|| format!("Audio device {name} is unavailable."))
}

#[cfg(not(target_os = "linux"))]
pub fn requested_output() -> Result<Option<cpal::Device>, String> {
    Ok(None)
}

/// PulseAudio logs the same reactor message when the last local client closes
/// and when the server disconnects. CPAL's stream error callback distinguishes
/// these cases, so it is the source of playback failure diagnostics.
pub fn duplicate_reactor_disconnect(target: &str, message: std::fmt::Arguments<'_>) -> bool {
    cfg!(target_os = "linux")
        && target == "pulseaudio::client::reactor"
        && message.to_string() == "Reactor error: Client disconnected"
}
