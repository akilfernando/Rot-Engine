//! Binding and searching directed links, and advancing a route with crossings.
use std::collections::{BTreeMap, HashSet};

use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::navigation::NavLink;

use super::{Arc, DMat4, NavCommand, NavGrid, Node, NonZeroU64, Searched, STEP};

const POSITION_EPSILON: f64 = 1e-6;

#[cfg(test)]
thread_local! {
    static BINDING_ATTEMPTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn take_binding_attempts() -> usize {
    BINDING_ATTEMPTS.with(|attempts| attempts.replace(0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavLinkBindingStatus {
    Bound,
    Disabled,
    InvalidTransform,
    UnboundStart,
    UnboundEnd,
    UnboundBoth,
    SameCell,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NavLinkSlot {
    pub(crate) id: Arc<str>,
    link: NavLink,
    enabled: bool,
    owner: DMat4,
}

impl NavLinkSlot {
    pub(crate) fn collect(
        scene: &ComponentScene,
        world: &[DMat4],
        enabled: impl Fn(usize) -> bool,
    ) -> Vec<Self> {
        Self::of(scene, 0..scene.objects.len(), world, &enabled).collect()
    }

    /// The links on the objects at `owners`.
    pub(super) fn of<'a>(
        scene: &'a ComponentScene,
        owners: impl Iterator<Item = usize> + 'a,
        world: &'a [DMat4],
        enabled: &'a impl Fn(usize) -> bool,
    ) -> impl Iterator<Item = Self> + 'a {
        owners.flat_map(move |index| {
            scene.objects[index]
                .components
                .iter()
                .filter_map(move |part| {
                    let Component::NavLink(link) = &part.kind else {
                        return None;
                    };
                    Some(Self {
                        id: part.id.as_str().into(),
                        link: link.clone(),
                        enabled: part.enabled && enabled(index),
                        owner: world[index],
                    })
                })
        })
    }

    #[cfg(test)]
    pub(super) fn at(id: &str, link: NavLink, owner: DMat4) -> Self {
        Self {
            id: id.into(),
            link,
            enabled: true,
            owner,
        }
    }

    /// Whether this is that component as it stands now.
    pub(super) fn is(&self, id: &str, link: &NavLink, enabled: bool, owner: &DMat4) -> bool {
        *self.id == *id && self.enabled == enabled && self.owner == *owner && self.link == *link
    }

    pub(crate) fn status(&self, grid: Option<&NavGrid>) -> NavLinkBindingStatus {
        self.bind(grid)
            .map_or_else(|error| error, |_| NavLinkBindingStatus::Bound)
    }

    fn bind(&self, grid: Option<&NavGrid>) -> Result<[Endpoint; 2], NavLinkBindingStatus> {
        use NavLinkBindingStatus::*;
        if !self.enabled {
            return Err(Disabled);
        }
        let [start, end] = self
            .link
            .world_endpoints(self.owner)
            .ok_or(InvalidTransform)?;
        let grid = grid.ok_or(UnboundBoth)?;
        match (grid.link_endpoint(start), grid.link_endpoint(end)) {
            (Some(start), Some(end)) if start.node != end.node => Ok([start, end]),
            (Some(_), Some(_)) => Err(SameCell),
            (None, None) => Err(UnboundBoth),
            (None, Some(_)) => Err(UnboundStart),
            (Some(_), None) => Err(UnboundEnd),
        }
    }
}

#[derive(Clone, Copy)]
struct Endpoint {
    node: Node,
    point: [f64; 3],
}

#[derive(Clone, Debug, PartialEq)]
struct Crossing {
    id: Arc<str>,
    start: [f64; 3],
    end: [f64; 3],
    arc_height: f64,
    length: f64,
}

#[derive(Debug)]
pub(super) struct DirectedLink {
    from: usize,
    pub(super) to: Node,
    pub(super) cost: f64,
    crossing: Crossing,
}

#[derive(Debug)]
pub(super) struct GridLinks {
    edges: Vec<DirectedLink>,
    regions: BTreeMap<u32, Vec<u32>>,
}

impl GridLinks {
    pub(super) fn leaving(&self, cell: usize) -> impl Iterator<Item = (usize, &DirectedLink)> + '_ {
        let start = self.edges.partition_point(|edge| edge.from < cell);
        self.edges[start..]
            .iter()
            .take_while(move |edge| edge.from == cell)
            .enumerate()
            .map(move |(index, edge)| (start + index, edge))
    }

    pub(super) fn reachable(&self, start: u32) -> HashSet<u32> {
        let mut seen = HashSet::from([start]);
        let mut pending = vec![start];
        while let Some(region) = pending.pop() {
            if let Some(next) = self.regions.get(&region) {
                pending.extend(next.iter().copied().filter(|&region| seen.insert(region)));
            }
        }
        seen
    }
}

impl NavGrid {
    /// The span an endpoint binds to: the one in its cell within a step of
    /// its height, the nearest on ground with lower spans.
    fn link_endpoint(&self, [x, y, z]: [f64; 3]) -> Option<Endpoint> {
        let node = self.step_to(y, self.index(self.cell_of(x, z)?), STEP)?;
        let height = self.node_height(node)?;
        Some(Endpoint {
            node,
            point: [x, height, z],
        })
    }

    /// The ground height a link endpoint at `point` binds to.
    #[cfg(test)]
    pub(super) fn link_endpoint_height(&self, point: [f64; 3]) -> Option<f64> {
        self.link_endpoint(point).map(|endpoint| endpoint.point[1])
    }

    pub(crate) fn bind_links(&mut self, slots: &[NavLinkSlot]) {
        self.links = None;
        if slots.is_empty() {
            return;
        }
        let mut edges = Vec::new();
        let mut regions: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for slot in slots {
            #[cfg(test)]
            BINDING_ATTEMPTS.with(|attempts| attempts.set(attempts.get() + 1));
            let Ok([start, end]) = slot.bind(Some(self)) else {
                continue;
            };
            let id = Arc::clone(&slot.id);
            let mut directed = |from: Endpoint, to: Endpoint| {
                let length = horizontal_distance(from.point, to.point);
                // Travel from and back to the cell centres through the
                // authored anchors. Euclidean centre distance is a lower bound.
                let cost = (horizontal_distance(self.cell_point(from.node), from.point)
                    + length
                    + horizontal_distance(to.point, self.cell_point(to.node)))
                    / self.cell;
                let from_index = from.node;
                let from_region = self.regions[from_index];
                let to_region = self.regions[to.node];
                if from_region != to_region {
                    regions.entry(from_region).or_default().push(to_region);
                }
                edges.push(DirectedLink {
                    from: from_index,
                    to: to.node,
                    cost,
                    crossing: Crossing {
                        id: Arc::clone(&id),
                        start: from.point,
                        end: to.point,
                        arc_height: f64::from(slot.link.arc_height),
                        length,
                    },
                });
            };
            directed(start, end);
            if slot.link.bidirectional {
                directed(end, start);
            }
        }
        if !edges.is_empty() {
            edges.sort_by(|a, b| {
                a.from
                    .cmp(&b.from)
                    .then_with(|| a.crossing.id.cmp(&b.crossing.id))
            });
            self.links = Some(Arc::new(GridLinks { edges, regions }));
        }
    }

    pub(super) fn route(&self, start: [f64; 3], goal: [f64; 3]) -> Option<NavRoute> {
        match self.plan(start, goal, usize::MAX, &mut 0) {
            Plan::Route {
                route,
                complete: true,
            } => Some(route),
            _ => None,
        }
    }

    /// The route an agent standing at `start` takes to `goal`, searching at
    /// most `limit` cells and adding the cells searched to `work`. A search
    /// stopped by the limit gives the route to the searched cell estimated
    /// nearest the goal, marked incomplete.
    pub(crate) fn plan(
        &self,
        start: [f64; 3],
        goal: [f64; 3],
        limit: usize,
        work: &mut usize,
    ) -> Plan {
        match self.standing_node(start) {
            Some(from) => self.plan_from(from, goal, limit, work),
            None => Plan::NoGround,
        }
    }

    /// [`Self::plan`] for an agent standing on the node `from`.
    pub(super) fn plan_from(
        &self,
        from: Node,
        goal: [f64; 3],
        limit: usize,
        work: &mut usize,
    ) -> Plan {
        let Some(links) = &self.links else {
            let region = self.regions[from];
            let Some(to) = self.goal_node(goal, |target| target == region) else {
                return Plan::Unreachable;
            };
            return match self.search_within::<false>(from, to, limit, work) {
                Searched::Found((cells, _)) => Plan::Route {
                    route: NavRoute::Walking(self.ground_points(&cells, to, goal)),
                    complete: true,
                },
                Searched::Stopped((cells, _)) => {
                    let end = *cells.last().expect("a route has its start");
                    Plan::Route {
                        route: NavRoute::Walking(self.ground_points(
                            &cells,
                            end,
                            self.cell_point(end),
                        )),
                        complete: false,
                    }
                }
                Searched::Failed => Plan::Unreachable,
            };
        };
        let reachable = links.reachable(self.regions[from]);
        let Some(to) = self.goal_node(goal, |region| reachable.contains(&region)) else {
            return Plan::Unreachable;
        };
        let ((cells, incoming), end, goal, complete) =
            match self.search_within::<true>(from, to, limit, work) {
                Searched::Found(path) => (path, to, goal, true),
                Searched::Stopped(path) => {
                    let end = *path.0.last().expect("a route has its start");
                    (path, end, self.cell_point(end), false)
                }
                Searched::Failed => return Plan::Unreachable,
            };
        let to = end;
        let route = if incoming.iter().all(Option::is_none) {
            NavRoute::Walking(self.ground_points(&cells, to, goal))
        } else {
            self.linked_route(links, &cells, incoming, to, goal)
        };
        Plan::Route { route, complete }
    }

    /// Whether an agent standing at `start` has a route to `goal`, by the
    /// connected stretches of ground and the links between them alone.
    pub(super) fn reaches(&self, start: [f64; 3], goal: [f64; 3]) -> Option<bool> {
        let from = self.standing_node(start)?;
        let region = self.regions[from];
        Some(match &self.links {
            None => self.goal_node(goal, |target| target == region).is_some(),
            Some(links) => {
                let reachable = links.reachable(region);
                self.goal_node(goal, |target| reachable.contains(&target))
                    .is_some()
            }
        })
    }

    fn linked_route(
        &self,
        links: &GridLinks,
        cells: &[Node],
        incoming: Vec<Option<usize>>,
        to: Node,
        goal: [f64; 3],
    ) -> NavRoute {
        let mut segments = Vec::new();
        let mut anchor = 0;
        let mut links_left = 0;
        for (index, edge) in incoming.into_iter().enumerate() {
            let Some(edge) = edge else {
                continue;
            };
            if anchor > 0 && anchor < index {
                segments.push(Segment::Walk(self.cell_point(cells[anchor])));
            }
            self.smooth(&cells[anchor..=index], |point| {
                segments.push(Segment::Walk(point))
            });
            segments.push(Segment::Cross(links.edges[edge].crossing.clone()));
            links_left += 1;
            anchor = index + 1;
        }
        if anchor + 1 < cells.len() {
            segments.push(Segment::Walk(self.cell_point(cells[anchor])));
        }
        segments.extend(
            self.ground_points(&cells[anchor..], to, goal)
                .into_iter()
                .map(Segment::Walk),
        );
        NavRoute::Linked(Box::new(LinkRoute {
            segments: segments.into(),
            next: 0,
            travelled: 0.0,
            links_left,
            queued: None,
        }))
    }
}

/// What a route request found.
pub(crate) enum Plan {
    /// No walkable ground where the agent stands, within 2 units.
    NoGround,
    /// No route joins the start to the goal.
    Unreachable,
    Route {
        route: NavRoute,
        complete: bool,
    },
}

impl NavRoute {
    /// Walk to `point` first.
    pub(super) fn starting_at(self, point: [f64; 3]) -> Self {
        match self {
            Self::Walking(mut points) => {
                points.insert(0, point);
                Self::Walking(points)
            }
            Self::Linked(mut route) => {
                route.segments = std::iter::once(Segment::Walk(point))
                    .chain(route.segments.iter().cloned())
                    .collect();
                Self::Linked(route)
            }
        }
    }

    /// The points the route passes, in order: walking corners, and each
    /// crossing's takeoff and landing.
    pub(super) fn points(&self) -> Vec<[f64; 3]> {
        match self {
            Self::Walking(points) => points.clone(),
            Self::Linked(route) => route
                .segments
                .iter()
                .flat_map(|segment| match segment {
                    Segment::Walk(point) => vec![*point],
                    Segment::Cross(crossing) => vec![crossing.start, crossing.end],
                })
                .collect(),
        }
    }
}

pub(super) fn horizontal_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[2])
}

