//! FBX objects and connections to an intermediate model in Rot's axes:
//! right-handed, Y up, metres.
use super::super::{error, AssetError, MAX_GLB_SOURCE_BYTES, MAX_MODEL_ITEMS};
use super::container::{Document, Node, Property};
use super::geometry::{self, Primitive, VertexTransform};
use super::skin::{self, RawCluster};
use glam::{DMat3, DMat4, DQuat, DVec3};
use std::collections::{BTreeMap, BTreeSet};

mod anim;
pub(super) use anim::{SceneClip, TrackProperty};

/// Most warnings kept per file; further ones are summarized.
const MAX_WARNINGS: usize = 24;
const MAX_NAME_CHARS: usize = 64;
/// Rot places at most 64 Group levels.
const MAX_DEPTH: usize = 64;
const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG_MAGIC: &[u8] = b"\xff\xd8\xff";

pub(super) struct Model {
    pub nodes: Vec<SceneNode>,
    pub roots: Vec<usize>,
    pub materials: Vec<SceneMaterial>,
    pub textures: Vec<SceneTexture>,
    pub skins: Vec<SceneSkin>,
    pub clips: Vec<SceneClip>,
    pub warnings: Vec<String>,
}

/// A skin in Rot's axes: joints as node indices and their inverse bind
/// matrices, which take the mesh's vertices into each joint's space.
pub(super) struct SceneSkin {
    pub name: String,
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<DMat4>,
}

pub(super) struct SceneNode {
    pub name: String,
    pub children: Vec<usize>,
    pub translation: DVec3,
    pub rotation: DQuat,
    pub scale: DVec3,
    pub primitives: Vec<Primitive>,
    /// Index into the model's skins.
    pub skin: Option<usize>,
}

#[derive(Debug, PartialEq)]
pub(super) struct SceneMaterial {
    pub name: Option<String>,
    pub base_color: [f64; 3],
    pub opacity: f64,
    pub emissive: [f64; 3],
    pub roughness: f64,
    pub base_color_texture: Option<usize>,
    pub normal_texture: Option<usize>,
}

pub(super) struct SceneTexture {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
    pub repeat: bool,
}

/// Collected warnings, deduplicated and bounded.
#[derive(Default)]
pub(super) struct Warnings(BTreeSet<String>);

impl Warnings {
    pub(super) fn add(&mut self, message: String) {
        self.0.insert(message);
    }

    fn finish(self) -> Vec<String> {
        let total = self.0.len();
        let mut list: Vec<String> = self.0.into_iter().take(MAX_WARNINGS).collect();
        if total > MAX_WARNINGS {
            list.push(format!(
                "{} more FBX warnings not shown.",
                total - MAX_WARNINGS
            ));
        }
        list
    }
}

/// A name that is safe to quote in a warning: no controls, bounded length.
pub(super) fn quoted(name: &str) -> String {
    let mut clean: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    if name.chars().count() > MAX_NAME_CHARS {
        clean.push('…');
    }
    format!("\"{clean}\"")
}

/// FBX object names are `Name\0\x01Class` in binary files.
pub(super) fn object_name(node: &Node) -> String {
    let raw = node.property(1).and_then(Property::as_bytes).unwrap_or(&[]);
    let raw = match raw.windows(2).position(|pair| pair == b"\0\x01") {
        Some(end) => &raw[..end],
        None => raw,
    };
    let name = String::from_utf8_lossy(raw);
    match name.split_once("::") {
        Some((_, rest)) if !raw.contains(&0) => rest.to_owned(),
        _ => name.into_owned(),
    }
}

fn subclass(node: &Node) -> &[u8] {
    node.property(2).and_then(Property::as_bytes).unwrap_or(&[])
}

fn object_id(node: &Node) -> Option<i64> {
    node.property(0).and_then(Property::as_i64)
}

fn string_child<'a>(node: &'a Node, name: &str) -> Option<&'a [u8]> {
    node.child(name)?.property(0)?.as_bytes()
}

/// `Properties70` of an object with its type's template as the fallback.
#[derive(Clone, Copy)]
struct Props<'a> {
    own: Option<&'a Node>,
    template: Option<&'a Node>,
}

impl<'a> Props<'a> {
    fn find(&self, name: &str) -> Option<&'a Node> {
        let lookup = |list: Option<&'a Node>| {
            list?
                .children_named("P")
                .find(|p| p.property(0).and_then(Property::as_bytes) == Some(name.as_bytes()))
        };
        lookup(self.own).or_else(|| lookup(self.template))
    }

    fn numbers<const N: usize>(&self, name: &str, default: [f64; N]) -> [f64; N] {
        let Some(p) = self.find(name) else {
            return default;
        };
        let mut out = default;
        for (index, value) in out.iter_mut().enumerate() {
            match p.property(4 + index).and_then(Property::as_f64) {
                Some(number) => *value = number,
                None => return default,
            }
        }
        out
    }

    fn number(&self, name: &str, default: f64) -> f64 {
        self.numbers(name, [default])[0]
    }

    fn vector(&self, name: &str, default: [f64; 3]) -> DVec3 {
        DVec3::from_array(self.numbers(name, default))
    }

    fn int(&self, name: &str, default: i64) -> i64 {
        self.find(name)
            .and_then(|p| p.property(4))
            .and_then(|value| value.as_i64().or_else(|| value.as_f64().map(|n| n as i64)))
            .unwrap_or(default)
    }

    fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }
}

