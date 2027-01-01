//! The map as something to draw: a dot for each conversation and a line for each link: `knowledge-graph-scene.ts`.
//!
//! Every change of color, size or strength is written into numbers that the graphics card already has. Only another
//! map makes a new scene. All of it runs without a page, on any [`Surface`].

use kangentic_graph_view::camera::{Camera, ViewOffset, half_tangent};
use kangentic_graph_view::color::{Linear, WHITE, from_css, from_hsl};
use kangentic_graph_view::draw::{Attribute, Blending, Error, Layer, Pass, Shape, Surface};
use kangentic_graph_view::math::{Sphere, Vector3};
use kangentic_graph_view::pick::points_near;
use kangentic_shared_types::{KnowledgeGraphEdge, KnowledgeGraphNode, Number};

/// The width of the cube that one project's map is spread over. Its places come in from 0 to 1.
pub const WORLD_SIZE: f64 = 100.0;

/// From the top of the view to its bottom, in degrees.
pub const FIELD_OF_VIEW: f64 = 45.0;
const NEAR_PLANE: f64 = 0.1;
const FAR_PLANE: f64 = 4000.0;

/// Drawing finer than this costs much more, and a cloud of dots looks the same.
const MAX_PIXEL_RATIO: f64 = 2.0;

const BASE_POINT_SIZE: f64 = 2.6;
/// How many pixels a dot of size 1 has at a distance of 1.
const POINT_SIZE_SCALE: f32 = 240.0;
/// How much wider a dot is drawn than what one sees of it, which leaves room for its glow. The time a frame takes
/// grows with its square.
const HALO_EXPANSION: f32 = 5.5;
const HALO_STRENGTH: f32 = 1.45;

/// What is far away is paler. The band it happens in goes with the camera, so it shows depth at any distance. These
/// are shares of the map's radius, before and behind its middle.
const FOG_SPAN_NEAR: f64 = 0.85;
const FOG_SPAN_FAR: f64 = 1.15;
/// How bright the farthest dot is, against the nearest.
const FOG_FLOOR: f32 = 0.62;

/// Steps of this angle give any number of hues that lie far from each other.
const GOLDEN_ANGLE_DEGREES: f64 = 137.508;

/// The hue of a region, for its dots and for the links inside it.
#[must_use]
pub fn cluster_hue(cluster: Number) -> f64 {
    (cluster.get() * GOLDEN_ANGLE_DEGREES) % 360.0
}

/// How near to a dot counts as on it.
const PICK_THRESHOLD: f64 = 2.2;
/// Faint, because there are thousands of links.
const BASE_EDGE_OPACITY: f64 = 0.14;

/// How a dot is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SceneNodeStyle {
    pub color: Linear,
    /// Times the usual size.
    pub scale: f64,
    /// 0 hides it: it cannot be picked, and the links to it go too.
    pub alpha: f64,
    /// 1 draws a white ring around it, for what the agent's own search found.
    pub ring: f64,
}

const HIDDEN_ALPHA_THRESHOLD: f32 = 0.001;

/// How long a change of styles takes, so that it reads as the same map and not as another one.
const STYLE_TRANSITION_MS: f64 = 380.0;

fn ease_out(progress: f64) -> f64 {
    1.0 - (1.0 - progress).powi(3)
}

const NODE_VERTEX_SHADER: &str = "
attribute vec3 nodeColor;
attribute float nodeSize;
uniform float haloExpansion;
uniform float fogNear;
uniform float fogFar;
uniform float fogFloor;
attribute float nodeAlpha;
attribute float nodeRing;
uniform float pixelRatio;
uniform float sizeScale;
varying vec3 vColor;
varying float vAlpha;
varying float vFog;
varying float vRing;
void main() {
  vColor = nodeColor;
  vAlpha = nodeAlpha;
  vRing = nodeRing;
  vec4 viewPosition = modelViewMatrix * vec4(position, 1.0);
  // gl_PointSize counts the screen's own pixels, so without pixelRatio a dot is half as large on a fine screen.
  gl_PointSize = nodeSize * haloExpansion * pixelRatio * (sizeScale / -viewPosition.z);
  vFog = fogFloor + (1.0 - fogFloor) * clamp(1.0 - (-viewPosition.z - fogNear) / (fogFar - fogNear), 0.0, 1.0);
  gl_Position = projectionMatrix * viewPosition;
}
";

