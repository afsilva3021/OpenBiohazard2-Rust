//! Room effect sprites placed by `SCE_ESPR_ON`, migrated from Go
//! `render/sprite.go` (`SpriteGroupEntity`, `BuildSpriteTexture`,
//! `AddSprite`, `advanceSpriteFrame`) and `geometry/quad.go`
//! (`NewBillboardSprite`).
//!
//! Go builds the billboards but never draws them (`RenderSprites` is commented
//! out in `render/rendermain.go`). Rust draws them with Go's sprite shader
//! path (`renderSprite` + `renderBackgroundTransparent`): binary alpha, where
//! a transparent pixel writes no depth, so camera masks hide the sprite.
//!
//! For the Pi Zero 2 W each ESP sheet is uploaded once per room as one texture
//! (the TIM itself is the atlas) and the billboards live in one static VBO.
//! The VBO is rebuilt only when the script changes the sprite list; camera
//! orientation and the animated frame are uniforms.

use std::{ffi::CString, mem};

use super::texture::Texture;
use crate::fileio::{
    esp::{EspAnimation, FrameRect},
    rdt::RdtCamera,
    scd::ScriptSprite,
};
use crate::math::{cross, normalize, subtract, Mat4};

/// Go `SPRITE_FRAME_TIME`: each frame is shown for 0.5 s.
pub const SPRITE_FRAME_TIME: f64 = 0.5;
const VERTICES_PER_SPRITE: usize = 6;
/// Billboard corners in units of the sprite size, centred on the sprite.
const CORNERS: [[f32; 2]; VERTICES_PER_SPRITE] = [
    [-0.5, 0.5],
    [0.5, 0.5],
    [0.5, -0.5],
    [-0.5, 0.5],
    [0.5, -0.5],
    [-0.5, -0.5],
];

// The billboard is 2048 world units wide, Go `AddSprite` `spriteWidth`.
const VERTEX_SHADER_SOURCE: &str = r#"
attribute vec3 a_center;
attribute vec2 a_corner;
uniform mat4 u_view_projection;
uniform vec3 u_right;
uniform vec3 u_up;
uniform vec4 u_uv_rect;
varying vec2 v_uv;

void main() {
    vec3 position = a_center + (u_right * a_corner.x + u_up * a_corner.y) * 2048.0;
    v_uv = u_uv_rect.xy + vec2(a_corner.x + 0.5, 0.5 - a_corner.y) * u_uv_rect.zw;
    gl_Position = u_view_projection * vec4(position, 1.0);
}
"#;

const FRAGMENT_SHADER_SOURCE: &str = r#"
#ifdef GL_ES
precision mediump float;
#endif
uniform sampler2D u_texture;
varying vec2 v_uv;

void main() {
    vec4 color = texture2D(u_texture, v_uv);
    if (color.a < 0.5) {
        discard;
    }
    gl_FragColor = vec4(color.rgb, 1.0);
}
"#;

/// One ESP sheet: its texture, the UV rectangle of each drawable frame and
/// Go's animation state (shared by every sprite using the sheet).
struct Sheet {
    id: u8,
    texture: Texture,
    frames: Vec<[f32; 4]>,
    elapsed: f64,
    frame: usize,
}

/// A billboard in the VBO and the sheet it samples.
struct Placed {
    sheet: usize,
    first_vertex: gl::types::GLint,
}

pub struct SpriteRenderer {
    program: gl::types::GLuint,
    vertex_buffer: gl::types::GLuint,
    center_attribute: gl::types::GLuint,
    corner_attribute: gl::types::GLuint,
    view_projection_uniform: gl::types::GLint,
    right_uniform: gl::types::GLint,
    up_uniform: gl::types::GLint,
    uv_rect_uniform: gl::types::GLint,
    texture_uniform: gl::types::GLint,
    sheets: Vec<Sheet>,
    placed: Vec<Placed>,
    /// Script sprite list the VBO was built from.
    built_from: Vec<ScriptSprite>,
    view_projection: Mat4,
    right: [f32; 3],
    up: [f32; 3],
}