/// Converts file axes and units to Rot's.
#[derive(Clone, Copy)]
struct Axes {
    /// Signed permutation from file axes to right, up, back (+Z).
    basis: DMat3,
    /// Metres per file unit.
    metres: f64,
}

impl Axes {
    fn read(document: &Document) -> Result<Self, AssetError> {
        let props = Props {
            own: document
                .node("GlobalSettings")
                .and_then(|node| node.child("Properties70")),
            template: None,
        };
        let axis = |name: &str, sign: &str, default: i64| -> Result<DVec3, AssetError> {
            let index = props.int(name, default);
            let sign = props.int(sign, 1);
            if !matches!(sign, -1 | 1) {
                return Err(error(format!(
                    "FBX GlobalSettings {name} sign {sign} is invalid"
                )));
            }
            let unit = match index {
                0 => DVec3::X,
                1 => DVec3::Y,
                2 => DVec3::Z,
                _ => {
                    return Err(error(format!(
                        "FBX GlobalSettings {name} {index} is invalid"
                    )))
                }
            };
            Ok(unit * sign as f64)
        };
        let right = axis("CoordAxis", "CoordAxisSign", 0)?;
        let up = axis("UpAxis", "UpAxisSign", 1)?;
        let front = axis("FrontAxis", "FrontAxisSign", 2)?;
        if right.dot(up) != 0. || right.dot(front) != 0. || up.dot(front) != 0. {
            return Err(error("FBX GlobalSettings names the same axis twice"));
        }
        // Rows map the file's right, up and front onto X, Y and Z.
        let basis = DMat3::from_cols(right, up, front).transpose();
        let centimetres = props.number("UnitScaleFactor", 1.0);
        if !(centimetres.is_finite() && (1e-6..=1e6).contains(&centimetres)) {
            return Err(error(format!(
                "FBX unit scale {centimetres} is outside 1e-6..1e6 centimetres"
            )));
        }
        Ok(Self {
            basis,
            metres: centimetres / 100.,
        })
    }

    fn matrix(self, factor: f64) -> DMat4 {
        DMat4::from_mat3(self.basis * factor)
    }

    /// How a subtree's local axes relate to the file's. The axis change
    /// sits on the roots only, as a rotation, so every node and bone keeps
    /// its own axes and a Z-up export imports like a Y-up one of the same
    /// scene. A mirroring axis change cannot be a rotation; it is folded
    /// into every node's axes and vertices instead.
    fn frame(self, factor: f64) -> DMat4 {
        if self.basis.determinant() > 0. {
            DMat4::from_scale(DVec3::splat(factor))
        } else {
            self.matrix(factor)
        }
    }
}

fn euler(degrees: DVec3, order: i64) -> DQuat {
    let r = degrees * (std::f64::consts::PI / 180.);
    let (x, y, z) = (
        DQuat::from_rotation_x(r.x),
        DQuat::from_rotation_y(r.y),
        DQuat::from_rotation_z(r.z),
    );
    // The order names the axis applied first; matrices compose right to left.
    match order {
        1 => y * z * x, // XZY
        2 => x * z * y, // YZX
        3 => z * x * y, // YXZ
        4 => y * x * z, // ZXY
        5 => x * y * z, // ZYX
        _ => z * y * x, // XYZ
    }
}

/// A Model's local transform: its `Lcl` values with pivots, offsets and
/// pre- and post-rotation. Animation replaces the `Lcl` values per key.
#[derive(Clone, Copy)]
pub(super) struct LocalTransform {
    /// `Lcl Translation`, `Lcl Rotation` (Euler degrees) and `Lcl Scaling`.
    pub lcl: [DVec3; 3],
    order: i64,
    rotation_offset: DVec3,
    rotation_pivot: DVec3,
    scaling_offset: DVec3,
    scaling_pivot: DVec3,
    pre: DQuat,
    post: DQuat,
}

impl LocalTransform {
    fn read(props: Props<'_>, name: &str) -> Result<Self, AssetError> {
        let order = props.int("RotationOrder", 0);
        if !(0..=5).contains(&order) {
            return Err(error(format!(
                "FBX model {} uses rotation order {order}, which is not supported",
                quoted(name)
            )));
        }
        Ok(Self {
            lcl: [
                props.vector("Lcl Translation", [0.; 3]),
                props.vector("Lcl Rotation", [0.; 3]),
                props.vector("Lcl Scaling", [1.; 3]),
            ],
            order,
            rotation_offset: props.vector("RotationOffset", [0.; 3]),
            rotation_pivot: props.vector("RotationPivot", [0.; 3]),
            scaling_offset: props.vector("ScalingOffset", [0.; 3]),
            scaling_pivot: props.vector("ScalingPivot", [0.; 3]),
            pre: euler(props.vector("PreRotation", [0.; 3]), 0),
            post: euler(props.vector("PostRotation", [0.; 3]), 0),
        })
    }