const EDGE_VERTEX_SHADER: &str = "
attribute float edgeAlpha;
attribute vec3 edgeColor;
uniform float fogNear;
uniform float fogFar;
uniform float fogFloor;
varying vec3 vColor;
varying float vAlpha;
varying float vFog;
void main() {
  vColor = edgeColor;
  vAlpha = edgeAlpha;
  vec4 viewPosition = modelViewMatrix * vec4(position, 1.0);
  vFog = fogFloor + (1.0 - fogFloor) * clamp(1.0 - (-viewPosition.z - fogNear) / (fogFar - fogNear), 0.0, 1.0);
  gl_Position = projectionMatrix * viewPosition;
}
";

const EDGE_FRAGMENT_SHADER: &str = "
uniform float baseOpacity;
varying vec3 vColor;
varying float vAlpha;
varying float vFog;
void main() {
  float alpha = vAlpha * baseOpacity * vFog;
  if (alpha <= 0.0) discard;
  gl_FragColor = vec4(vColor, alpha);
}
";

const NODE_FRAGMENT_SHADER: &str = "
uniform float haloExpansion;
uniform float haloStrength;
varying vec3 vColor;
varying float vAlpha;
varying float vFog;
varying float vRing;
void main() {
  // 0 in the middle and 1 at the edge. The middle part shrinks as much as the vertex shader made the dot larger.
  vec2 offset = gl_PointCoord - vec2(0.5);
  float d = length(offset) * 2.0;
  if (d > 1.0) discard;

  float coreRadius = 1.0 / haloExpansion;
  float core = 1.0 - smoothstep(coreRadius * 0.62, coreRadius, d);
  // A bright narrow glow and a faint wide one. One of them alone does not look like light.
  float falloff = 1.0 - d;
  float wide = falloff * falloff;
  float tight = wide * wide * wide;
  float halo = wide * 0.45 + tight * 0.55;

  // The middle makes the color stronger and adds no white, so the hue stays where dots overlap.
  vec3 lit = vColor * (0.55 + core * 0.85);
  // What is far away loses a little of its color too, not only its light.
  float luma = dot(lit, vec3(0.299, 0.587, 0.114));
  vec3 faded = mix(vec3(luma), lit, mix(0.82, 1.0, vFog)) * vFog;
  float intensity = core + halo * haloStrength;
  // The ring is just outside of the middle part, where the glow is, so the dot keeps its size.
  float ringCenter = coreRadius * 1.55;
  float ringBand = 1.0 - smoothstep(coreRadius * 0.14, coreRadius * 0.26, abs(d - ringCenter));
  float ring = ringBand * vRing;
  vec3 color = mix(faded, vec3(vFog), ring);
  gl_FragColor = vec4(color, max(intensity, ring * 1.2) * vAlpha);
}
";

/// Where the first view looks from when the map has no shape of its own.
#[must_use]
pub fn default_view_direction() -> Vector3 {
    Vector3::new(0.45, 0.35, 0.8).normalized()
}

/// Room around the map.
const FRAME_PADDING: f64 = 1.18;

/// The share of the dots that the view is fitted to. The rest lies far outside by the way the map is made, and would
/// make everything small.
const FRAME_COVERAGE: f64 = 0.97;

/// A map whose thinnest side is more than this share of its widest is a ball, and has no best side to look at.
const ISOTROPY_LIMIT: f64 = 0.72;

const CENTERING_PASSES: usize = 3;

/// How near to the camera a dot may count while the view is centered, as a share of the camera's distance.
const MIN_DEPTH_FRACTION: f64 = 0.05;

/// How many pixels of the canvas are under the panels, on each side.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ViewportInsets {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}

/// With so little of the canvas left, the map goes under the panels instead of getting smaller.
const MIN_SAFE_FRACTION: f64 = 0.4;

/// The part of the canvas that no panel covers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportDescription {
    pub aspect: f64,
    /// How far its middle is from the middle of the canvas, in pixels, as [`ViewOffset`] takes it.
    pub offset_x: f64,
    pub offset_y: f64,
    /// Its share of the canvas.
    pub safe_fraction_x: f64,
    pub safe_fraction_y: f64,
}

