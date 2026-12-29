//! Drawing with WebGL2.
//!
//! Follows what `WebGLRenderer.js`, `WebGLProgram.js` and `WebGLState.js` of three.js do for a `ShaderMaterial`: the
//! lines in front of its shaders and the blending. three.js also tests the depth. Nothing here writes one, so the test
//! would let everything through, and it is left out.
//! Copyright (c) 2010-2026 three.js authors. MIT License.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::Float32Array;
use wasm_bindgen::JsCast;
use web_sys::{
    Event, HtmlCanvasElement, WebGl2RenderingContext as Gl, WebGlBuffer, WebGlContextAttributes,
    WebGlPowerPreference, WebGlProgram, WebGlUniformLocation, WebGlVertexArrayObject,
    WebglLoseContext,
};

use super::listener::Listener;
use crate::draw::{Blending, Error, Layer, Pass, Shape, Surface};

const VERTEX_HEAD: &str = "#version 300 es
#define attribute in
#define varying out
precision highp float;
precision highp int;
uniform mat4 modelViewMatrix;
uniform mat4 projectionMatrix;
attribute vec3 position;
";

const FRAGMENT_HEAD: &str = "#version 300 es
#define varying in
precision highp float;
precision highp int;
layout(location = 0) out highp vec4 pc_fragColor;
#define gl_FragColor pc_fragColor
";

/// What can go wrong in a drawing without its owner calling it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The graphics card is back, and the drawing could not be put on it again.
    NotRebuilt,
    /// A shader does not build, so its layer is not drawn.
    ShaderRefused,
    /// New numbers for a layer that has no such numbers, or another count of them. The old ones stay.
    NumbersRefused,
}

impl Fault {
    /// A fixed word for a report.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::NotRebuilt => "not_rebuilt",
            Self::ShaderRefused => "shader_refused",
            Self::NumbersRefused => "numbers_refused",
        }
    }
}

type Tell = Rc<dyn Fn(Fault)>;

/// The numbers of one attribute, kept here for when the graphics card loses its own.
struct Numbers {
    name: &'static str,
    size: usize,
    data: Float32Array,
}

