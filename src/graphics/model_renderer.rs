use std::{ffi::CString, mem};

use super::texture::Texture;
use crate::fileio::{
    lit::CameraLight,
    pld::{ComponentRange, ModelVertex, PldModel},
    rdt::RdtCamera,
    tim::TimImage,
};
use crate::math::{look_at, multiply, perspective, rotation_y, scale, translation, Mat4};

// GLSL ES 1.00 port of the Go entity shader: model × boneOffset × position,
// textured with the PLD TIM and multiplied by the camera light. Go's light is
// the LIT ambient colour only; Rust adds the LIT point lights per vertex (see
// `ModelLight`), evaluated per vertex to keep the Pi Zero 2 W fragment cost
// at one texture fetch and one multiply. `mat3(mat4)` is not available in GLSL ES 1.00, so the normal
// is transformed as a direction (w = 0); bone and model matrices have no scale.
const VERTEX_SHADER_SOURCE: &str = r#"
attribute vec3 a_position;
attribute vec2 a_uv;
attribute vec3 a_normal;
uniform mat4 u_mvp;
uniform mat4 u_model;
uniform mat4 u_bone;
uniform vec3 u_ambient;
uniform vec3 u_light_position[3];
uniform vec3 u_light_color[3];
uniform float u_light_range[3];
varying vec2 v_uv;
varying vec3 v_light;

void main() {
    v_uv = a_uv;
    mat4 world = u_model * u_bone;
    vec3 position = (world * vec4(a_position, 1.0)).xyz;
    vec3 normal = (world * vec4(a_normal, 0.0)).xyz;
    vec3 light = u_ambient;
    for (int i = 0; i < 3; i++) {
        vec3 to_light = u_light_position[i] - position;
        float distance = length(to_light);
        if (u_light_range[i] > 0.0 && distance > 0.0) {
            float falloff = clamp(1.0 - distance / u_light_range[i], 0.0, 1.0);
            float lambert = max(dot(normal, to_light / distance), 0.0);
            light += u_light_color[i] * (lambert * falloff);
        }
    }
    v_light = min(light, vec3(2.0));
    gl_Position = u_mvp * u_bone * vec4(a_position, 1.0);
}
"#;

const FRAGMENT_SHADER_SOURCE: &str = r#"
#ifdef GL_ES
precision mediump float;
#endif
uniform sampler2D u_texture;
varying vec2 v_uv;
varying vec3 v_light;

void main() {
    gl_FragColor = vec4(texture2D(u_texture, v_uv).rgb * v_light, 1.0);
}
"#;

/// Light applied to the model for one camera.
///
/// Go's `BuildEnvironmentLight` multiplies the texture by LIT ambient / 255
/// and ignores the point lights. On the stage data that draws the player at
/// about 28 % brightness on average. LIT colours are PlayStation texture
/// modulation values, where 128 leaves the texel unchanged, and 79 % of the
/// cameras have an ambient of 64–95, i.e. slightly below neutral. Rust
/// therefore scales colours by 1/128 and adds the three LIT point lights:
/// Lambert term with the MD1 normal and a linear falloff that reaches zero at
/// `brightness` world units (LIT positions are world coordinates; brightness
/// values of 100–24000 match room distances). As on the PlayStation, the sum
/// may brighten the texel up to 2×.
/// LIT colour value that leaves the texel unchanged (PlayStation modulation).
const NEUTRAL_LIGHT: f32 = 128.0;
/// PlayStation texture modulation saturates at twice the texel (the vertex
/// shader uses the same `vec3(2.0)` limit).
#[cfg(test)]
const MAX_LIGHT: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelLight {
    pub ambient: [f32; 3],
    pub positions: [[f32; 3]; 3],
    pub colors: [[f32; 3]; 3],
    pub ranges: [f32; 3],
}

impl ModelLight {
    /// Full brightness, used when a room has no readable LIT record.
    pub const FULL: Self = Self {
        ambient: [1.0; 3],
        positions: [[0.0; 3]; 3],
        colors: [[0.0; 3]; 3],
        ranges: [0.0; 3],
    };

    pub fn from_camera(light: &CameraLight) -> Self {
        Self {
            ambient: light
                .ambient
                .map(|channel| f32::from(channel) / NEUTRAL_LIGHT),
            positions: light.positions.map(|position| position.map(f32::from)),
            colors: light
                .colors
                .map(|color| color.map(|channel| f32::from(channel) / NEUTRAL_LIGHT)),
            ranges: light.brightness.map(f32::from),
        }
    }

