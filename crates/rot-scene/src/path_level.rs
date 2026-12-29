//! The line under a Path Mesh that Flatten Along Path levels a terrain to.
use super::*;

/// The ground to level under a road, for Flatten Along Path.
#[derive(Clone, Debug)]
pub struct LevelLine {
    /// The terrain's mesh asset.
    pub asset: String,
    /// Places along the middle of the road in the terrain's own space, at
    /// the height the ground should have.
    pub line: Vec<[f32; 3]>,
    /// World units one unit of the terrain's X and Z covers.
    pub scale: [f32; 2],
    /// The longer side of one grid square, in world units.
    pub square: f32,
}

/// Why there is nothing to level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelError {
    /// The object has no enabled Path Mesh along a path of some length.
    NoMesh,
    NoTerrain,
    /// The terrain leans, so its heights are not world heights.
    Tilted,
}

/// The line Flatten Along Path levels under an object's Path Mesh: on the
/// terrain under most of it. A mesh that follows the ground keeps the
/// ground's height along its middle, evened out over its own width; one
/// that does not brings the ground to its path.
pub fn level_line(
    scene: &ComponentScene,
    parents: &[Option<usize>],
    enabled: &[bool],
    meshes: &MeshMap,
    world: &[DMat4],
    owner: usize,
) -> Result<LevelLine, LevelError> {
    let planned = PlannedPathMesh::of_object(scene, parents, enabled, meshes, owner)
        .ok_or(LevelError::NoMesh)?;
    let points: Vec<_> = planned
        .points
        .iter()
        .map(|&index| world[index].w_axis.truncate())
        .collect();
    let table = planned
        .path
        .and_then(|path| PathTable::build(&points, path))
        .ok_or(LevelError::NoMesh)?;
    let found = grounds(scene, enabled, meshes);
    let grounds: Vec<Option<Ground>> = found
        .iter()
        .map(|ground| Ground::new(&ground.mesh, &ground.grid, world[ground.owner]))
        .collect();
    let steps = (table.length().ceil() as usize).clamp(1, MAX_RINGS);
    let places: Vec<_> = (0..=steps)
        .map(|step| {
            let distance = table.length() * step as f64 / steps as f64;
            // The end of a closed path is its start.
            table.position_at(if step == steps && !table.closed() {
                table.length()
            } else {
                distance
            })
        })
        .collect();
    let (count, chosen) = grounds
        .iter()
        .enumerate()
        .map(|(index, ground)| {
            let under = places
                .iter()
                .filter(|place| {
                    ground
                        .as_ref()
                        .is_some_and(|ground| ground.height(place.x, place.z).is_some())
                })
                .count();
            (under, index)
        })
        // The first in the Hierarchy of those under as much of it.
        .max_by_key(|&(under, index)| (under, std::cmp::Reverse(index)))
        .filter(|&(under, _)| under > 0)
        .ok_or(LevelError::NoTerrain)?;
    debug_assert!(count > 0);
    let ground = grounds[chosen].as_ref().ok_or(LevelError::NoTerrain)?;
    let matrix = world[found[chosen].owner];
    let level = |axis: glam::DVec4| axis.y.abs() <= 1e-4 * axis.length();
    if !level(matrix.x_axis)
        || !level(matrix.z_axis)
        || matrix.y_axis.x.hypot(matrix.y_axis.z) > 1e-4 * matrix.y_axis.length()
    {
        return Err(LevelError::Tilted);
    }
    let heights: Vec<Option<f64>> = if planned.settings.follow_ground {
        let own: Vec<_> = places
            .iter()
            .map(|place| ground.height(place.x, place.z))
            .collect();
        // Even out over the road's width either way.
        let reach = f64::from(planned.settings.width) * steps as f64 / table.length();
        let reach = (reach.ceil() as usize).max(1);
        (0..own.len())
            .map(|index| {
                own[index]?;
                let near = &own[index.saturating_sub(reach)..(index + reach + 1).min(own.len())];
                let known = near.iter().flatten();
                Some(known.clone().sum::<f64>() / known.count() as f64)
            })
            .collect()
    } else {
        places.iter().map(|place| Some(place.y)).collect()
    };
    let inverse = matrix.inverse();
    let line: Vec<[f32; 3]> = places
        .iter()
        .zip(heights)
        .filter_map(|(place, height)| {
            let place = glam::DVec3::new(place.x, height?, place.z);
            Some(inverse.transform_point3(place).as_vec3().to_array())
        })
        .collect();
    if line.len() < 2 {
        return Err(LevelError::NoTerrain);
    }
    let length = |axis: glam::DVec4| axis.truncate().length() as f32;
    let scale = [length(matrix.x_axis), length(matrix.z_axis)];
    let step = found[chosen].grid.step();
    Ok(LevelLine {
        asset: found[chosen].asset.to_string(),
        line,
        scale,
        square: (step[0] * scale[0]).max(step[1] * scale[1]),
    })
}