/// Where the free part of a side starts, and how long it is.
fn safe_span(near_inset: f64, far_inset: f64, extent: f64) -> (f64, f64) {
    let near = near_inset.max(0.0);
    let far = far_inset.max(0.0);
    let remaining = extent - near - far;
    let minimum = extent * MIN_SAFE_FRACTION;
    if remaining >= minimum {
        return (near, remaining);
    }
    // Under both panels as much, not under one of them.
    let middle = near + remaining / 2.0;
    let start = (middle - minimum / 2.0)
        .max(0.0)
        .min((extent - minimum).max(0.0));
    (start, minimum.min(extent))
}

#[must_use]
pub fn describe_viewport(width: f64, height: f64, insets: &ViewportInsets) -> ViewportDescription {
    if width <= 0.0 || height <= 0.0 {
        return ViewportDescription {
            aspect: 1.0,
            offset_x: 0.0,
            offset_y: 0.0,
            safe_fraction_x: 1.0,
            safe_fraction_y: 1.0,
        };
    }
    let (left, across) = safe_span(insets.left, insets.right, width);
    let (top, down) = safe_span(insets.top, insets.bottom, height);
    ViewportDescription {
        aspect: width / height,
        // A larger offset moves the picture to the left.
        offset_x: width / 2.0 - (left + across / 2.0),
        offset_y: height / 2.0 - (top + down / 2.0),
        safe_fraction_x: across / width,
        safe_fraction_y: down / height,
    }
}

/// Points the camera at the free part of the canvas. This is in its projection, so picking and the labels go along.
pub fn apply_viewport(
    camera: &mut Camera,
    width: f64,
    height: f64,
    insets: &ViewportInsets,
) -> ViewportDescription {
    let viewport = describe_viewport(width, height, insets);
    if viewport.offset_x == 0.0 && viewport.offset_y == 0.0 {
        camera.clear_view_offset();
        camera.aspect = viewport.aspect;
        camera.update_projection();
    } else {
        camera.set_view_offset(ViewOffset {
            full_width: width,
            full_height: height,
            x: viewport.offset_x,
            y: viewport.offset_y,
            width,
            height,
        });
    }
    viewport
}

/// The side the map is best seen from: along its thinnest direction, a little from above. The layout has no top of its
/// own, so a fixed direction would show some maps from their edge.
fn principal_view_direction(positions: &[Vector3], center: Vector3) -> Vector3 {
    if positions.len() < 8 {
        return default_view_direction();
    }
    let mut covariance = [[0.0; 3]; 3];
    for &position in positions {
        let offset = position - center;
        let components = [offset.x, offset.y, offset.z];
        for (row, down) in covariance.iter_mut().zip(components) {
            for (cell, across) in row.iter_mut().zip(components) {
                *cell += down * across;
            }
        }
    }
    for cell in covariance.iter_mut().flatten() {
        *cell /= positions.len() as f64;
    }

    let vectors = turn_to_diagonal(&mut covariance);
    let spread = [covariance[0][0], covariance[1][1], covariance[2][2]];
    let (mut thinnest, mut widest) = (0, 0);
    for axis in 1..3 {
        if spread[axis] < spread[thinnest] {
            thinnest = axis;
        }
        if spread[axis] > spread[widest] {
            widest = axis;
        }
    }
    if spread[widest] <= 0.0 || spread[thinnest] / spread[widest] > ISOTROPY_LIMIT {
        return default_view_direction();
    }

    let direction = Vector3::new(
        vectors[0][thinnest],
        vectors[1][thinnest],
        vectors[2][thinnest],
    )
    .normalized();
    // It could as well point the other way, and the same map has to look the same each time.
    let (x, y, z) = (direction.x.abs(), direction.y.abs(), direction.z.abs());
    let dominant = if x >= y && x >= z {
        direction.x
    } else if y >= z {
        direction.y
    } else {
        direction.z
    };
    let direction = if dominant < 0.0 {
        direction * -1.0
    } else {
        direction
    };
    (direction * 0.92 + Vector3::UP * 0.28).normalized()
}