    /// The local matrix for these `Lcl` values.
    pub(super) fn matrix(&self, lcl: [DVec3; 3], name: &str) -> Result<DMat4, AssetError> {
        let t = DMat4::from_translation;
        let [translation, rotation, scaling] = lcl;
        let matrix = t(translation)
            * t(self.rotation_offset)
            * t(self.rotation_pivot)
            * DMat4::from_quat(self.pre * euler(rotation, self.order) * self.post.inverse())
            * t(-self.rotation_pivot)
            * t(self.scaling_offset)
            * t(self.scaling_pivot)
            * DMat4::from_scale(scaling)
            * t(-self.scaling_pivot);
        if !matrix.is_finite() {
            return Err(error(format!(
                "FBX model {} has a non-finite transform",
                quoted(name)
            )));
        }
        Ok(matrix)
    }
}

fn geometric_matrix(props: Props<'_>) -> DMat4 {
    DMat4::from_translation(props.vector("GeometricTranslation", [0.; 3]))
        * DMat4::from_quat(euler(props.vector("GeometricRotation", [0.; 3]), 0))
        * DMat4::from_scale(props.vector("GeometricScaling", [1.; 3]))
}

fn axis_lengths(matrix: &DMat4) -> DVec3 {
    DVec3::new(
        matrix.x_axis.truncate().length(),
        matrix.y_axis.truncate().length(),
        matrix.z_axis.truncate().length(),
    )
}

/// Whether the linear part is a rotation times a uniform scale.
fn similarity(matrix: &DMat4) -> bool {
    let lengths = axis_lengths(matrix);
    let mean = (lengths.x + lengths.y + lengths.z) / 3.;
    let [x, y, z] = [matrix.x_axis, matrix.y_axis, matrix.z_axis].map(|a| a.truncate());
    mean > 0.
        && lengths
            .to_array()
            .iter()
            .all(|l| (l - mean).abs() <= 1e-5 * mean)
        && [x.dot(y), x.dot(z), y.dot(z)]
            .iter()
            .all(|d| d.abs() <= 1e-5 * mean * mean)
}

fn decompose(matrix: DMat4, name: &str) -> Result<(DVec3, DQuat, DVec3), AssetError> {
    let named = |what: &str| error(format!("FBX model {}: {what}", quoted(name)));
    let lengths = axis_lengths(&matrix);
    if !lengths.is_finite() || lengths.min_element() <= 1e-12 {
        return Err(named("transform has zero or non-finite scale"));
    }
    let [x, y, z] = [matrix.x_axis, matrix.y_axis, matrix.z_axis]
        .map(|a| a.truncate())
        .into_iter()
        .zip(lengths.to_array())
        .map(|(axis, length)| axis / length)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| named("transform is invalid"))?;
    if [x.dot(y), x.dot(z), y.dot(z)]
        .iter()
        .any(|d: &f64| d.abs() > 1e-5)
    {
        return Err(named(
            "transform contains shear, which Rot cannot hold; apply scale before export",
        ));
    }
    if x.cross(y).dot(z) < 0. {
        return Err(named(
            "transform mirrors (negative scale), which Rot cannot hold; apply scale before export",
        ));
    }
    let rotation = DQuat::from_mat3(&DMat3::from_cols(x, y, z)).normalize();
    Ok((matrix.w_axis.truncate(), rotation, lengths))
}

/// Connections from one object to others, in file order, with the OP
/// property name.
type Links<'a> = BTreeMap<i64, Vec<(i64, Option<&'a [u8]>)>>;

enum TextureSource<'a> {
    Embedded(&'a [u8]),
    Candidates(Vec<String>),
}

enum TextureSlot {
    BaseColor,
    Normal,
}

fn texture_slot(property: &[u8]) -> Option<TextureSlot> {
    match property {
        b"DiffuseColor" | b"Diffuse" => Some(TextureSlot::BaseColor),
        b"NormalMap" => Some(TextureSlot::Normal),
        _ => None,
    }
}

fn embedded_content(video: &Node) -> Option<&[u8]> {
    video
        .child("Content")
        .and_then(|content| content.property(0))
        .and_then(Property::as_bytes)
        .filter(|bytes| !bytes.is_empty())
}

struct Reader<'a> {
    objects: BTreeMap<i64, &'a Node>,
    /// Child to parents, in file order, with the OP property name.
    parents: Links<'a>,
    /// Parent to children, in file order, with the OP property name.
    children: Links<'a>,
    templates: BTreeMap<&'a [u8], &'a Node>,
    embedded_videos: BTreeMap<&'a [u8], (i64, &'a [u8])>,
    axes: Axes,
    read_beside: &'a dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
    warnings: Warnings,
    materials: Vec<SceneMaterial>,
    material_index: BTreeMap<i64, usize>,
    textures: Vec<SceneTexture>,
    texture_index: BTreeMap<i64, Option<usize>>,
    texture_bytes: usize,
    /// Placed models: node index and the metres per file unit baked there.
    placed: BTreeMap<i64, (usize, f64)>,
    /// Skins read from meshes, resolved once every bone is placed.
    pending_skins: Vec<PendingSkin>,
    /// How each placed model's local transform becomes its node's.
    frames: BTreeMap<i64, NodeFrame>,
}

/// A placed model's transform and its conversion into Rot's axes: the
/// node's local matrix is `left * transform.matrix(lcl) * right`.
#[derive(Clone)]
struct NodeFrame {
    index: usize,
    name: String,
    transform: LocalTransform,
    left: DMat4,
    right: DMat4,
    inherit: i64,
}