/// A layer on the graphics card.
struct Built {
    program: WebGlProgram,
    array: WebGlVertexArrayObject,
    /// One for each of the layer's numbers.
    buffers: Vec<WebGlBuffer>,
    view: Option<WebGlUniformLocation>,
    projection: Option<WebGlUniformLocation>,
    uniforms: Vec<(&'static str, Option<WebGlUniformLocation>)>,
}

struct Kept {
    shape: Shape,
    blending: Blending,
    vertex_shader: &'static str,
    fragment_shader: &'static str,
    numbers: Vec<Numbers>,
    vertices: usize,
    /// `None` when its shaders do not fit together.
    built: Option<Built>,
}

struct Inner {
    gl: Gl,
    layers: Vec<Kept>,
}

/// A canvas that is drawn with WebGL2. Its drawing comes back by itself after the graphics card was reset, with the
/// next [`Surface::draw`].
pub struct GlSurface {
    canvas: HtmlCanvasElement,
    inner: Rc<RefCell<Inner>>,
    tell: Tell,
    _listeners: [Listener; 2],
}

impl GlSurface {
    /// `tell` hears of a fault. It must not draw.
    ///
    /// # Errors
    /// When the browser gives no WebGL2 for this canvas, or only one that is lost already.
    pub fn new(
        canvas: &HtmlCanvasElement,
        layers: &[Layer<'_>],
        tell: impl Fn(Fault) + 'static,
    ) -> Result<Self, Error> {
        let tell: Tell = Rc::new(tell);
        let options = WebGlContextAttributes::new();
        options.set_alpha(true);
        options.set_depth(true);
        options.set_stencil(false);
        options.set_antialias(true);
        options.set_premultiplied_alpha(true);
        options.set_preserve_drawing_buffer(false);
        options.set_power_preference(WebGlPowerPreference::HighPerformance);
        let gl: Gl = canvas
            .get_context_with_context_options("webgl2", &options)
            .ok()
            .flatten()
            .and_then(|context| context.dyn_into().ok())
            .ok_or_else(|| Error::Unavailable("Error creating WebGL context.".to_owned()))?;
        // A canvas keeps the one it had. three.js cannot start on a lost one either.
        if gl.is_context_lost() {
            return Err(missing());
        }
        let layers = layers.iter().map(Kept::new).collect();
        let inner = Rc::new(RefCell::new(Inner { gl, layers }));
        inner.borrow_mut().build()?;
        if !inner.borrow().is_whole() {
            tell(Fault::ShaderRefused);
        }

        let restored = Rc::clone(&inner);
        let tell_restored = Rc::clone(&tell);
        let listeners = [
            // Without this the browser never gives it back. What is drawn or written meanwhile goes nowhere.
            Listener::new(canvas, "webglcontextlost", false, |event: Event| {
                event.prevent_default();
            }),
            Listener::new(canvas, "webglcontextrestored", true, move |_: Event| {
                // A refusal means that it is lost again, and it says so when it is back. All else is a fault.
                let is_fault = {
                    let mut inner = restored.borrow_mut();
                    let rebuilt = inner.build();
                    !inner.gl.is_context_lost() && (rebuilt.is_err() || !inner.is_whole())
                };
                if is_fault {
                    tell_restored(Fault::NotRebuilt);
                }
            }),
        ];
        Ok(Self {
            canvas: canvas.clone(),
            inner,
            tell,
            _listeners: listeners,
        })
    }
}

impl Drop for GlSurface {
    fn drop(&mut self) {
        let mut inner = self.inner.borrow_mut();
        let Inner { gl, layers } = &mut *inner;
        for built in layers.iter_mut().filter_map(|layer| layer.built.take()) {
            gl.delete_program(Some(&built.program));
            gl.delete_vertex_array(Some(&built.array));
            for buffer in &built.buffers {
                gl.delete_buffer(Some(buffer));
            }
        }
    }
}

impl Surface for GlSurface {
    fn write(&mut self, layer: usize, attribute: &'static str, data: &[f32]) {
        let mut inner = self.inner.borrow_mut();
        let Inner { gl, layers } = &mut *inner;
        let Some(layer) = layers.get(layer) else {
            return (self.tell)(Fault::NumbersRefused);
        };
        let Some(at) = layer
            .numbers
            .iter()
            .position(|numbers| numbers.name == attribute)
        else {
            return (self.tell)(Fault::NumbersRefused);
        };
        let kept = &layer.numbers[at].data;
        if kept.length() as usize != data.len() {
            return (self.tell)(Fault::NumbersRefused);
        }
        kept.copy_from(data);
        if let Some(built) = &layer.built {
            gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&built.buffers[at]));
            gl.buffer_sub_data_with_i32_and_array_buffer_view(Gl::ARRAY_BUFFER, 0, kept);
        }
    }

    fn set_size(&mut self, canvas: (u32, u32), view: (u32, u32)) {
        self.canvas.set_width(canvas.0);
        self.canvas.set_height(canvas.1);
        self.inner
            .borrow()
            .gl
            .viewport(0, 0, view.0 as i32, view.1 as i32);
    }

    fn draw(&mut self, view: &[f32; 16], projection: &[f32; 16], passes: &[Pass<'_>]) {
        let mut inner = self.inner.borrow_mut();
        let Inner { gl, layers } = &mut *inner;
        gl.clear(Gl::COLOR_BUFFER_BIT);
        for pass in passes {
            let Some(layer) = layers.get_mut(pass.layer) else {
                continue;
            };
            let Some(built) = &mut layer.built else {
                continue;
            };
            gl.use_program(Some(&built.program));
            gl.bind_vertex_array(Some(&built.array));
            gl.uniform_matrix4fv_with_f32_array(built.view.as_ref(), false, view);
            gl.uniform_matrix4fv_with_f32_array(built.projection.as_ref(), false, projection);
            for (name, value) in pass.uniforms {
                gl.uniform1f(built.uniform(gl, name), *value);
            }
            let to = match layer.blending {
                Blending::Normal => Gl::ONE_MINUS_SRC_ALPHA,
                Blending::Additive => Gl::ONE,
            };
            gl.blend_func_separate(Gl::SRC_ALPHA, to, Gl::ONE, to);
            let shape = match layer.shape {
                Shape::Points => Gl::POINTS,
                Shape::Lines => Gl::LINES,
            };
            gl.draw_arrays(shape, 0, layer.vertices as i32);
        }
        gl.bind_vertex_array(None);
    }

    fn lose_context(&self) {
        if let Ok(Some(extension)) = self.inner.borrow().gl.get_extension("WEBGL_lose_context") {
            extension
                .unchecked_into::<WebglLoseContext>()
                .lose_context();
        }
    }
}

impl Inner {
    /// False when one of the layers has a shader that does not build. A drawing that was taken away meanwhile builds
    /// nothing, and that is no fault of a shader.
    fn is_whole(&self) -> bool {
        self.gl.is_context_lost() || self.layers.iter().all(|layer| layer.built.is_some())
    }