pub(crate) enum NavRoute {
    Walking(Vec<[f64; 3]>),
    Linked(Box<LinkRoute>),
}

#[derive(Clone, Debug, PartialEq)]
enum Segment {
    Walk([f64; 3]),
    Cross(Crossing),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct QueuedNavCommand {
    pub(super) command: NavCommand,
    pub(super) token: Option<NonZeroU64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LinkRoute {
    segments: Arc<[Segment]>,
    next: usize,
    travelled: f64,
    links_left: usize,
    pub(super) queued: Option<QueuedNavCommand>,
}

pub(super) struct LinkedMove {
    pub(super) position: [f64; 3],
    pub(super) heading: [f64; 2],
    pub(super) crossing: bool,
}

impl LinkRoute {
    pub(super) fn is_crossing(&self) -> bool {
        self.travelled > 0.0
    }

    pub(super) fn has_links(&self) -> bool {
        self.links_left > 0
    }

    /// The points still ahead: each corner, and each link's takeoff and
    /// landing.
    pub(super) fn ahead(&self) -> Vec<[f64; 3]> {
        let mut points = Vec::new();
        for (offset, segment) in self.segments[self.next..].iter().enumerate() {
            match segment {
                Segment::Walk(point) => points.push(*point),
                Segment::Cross(crossing) => {
                    if offset != 0 || !self.is_crossing() {
                        points.push(crossing.start);
                    }
                    points.push(crossing.end);
                }
            }
        }
        points
    }

    pub(super) fn remaining(&self, mut from: [f64; 3]) -> f64 {
        let mut total = 0.0;
        for (offset, segment) in self.segments[self.next..].iter().enumerate() {
            match segment {
                Segment::Walk(point) => {
                    total += horizontal_distance(from, *point);
                    from = *point;
                }
                Segment::Cross(crossing) => {
                    total += if offset == 0 && self.is_crossing() {
                        crossing.length - self.travelled
                    } else {
                        horizontal_distance(from, crossing.start) + crossing.length
                    };
                    from = crossing.end;
                }
            }
        }
        total
    }

    pub(super) fn advance(
        &mut self,
        origin: [f64; 3],
        mut budget: f64,
        stopping: f64,
        lift: f64,
    ) -> Option<LinkedMove> {
        if !self.has_links() {
            budget = budget.min((self.remaining(origin) - stopping).max(0.0));
        }
        let mut at = origin;
        let mut heading = None;
        while budget > 1e-9 {
            let Some(segment) = self.segments.get(self.next) else {
                break;
            };
            let (target, takeoff) = match segment {
                Segment::Walk(point) => (*point, false),
                Segment::Cross(crossing) => {
                    let rounding = f64::from(f32::EPSILON)
                        * 4.0
                        * (crossing.start[0].abs().max(crossing.start[2].abs()) + 1.0);
                    if self.is_crossing()
                        || horizontal_distance(origin, crossing.start)
                            <= POSITION_EPSILON.max(rounding)
                    {
                        self.travelled = (self.travelled + budget).min(crossing.length);
                        let t = self.travelled / crossing.length;
                        let mut position = std::array::from_fn(|axis| {
                            crossing.start[axis] + (crossing.end[axis] - crossing.start[axis]) * t
                        });
                        position[1] += lift + 4.0 * crossing.arc_height * t * (1.0 - t);
                        let heading = [
                            (crossing.end[0] - crossing.start[0]) / crossing.length,
                            (crossing.end[2] - crossing.start[2]) / crossing.length,
                        ];
                        if self.travelled + 1e-9 >= crossing.length {
                            position = crossing.end;
                            position[1] += lift;
                            self.next += 1;
                            self.links_left -= 1;
                            self.travelled = 0.0;
                        }
                        return Some(LinkedMove {
                            position,
                            heading,
                            crossing: true,
                        });
                    }
                    (crossing.start, true)
                }
            };
            let distance = horizontal_distance(at, target);
            if distance > 1e-9 {
                heading = Some([
                    (target[0] - at[0]) / distance,
                    (target[2] - at[2]) / distance,
                ]);
            }
            let mut target = target;
            target[1] += lift;
            if distance > budget {
                let t = budget / distance;
                at = std::array::from_fn(|axis| at[axis] + (target[axis] - at[axis]) * t);
                break;
            }
            at = target;
            // Let normal walking avoidance accept the takeoff position before
            // starting the crossing on the next fixed tick.
            if takeoff {
                break;
            }
            budget -= distance;
            self.next += 1;
        }
        heading.map(|heading| LinkedMove {
            position: at,
            heading,
            crossing: false,
        })
    }
}