struct PendingSkin {
    node: usize,
    mesh_bake: f64,
    skin: skin::Skin,
}

impl<'a> Reader<'a> {
    fn models(&self) -> Result<Vec<i64>, AssetError> {
        let models: Vec<i64> = self
            .objects
            .iter()
            .filter_map(|(&id, node)| (node.name == "Model").then_some(id))
            .collect();
        if models.len() > MAX_MODEL_ITEMS {
            return Err(error(format!(
                "FBX file has {} models; the limit is {MAX_MODEL_ITEMS}",
                models.len()
            )));
        }
        Ok(models)
    }

    fn mesh_materials(&self, id: i64) -> impl Iterator<Item = i64> + '_ {
        self.connected(id, "Material")
            .filter(|(_, property)| property.is_none())
            .filter_map(|(material, _)| object_id(material))
    }

    fn material_textures(&self, id: i64) -> impl Iterator<Item = (i64, &'a [u8])> + '_ {
        self.connected(id, "Texture")
            .filter_map(|(texture, property)| Some((object_id(texture)?, property?)))
    }

    /// Embedded content first, then paths beside the FBX by relative name
    /// and by file name. Preserve the order of the importer's fallback.
    fn texture_source(&self, id: i64, texture: &Node) -> TextureSource<'a> {
        let mut paths = Vec::new();
        for (video, _) in self.connected(id, "Video") {
            if let Some(bytes) = embedded_content(video) {
                return TextureSource::Embedded(bytes);
            }
            for field in ["RelativeFilename", "Filename", "FileName"] {
                paths.extend(string_child(video, field));
            }
        }
        for field in ["RelativeFilename", "FileName", "Filename"] {
            paths.extend(string_child(texture, field));
        }
        // Exporters embed a shared file once; other videos name the same file.
        if let Some((_, bytes)) = paths
            .iter()
            .filter_map(|name| self.embedded_videos.get(name))
            .min_by_key(|(id, _)| id)
        {
            return TextureSource::Embedded(bytes);
        }
        let mut seen = BTreeSet::new();
        let mut candidates = Vec::new();
        for raw in paths {
            let text = String::from_utf8_lossy(raw).replace('\\', "/");
            let relative = text.trim_start_matches("./");
            let file_name = relative.rsplit('/').next().unwrap_or_default();
            for candidate in [relative, file_name] {
                if !candidate.is_empty() && seen.insert(candidate.to_owned()) {
                    candidates.push(candidate.to_owned());
                }
            }
        }
        TextureSource::Candidates(candidates)
    }

    fn props(&self, node: &'a Node, kind: &[u8]) -> Props<'a> {
        Props {
            own: node.child("Properties70"),
            template: self.templates.get(kind).copied(),
        }
    }

    fn connected(
        &self,
        id: i64,
        class: &str,
    ) -> impl Iterator<Item = (&'a Node, Option<&'a [u8]>)> + '_ {
        let class = class.to_owned();
        self.children
            .get(&id)
            .into_iter()
            .flatten()
            .filter_map(move |&(child, property)| {
                let node = *self.objects.get(&child)?;
                (node.name == class).then_some((node, property))
            })
    }

    fn model_parent(&self, id: i64) -> Option<i64> {
        self.parents
            .get(&id)?
            .iter()
            .find_map(|&(parent, property)| {
                (property.is_none()
                    && (parent == 0
                        || self
                            .objects
                            .get(&parent)
                            .is_some_and(|node| node.name == "Model")))
                .then_some(parent)
            })
    }
}

fn reader<'a>(
    document: &'a Document,
    read_beside: &'a dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
) -> Result<Reader<'a>, AssetError> {
    let objects_node = document
        .node("Objects")
        .ok_or_else(|| error("FBX file has no Objects section"))?;
    let connections = document
        .node("Connections")
        .ok_or_else(|| error("FBX file has no Connections section"))?;
    let mut objects = BTreeMap::new();
    for object in &objects_node.children {
        let Some(id) = object_id(object) else {
            continue;
        };
        if id == 0 || objects.insert(id, object).is_some() {
            return Err(error(format!("FBX object ID {id} is repeated or reserved")));
        }
    }
    let mut parents: BTreeMap<i64, Vec<_>> = BTreeMap::new();
    let mut children: BTreeMap<i64, Vec<_>> = BTreeMap::new();
    for record in connections.children_named("C") {
        let kind = record.property(0).and_then(Property::as_bytes);
        let child = record.property(1).and_then(Property::as_i64);
        let parent = record.property(2).and_then(Property::as_i64);
        let (Some(kind), Some(child), Some(parent)) = (kind, child, parent) else {
            return Err(error("FBX connection record is malformed"));
        };
        let property = match kind {
            b"OO" => None,
            b"OP" => Some(
                record
                    .property(3)
                    .and_then(Property::as_bytes)
                    .ok_or_else(|| error("FBX property connection has no property name"))?,
            ),
            // Property-to-object and property-to-property links carry
            // animation and constraints, which this step does not import.
            _ => continue,
        };
        parents.entry(child).or_default().push((parent, property));
        children.entry(parent).or_default().push((child, property));
    }
    let mut templates = BTreeMap::new();
    if let Some(definitions) = document.node("Definitions") {
        for object_type in definitions.children_named("ObjectType") {
            let Some(template) = object_type
                .child("PropertyTemplate")
                .and_then(|template| template.child("Properties70"))
            else {
                continue;
            };
            if let Some(kind) = object_type.property(0).and_then(Property::as_bytes) {
                templates.entry(kind).or_insert(template);
            }
        }
    }
    let mut embedded_videos = BTreeMap::new();
    for (&id, video) in objects.iter().filter(|(_, node)| node.name == "Video") {
        if let Some(bytes) = embedded_content(video) {
            for field in ["RelativeFilename", "Filename"] {
                if let Some(name) = string_child(video, field) {
                    embedded_videos.entry(name).or_insert((id, bytes));
                }
            }
        }
    }
    Ok(Reader {
        objects,
        parents,
        children,
        templates,
        embedded_videos,
        axes: Axes::read(document)?,
        read_beside,
        warnings: Warnings::default(),
        materials: Vec::new(),
        material_index: BTreeMap::new(),
        textures: Vec::new(),
        texture_index: BTreeMap::new(),
        texture_bytes: 0,
        placed: BTreeMap::new(),
        pending_skins: Vec::new(),
        frames: BTreeMap::new(),
    })
}