    /// Puts every layer on the graphics card.
    fn build(&mut self) -> Result<(), Error> {
        let gl = &self.gl;
        gl.enable(Gl::BLEND);
        gl.clear_color(0.0, 0.0, 0.0, 0.0);
        for layer in &mut self.layers {
            layer.built = Built::new(gl, layer)?;
        }
        Ok(())
    }
}

impl Kept {
    fn new(layer: &Layer<'_>) -> Self {
        let count = |name| {
            layer
                .attributes
                .iter()
                .find(|attribute| attribute.name == name)
                .map_or(0, |attribute| attribute.data.len() / attribute.size)
        };
        Self {
            shape: layer.shape,
            blending: layer.blending,
            vertex_shader: layer.vertex_shader,
            fragment_shader: layer.fragment_shader,
            vertices: count("position"),
            numbers: layer
                .attributes
                .iter()
                .map(|attribute| Numbers {
                    name: attribute.name,
                    size: attribute.size,
                    data: Float32Array::from(attribute.data),
                })
                .collect(),
            built: None,
        }
    }
}

impl Built {
    /// `None` when the shaders do not fit together. As in three.js that is only logged, and the layer is not drawn.
    fn new(gl: &Gl, layer: &Kept) -> Result<Option<Self>, Error> {
        let Some(program) = program(gl, layer.vertex_shader, layer.fragment_shader)? else {
            return Ok(None);
        };
        let array = gl.create_vertex_array().ok_or_else(missing)?;
        gl.bind_vertex_array(Some(&array));
        let mut buffers = Vec::with_capacity(layer.numbers.len());
        for numbers in &layer.numbers {
            let buffer = gl.create_buffer().ok_or_else(missing)?;
            gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&buffer));
            gl.buffer_data_with_array_buffer_view(
                Gl::ARRAY_BUFFER,
                &numbers.data,
                Gl::DYNAMIC_DRAW,
            );
            // -1 for one that the shader does not use.
            if let Ok(at) = u32::try_from(gl.get_attrib_location(&program, numbers.name)) {
                gl.enable_vertex_attrib_array(at);
                gl.vertex_attrib_pointer_with_i32(at, numbers.size as i32, Gl::FLOAT, false, 0, 0);
            }
            buffers.push(buffer);
        }
        gl.bind_vertex_array(None);
        Ok(Some(Self {
            view: gl.get_uniform_location(&program, "modelViewMatrix"),
            projection: gl.get_uniform_location(&program, "projectionMatrix"),
            uniforms: Vec::new(),
            program,
            array,
            buffers,
        }))
    }

    /// Looked up once.
    fn uniform(&mut self, gl: &Gl, name: &'static str) -> Option<&WebGlUniformLocation> {
        let at = self
            .uniforms
            .iter()
            .position(|(known, _)| *known == name)
            .unwrap_or_else(|| {
                self.uniforms
                    .push((name, gl.get_uniform_location(&self.program, name)));
                self.uniforms.len() - 1
            });
        self.uniforms[at].1.as_ref()
    }
}

fn missing() -> Error {
    Error::Unavailable("Error creating WebGL context.".to_owned())
}

fn program(gl: &Gl, vertex: &str, fragment: &str) -> Result<Option<WebGlProgram>, Error> {
    let program = gl.create_program().ok_or_else(missing)?;
    for (kind, head, source) in [
        (Gl::VERTEX_SHADER, VERTEX_HEAD, vertex),
        (Gl::FRAGMENT_SHADER, FRAGMENT_HEAD, fragment),
    ] {
        let shader = gl.create_shader(kind).ok_or_else(missing)?;
        gl.shader_source(&shader, &format!("{head}{source}"));
        gl.compile_shader(&shader);
        gl.attach_shader(&program, &shader);
        // It goes with the program.
        gl.delete_shader(Some(&shader));
    }
    gl.link_program(&program);
    if gl
        .get_program_parameter(&program, Gl::LINK_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(Some(program))
    } else {
        let log = gl.get_program_info_log(&program).unwrap_or_default();
        tracing::error!("[knowledge-graph] a shader does not build: {log}");
        gl.delete_program(Some(&program));
        Ok(None)
    }
}