    /// CPU version of the vertex-shader light, used by the tests.
    #[cfg(test)]
    pub fn at(&self, position: [f32; 3], normal: [f32; 3]) -> [f32; 3] {
        let mut light = self.ambient;
        for index in 0..3 {
            let to_light = [
                self.positions[index][0] - position[0],
                self.positions[index][1] - position[1],
                self.positions[index][2] - position[2],
            ];
            let distance =
                (to_light[0] * to_light[0] + to_light[1] * to_light[1] + to_light[2] * to_light[2])
                    .sqrt();
            if self.ranges[index] > 0.0 && distance > 0.0 {
                let falloff = (1.0 - distance / self.ranges[index]).clamp(0.0, 1.0);
                let lambert =
                    ((normal[0] * to_light[0] + normal[1] * to_light[1] + normal[2] * to_light[2])
                        / distance)
                        .max(0.0);
                for channel in 0..3 {
                    light[channel] += self.colors[index][channel] * lambert * falloff;
                }
            }
        }
        light.map(|value| value.min(MAX_LIGHT))
    }
}

const CAMERA_NEAR: f32 = 16.0;
const CAMERA_FAR: f32 = 45_000.0;

/// World placement of the model (Go `Player.GetModelMatrix`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub position: [f32; 3],
    pub yaw_degrees: f32,
}

impl Placement {
    pub fn model_matrix(&self) -> Mat4 {
        multiply(
            translation(self.position),
            rotation_y(self.yaw_degrees.to_radians()),
        )
    }
}

pub struct ModelRenderer {
    program: gl::types::GLuint,
    vertex_buffer: gl::types::GLuint,
    texture: Texture,
    position_attribute: gl::types::GLuint,
    uv_attribute: gl::types::GLuint,
    normal_attribute: gl::types::GLuint,
    mvp_uniform: gl::types::GLint,
    model_uniform: gl::types::GLint,
    bone_uniform: gl::types::GLint,
    texture_uniform: gl::types::GLint,
    light_uniforms: LightUniforms,
    components: Vec<(gl::types::GLint, gl::types::GLsizei)>,
    /// Projection × view (with the background fit) for the active camera.
    view_projection: Mat4,
    light: ModelLight,
}

struct LightUniforms {
    ambient: gl::types::GLint,
    positions: gl::types::GLint,
    colors: gl::types::GLint,
    ranges: gl::types::GLint,
}

impl ModelRenderer {
    pub fn new(model: &PldModel, depth_bits: u8) -> Result<Self, String> {
        if depth_bits < 16 {
            return Err(format!(
                "3D model rendering needs a depth buffer of at least 16 bits; context reports {depth_bits}"
            ));
        }
        println!("SDL/OpenGL depth buffer: {depth_bits} bits");
        Self::from_mesh(
            &model.vertices,
            &model.components,
            &model.texture,
            "PLD TIM texture",
        )
    }