/// Turns the matrix until only its diagonal is left (Jacobi), and gives the turns: its eigenvectors, as columns.
fn turn_to_diagonal(matrix: &mut [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut vectors = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..24 {
        let (mut p, mut q) = (0, 1);
        let mut largest = matrix[0][1].abs();
        for (row, column) in [(0, 2), (1, 2)] {
            if matrix[row][column].abs() > largest {
                largest = matrix[row][column].abs();
                (p, q) = (row, column);
            }
        }
        if largest < 1e-9 {
            break;
        }

        let theta = (matrix[q][q] - matrix[p][p]) / (2.0 * matrix[p][q]);
        let sign = if theta >= 0.0 { 1.0 } else { -1.0 };
        let t = sign / (theta.abs() + (theta * theta + 1.0).sqrt());
        let cosine = 1.0 / (t * t + 1.0).sqrt();
        let sine = t * cosine;
        let turned = |first: f64, second: f64| {
            (
                cosine * first - sine * second,
                sine * first + cosine * second,
            )
        };

        for row in matrix.iter_mut() {
            (row[p], row[q]) = turned(row[p], row[q]);
        }
        let (above, below) = (matrix[p], matrix[q]);
        matrix[p] = std::array::from_fn(|column| turned(above[column], below[column]).0);
        matrix[q] = std::array::from_fn(|column| turned(above[column], below[column]).1);
        for row in &mut vectors {
            (row[p], row[q]) = turned(row[p], row[q]);
        }
    }
    vectors
}

fn median(values: impl Iterator<Item = f64>) -> f64 {
    let mut values: Vec<f64> = values.collect();
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        f64::midpoint(values[middle - 1], values[middle])
    } else {
        values[middle]
    }
}

/// The middle of what is left after the farthest few on both ends are taken away.
fn trimmed_midpoint(mut values: Vec<f64>) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    let drop = ((values.len() as f64 * (1.0 - FRAME_COVERAGE)) / 2.0).floor() as usize;
    f64::midpoint(values[drop], values[values.len() - 1 - drop])
}

/// Where to look, from which side, and from how far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Framing {
    pub center: Vector3,
    /// From the middle to the camera, with length 1.
    pub direction: Vector3,
    pub distance: f64,
}

/// What the camera sees from one side.
struct Side {
    to_camera: Vector3,
    right: Vector3,
    up: Vector3,
    tan_horizontal: f64,
    tan_vertical: f64,
}

/// The view that shows these places as large as the free part of the canvas allows, in its middle. `None` when there
/// are none.
///
/// Without `view_direction` it takes the side the map is best seen from. A fly to some of the dots gives the side it
/// is on already.
#[must_use]
pub fn fit_default_view(
    positions: &[Vector3],
    vertical_fov_degrees: f64,
    viewport: &ViewportDescription,
    view_direction: Option<Vector3>,
) -> Option<Framing> {
    if positions.is_empty() {
        return None;
    }
    // The median, because a few dots that are far away move the middle of the box and not this.
    let world_center = Vector3::new(
        median(positions.iter().map(|position| position.x)),
        median(positions.iter().map(|position| position.y)),
        median(positions.iter().map(|position| position.z)),
    );

    let to_camera = view_direction.map_or_else(
        || principal_view_direction(positions, world_center),
        Vector3::normalized,
    );
    let mut right = Vector3::UP.cross(to_camera).normalized();
    if right.length_squared() < 1e-6 {
        right = Vector3::new(1.0, 0.0, 0.0);
    }
    let up = to_camera.cross(right).normalized();
    let half_fov = half_tangent(vertical_fov_degrees);
    let side = Side {
        to_camera,
        right,
        up,
        tan_horizontal: half_fov * viewport.aspect.max(0.0001) * viewport.safe_fraction_x,
        tan_vertical: half_fov * viewport.safe_fraction_y,
    };

    // The middle of what one sees is not the middle of the map: a near dot is farther out in the picture than a far
    // one. So this measures where the dots land, moves there, and measures again.
    let mut center = world_center;
    let mut distance = side.percentile_distance(positions, center);
    for _ in 0..CENTERING_PASSES {
        let landed = |axis: Vector3, tangent: f64| {
            let place = |&position: &Vector3| {
                let offset = position - center;
                let depth = (distance - offset.dot(side.to_camera))
                    .max(distance * MIN_DEPTH_FRACTION)
                    .max(1e-6);
                offset.dot(axis) / (depth * tangent)
            };
            trimmed_midpoint(positions.iter().map(place).collect())
        };
        let shift_right = landed(side.right, side.tan_horizontal);
        let shift_up = landed(side.up, side.tan_vertical);
        center = center
            + side.right * (shift_right * distance * side.tan_horizontal)
            + side.up * (shift_up * distance * side.tan_vertical);
        distance = side.percentile_distance(positions, center);
    }

    Some(Framing {
        center,
        direction: to_camera,
        // One dot alone needs no distance at all, and the camera would be in it.
        distance: (distance * FRAME_PADDING).max(WORLD_SIZE * 0.25),
    })
}

