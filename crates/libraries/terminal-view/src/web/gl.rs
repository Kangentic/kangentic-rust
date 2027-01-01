//! Drawing a scene with WebGL2.
//!
//! Follows `GlyphRenderer.ts` and `RectangleRenderer.ts` of xterm.js's WebGL addon. Places are whole pixels
//! of the screen here, so a glyph takes 16 bytes and not 44.
//! Copyright (c) 2018 The xterm.js authors. MIT License.

use wasm_bindgen::JsCast;
use web_sys::{
    HtmlCanvasElement, WebGl2RenderingContext as Gl, WebGlBuffer, WebGlContextAttributes,
    WebGlProgram, WebGlTexture, WebGlUniformLocation, WebGlVertexArrayObject,
};

use super::Error;
use crate::draw::atlas::{MOST_PAGES, Page};
use crate::draw::scene::{Quad, Rect, Scene, Setting};

const RECT_BYTES: i32 = size_of::<Rect>() as i32;
const QUAD_BYTES: i32 = size_of::<Quad>() as i32;
/// The corners of a rectangle 1 wide and 1 high, one byte a number.
const CORNERS: [u8; 8] = [0, 0, 1, 0, 0, 1, 1, 1];
/// Lets a page ask whether a program is linked without waiting for it.
const PARALLEL: &str = "KHR_parallel_shader_compile";
const COMPLETION_STATUS: u32 = 0x91B1;
/// After so many frames the programs are waited for, whatever the browser says of them.
const MOST_FRAMES: u32 = 30;

const PLACE: &str = "
vec4 place(vec2 at) {
  vec2 part = at / u_resolution;
  return vec4(part.x * 2.0 - 1.0, 1.0 - part.y * 2.0, 0.0, 1.0);
}";

fn rect_vertex() -> String {
    format!(
        "#version 300 es
layout (location = 0) in vec2 a_corner;
layout (location = 1) in vec2 a_place;
layout (location = 2) in vec2 a_size;
layout (location = 3) in vec4 a_color;
uniform vec2 u_resolution;
out vec4 v_color;
{PLACE}
void main() {{
  gl_Position = place(a_place + a_corner * a_size);
  v_color = a_color;
}}"
    )
}

const RECT_FRAGMENT: &str = "#version 300 es
precision lowp float;
in vec4 v_color;
out vec4 color;
void main() {
  color = v_color;
}";

fn glyph_vertex() -> String {
    format!(
        "#version 300 es
layout (location = 0) in vec2 a_corner;
layout (location = 1) in vec2 a_place;
layout (location = 2) in vec2 a_size;
layout (location = 3) in vec2 a_from;
layout (location = 4) in float a_page;
uniform vec2 u_resolution;
uniform float u_page_size;
out vec2 v_from;
flat out int v_page;
{PLACE}
void main() {{
  gl_Position = place(a_place + a_corner * a_size);
  v_from = (a_from + a_corner * a_size) / u_page_size;
  v_page = int(a_page);
}}"
    )
}

fn glyph_fragment() -> String {
    let pages: String = (1..MOST_PAGES)
        .map(|page| {
            format!(" else if (v_page == {page}) color = texture(u_pages[{page}], v_from);\n")
        })
        .collect();
    format!(
        "#version 300 es
precision lowp float;
in highp vec2 v_from;
flat in int v_page;
uniform sampler2D u_pages[{MOST_PAGES}];
out vec4 color;
void main() {{
  if (v_page == 0) color = texture(u_pages[0], v_from);
{pages}}}"
    )
}

/// Has the browser compile and link a program. Whether that worked is asked later, because the answer waits for
/// the graphics card.
fn start(gl: &Gl, vertex: &str, fragment: &str) -> Result<WebGlProgram, Error> {
    let program = gl.create_program().ok_or(Error::Missing("WebGL program"))?;
    for (kind, source) in [(Gl::VERTEX_SHADER, vertex), (Gl::FRAGMENT_SHADER, fragment)] {
        let shader = gl
            .create_shader(kind)
            .ok_or(Error::Missing("WebGL shader"))?;
        gl.shader_source(&shader, source);
        gl.compile_shader(&shader);
        gl.attach_shader(&program, &shader);
        // It goes with the program.
        gl.delete_shader(Some(&shader));
    }
    gl.link_program(&program);
    Ok(program)
}