/// Walk the texture links the importer can follow before building geometry.
pub(super) fn visit_resource_names(
    document: &Document,
    mut visit: impl FnMut(&str) -> Result<(), AssetError>,
) -> Result<(), AssetError> {
    let reader = reader(document, &|_| {
        unreachable!("dependency scan reads no resources")
    })?;
    let mut materials_seen = BTreeSet::new();
    let mut textures_seen = BTreeSet::new();
    for model in reader.models()? {
        if !reader
            .connected(model, "Geometry")
            .any(|(geometry, _)| subclass(geometry) == b"Mesh")
        {
            continue;
        }
        for material in reader.mesh_materials(model) {
            if !materials_seen.insert(material) {
                continue;
            }
            for (texture, property) in reader.material_textures(material) {
                if texture_slot(property).is_none() || !textures_seen.insert(texture) {
                    continue;
                }
                if let TextureSource::Candidates(paths) =
                    reader.texture_source(texture, reader.objects[&texture])
                {
                    for path in paths {
                        visit(&path)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// Read objects and connections into a model in Rot's axes and units.
pub(super) fn read(
    document: &Document,
    read_beside: &dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
) -> Result<Model, AssetError> {
    let mut reader = reader(document, read_beside)?;
    let connections = document
        .node("Connections")
        .expect("reader checked Connections");
    reader.note_omitted_content();
    let models = reader.models()?;
    // Roots and children in connection order.
    let mut roots = Vec::new();
    let mut child_lists: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    for record in connections.children_named("C") {
        let (Some(child), Some(parent)) = (
            record.property(1).and_then(Property::as_i64),
            record.property(2).and_then(Property::as_i64),
        ) else {
            continue;
        };
        if record.property(0).and_then(Property::as_bytes) != Some(b"OO")
            || !reader
                .objects
                .get(&child)
                .is_some_and(|n| n.name == "Model")
            || reader.model_parent(child) != Some(parent)
        {
            continue;
        }
        let list = if parent == 0 {
            &mut roots
        } else {
            child_lists.entry(parent).or_default()
        };
        if !list.contains(&child) {
            list.push(child);
        }
    }
    for &id in &models {
        if reader.model_parent(id).is_none() {
            // Not connected to the scene root or another model.
            roots.push(id);
        }
    }
    let mut model = Model {
        nodes: Vec::new(),
        roots: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        skins: Vec::new(),
        clips: Vec::new(),
        warnings: Vec::new(),
    };
    let mut visited = BTreeSet::new();
    for root in roots {
        let index = reader.node(root, None, &child_lists, &mut visited, &mut model, 0)?;
        model.roots.push(index);
    }
    if visited.len() != models.len() {
        return Err(error("FBX model hierarchy contains a cycle"));
    }
    reader.resolve_skins(&mut model)?;
    model.clips = reader.clips(document, &model)?;
    model.materials = std::mem::take(&mut reader.materials);
    model.textures = std::mem::take(&mut reader.textures);
    model.warnings = std::mem::take(&mut reader.warnings).finish();
    Ok(model)
}

/// The file-space world transform of the parent, its local transform and
/// how this subtree converts to Rot's units.
#[derive(Clone, Copy)]
struct ParentFrame {
    world: DMat4,
    local_scale: DVec3,
    /// Metres per file unit baked into this subtree's translations and vertices.
    bake: f64,
}

impl Reader<'_> {
    #[allow(clippy::too_many_arguments)]
    fn node(
        &mut self,
        id: i64,
        parent: Option<ParentFrame>,
        child_lists: &BTreeMap<i64, Vec<i64>>,
        visited: &mut BTreeSet<i64>,
        model: &mut Model,
        depth: usize,
    ) -> Result<usize, AssetError> {
        if !visited.insert(id) {
            return Err(error("FBX model hierarchy contains a cycle"));
        }
        if depth >= MAX_DEPTH {
            return Err(error(format!(
                "FBX model hierarchy is deeper than {MAX_DEPTH} levels"
            )));
        }
        let node = self.objects[&id];
        let name = object_name(node);
        let props = self.props(node, b"Model");
        let transform = LocalTransform::read(props, &name)?;
        let local = transform.matrix(transform.lcl, &name)?;
        let inherit = props.int("InheritType", 0);
        let world = match parent {
            None => local,
            Some(frame) => {
                match inherit {
                    1 => {}
                    // RrSs: equal to RSrs while the parent's world scale is uniform.
                    0 if similarity(&frame.world) => {}
                    // Rrs: equal to RSrs while the parent has no local scale.
                    2 if (frame.local_scale - DVec3::ONE).abs().max_element() <= 1e-6 => {}
                    inherit => {
                        let what = match inherit {
                            0 => "inherit type RrSs under a non-uniformly scaled parent",
                            2 => "inherit type Rrs (segment scale compensation) under a scaled parent",
                            _ => "an unknown inherit type",
                        };
                        return Err(error(format!(
                            "FBX model {} uses {what}, which Rot cannot hold",
                            quoted(&name)
                        )));
                    }
                }
                frame.world * local
            }
        };
        let metres = self.axes.metres;
        let (bake, left, right) = match parent {
            Some(frame) => {
                let into = self.axes.frame(frame.bake);
                (frame.bake, into, into.inverse())
            }
            None => {
                // Keep the root's own scale nearest one: Blender scales root
                // objects by 100 in centimetre files, other tools do not.
                let lengths = axis_lengths(&local);
                let mean = (lengths.x * lengths.y * lengths.z).cbrt();
                let bake = if (metres * mean).ln().abs() < mean.ln().abs() {
                    1.0
                } else {
                    metres
                };
                let into = self.axes.frame(bake);
                (bake, self.axes.matrix(metres), into.inverse())
            }
        };
        let (translation, rotation, scale) = decompose(left * local * right, &name)?;
        let (primitives, skin) = self.mesh(id, &name, props, bake, &world)?;
        self.note_attribute(id, node, &name);
        let index = model.nodes.len();
        if let Some(skin) = skin {
            self.pending_skins.push(PendingSkin {
                node: index,
                mesh_bake: bake,
                skin,
            });
        }
        self.placed.insert(id, (index, bake));
        self.frames.insert(
            id,
            NodeFrame {
                index,
                name: name.clone(),
                transform,
                left,
                right,
                inherit,
            },
        );
        model.nodes.push(SceneNode {
            name,
            children: Vec::new(),
            translation,
            rotation,
            scale,
            primitives,
            skin: None,
        });
        let frame = ParentFrame {
            world,
            local_scale: transform.lcl[2],
            bake,
        };
        for &child in child_lists.get(&id).into_iter().flatten() {
            let child_index =
                self.node(child, Some(frame), child_lists, visited, model, depth + 1)?;
            model.nodes[index].children.push(child_index);
        }
        Ok(index)
    }

    fn mesh(
        &mut self,
        id: i64,
        name: &str,
        props: Props<'_>,
        bake: f64,
        world: &DMat4,
    ) -> Result<(Vec<Primitive>, Option<skin::Skin>), AssetError> {
        let geometries: Vec<&Node> = self.connected(id, "Geometry").map(|(n, _)| n).collect();
        let Some(geometry) = geometries
            .iter()
            .copied()
            .find(|geometry| subclass(geometry) == b"Mesh")
        else {
            if let Some(other) = geometries.first() {
                self.warnings.add(format!(
                    "Geometry {} of type {} on {} omitted; only polygon meshes import.",
                    quoted(&object_name(other)),
                    quoted(&String::from_utf8_lossy(subclass(other))),
                    quoted(name)
                ));
            }
            return Ok((Vec::new(), None));
        };
        let material_ids: Vec<_> = self.mesh_materials(id).collect();
        let mut slots = Vec::with_capacity(material_ids.len());
        for material in material_ids {
            slots.push(self.material(material)?);
        }
        let to_rot = self.axes.frame(bake);
        let geometric = geometric_matrix(props);
        let transform = VertexTransform::new(to_rot * geometric);
        let geometry_name = object_name(geometry);
        let label = if geometry_name.is_empty() {
            name
        } else {
            &geometry_name
        };
        let skin = self.skin(geometry, name, &geometric, world)?;
        let primitives = geometry::build(
            geometry,
            label,
            &transform,
            &slots,
            skin.as_ref().map(|skin| &skin.influences),
            &mut self.warnings,
        )?;
        if let Some(skin) = &skin {
            if skin.influences.dropped {
                self.warnings.add(format!(
                    "Mesh {}: vertices kept their four largest bone influences.",
                    quoted(name)
                ));
            }
            if let Some(kind) = &skin.non_linear {
                self.warnings.add(format!(
                    "Skin on {} uses {} skinning; imported as linear.",
                    quoted(name),
                    quoted(kind)
                ));
            }
        }
        Ok((primitives, skin))
    }

    /// The skin deformer on a mesh geometry, read and checked.
    fn skin(
        &mut self,
        geometry: &Node,
        name: &str,
        geometric: &DMat4,
        world: &DMat4,
    ) -> Result<Option<skin::Skin>, AssetError> {
        let Some(geometry_id) = object_id(geometry) else {
            return Ok(None);
        };
        let skins: Vec<&Node> = self
            .connected(geometry_id, "Deformer")
            .map(|(n, _)| n)
            .filter(|n| subclass(n) == b"Skin")
            .collect();
        let Some(&deformer) = skins.first() else {
            return Ok(None);
        };
        if skins.len() > 1 {
            return Err(error(format!(
                "FBX mesh {} has {} skins; Rot holds one per mesh",
                quoted(name),
                skins.len()
            )));
        }
        if !geometric.abs_diff_eq(DMat4::IDENTITY, 1e-9) {
            self.warnings.add(format!(
                "Skin on {} not imported: the mesh has a geometric transform; \
                 the mesh imports in its bind pose.",
                quoted(name)
            ));
            return Ok(None);
        }
        let skin_id = object_id(deformer).unwrap_or_default();
        let clusters: Vec<RawCluster<'_>> = self
            .connected(skin_id, "Deformer")
            .map(|(n, _)| n)
            .filter(|n| subclass(n) == b"Cluster")
            .map(|node| RawCluster {
                node,
                name: object_name(node),
                bone: object_id(node).and_then(|cluster| {
                    self.connected(cluster, "Model")
                        .next()
                        .and_then(|(bone, _)| object_id(bone))
                }),
            })
            .collect();
        if clusters.is_empty() {
            self.warnings.add(format!(
                "Skin on {} has no bones; the mesh imports unskinned.",
                quoted(name)
            ));
            return Ok(None);
        }
        skin::read(
            deformer,
            &clusters,
            geometry::control_points(geometry),
            name,
            world,
        )
        .map(Some)
    }

    /// Joints as node indices and inverse bind matrices in Rot's axes.
    fn resolve_skins(&mut self, model: &mut Model) -> Result<(), AssetError> {
        for pending in std::mem::take(&mut self.pending_skins) {
            let mesh_name = model.nodes[pending.node].name.clone();
            let from_mesh = self.axes.frame(pending.mesh_bake).inverse();
            let mut joints = Vec::with_capacity(pending.skin.clusters.len());
            let mut inverse_bind = Vec::with_capacity(pending.skin.clusters.len());
            for cluster in &pending.skin.clusters {
                let &(joint, bone_bake) = self.placed.get(&cluster.bone).ok_or_else(|| {
                    error(format!(
                        "FBX skin on {}: a bone is not in the model hierarchy",
                        quoted(&mesh_name)
                    ))
                })?;
                let matrix = self.axes.frame(bone_bake) * cluster.geometry_to_bone * from_mesh;
                if !matrix.as_mat4().is_finite() {
                    return Err(error(format!(
                        "FBX skin on {}: a bind matrix is out of range",
                        quoted(&mesh_name)
                    )));
                }
                joints.push(joint);
                inverse_bind.push(matrix);
            }
            model.nodes[pending.node].skin = Some(model.skins.len());
            model.skins.push(SceneSkin {
                name: pending.skin.name,
                joints,
                inverse_bind,
            });
        }
        Ok(())
    }

    fn material(&mut self, id: i64) -> Result<usize, AssetError> {
        if let Some(&index) = self.material_index.get(&id) {
            return Ok(index);
        }
        let node = self.objects[&id];
        let name = object_name(node);
        let props = self.props(node, b"Material");
        let shading = string_child(node, "ShadingModel")
            .map(|s| String::from_utf8_lossy(s).to_ascii_lowercase())
            .unwrap_or_else(|| "phong".into());
        let color = |props: Props<'_>, names: &[&str], default: [f64; 3]| {
            names
                .iter()
                .find(|n| props.has(n))
                .map_or(default, |n| props.numbers(n, default))
        };
        let diffuse = color(props, &["DiffuseColor", "Diffuse"], [0.8; 3]);
        let diffuse_factor = props.number("DiffuseFactor", 1.0);
        let base_color = diffuse.map(|c| unit(c * diffuse_factor));
        let opacity = if props.has("Opacity") {
            unit(props.number("Opacity", 1.0))
        } else {
            unit(1. - props.number("TransparencyFactor", 0.0))
        };
        let emissive_factor = props.number("EmissiveFactor", 1.0);
        let emissive = color(props, &["EmissiveColor", "Emissive"], [0.0; 3])
            .map(|c| finite_or_zero(c * emissive_factor).max(0.));
        let lambert = shading == "lambert";
        if !lambert && shading != "phong" {
            self.warnings.add(format!(
                "Material {} uses shading model {}; imported from its Phong values.",
                quoted(&name),
                quoted(&shading)
            ));
        }
        // Blender writes (1 - roughness)^2 * 100; this inverts it, and maps
        // other tools' Phong exponents of 0..100 onto roughness 1..0.
        let roughness = if lambert {
            1.0
        } else {
            let exponent = if props.has("ShininessExponent") {
                props.number("ShininessExponent", 20.)
            } else {
                props.number("Shininess", 20.)
            };
            1. - unit(finite_or_zero(exponent) / 100.).sqrt()
        };
        let mut material = SceneMaterial {
            name: material_name(&name),
            base_color,
            opacity,
            emissive,
            roughness,
            base_color_texture: None,
            normal_texture: None,
        };
        let textures: Vec<_> = self.material_textures(id).collect();
        for (texture, property) in textures {
            let slot = match texture_slot(property) {
                Some(TextureSlot::BaseColor) => &mut material.base_color_texture,
                Some(TextureSlot::Normal) => &mut material.normal_texture,
                None => {
                    self.warnings.add(format!(
                        "Material {}: {} map omitted.",
                        quoted(&name),
                        quoted(&String::from_utf8_lossy(property))
                    ));
                    continue;
                }
            };
            if slot.is_some() {
                self.warnings.add(format!(
                    "Material {}: only the first layered texture imported.",
                    quoted(&name)
                ));
                continue;
            }
            *slot = self.texture(texture, &name);
        }
        if material.base_color_texture.is_some() {
            // An FBX texture replaces the colour it is connected to; glTF
            // multiplies its factor with the texture.
            material.base_color = [unit(diffuse_factor); 3];
        }
        let index = self.materials.len();
        self.materials.push(material);
        self.material_index.insert(id, index);
        Ok(index)
    }

    fn texture(&mut self, id: i64, material: &str) -> Option<usize> {
        if let Some(&index) = self.texture_index.get(&id) {
            return index;
        }
        let node = self.objects[&id];
        let name = object_name(node);
        let props = self.props(node, b"Texture");
        let wrap = [props.int("WrapModeU", 0), props.int("WrapModeV", 0)];
        if props.vector("Translation", [0.; 3]) != DVec3::ZERO
            || props.vector("Rotation", [0.; 3]) != DVec3::ZERO
            || props.vector("Scaling", [1.; 3]) != DVec3::ONE
        {
            self.warnings
                .add(format!("Texture {}: UV transform omitted.", quoted(&name)));
        }
        let found = self.texture_bytes(id, node);
        let index = match found {
            Ok(bytes) => {
                let mime = if bytes.starts_with(PNG_MAGIC) {
                    Some("image/png")
                } else if bytes.starts_with(JPEG_MAGIC) {
                    Some("image/jpeg")
                } else {
                    None
                };
                let total = self.texture_bytes.saturating_add(bytes.len());
                match mime {
                    Some(_) if total > MAX_GLB_SOURCE_BYTES => {
                        self.warnings.add(format!(
                            "Texture {} omitted: textures exceed the 64 MiB model limit.",
                            quoted(&name)
                        ));
                        None
                    }
                    Some(mime) => {
                        self.texture_bytes = total;
                        self.textures.push(SceneTexture {
                            bytes,
                            mime,
                            repeat: wrap != [1, 1],
                        });
                        Some(self.textures.len() - 1)
                    }
                    None => {
                        self.warnings.add(format!(
                            "Texture {} on material {} omitted: only PNG and JPEG import.",
                            quoted(&name),
                            quoted(material)
                        ));
                        None
                    }
                }
            }
            Err(looked) => {
                self.warnings.add(format!(
                    "Texture {} on material {} not found; looked for {looked}.",
                    quoted(&name),
                    quoted(material)
                ));
                None
            }
        };
        self.texture_index.insert(id, index);
        index
    }

    fn texture_bytes(&self, id: i64, texture: &Node) -> Result<Vec<u8>, String> {
        let paths = match self.texture_source(id, texture) {
            TextureSource::Embedded(bytes) => return Ok(bytes.to_vec()),
            TextureSource::Candidates(paths) => paths,
        };
        for candidate in &paths {
            if let Ok(bytes) = (self.read_beside)(candidate) {
                return Ok(bytes);
            }
        }
        if paths.is_empty() {
            return Err("no file name".into());
        }
        Err(paths
            .iter()
            .take(3)
            .map(|t| quoted(t))
            .collect::<Vec<_>>()
            .join(", "))
    }

    fn note_attribute(&mut self, id: i64, node: &Node, name: &str) {
        let mut kinds: Vec<&[u8]> = vec![subclass(node)];
        kinds.extend(
            self.connected(id, "NodeAttribute")
                .map(|(attribute, _)| subclass(attribute)),
        );
        for kind in kinds {
            let what = match kind {
                b"Light" => "Light",
                b"Camera" | b"CameraStereo" => "Camera",
                _ => continue,
            };
            self.warnings.add(format!(
                "{what} {} not imported; its node is kept.",
                quoted(name)
            ));
            break;
        }
    }

    /// Blend shapes are a later step of the reader.
    fn note_omitted_content(&mut self) {
        let mut notes = Vec::new();
        for (&id, node) in &self.objects {
            let kind = subclass(node);
            let owner = || {
                self.parents
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .find_map(|(parent, _)| self.objects.get(parent))
                    .map(|n| quoted(&object_name(n)))
                    .unwrap_or_else(|| quoted(&object_name(node)))
            };
            if node.name == "Deformer" && kind == b"BlendShape" {
                notes.push(format!("Blend shapes on {} not imported.", owner()));
            }
        }
        for note in notes {
            self.warnings.add(note);
        }
    }
}

fn unit(value: f64) -> f64 {
    finite_or_zero(value).clamp(0., 1.)
}

fn finite_or_zero(value: f64) -> f64 {
    if value.is_finite() {
        value
    } else {
        0.
    }
}

/// A material name the GLB importer accepts, or none for its fallback.
fn material_name(name: &str) -> Option<String> {
    let cleaned: String = name
        .chars()
        .map(|c| if c == '/' { '-' } else { c })
        .filter(|c| !c.is_control())
        .collect();
    let mut cleaned = cleaned.trim().to_owned();
    while cleaned.len() > 128 {
        cleaned.pop();
    }
    let cleaned = cleaned.trim_end().to_owned();
    (!cleaned.is_empty()).then_some(cleaned)
}
