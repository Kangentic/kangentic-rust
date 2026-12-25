//! What a scene asks of the graphics card, so that its logic runs without one.

/// A drawing that cannot be made here.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The computer's own reason, such as WebGL being off or too many canvases that use it.
    #[error("{0}")]
    Unavailable(String),
    #[error("a shader does not build: {0}")]
    Program(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// One square for each vertex, as large as `gl_PointSize` says.
    Points,
    /// One line for each two vertices.
    Lines,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blending {
    Normal,
    /// What overlaps gets brighter.
    Additive,
}

/// Numbers that each vertex has of its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Attribute<'data> {
    pub name: &'static str,
    /// How many numbers one vertex takes, 1 to 4.
    pub size: usize,
    pub data: &'data [f32],
}

/// Something that is drawn with one call. The shaders are written as three.js takes them, with `attribute`,
/// `varying` and `gl_FragColor`, and `position`, `modelViewMatrix` and `projectionMatrix` are declared for them.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer<'data> {
    pub shape: Shape,
    pub blending: Blending,
    pub vertex_shader: &'static str,
    pub fragment_shader: &'static str,
    /// `position` is one of them.
    pub attributes: Vec<Attribute<'data>>,
}

/// One draw of a layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Pass<'values> {
    /// Its place among the layers.
    pub layer: usize,
    pub uniforms: &'values [(&'static str, f32)],
}

/// A canvas a scene draws on.
pub trait Surface {
    /// Changes what a layer's vertices have. `data` is as long as it was.
    fn write(&mut self, layer: usize, attribute: &'static str, data: &[f32]);

    /// Both in the screen's own pixels. `view` is what the picture is stretched over, and can be larger than the
    /// canvas by one. A drawing goes away when this changes.
    fn set_size(&mut self, canvas: (u32, u32), view: (u32, u32));

    /// Clears the canvas and draws `passes` in this order. The matrices are column by column.
    fn draw(&mut self, view: &[f32; 16], projection: &[f32; 16], passes: &[Pass<'_>]);

    /// Gives the canvas's place among the browser's few back at once. Nothing draws on it again.
    fn lose_context(&self);
}