/// Something that is drawn many times at once, from a list of places.
struct Batch {
    program: WebGlProgram,
    array: WebGlVertexArrayObject,
    buffer: WebGlBuffer,
    corners: WebGlBuffer,
    resolution: Option<WebGlUniformLocation>,
}

impl Batch {
    /// `parts` are the numbers of one place: how many belong together, their type, whether they count
    /// from 0 to 1, and how many bytes in they start.
    fn new(
        gl: &Gl,
        (vertex, fragment): (&str, &str),
        stride: i32,
        parts: &[(i32, u32, bool, i32)],
    ) -> Result<Self, Error> {
        let program = start(gl, vertex, fragment)?;
        let array = gl
            .create_vertex_array()
            .ok_or(Error::Missing("WebGL vertex array"))?;
        gl.bind_vertex_array(Some(&array));
        let corners = gl.create_buffer().ok_or(Error::Missing("WebGL buffer"))?;
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&corners));
        gl.buffer_data_with_u8_array(Gl::ARRAY_BUFFER, &CORNERS, Gl::STATIC_DRAW);
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_with_i32(0, 2, Gl::UNSIGNED_BYTE, false, 0, 0);

        let buffer = gl.create_buffer().ok_or(Error::Missing("WebGL buffer"))?;
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&buffer));
        for (index, (count, kind, is_share, start)) in (1..).zip(parts) {
            gl.enable_vertex_attrib_array(index);
            gl.vertex_attrib_pointer_with_i32(index, *count, *kind, *is_share, stride, *start);
            gl.vertex_attrib_divisor(index, 1);
        }
        Ok(Self {
            resolution: None,
            program,
            array,
            buffer,
            corners,
        })
    }

    fn says(&self, gl: &Gl, what: u32) -> bool {
        let answer = gl.get_program_parameter(&self.program, what);
        answer.as_bool().unwrap_or(false)
    }

    /// Waits until the program is linked.
    fn finish(&mut self, gl: &Gl) -> Result<(), Error> {
        if !self.says(gl, Gl::LINK_STATUS) {
            let log = gl.get_program_info_log(&self.program);
            return Err(Error::Program(log.unwrap_or_default()));
        }
        self.resolution = gl.get_uniform_location(&self.program, "u_resolution");
        Ok(())
    }

    fn draw(&self, gl: &Gl, bytes: &[u8], stride: i32) {
        let count = bytes.len() as i32 / stride;
        if count == 0 {
            return;
        }
        gl.use_program(Some(&self.program));
        gl.bind_vertex_array(Some(&self.array));
        gl.bind_buffer(Gl::ARRAY_BUFFER, Some(&self.buffer));
        gl.buffer_data_with_u8_array(Gl::ARRAY_BUFFER, bytes, Gl::STREAM_DRAW);
        gl.draw_arrays_instanced(Gl::TRIANGLE_STRIP, 0, 4, count);
    }

    fn delete(&self, gl: &Gl) {
        gl.delete_program(Some(&self.program));
        gl.delete_vertex_array(Some(&self.array));
        gl.delete_buffer(Some(&self.buffer));
        gl.delete_buffer(Some(&self.corners));
    }
}

/// The graphics card's copy of a page of the atlas.
struct Copy {
    texture: WebGlTexture,
    size: u32,
    /// How many of the page's changes it has.
    seen: usize,
}

/// A canvas that is drawn with WebGL2.
pub struct GlCanvas {
    canvas: HtmlCanvasElement,
    gl: Gl,
    rects: Batch,
    glyphs: Batch,
    page_size: Option<WebGlUniformLocation>,
    /// Whether the programs are linked and have their numbers.
    is_ready: bool,
    /// Whether the browser can say that a program is linked.
    can_ask: bool,
    /// How many frames came before the programs were linked.
    waited: u32,
    /// The scene's, in screen pixels.
    size: (u32, u32),
    copies: Vec<Copy>,
    layout: u64,
    bytes: Vec<u8>,
}