    /// Uploads any textured MD1 mesh (player PLD or room object model). Each
    /// component is drawn with the bone matrix of the same index, or the
    /// identity when none is given.
    pub fn from_mesh(
        vertices: &[ModelVertex],
        components: &[ComponentRange],
        tim: &TimImage,
        label: &str,
    ) -> Result<Self, String> {
        let buffer_bytes = vertices
            .len()
            .checked_mul(mem::size_of::<ModelVertex>())
            .filter(|&size| size <= isize::MAX as usize)
            .ok_or_else(|| "PLD vertex buffer size exceeds OpenGL ES limits".to_owned())?;
        let components = components
            .iter()
            .map(|range| {
                Ok((
                    gl::types::GLint::try_from(range.first)
                        .map_err(|_| "PLD vertex offset exceeds OpenGL ES limits".to_owned())?,
                    gl::types::GLsizei::try_from(range.count)
                        .map_err(|_| "PLD vertex count exceeds OpenGL ES limits".to_owned())?,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;

        let texture = Texture::from_rgba(
            tim.width() as u32,
            tim.height() as u32,
            tim.to_rgba(),
            label,
        )?;
        // Go samples PLD textures with GL_NEAREST.
        unsafe {
            gl::BindTexture(gl::TEXTURE_2D, texture.id());
            gl::TexParameteri(
                gl::TEXTURE_2D,
                gl::TEXTURE_MIN_FILTER,
                gl::NEAREST as gl::types::GLint,
            );
            gl::TexParameteri(
                gl::TEXTURE_2D,
                gl::TEXTURE_MAG_FILTER,
                gl::NEAREST as gl::types::GLint,
            );
        }

        let bindings = create_model_program()?;
        let mut vertex_buffer = 0;
        unsafe { gl::GenBuffers(1, &mut vertex_buffer) };
        if vertex_buffer == 0 {
            unsafe { gl::DeleteProgram(bindings.program) };
            return Err("glGenBuffers returned buffer 0 for PLD model".to_owned());
        }
        unsafe {
            gl::BindBuffer(gl::ARRAY_BUFFER, vertex_buffer);
            gl::BufferData(
                gl::ARRAY_BUFFER,
                buffer_bytes as gl::types::GLsizeiptr,
                vertices.as_ptr().cast(),
                gl::STATIC_DRAW,
            );
        }
        let upload_error = unsafe { gl::GetError() };
        if upload_error != gl::NO_ERROR {
            unsafe {
                gl::DeleteBuffers(1, &vertex_buffer);
                gl::DeleteProgram(bindings.program);
            }
            return Err(format!(
                "OpenGL ES failed to upload PLD vertex buffer (error 0x{upload_error:04x})"
            ));
        }
        Ok(Self {
            program: bindings.program,
            vertex_buffer,
            texture,
            position_attribute: bindings.position_attribute as gl::types::GLuint,
            uv_attribute: bindings.uv_attribute as gl::types::GLuint,
            normal_attribute: bindings.normal_attribute as gl::types::GLuint,
            mvp_uniform: bindings.mvp_uniform,
            model_uniform: bindings.model_uniform,
            bone_uniform: bindings.bone_uniform,
            texture_uniform: bindings.texture_uniform,
            light_uniforms: bindings.light,
            components,
            view_projection: crate::math::identity(),
            light: ModelLight::FULL,
        })
    }

    /// Light of the active camera (changes with every camera switch).
    pub fn set_light(&mut self, light: ModelLight) {
        self.light = light;
    }

    /// Validates and returns the camera matrix without changing state, so a
    /// failed camera switch can keep the previous view.
    pub fn prepare_camera(
        &self,
        camera: &RdtCamera,
        projection_aspect: f32,
        screen_fit: [f32; 2],
    ) -> Result<Mat4, String> {
        camera_mvp(
            camera,
            projection_aspect,
            screen_fit,
            crate::math::identity(),
        )
    }

    pub fn set_view_projection(&mut self, view_projection: Mat4) {
        self.view_projection = view_projection;
    }

    /// Draws every MD1 component with its bone transform. The caller is
    /// responsible for the depth buffer contents (background masks).
    pub fn render(&self, placement: &Placement, bones: &[Mat4]) {
        let model = placement.model_matrix();
        let mvp = multiply(self.view_projection, model);
        let stride = mem::size_of::<ModelVertex>() as gl::types::GLsizei;
        let light = &self.light;
        unsafe {
            gl::Enable(gl::DEPTH_TEST);
            gl::DepthFunc(gl::LESS);
            gl::DepthMask(gl::TRUE);
            gl::UseProgram(self.program);
            gl::UniformMatrix4fv(self.mvp_uniform, 1, gl::FALSE, mvp.as_ptr());
            gl::UniformMatrix4fv(self.model_uniform, 1, gl::FALSE, model.as_ptr());
            let uniforms = &self.light_uniforms;
            gl::Uniform3fv(uniforms.ambient, 1, light.ambient.as_ptr());
            gl::Uniform3fv(uniforms.positions, 3, light.positions.as_ptr().cast());
            gl::Uniform3fv(uniforms.colors, 3, light.colors.as_ptr().cast());
            gl::Uniform1fv(uniforms.ranges, 3, light.ranges.as_ptr());
            gl::ActiveTexture(gl::TEXTURE0);
            gl::BindTexture(gl::TEXTURE_2D, self.texture.id());
            gl::Uniform1i(self.texture_uniform, 0);
            gl::BindBuffer(gl::ARRAY_BUFFER, self.vertex_buffer);
            gl::EnableVertexAttribArray(self.position_attribute);
            gl::VertexAttribPointer(
                self.position_attribute,
                3,
                gl::FLOAT,
                gl::FALSE,
                stride,
                std::ptr::null(),
            );
            gl::EnableVertexAttribArray(self.uv_attribute);
            gl::VertexAttribPointer(
                self.uv_attribute,
                2,
                gl::FLOAT,
                gl::FALSE,
                stride,
                (3 * mem::size_of::<f32>()) as *const _,
            );
            gl::EnableVertexAttribArray(self.normal_attribute);
            gl::VertexAttribPointer(
                self.normal_attribute,
                3,
                gl::FLOAT,
                gl::FALSE,
                stride,
                (5 * mem::size_of::<f32>()) as *const _,
            );
            let neutral = crate::math::identity();
            for (index, &(first, count)) in self.components.iter().enumerate() {
                let bone = bones.get(index).unwrap_or(&neutral);
                gl::UniformMatrix4fv(self.bone_uniform, 1, gl::FALSE, bone.as_ptr());
                gl::DrawArrays(gl::TRIANGLES, first, count);
            }
            gl::DisableVertexAttribArray(self.position_attribute);
            gl::DisableVertexAttribArray(self.uv_attribute);
            gl::DisableVertexAttribArray(self.normal_attribute);
            gl::Disable(gl::DEPTH_TEST);
        }
    }
}

impl Drop for ModelRenderer {
    fn drop(&mut self) {
        unsafe {
            gl::DeleteBuffers(1, &self.vertex_buffer);
            gl::DeleteProgram(self.program);
        }
    }
}

pub fn camera_mvp(
    camera: &RdtCamera,
    projection_aspect: f32,
    screen_fit: [f32; 2],
    model_matrix: Mat4,
) -> Result<Mat4, String> {
    if !projection_aspect.is_finite() || projection_aspect <= 0.0 {
        return Err(format!(
            "invalid 3D projection aspect ratio {projection_aspect}"
        ));
    }
    if screen_fit
        .iter()
        .any(|value| !value.is_finite() || *value <= 0.0)
    {
        return Err("invalid background fit scale for 3D overlay".to_owned());
    }
    let fov = camera.fov_degrees.to_radians();
    if !fov.is_finite() || fov <= 0.0 || fov >= std::f32::consts::PI {
        return Err(format!(
            "invalid RDT camera field of view {}°",
            camera.fov_degrees
        ));
    }

    let eye = camera.from.map(|value| value as f32);
    let target = camera.to.map(|value| value as f32);
    let view = look_at(eye, target, [0.0, -1.0, 0.0])?;
    let projection = perspective(fov, projection_aspect, CAMERA_NEAR, CAMERA_FAR);
    let fit = scale(screen_fit[0], screen_fit[1], 1.0);
    Ok(multiply(
        fit,
        multiply(projection, multiply(view, model_matrix)),
    ))
}

fn create_model_program() -> Result<ProgramBindings, String> {
    let vertex_shader = compile_shader(gl::VERTEX_SHADER, "model vertex", VERTEX_SHADER_SOURCE)?;
    let fragment_shader = match compile_shader(
        gl::FRAGMENT_SHADER,
        "model fragment",
        FRAGMENT_SHADER_SOURCE,
    ) {
        Ok(shader) => shader,
        Err(error) => {
            unsafe { gl::DeleteShader(vertex_shader) };
            return Err(error);
        }
    };
    let program = unsafe { gl::CreateProgram() };
    if program == 0 {
        unsafe {
            gl::DeleteShader(vertex_shader);
            gl::DeleteShader(fragment_shader);
        }
        return Err("glCreateProgram returned program 0 for PLD model".to_owned());
    }
    let position_name = CString::new("a_position").map_err(|error| error.to_string())?;
    let uv_name = CString::new("a_uv").map_err(|error| error.to_string())?;
    let normal_name = CString::new("a_normal").map_err(|error| error.to_string())?;
    unsafe {
        gl::AttachShader(program, vertex_shader);
        gl::AttachShader(program, fragment_shader);
        gl::BindAttribLocation(program, 0, position_name.as_ptr());
        gl::BindAttribLocation(program, 1, uv_name.as_ptr());
        gl::BindAttribLocation(program, 2, normal_name.as_ptr());
        gl::LinkProgram(program);
    }
    let mut linked = gl::FALSE as gl::types::GLint;
    unsafe { gl::GetProgramiv(program, gl::LINK_STATUS, &mut linked) };
    unsafe {
        gl::DeleteShader(vertex_shader);
        gl::DeleteShader(fragment_shader);
    }
    if linked != gl::TRUE as gl::types::GLint {
        let log = program_info_log(program);
        eprintln!("[model shader] program link failed:\n{log}");
        unsafe { gl::DeleteProgram(program) };
        return Err(format!("PLD model shader link failed: {log}"));
    }

    let uniform = |name: &str| -> Result<gl::types::GLint, String> {
        let name = CString::new(name).map_err(|error| error.to_string())?;
        Ok(unsafe { gl::GetUniformLocation(program, name.as_ptr()) })
    };
    let bindings = ProgramBindings {
        program,
        position_attribute: unsafe { gl::GetAttribLocation(program, position_name.as_ptr()) },
        uv_attribute: unsafe { gl::GetAttribLocation(program, uv_name.as_ptr()) },
        normal_attribute: unsafe { gl::GetAttribLocation(program, normal_name.as_ptr()) },
        mvp_uniform: uniform("u_mvp")?,
        model_uniform: uniform("u_model")?,
        bone_uniform: uniform("u_bone")?,
        texture_uniform: uniform("u_texture")?,
        light: LightUniforms {
            ambient: uniform("u_ambient")?,
            positions: uniform("u_light_position")?,
            colors: uniform("u_light_color")?,
            ranges: uniform("u_light_range")?,
        },
    };
    if bindings.position_attribute < 0
        || bindings.uv_attribute < 0
        || bindings.normal_attribute < 0
        || bindings.mvp_uniform < 0
        || bindings.model_uniform < 0
        || bindings.bone_uniform < 0
        || bindings.texture_uniform < 0
        || bindings.light.ambient < 0
        || bindings.light.positions < 0
        || bindings.light.colors < 0
        || bindings.light.ranges < 0
    {
        unsafe { gl::DeleteProgram(program) };
        return Err(
            "PLD model shader did not expose its required attributes and uniforms".to_owned(),
        );
    }
    Ok(bindings)
}

fn compile_shader(kind: gl::types::GLenum, label: &str, source: &str) -> Result<u32, String> {
    let shader = unsafe { gl::CreateShader(kind) };
    if shader == 0 {
        return Err(format!("glCreateShader returned 0 for {label}"));
    }
    let source = CString::new(source).map_err(|error| error.to_string())?;
    unsafe {
        gl::ShaderSource(shader, 1, &source.as_ptr(), std::ptr::null());
        gl::CompileShader(shader);
    }
    let mut compiled = gl::FALSE as gl::types::GLint;
    unsafe { gl::GetShaderiv(shader, gl::COMPILE_STATUS, &mut compiled) };
    if compiled != gl::TRUE as gl::types::GLint {
        let log = shader_info_log(shader);
        eprintln!("[model shader] {label} compilation failed:\n{log}");
        unsafe { gl::DeleteShader(shader) };
        return Err(format!(
            "PLD model {label} shader compilation failed: {log}"
        ));
    }
    Ok(shader)
}

fn shader_info_log(shader: gl::types::GLuint) -> String {
    let mut length = 0;
    unsafe { gl::GetShaderiv(shader, gl::INFO_LOG_LENGTH, &mut length) };
    if length <= 1 {
        return "(empty shader info log)".to_owned();
    }
    let mut bytes = vec![0_u8; length as usize];
    let mut written = 0;
    unsafe {
        gl::GetShaderInfoLog(shader, length, &mut written, bytes.as_mut_ptr().cast());
    }
    bytes.truncate(written.max(0) as usize);
    String::from_utf8_lossy(&bytes).into_owned()
}

fn program_info_log(program: gl::types::GLuint) -> String {
    let mut length = 0;
    unsafe { gl::GetProgramiv(program, gl::INFO_LOG_LENGTH, &mut length) };
    if length <= 1 {
        return "(empty program info log)".to_owned();
    }
    let mut bytes = vec![0_u8; length as usize];
    let mut written = 0;
    unsafe {
        gl::GetProgramInfoLog(program, length, &mut written, bytes.as_mut_ptr().cast());
    }
    bytes.truncate(written.max(0) as usize);
    String::from_utf8_lossy(&bytes).into_owned()
}

struct ProgramBindings {
    program: gl::types::GLuint,
    position_attribute: gl::types::GLint,
    uv_attribute: gl::types::GLint,
    normal_attribute: gl::types::GLint,
    mvp_uniform: gl::types::GLint,
    model_uniform: gl::types::GLint,
    bone_uniform: gl::types::GLint,
    texture_uniform: gl::types::GLint,
    light: LightUniforms,
}

#[cfg(test)]
mod light_tests {
    use super::ModelLight;
    use crate::fileio::lit::CameraLight;

    fn camera_light(ambient: [u8; 3]) -> CameraLight {
        CameraLight {
            light_type: [1, 1],
            colors: [[255, 0, 0], [0, 0, 0], [0, 0, 0]],
            ambient,
            positions: [[1000, 0, 0], [0, 0, 0], [0, 0, 0]],
            brightness: [2000, 0, 0],
        }
    }

    #[test]
    fn ambient_uses_playstation_neutral_128() {
        let light = ModelLight::from_camera(&camera_light([64, 128, 255]));
        let far = light.at([-50_000.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert_eq!(far[0], 0.5);
        assert_eq!(far[1], 1.0);
        assert!((far[2] - 255.0 / 128.0).abs() < 1e-6);
    }

    #[test]
    fn point_light_uses_lambert_and_linear_falloff() {
        let light = ModelLight::from_camera(&camera_light([0, 0, 0]));
        // Colour 255/128, facing the light at half its range: × 0.5.
        let expected = 255.0 / 128.0 * 0.5;
        assert!((light.at([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])[0] - expected).abs() < 1e-6);
        // Facing away: no contribution.
        assert_eq!(light.at([0.0, 0.0, 0.0], [-1.0, 0.0, 0.0])[0], 0.0);
        // Beyond the range: no contribution.
        assert_eq!(light.at([-1500.0, 0.0, 0.0], [1.0, 0.0, 0.0])[0], 0.0);
        // Unlit channels stay at the ambient value.
        assert_eq!(light.at([0.0, 0.0, 0.0], [1.0, 0.0, 0.0])[1], 0.0);
    }

    #[test]
    fn light_saturates_at_twice_the_texel() {
        let light = ModelLight::from_camera(&camera_light([255, 255, 255]));
        assert_eq!(light.at([900.0, 0.0, 0.0], [1.0, 0.0, 0.0])[0], 2.0);
        assert_eq!(ModelLight::FULL.at([0.0; 3], [0.0; 3]), [1.0, 1.0, 1.0]);
    }
}

#[cfg(test)]
mod tests {
    use super::camera_mvp;
    use crate::fileio::rdt::RdtCamera;
    use crate::math::{identity, look_at, multiply, perspective, rotation_y, translation};

    fn camera(from: [i32; 3], to: [i32; 3], fov_degrees: f32) -> RdtCamera {
        RdtCamera {
            flag: 0,
            distance_to_screen: 1,
            from,
            to,
            mask_offset: None,
            mask_count: None,
            fov_degrees,
        }
    }

    #[test]
    fn go_camera_target_maps_to_negative_view_z() {
        let view = look_at([0.0, 0.0, 0.0], [0.0, 0.0, 10.0], [0.0, -1.0, 0.0])
            .expect("valid camera basis");
        let target = [
            view[8] * 10.0 + view[12],
            view[9] * 10.0 + view[13],
            view[10] * 10.0 + view[14],
        ];
        assert!((target[2] + 10.0).abs() < 1e-5);
    }

    #[test]
    fn projection_and_model_transform_are_finite_for_room1000_camera() {
        let room_camera = camera([11268, -2664, -3600], [22356, -2466, 522], 59.963276);
        let model = multiply(
            translation([18800.0, 0.0, -3160.0]),
            rotation_y(180_f32.to_radians()),
        );
        let mvp = camera_mvp(&room_camera, 4.0 / 3.0, [0.9, 0.9], model)
            .expect("verified ROOM1000 camera and Go diagnostic placement");
        assert!(mvp.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn rejects_degenerate_or_invalid_camera_projection_data() {
        assert!(look_at([1.0; 3], [1.0; 3], [0.0, -1.0, 0.0]).is_err());
        let invalid = camera([0, 0, 0], [0, 0, 0], 0.0);
        assert!(camera_mvp(&invalid, 4.0 / 3.0, [0.9, 0.9], identity()).is_err());
        let valid = perspective(1.0, 4.0 / 3.0, 16.0, 45_000.0);
        assert!(valid.iter().all(|value| value.is_finite()));
    }
}
