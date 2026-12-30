//! Shared asset browser glyphs and OS file picking.
#[cfg(any(target_os = "linux", windows))]
use crate::strings::Text;
#[cfg(any(target_os = "linux", windows))]
use eframe::egui;
#[cfg(any(target_os = "linux", windows))]
use std::path::PathBuf;
#[cfg(any(target_os = "linux", windows))]
use std::sync::mpsc;

/// File types the importer reads.
#[cfg(any(target_os = "linux", windows))]
const IMPORTABLE: [&str; 16] = [
    "glb", "gltf", "fbx", "obj", "terrain", "rig2d", "png", "jpg", "jpeg", "tga", "hdr", "wav",
    "ogg", "mp3", "flac", "lua",
];

pub(super) fn asset_glyph(kind: &str) -> &'static str {
    match kind {
        "Mesh" => "▲",
        "Sound" => "♪",
        "Texture" => "▦",
        "Material" => "◉",
        _ => "◆",
    }
}

#[cfg(any(target_os = "linux", windows))]
pub(super) fn pick_asset_files(ctx: egui::Context) -> mpsc::Receiver<Vec<PathBuf>> {
    let (send, receive) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let picked =
            crate::platform::dialogs::pick_files(Text::ImportAssets.plain(), "Assets", &IMPORTABLE);
        let _ = send.send(picked);
        ctx.request_repaint();
    });
    receive
}