impl GlCanvas {
    /// The browser still links the programs when this is back. [`Self::is_ready`] asks for that, and
    /// [`Self::finish`] waits for it.
    pub fn new(canvas: HtmlCanvasElement) -> Result<Self, Error> {
        let options = WebGlContextAttributes::new();
        options.set_antialias(false);
        options.set_depth(false);
        let gl: Gl = canvas
            .get_context_with_context_options("webgl2", &options)?
            .and_then(|context| context.dyn_into().ok())
            .ok_or(Error::Missing("WebGL2"))?;
        // Before the programs, or the browser does not keep the answer for them.
        let can_ask = gl.get_extension(PARALLEL).is_ok_and(|one| one.is_some());
        let rects = Batch::new(
            &gl,
            (&rect_vertex(), RECT_FRAGMENT),
            RECT_BYTES,
            &[
                (2, Gl::FLOAT, false, 0),
                (2, Gl::FLOAT, false, 8),
                (4, Gl::UNSIGNED_BYTE, true, 16),
            ],
        )?;
        let glyphs = Batch::new(
            &gl,
            (&glyph_vertex(), &glyph_fragment()),
            QUAD_BYTES,
            &[
                (2, Gl::SHORT, false, 0),
                (2, Gl::UNSIGNED_SHORT, false, 4),
                (2, Gl::UNSIGNED_SHORT, false, 8),
                (1, Gl::UNSIGNED_SHORT, false, 12),
            ],
        )?;
        gl.enable(Gl::BLEND);
        gl.blend_func(Gl::SRC_ALPHA, Gl::ONE_MINUS_SRC_ALPHA);
        Ok(Self {
            page_size: None,
            is_ready: false,
            can_ask,
            waited: 0,
            size: (0, 0),
            canvas,
            gl,
            rects,
            glyphs,
            copies: Vec::new(),
            layout: 0,
            bytes: Vec::new(),
        })
    }

    /// Waits until the programs are linked, and gives them what they need.
    pub fn finish(&mut self) -> Result<(), Error> {
        let gl = &self.gl;
        self.rects.finish(gl)?;
        self.glyphs.finish(gl)?;
        let program = &self.glyphs.program;
        gl.use_program(Some(program));
        let units: Vec<i32> = (0..MOST_PAGES as i32).collect();
        let pages = gl.get_uniform_location(program, "u_pages");
        gl.uniform1iv_with_i32_array(pages.as_ref(), &units);
        self.page_size = gl.get_uniform_location(program, "u_page_size");
        self.is_ready = true;
        self.show_size();
        Ok(())
    }

    /// Whether it can draw now. Asked once a frame.
    pub fn is_ready(&mut self) -> Result<bool, Error> {
        // A graphics card that was taken away draws nothing, and tells so by itself.
        if self.is_ready || self.gl.is_context_lost() {
            return Ok(true);
        }
        let is_linked = |batch: &Batch| batch.says(&self.gl, COMPLETION_STATUS);
        let waits = self.can_ask && self.waited < MOST_FRAMES;
        if waits && !(is_linked(&self.rects) && is_linked(&self.glyphs)) {
            self.waited += 1;
            return Ok(false);
        }
        self.finish()?;
        Ok(true)
    }

    #[must_use]
    pub const fn canvas(&self) -> &HtmlCanvasElement {
        &self.canvas
    }

    /// The next draw gets its glyphs from another atlas.
    pub const fn forget(&mut self) {
        self.layout = 0;
    }

