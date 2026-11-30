//! Translucent debug overlay (Go `render/debugentity.go`,
//! `RenderDebugEntities`): one VBO, one draw per colour range.

use std::{ffi::CString, mem};

use crate::debug_geometry::DebugMesh;
use crate::math::Mat4;

const VERTEX_SHADER_SOURCE: &str = r#"
attribute vec3 a_position;
uniform mat4 u_mvp;

void main() {
    gl_Position = u_mvp * vec4(a_position, 1.0);
}
"#;

// Go's debug shader writes `debugColor` as is.
const FRAGMENT_SHADER_SOURCE: &str = r#"
#ifdef GL_ES
precision mediump float;
#endif
uniform vec4 u_color;

void main() {
    gl_FragColor = u_color;
}
"#;

pub struct DebugRenderer {
    program: gl::types::GLuint,
    vertex_buffer: gl::types::GLuint,
    position_attribute: gl::types::GLuint,
    mvp_uniform: gl::types::GLint,
    color_uniform: gl::types::GLint,
    /// Bytes allocated in the VBO; grown, never shrunk.
    capacity: usize,
    mesh: DebugMesh,
}

impl DebugRenderer {
    pub fn new() -> Result<Self, String> {
        let program = link_program()?;
        let position_name = CString::new("a_position").map_err(|error| error.to_string())?;
        let mvp_name = CString::new("u_mvp").map_err(|error| error.to_string())?;
        let color_name = CString::new("u_color").map_err(|error| error.to_string())?;
        let position_attribute = unsafe { gl::GetAttribLocation(program, position_name.as_ptr()) };
        let mvp_uniform = unsafe { gl::GetUniformLocation(program, mvp_name.as_ptr()) };
        let color_uniform = unsafe { gl::GetUniformLocation(program, color_name.as_ptr()) };
        if position_attribute < 0 || mvp_uniform < 0 || color_uniform < 0 {
            unsafe { gl::DeleteProgram(program) };
            return Err("debug shader did not expose its attribute and uniforms".to_owned());
        }
        let mut vertex_buffer = 0;
        unsafe { gl::GenBuffers(1, &mut vertex_buffer) };
        Ok(Self {
            program,
            vertex_buffer,
            position_attribute: position_attribute as gl::types::GLuint,
            mvp_uniform,
            color_uniform,
            capacity: 0,
            mesh: DebugMesh::default(),
        })
    }

    /// Uploads a new overlay. The buffer only grows, so rebuilding the
    /// overlay each frame does not reallocate once the room is drawn.
    pub fn set_mesh(&mut self, mesh: DebugMesh) {
        let bytes = mesh.vertices.len() * mem::size_of::<[f32; 3]>();
        unsafe {
            gl::BindBuffer(gl::ARRAY_BUFFER, self.vertex_buffer);
            if bytes > self.capacity {
                gl::BufferData(
                    gl::ARRAY_BUFFER,
                    bytes as gl::types::GLsizeiptr,
                    mesh.vertices.as_ptr().cast(),
                    gl::DYNAMIC_DRAW,
                );
                self.capacity = bytes;
            } else if bytes > 0 {
                gl::BufferSubData(
                    gl::ARRAY_BUFFER,
                    0,
                    bytes as gl::types::GLsizeiptr,
                    mesh.vertices.as_ptr().cast(),
                );
            }
            gl::BindBuffer(gl::ARRAY_BUFFER, 0);
        }
        self.mesh = mesh;
    }

    /// Drawn last, blended and without depth test so the shapes stay visible
    /// over the background masks.
    pub fn render(&self, view_projection: &Mat4) {
        if self.mesh.ranges.is_empty() {
            return;
        }
        unsafe {
            gl::Disable(gl::DEPTH_TEST);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::UseProgram(self.program);
            gl::UniformMatrix4fv(self.mvp_uniform, 1, gl::FALSE, view_projection.as_ptr());
            gl::BindBuffer(gl::ARRAY_BUFFER, self.vertex_buffer);
            gl::EnableVertexAttribArray(self.position_attribute);
            gl::VertexAttribPointer(
                self.position_attribute,
                3,
                gl::FLOAT,
                gl::FALSE,
                mem::size_of::<[f32; 3]>() as gl::types::GLsizei,
                std::ptr::null(),
            );
            for range in &self.mesh.ranges {
                gl::Uniform4fv(self.color_uniform, 1, range.color.as_ptr());
                gl::DrawArrays(
                    gl::TRIANGLES,
                    range.first as gl::types::GLint,
                    range.count as gl::types::GLsizei,
                );
            }
            gl::DisableVertexAttribArray(self.position_attribute);
            gl::BindBuffer(gl::ARRAY_BUFFER, 0);
            gl::Disable(gl::BLEND);
        }
    }
}

impl Drop for DebugRenderer {
    fn drop(&mut self) {
        unsafe {
            gl::DeleteBuffers(1, &self.vertex_buffer);
            gl::DeleteProgram(self.program);
        }
    }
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
        return Err(format!("debug shader link failed: {log}"));
    }
    Ok(program)
}

fn compile_shader(kind: gl::types::GLenum, label: &str, source: &str) -> Result<u32, String> {
    let shader = unsafe { gl::CreateShader(kind) };
    if shader == 0 {
        return Err(format!(
            "glCreateShader returned 0 for the debug {label} shader"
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
        return Err(format!("debug {label} shader compilation failed: {log}"));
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