impl Side {
    /// How far away the camera has to be to see nearly all of them.
    fn percentile_distance(&self, positions: &[Vector3], center: Vector3) -> f64 {
        let needs = |&position: &Vector3| {
            let offset = position - center;
            let depth = offset.dot(self.to_camera);
            let horizontal = offset.dot(self.right).abs();
            let vertical = offset.dot(self.up).abs();
            (depth + horizontal / self.tan_horizontal).max(depth + vertical / self.tan_vertical)
        };
        let mut required: Vec<f64> = positions.iter().map(needs).collect();
        required.sort_by(f64::total_cmp);
        let nearly_all = (required.len() as f64 * FRAME_COVERAGE).ceil() as usize;
        required
            .get(nearly_all.saturating_sub(1))
            .copied()
            .unwrap_or_default()
    }
}

fn to_world(value: Number) -> f64 {
    (value.get() - 0.5) * WORLD_SIZE
}

const MIN_EDGE_STRENGTH: f64 = 0.35;

/// How strong each link is drawn, by its place among the others. The similarities themselves lie so close together
/// that all links would look alike.
#[must_use]
pub fn build_edge_strengths(similarities: &[f64]) -> Vec<f32> {
    if similarities.len() < 2 {
        return vec![1.0; similarities.len()];
    }
    let mut order: Vec<usize> = (0..similarities.len()).collect();
    order.sort_by(|&first, &second| similarities[first].total_cmp(&similarities[second]));
    let span = (order.len() - 1) as f64;
    let mut strengths = vec![0.0; similarities.len()];
    for (rank, index) in order.into_iter().enumerate() {
        strengths[index] =
            (MIN_EDGE_STRENGTH + (1.0 - MIN_EDGE_STRENGTH) * (rank as f64 / span)) as f32;
    }
    strengths
}

/// How many of the screen's own pixels one pixel of the page has here.
fn drawn_pixel_ratio(device_pixel_ratio: f64) -> f64 {
    let ratio = if device_pixel_ratio == 0.0 {
        1.0
    } else {
        device_pixel_ratio
    };
    ratio.min(MAX_PIXEL_RATIO)
}

/// The changing numbers of the dots.
#[derive(Clone)]
struct NodeStyles {
    colors: Vec<f32>,
    sizes: Vec<f32>,
    alphas: Vec<f32>,
    rings: Vec<f32>,
}

impl NodeStyles {
    fn new(count: usize, size: f64, alpha: f32) -> Self {
        Self {
            colors: vec![0.0; count * 3],
            sizes: vec![size as f32; count],
            alphas: vec![alpha; count],
            rings: vec![0.0; count],
        }
    }

    const fn parts(&self) -> [&Vec<f32>; 4] {
        [&self.colors, &self.sizes, &self.alphas, &self.rings]
    }

    const fn parts_mut(&mut self) -> [&mut Vec<f32>; 4] {
        [
            &mut self.colors,
            &mut self.sizes,
            &mut self.alphas,
            &mut self.rings,
        ]
    }

    /// Between the two, `share` of the way.
    fn between(&mut self, from: &Self, to: &Self, share: f64) {
        for ((drawn, from), to) in self
            .parts_mut()
            .into_iter()
            .zip(from.parts())
            .zip(to.parts())
        {
            for ((drawn, &from), &to) in drawn.iter_mut().zip(from).zip(to) {
                let from = f64::from(from);
                *drawn = (from + (f64::from(to) - from) * share) as f32;
            }
        }
    }
}

/// What a scene is made of.
pub struct SceneOptions<'map> {
    pub nodes: &'map [KnowledgeGraphNode],
    pub edges: &'map [KnowledgeGraphEdge],
    /// The color of links between regions, as a canvas writes it.
    pub edge_color: &'map str,
    /// The region a node is in now.
    pub region_of: &'map dyn Fn(&KnowledgeGraphNode) -> Number,
}

const EDGES: usize = 0;
const NODES: usize = 1;