impl SpriteRenderer {
    /// Uploads one texture per ESP sheet that has drawable frames.
    pub fn new(animations: &[EspAnimation]) -> Result<Self, String> {
        let mut sheets = Vec::new();
        for animation in animations {
            let rects = animation.drawable_frames();
            let Some(image) = animation.image.as_ref().filter(|_| !rects.is_empty()) else {
                continue;
            };
            let texture = Texture::from_rgba(
                image.width() as u32,
                image.height() as u32,
                image.to_rgba(),
                &format!("ESP sprite {} TIM", animation.id),
            )?;
            sheets.push(Sheet {
                id: animation.id,
                texture,
                frames: rects
                    .iter()
                    .map(|&rect| frame_uv(rect, image.width(), image.height()))
                    .collect(),
                elapsed: 0.0,
                frame: 0,
            });
        }

        let program = link_program()?;
        let location = |name: &str, attribute: bool| {
            let name = CString::new(name).expect("static GLSL name");
            unsafe {
                if attribute {
                    gl::GetAttribLocation(program, name.as_ptr())
                } else {
                    gl::GetUniformLocation(program, name.as_ptr())
                }
            }
        };
        let center = location("a_center", true);
        let corner = location("a_corner", true);
        let view_projection_uniform = location("u_view_projection", false);
        let right_uniform = location("u_right", false);
        let up_uniform = location("u_up", false);
        let uv_rect_uniform = location("u_uv_rect", false);
        let texture_uniform = location("u_texture", false);
        if center < 0
            || corner < 0
            || [
                view_projection_uniform,
                right_uniform,
                up_uniform,
                uv_rect_uniform,
                texture_uniform,
            ]
            .contains(&-1)
        {
            unsafe { gl::DeleteProgram(program) };
            return Err("sprite shader did not expose its attributes and uniforms".to_owned());
        }
        let mut vertex_buffer = 0;
        unsafe { gl::GenBuffers(1, &mut vertex_buffer) };
        Ok(Self {
            program,
            vertex_buffer,
            center_attribute: center as gl::types::GLuint,
            corner_attribute: corner as gl::types::GLuint,
            view_projection_uniform,
            right_uniform,
            up_uniform,
            uv_rect_uniform,
            texture_uniform,
            sheets,
            placed: Vec::new(),
            built_from: Vec::new(),
            view_projection: crate::math::identity(),
            right: [1.0, 0.0, 0.0],
            up: [0.0, -1.0, 0.0],
        })
    }

    pub fn sheet_count(&self) -> usize {
        self.sheets.len()
    }

    /// Rebuilds the VBO when the script's sprite list changed. A sprite whose
    /// id has no sheet in the room (the common `CORE00.ESP` effects) is
    /// logged and skipped.
    pub fn set_sprites(&mut self, sprites: &[ScriptSprite]) {
        if sprites == self.built_from.as_slice() {
            return;
        }
        self.built_from = sprites.to_vec();
        self.placed.clear();
        let mut vertices: Vec<f32> = Vec::with_capacity(sprites.len() * VERTICES_PER_SPRITE * 5);
        for sprite in sprites {
            let Some(sheet) = self.sheets.iter().position(|sheet| sheet.id == sprite.id) else {
                eprintln!(
                    "Sprite id {} at {:?}: no ESP sheet with that id in this room; not drawn",
                    sprite.id, sprite.position
                );
                continue;
            };
            self.placed.push(Placed {
                sheet,
                first_vertex: (vertices.len() / 5) as gl::types::GLint,
            });
            let center = sprite.position.map(f32::from);
            for corner in CORNERS {
                vertices
                    .extend_from_slice(&[center[0], center[1], center[2], corner[0], corner[1]]);
            }
        }
        if vertices.is_empty() {
            return;
        }
        unsafe {
            gl::BindBuffer(gl::ARRAY_BUFFER, self.vertex_buffer);
            gl::BufferData(
                gl::ARRAY_BUFFER,
                (vertices.len() * mem::size_of::<f32>()) as gl::types::GLsizeiptr,
                vertices.as_ptr().cast(),
                gl::STATIC_DRAW,
            );
            gl::BindBuffer(gl::ARRAY_BUFFER, 0);
        }
    }

    pub fn set_camera(&mut self, camera: &RdtCamera, view_projection: Mat4) {
        self.view_projection = view_projection;
        if let Some((right, up)) = billboard_axes(camera) {
            self.right = right;
            self.up = up;
        }
    }

    /// Go `advanceSpriteFrame`, per sheet.
    pub fn update(&mut self, elapsed_seconds: f64) {
        for sheet in &mut self.sheets {
            (sheet.elapsed, sheet.frame) = advance_frame(
                sheet.elapsed,
                sheet.frame,
                sheet.frames.len(),
                elapsed_seconds,
            );
        }
    }