    /// `width` and `height` are the scene's, in screen pixels.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.size = (width, height);
        if self.is_ready {
            self.show_size();
        }
    }

    fn show_size(&self) {
        let (width, height) = self.size;
        self.gl.viewport(0, 0, width as i32, height as i32);
        for batch in [&self.rects, &self.glyphs] {
            self.gl.use_program(Some(&batch.program));
            self.gl
                .uniform2f(batch.resolution.as_ref(), width as f32, height as f32);
        }
    }

    /// Sends the pages what they do not have yet. False when the browser threw at a part. The next draw
    /// sends that part again.
    fn follow(&mut self, pages: &[Page], layout: u64) -> bool {
        let gl = &self.gl;
        let mut has_all = true;
        if self.layout != layout {
            self.layout = layout;
            for copy in &mut self.copies {
                copy.seen = 0;
            }
        }
        for (index, page) in pages.iter().enumerate() {
            let unit = Gl::TEXTURE0 + index as u32;
            let size = page.size();
            if index == self.copies.len() {
                let Some(texture) = gl.create_texture() else {
                    // A graphics card that was taken away has none, and tells so by itself.
                    return gl.is_context_lost();
                };
                gl.active_texture(unit);
                gl.bind_texture(Gl::TEXTURE_2D, Some(&texture));
                for (name, value) in [
                    (Gl::TEXTURE_WRAP_S, Gl::CLAMP_TO_EDGE),
                    (Gl::TEXTURE_WRAP_T, Gl::CLAMP_TO_EDGE),
                    (Gl::TEXTURE_MIN_FILTER, Gl::LINEAR),
                    (Gl::TEXTURE_MAG_FILTER, Gl::LINEAR),
                ] {
                    gl.tex_parameteri(Gl::TEXTURE_2D, name, value as i32);
                }
                self.copies.push(Copy {
                    texture,
                    size: 0,
                    seen: 0,
                });
            }
            // Each page before this one has a copy, so there is one for this one now.
            let copy = &mut self.copies[index];
            if copy.size != size {
                gl.active_texture(unit);
                let made = gl
                    .tex_image_2d_with_i32_and_i32_and_i32_and_format_and_type_and_opt_u8_array(
                        Gl::TEXTURE_2D,
                        0,
                        Gl::RGBA as i32,
                        size as i32,
                        size as i32,
                        0,
                        Gl::RGBA,
                        Gl::UNSIGNED_BYTE,
                        None,
                    );
                if made.is_err() {
                    has_all = false;
                    continue;
                }
                copy.size = size;
                copy.seen = 0;
            }
            if let Some(rows) = page.filled_since(copy.seen) {
                gl.active_texture(unit);
                let sent = gl.tex_sub_image_2d_with_i32_and_i32_and_u32_and_type_and_opt_u8_array(
                    Gl::TEXTURE_2D,
                    0,
                    0,
                    rows.0 as i32,
                    size as i32,
                    (rows.1 - rows.0) as i32,
                    Gl::RGBA,
                    Gl::UNSIGNED_BYTE,
                    Some(page.pixels(rows)),
                );
                if sent.is_ok() {
                    copy.seen = page.changes();
                } else {
                    has_all = false;
                }
            }
        }
        if let Some(page) = pages.first() {
            gl.use_program(Some(&self.glyphs.program));
            gl.uniform1f(self.page_size.as_ref(), page.size() as f32);
        }
        has_all
    }

    /// Draws the whole scene. `layout` is the atlas's. False when letters can be missing.
    pub fn draw(
        &mut self,
        scene: &Scene,
        setting: &Setting<'_>,
        pages: &[Page],
        layout: u64,
    ) -> bool {
        let has_all = self.follow(pages, layout);
        self.bytes.clear();
        scene.push_behind(setting, &mut self.bytes);
        self.rects.draw(&self.gl, &self.bytes, RECT_BYTES);
        self.bytes.clear();
        scene.push_glyphs(&mut self.bytes);
        self.glyphs.draw(&self.gl, &self.bytes, QUAD_BYTES);
        self.rects
            .draw(&self.gl, scene.above().as_flattened(), RECT_BYTES);
        has_all
    }

    /// Frees what is on the graphics card at once. A browser keeps only so many of these, and closes the
    /// oldest when there are more.
    pub fn close(self) {
        self.rects.delete(&self.gl);
        self.glyphs.delete(&self.gl);
        for copy in &self.copies {
            self.gl.delete_texture(Some(&copy.texture));
        }
        if let Ok(Some(extension)) = self.gl.get_extension("WEBGL_lose_context") {
            extension
                .unchecked_into::<web_sys::WebglLoseContext>()
                .lose_context();
        }
    }
}
