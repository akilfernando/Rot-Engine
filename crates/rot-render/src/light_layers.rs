//! A Light's Affects Layers in the draw data.
//!
//! An instance carries its object's layer (0 to 31) beside the terrain
//! layer flag in `Instance::normal[2][3]`: `-layer` for an ordinary draw
//! and `1 + layer` for one with terrain layers, so the shaders' `> 0.5`
//! test for the flag still holds, Default writes the value it always had
//! and every value is exact in an f32. The surface and scene shaders read
//! it back in `object_layer`.
//!
//! A packed light carries the layers it leaves OUT, so zero, which every
//! light at its defaults has, reaches everything. The shaders skip a light
//! for an object it leaves out, and [`reaches`] keeps the object from that
//! light's shadow maps.
use super::Instance;

/// The layers a light with these Affects Layers leaves out.
pub(crate) fn excluded(affects_layers: u32) -> u32 {
    !affects_layers
}

/// `Instance::normal[2][3]` for a draw with this terrain layer flag whose
/// object is on `layer`.
pub(crate) fn tag(terrain_flag: f32, layer: u8) -> f32 {
    if terrain_flag > 0.5 {
        1.0 + f32::from(layer)
    } else {
        0.0 - f32::from(layer)
    }
}

/// The layer in an instance's tag, as the shaders' `object_layer` reads it.
pub(crate) fn object_layer(instance: &Instance) -> u32 {
    let tag = instance.normal[2][3];
    if tag > 0.5 {
        (tag - 1.0) as u32
    } else {
        -tag as u32
    }
}

/// Whether a light that leaves out `excluded` lights this instance, and so
/// takes a shadow from it.
pub(crate) fn reaches(excluded: u32, instance: &Instance) -> bool {
    excluded == 0 || excluded & 1u32.wrapping_shl(object_layer(instance)) == 0
}

#[cfg(test)]
#[path = "light_layers_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "light_layers_probe.rs"]
mod probe;