    /// Draws after the masks so their depth hides the sprites.
    pub fn render(&self) {
        if self.placed.is_empty() {
            return;
        }
        let stride = (5 * mem::size_of::<f32>()) as gl::types::GLsizei;
        unsafe {
            gl::Enable(gl::DEPTH_TEST);
            gl::DepthFunc(gl::LESS);
            gl::DepthMask(gl::TRUE);
            gl::UseProgram(self.program);
            gl::UniformMatrix4fv(
                self.view_projection_uniform,
                1,
                gl::FALSE,
                self.view_projection.as_ptr(),
            );
            gl::Uniform3fv(self.right_uniform, 1, self.right.as_ptr());
            gl::Uniform3fv(self.up_uniform, 1, self.up.as_ptr());
            gl::ActiveTexture(gl::TEXTURE0);
            gl::Uniform1i(self.texture_uniform, 0);
            gl::BindBuffer(gl::ARRAY_BUFFER, self.vertex_buffer);
            gl::EnableVertexAttribArray(self.center_attribute);
            gl::VertexAttribPointer(
                self.center_attribute,
                3,
                gl::FLOAT,
                gl::FALSE,
                stride,
                std::ptr::null(),
            );
            gl::EnableVertexAttribArray(self.corner_attribute);
            gl::VertexAttribPointer(
                self.corner_attribute,
                2,
                gl::FLOAT,
                gl::FALSE,
                stride,
                (3 * mem::size_of::<f32>()) as *const _,
            );
            for placed in &self.placed {
                let sheet = &self.sheets[placed.sheet];
                let Some(uv) = sheet.frames.get(sheet.frame) else {
                    continue;
                };
                gl::BindTexture(gl::TEXTURE_2D, sheet.texture.id());
                gl::Uniform4fv(self.uv_rect_uniform, 1, uv.as_ptr());
                gl::DrawArrays(
                    gl::TRIANGLES,
                    placed.first_vertex,
                    VERTICES_PER_SPRITE as gl::types::GLsizei,
                );
            }
            gl::DisableVertexAttribArray(self.center_attribute);
            gl::DisableVertexAttribArray(self.corner_attribute);
            gl::BindBuffer(gl::ARRAY_BUFFER, 0);
            gl::BindTexture(gl::TEXTURE_2D, 0);
            gl::UseProgram(0);
        }
    }
}

impl Drop for SpriteRenderer {
    fn drop(&mut self) {
        unsafe {
            gl::DeleteBuffers(1, &self.vertex_buffer);
            gl::DeleteProgram(self.program);
        }
    }
}

/// UV rectangle `[u, v, width, height]` of a frame in its sheet.
fn frame_uv(rect: FrameRect, width: usize, height: usize) -> [f32; 4] {
    let (width, height) = (width as f32, height as f32);
    let side = rect.side as f32;
    [
        rect.x as f32 / width,
        rect.y as f32 / height,
        side / width,
        side / height,
    ]
}

/// Go `advanceSpriteFrame`: after more than 0.5 s, reset the timer and show
/// the next frame, wrapping to 0.
fn advance_frame(elapsed: f64, frame: usize, frame_count: usize, step: f64) -> (f64, usize) {
    let elapsed = elapsed + step;
    if elapsed <= SPRITE_FRAME_TIME {
        return (elapsed, frame);
    }
    let next = frame + 1;
    (0.0, if next >= frame_count { 0 } else { next })
}

/// Camera right and up in world space, built like the view matrix
/// (`look_at` with up = -Y). Go reads these from the view matrix's first
/// column instead of its first row, which mixes the axes; Rust uses the rows.
fn billboard_axes(camera: &RdtCamera) -> Option<([f32; 3], [f32; 3])> {
    let eye = camera.from.map(|value| value as f32);
    let target = camera.to.map(|value| value as f32);
    let forward = normalize(subtract(target, eye), "sprite camera direction").ok()?;
    let right = normalize(cross(forward, [0.0, -1.0, 0.0]), "sprite camera up").ok()?;
    Some((right, cross(right, forward)))
}