/// Its nodes and links are drawn with one call each.
pub struct KnowledgeGraphScene {
    pub camera: Camera,
    surface: Box<dyn Surface>,
    positions: Vec<Vector3>,
    /// Picking reads these, and so sees what is drawn.
    node_positions: Vec<f32>,
    nodes_around: Sphere,
    edges_around: Sphere,
    drawn: NodeStyles,
    from: NodeStyles,
    target: NodeStyles,
    transition_start_ms: Option<f64>,
    styles_applied: bool,
    /// The two ends of each link.
    ends: Vec<[usize; 2]>,
    edge_strengths: Vec<f32>,
    edge_alphas: Vec<f32>,
    edge_colors: Vec<f32>,
    neutral_edges: Vec<bool>,
    neutral: Linear,
    edge_opacity: f64,
    pixel_ratio: f64,
    content_center: Vector3,
    content_radius: f64,
}

impl KnowledgeGraphScene {
    /// `surface` gets what is to be drawn, and makes the canvas ready for it.
    ///
    /// # Errors
    /// When `surface` cannot.
    pub fn new(
        options: &SceneOptions<'_>,
        device_pixel_ratio: f64,
        surface: impl FnOnce(&[Layer<'_>]) -> Result<Box<dyn Surface>, Error>,
    ) -> Result<Self, Error> {
        let SceneOptions {
            nodes,
            edges,
            edge_color,
            region_of,
        } = *options;
        let positions: Vec<Vector3> = nodes
            .iter()
            .map(|node| Vector3::new(to_world(node.x), to_world(node.y), to_world(node.z)))
            .collect();
        let node_positions: Vec<f32> = positions.iter().copied().flat_map(numbers).collect();
        let drawn = NodeStyles::new(nodes.len(), BASE_POINT_SIZE, 1.0);

        // A place that no node has stays one.
        let place = |index: Number| index.as_i64().map_or(usize::MAX, |index| index as usize);
        let ends: Vec<[usize; 2]> = edges
            .iter()
            .map(|edge| [place(edge.source), place(edge.target)])
            .collect();

        let neutral = from_css(edge_color).unwrap_or(WHITE);
        let mut edge_positions = Vec::with_capacity(edges.len() * 6);
        let mut edge_colors = Vec::with_capacity(edges.len() * 6);
        let mut neutral_edges = Vec::with_capacity(edges.len());
        for &[from, to] in &ends {
            let both = positions.get(from).zip(positions.get(to));
            let (first, second) = both.map_or((Vector3::ZERO, Vector3::ZERO), |(first, second)| {
                (*first, *second)
            });
            edge_positions.extend(numbers(first).into_iter().chain(numbers(second)));

            // A link inside a region has its hue, so a region is one body and the gray links are the bridges.
            let regions = nodes
                .get(from)
                .map(region_of)
                .zip(nodes.get(to).map(region_of));
            let region = regions.filter(|(first, second)| first == second);
            let tint = region.map_or(neutral, |(region, _)| {
                from_hsl(cluster_hue(region) / 360.0, 0.62, 0.62)
            });
            neutral_edges.push(region.is_none());
            for _ in 0..2 {
                edge_colors.extend(tint.map(|part| part as f32));
            }
        }
        let edge_alphas = vec![1.0; edges.len() * 2];

        let layers = [
            Layer {
                shape: Shape::Lines,
                blending: Blending::Normal,
                vertex_shader: EDGE_VERTEX_SHADER,
                fragment_shader: EDGE_FRAGMENT_SHADER,
                attributes: vec![
                    attribute("position", 3, &edge_positions),
                    attribute("edgeAlpha", 1, &edge_alphas),
                    attribute("edgeColor", 3, &edge_colors),
                ],
            },
            Layer {
                shape: Shape::Points,
                blending: Blending::Additive,
                vertex_shader: NODE_VERTEX_SHADER,
                fragment_shader: NODE_FRAGMENT_SHADER,
                attributes: vec![
                    attribute("position", 3, &node_positions),
                    attribute("nodeColor", 3, &drawn.colors),
                    attribute("nodeSize", 1, &drawn.sizes),
                    attribute("nodeAlpha", 1, &drawn.alphas),
                    attribute("nodeRing", 1, &drawn.rings),
                ],
            },
        ];
        let surface = surface(&layers)?;

        let (content_center, content_radius) = middle_of(&positions);
        let similarities: Vec<f64> = edges.iter().map(|edge| edge.similarity.get()).collect();
        Ok(Self {
            camera: Camera::new(FIELD_OF_VIEW, 1.0, NEAR_PLANE, FAR_PLANE),
            surface,
            nodes_around: Sphere::around(&node_positions),
            edges_around: Sphere::around(&edge_positions),
            positions,
            node_positions,
            from: NodeStyles::new(nodes.len(), 0.0, 0.0),
            target: NodeStyles::new(nodes.len(), 0.0, 1.0),
            drawn,
            transition_start_ms: None,
            styles_applied: false,
            ends,
            edge_strengths: build_edge_strengths(&similarities),
            edge_alphas,
            edge_colors,
            neutral_edges,
            neutral,
            edge_opacity: BASE_EDGE_OPACITY,
            pixel_ratio: drawn_pixel_ratio(device_pixel_ratio),
            content_center,
            content_radius,
        })
    }

    /// Where each node is.
    #[must_use]
    pub fn positions(&self) -> &[Vector3] {
        &self.positions
    }

    /// Fits the drawing and the camera to a canvas of this size, in pixels of the page.
    pub fn set_size(
        &mut self,
        width: f64,
        height: f64,
        device_pixel_ratio: f64,
        insets: &ViewportInsets,
    ) -> ViewportDescription {
        if width == 0.0 || height == 0.0 {
            return describe_viewport(0.0, 0.0, insets);
        }
        // It can be another one, when the window went to another screen.
        self.pixel_ratio = drawn_pixel_ratio(device_pixel_ratio);
        let (across, down) = (width * self.pixel_ratio, height * self.pixel_ratio);
        // three.js leaves a part of a pixel out of the canvas and rounds the view. At a scale of 125 percent one can
        // be larger than the other.
        self.surface.set_size(
            (across.floor() as u32, down.floor() as u32),
            (across.round() as u32, down.round() as u32),
        );
        apply_viewport(&mut self.camera, width, height, insets)
    }

    /// Changes how the nodes are drawn, slowly from what is seen now. The first call shows them at once.
    ///
    /// Without `animate`, for what follows the pointer, it does so at once too, or it joins a change that is under way.
    pub fn set_node_styles(
        &mut self,
        styles: &[SceneNodeStyle],
        animate: bool,
        is_motion_reduced: bool,
        now: f64,
    ) {
        for (index, style) in styles.iter().enumerate().take(self.positions.len()) {
            self.target.colors[index * 3..index * 3 + 3]
                .copy_from_slice(&style.color.map(|part| part as f32));
            self.target.sizes[index] = (BASE_POINT_SIZE * style.scale) as f32;
            self.target.alphas[index] = style.alpha as f32;
            self.target.rings[index] = style.ring as f32;
        }
        if !self.styles_applied
            || is_motion_reduced
            || (!animate && self.transition_start_ms.is_none())
        {
            self.styles_applied = true;
            self.transition_start_ms = None;
            self.write_drawn_styles(1.0);
            return;
        }
        // The change that is under way goes to the new styles from here on.
        if !animate {
            return;
        }
        self.from = self.drawn.clone();
        self.transition_start_ms = Some(now);
    }

    fn write_drawn_styles(&mut self, progress: f64) {
        if progress >= 1.0 {
            self.drawn.clone_from(&self.target);
        } else {
            self.drawn
                .between(&self.from, &self.target, ease_out(progress));
        }
        for (name, data) in ["nodeColor", "nodeSize", "nodeAlpha", "nodeRing"]
            .into_iter()
            .zip(self.drawn.parts())
        {
            self.surface.write(NODES, name, data);
        }

        // A link is seen only when both of its ends are.
        let alpha_of = |index: usize| self.drawn.alphas.get(index).copied().unwrap_or_default();
        for ((drawn, &[from, to]), &strength) in self
            .edge_alphas
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(&self.ends)
            .zip(&self.edge_strengths)
        {
            let (from, to) = (alpha_of(from), alpha_of(to));
            let is_seen = from > HIDDEN_ALPHA_THRESHOLD && to > HIDDEN_ALPHA_THRESHOLD;
            let visible = if is_seen { from.min(to) } else { 0.0 };
            *drawn = [(f64::from(visible) * f64::from(strength)) as f32; 2];
        }
        self.surface.write(EDGES, "edgeAlpha", &self.edge_alphas);
    }

    /// 0 takes all links away.
    pub const fn set_edge_opacity(&mut self, opacity: f64) {
        self.edge_opacity = opacity;
    }

    /// Changes the color of the links between regions. The others keep their region's. One that cannot be read changes
    /// nothing.
    pub fn set_edge_color(&mut self, css: &str) {
        self.neutral = from_css(css).unwrap_or(self.neutral);
        let [red, green, blue] = self.neutral.map(|part| part as f32);
        for (colors, is_neutral) in self
            .edge_colors
            .as_chunks_mut::<6>()
            .0
            .iter_mut()
            .zip(&self.neutral_edges)
        {
            if *is_neutral {
                *colors = [red, green, blue, red, green, blue];
            }
        }
        self.surface.write(EDGES, "edgeColor", &self.edge_colors);
    }

    /// The nearest node at a place in the picture, whose x and y go from -1 to 1. One that is on its way out is gone
    /// already.
    #[must_use]
    pub fn pick(&self, x: f64, y: f64) -> Option<usize> {
        points_near(
            &self.camera.ray(x, y),
            &self.node_positions,
            &self.nodes_around,
            PICK_THRESHOLD,
        )
        .into_iter()
        .find(|&index| self.target.alphas[index] > HIDDEN_ALPHA_THRESHOLD)
    }

    /// Draws one frame, and says whether a change of styles still goes on.
    pub fn render_frame(&mut self, now: f64) -> bool {
        let mut easing = false;
        if let Some(start) = self.transition_start_ms {
            let progress = ((now - start) / STYLE_TRANSITION_MS).min(1.0);
            self.write_drawn_styles(progress);
            if progress < 1.0 {
                easing = true;
            } else {
                self.transition_start_ms = None;
            }
        }

        let view_distance = self.camera.position.distance(self.content_center);
        let near = (view_distance - self.content_radius * FOG_SPAN_NEAR).max(0.01);
        let far = (view_distance + self.content_radius * FOG_SPAN_FAR).max(near + 0.01);
        let fog = [
            ("fogNear", near as f32),
            ("fogFar", far as f32),
            ("fogFloor", FOG_FLOOR),
        ];
        let node_uniforms = [
            ("pixelRatio", self.pixel_ratio as f32),
            ("sizeScale", POINT_SIZE_SCALE),
            ("haloExpansion", HALO_EXPANSION),
            ("haloStrength", HALO_STRENGTH),
            fog[0],
            fog[1],
            fog[2],
        ];
        let edge_uniforms = [
            ("baseOpacity", self.edge_opacity as f32),
            fog[0],
            fog[1],
            fog[2],
        ];
        let nodes = Pass {
            layer: NODES,
            uniforms: &node_uniforms,
        };
        let edges = Pass {
            layer: EDGES,
            uniforms: &edge_uniforms,
        };

        self.camera.update_matrices();
        // The one whose middle is farther away comes first, and the nodes when both are as far.
        let depth = |sphere: &Sphere| {
            let clip = self.camera.projection.times(&self.camera.view);
            clip.axis(0).z * sphere.center.x
                + clip.axis(1).z * sphere.center.y
                + clip.axis(2).z * sphere.center.z
                + clip.position().z
        };
        let passes = if self.edge_opacity <= 0.0 {
            vec![nodes]
        } else if depth(&self.edges_around) > depth(&self.nodes_around) {
            vec![edges, nodes]
        } else {
            vec![nodes, edges]
        };
        self.surface.draw(
            &self.camera.view.to_f32(),
            &self.camera.projection.to_f32(),
            &passes,
        );
        easing
    }

    /// Gives the canvas's place among the browser's few back. Call it when the canvas is gone, and draw nothing after.
    pub fn lose_context(&self) {
        self.surface.lose_context();
    }
}

fn numbers(vector: Vector3) -> [f32; 3] {
    [vector.x as f32, vector.y as f32, vector.z as f32]
}

const fn attribute<'data>(name: &'static str, size: usize, data: &'data [f32]) -> Attribute<'data> {
    Attribute { name, size, data }
}

/// The middle of the map's box, and how far its corners are from there.
fn middle_of(positions: &[Vector3]) -> (Vector3, f64) {
    let Some(&first) = positions.first() else {
        return (Vector3::ZERO, WORLD_SIZE * 0.5);
    };
    let (mut low, mut high) = (first, first);
    for position in positions {
        low = Vector3::new(
            low.x.min(position.x),
            low.y.min(position.y),
            low.z.min(position.z),
        );
        high = Vector3::new(
            high.x.max(position.x),
            high.y.max(position.y),
            high.z.max(position.z),
        );
    }
    (
        (low + high) * 0.5,
        (high.distance(low) * 0.5).max(WORLD_SIZE * 0.1),
    )
}