fn link_program() -> Result<gl::types::GLuint, String> {
    let vertex = compile_shader(gl::VERTEX_SHADER, "vertex", VERTEX_SHADER_SOURCE)?;
    let fragment = match compile_shader(gl::FRAGMENT_SHADER, "fragment", FRAGMENT_SHADER_SOURCE) {
        Ok(shader) => shader,
        Err(error) => {
            unsafe { gl::DeleteShader(vertex) };
            return Err(error);
        }
    };
    let program = unsafe { gl::CreateProgram() };
    unsafe {
        gl::AttachShader(program, vertex);
        gl::AttachShader(program, fragment);
        gl::LinkProgram(program);
        gl::DeleteShader(vertex);
        gl::DeleteShader(fragment);
    }
    let mut linked = gl::FALSE as gl::types::GLint;
    unsafe { gl::GetProgramiv(program, gl::LINK_STATUS, &mut linked) };
    if linked != gl::TRUE as gl::types::GLint {
        let log = info_log(program, false);
        unsafe { gl::DeleteProgram(program) };
        return Err(format!("sprite shader link failed: {log}"));
    }
    Ok(program)
}

fn compile_shader(kind: gl::types::GLenum, label: &str, source: &str) -> Result<u32, String> {
    let shader = unsafe { gl::CreateShader(kind) };
    if shader == 0 {
        return Err(format!(
            "glCreateShader returned 0 for the sprite {label} shader"
        ));
    }
    let source = CString::new(source).map_err(|error| error.to_string())?;
    unsafe {
        gl::ShaderSource(shader, 1, &source.as_ptr(), std::ptr::null());
        gl::CompileShader(shader);
    }
    let mut compiled = gl::FALSE as gl::types::GLint;
    unsafe { gl::GetShaderiv(shader, gl::COMPILE_STATUS, &mut compiled) };
    if compiled != gl::TRUE as gl::types::GLint {
        let log = info_log(shader, true);
        unsafe { gl::DeleteShader(shader) };
        return Err(format!("sprite {label} shader compilation failed: {log}"));
    }
    Ok(shader)
}

fn info_log(object: gl::types::GLuint, shader: bool) -> String {
    let mut length = 0;
    unsafe {
        if shader {
            gl::GetShaderiv(object, gl::INFO_LOG_LENGTH, &mut length);
        } else {
            gl::GetProgramiv(object, gl::INFO_LOG_LENGTH, &mut length);
        }
    }
    if length <= 1 {
        return "(empty info log)".to_owned();
    }
    let mut bytes = vec![0_u8; length as usize];
    let mut written = 0;
    unsafe {
        if shader {
            gl::GetShaderInfoLog(object, length, &mut written, bytes.as_mut_ptr().cast());
        } else {
            gl::GetProgramInfoLog(object, length, &mut written, bytes.as_mut_ptr().cast());
        }
    }
    bytes.truncate(written.max(0) as usize);
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(from: [i32; 3], to: [i32; 3]) -> RdtCamera {
        RdtCamera {
            flag: 0,
            distance_to_screen: 0,
            from,
            to,
            mask_offset: None,
            mask_count: None,
            fov_degrees: 60.0,
        }
    }

    #[test]
    fn frame_uv_is_the_cell_rectangle_in_sheet_units() {
        let uv = frame_uv(
            FrameRect {
                x: 64,
                y: 32,
                side: 32,
            },
            256,
            128,
        );
        assert_eq!(uv, [0.25, 0.25, 0.125, 0.25]);
    }

    #[test]
    fn frames_advance_only_after_more_than_half_a_second_and_wrap() {
        assert_eq!(advance_frame(0.0, 0, 3, 0.5), (0.5, 0));
        assert_eq!(advance_frame(0.5, 0, 3, 0.01), (0.0, 1));
        assert_eq!(advance_frame(0.4, 2, 3, 0.2), (0.0, 0));
        assert_eq!(advance_frame(0.4, 0, 1, 0.2), (0.0, 0));
    }

    #[test]
    fn billboard_faces_the_camera_with_screen_up_toward_negative_y() {
        // Camera looking along +Z: right is +X... after look_at with up -Y the
        // side vector is forward × up = (0,0,1) × (0,-1,0) = (1,0,0).
        let (right, up) = billboard_axes(&camera([0, 0, 0], [0, 0, 100])).expect("valid camera");
        assert_eq!(right, [1.0, 0.0, 0.0]);
        assert_eq!(up, [0.0, -1.0, 0.0]);
        assert!(billboard_axes(&camera([5, 5, 5], [5, 5, 5])).is_none());
    }
}
