//! Liquid Glass for egui. Copies what is already drawn behind a control and
//! draws it again, bent at the rim like a lens, with light along the edge.
//!
//! It costs one small copy and one small draw each time the window redraws,
//! and nothing while the window is still.

use eframe::egui::{self, emath::GuiRounding, Painter, Pos2, Rect, Shape};
use eframe::egui_glow::{self, glow, glow::HasContext as _, ShaderVersion};
use std::sync::Arc;

/// Room around the shape for its shadow, in points.
const MARGIN: f32 = 18.0;

#[derive(Clone, Copy)]
pub struct Look {
    /// Mixed into the glass by its alpha. Not premultiplied.
    pub tint: [f32; 4],
    /// How far the rim bends the picture, in points.
    pub bend: f32,
    /// How soft the picture gets, in points.
    pub blur: f32,
}

/// For tabs and buttons. Dark and soft enough to read white text on.
pub const REGULAR: Look = Look { tint: [0.17, 0.18, 0.19, 0.50], bend: 20.0, blur: 7.0 };
/// For boards with rows. They sit on soft colors, so they skip the blur, which
/// is the expensive part.
pub const BOARD: Look = Look { tint: [0.13, 0.13, 0.15, 0.52], bend: 16.0, blur: 0.0 };
/// For the warning, which covers text.
pub const SHEET: Look = Look { tint: [0.15, 0.15, 0.17, 0.74], bend: 26.0, blur: 11.0 };

impl Look {
    /// The same glass in another color. `amount` is how much of it shows.
    pub fn colored(self, color: egui::Color32, amount: f32) -> Self {
        let [r, g, b, _] = color.to_array().map(|c| f32::from(c) / 255.0);
        Self { tint: [r, g, b, amount.clamp(0.0, 1.0)], ..self }
    }

    /// Between this look and another one.
    pub fn toward(self, other: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t.clamp(0.0, 1.0);
        let tint = std::array::from_fn(|i| mix(self.tint[i], other.tint[i]));
        Self { tint, bend: mix(self.bend, other.bend), blur: mix(self.blur, other.blur) }
    }
}

pub struct Glass {
    /// None when this graphics driver can't do it.
    renderer: Option<Arc<Renderer>>,
}

impl Glass {
    pub fn new(gl: Option<&Arc<glow::Context>>) -> Self {
        let renderer = gl.and_then(|gl| match Renderer::new(gl) {
            Ok(r) => Some(Arc::new(r)),
            Err(e) => {
                eprintln!("Liquid Glass is off: {e}");
                None
            }
        });
        Self { renderer }
    }

    pub fn is_supported(&self) -> bool {
        self.renderer.is_some()
    }

    /// Draws glass over everything painted so far. Paint labels afterwards.
    /// `light` is where the pointer shines on it, with its strength.
    pub fn paint(&self, painter: &Painter, rect: Rect, radius: f32, look: Look, light: (Pos2, f32)) {
        let Some(renderer) = self.renderer.clone() else { return };
        // Whole pixels, or the copy would be off by a fraction.
        let outer = rect.expand(MARGIN).round_to_pixels(painter.pixels_per_point());
        // egui moves areas that reach past the window, so stay inside it.
        let outer = outer.intersect(painter.ctx().screen_rect());
        if !outer.is_positive() {
            return;
        }
        let opacity = painter.opacity();
        let callback = egui_glow::CallbackFn::new(move |info, p| {
            renderer.draw(p.gl(), &info, outer, rect, radius, look, light, opacity);
        });
        painter.add(Shape::Callback(egui::PaintCallback { rect: outer, callback: Arc::new(callback) }));
    }
}

struct Renderer {
    program: glow::Program,
    corners: glow::Buffer,
    array: Option<glow::VertexArray>,
    picture: glow::Texture,
    corner: u32,
}

const VERTEX: &str = r#"
IN vec2 corner;
OUT vec2 at;
void main() { at = corner * 0.5 + 0.5; gl_Position = vec4(corner, 0.0, 1.0); }
"#;

const FRAGMENT: &str = r#"
IN vec2 at;
uniform sampler2D picture;
uniform vec2 size;      // of the drawn area, in pixels
uniform vec2 low;       // the part of it that is inside the window
uniform vec2 high;
uniform vec2 center;
uniform vec2 halves;    // half the size of the glass
uniform float radius;
uniform float scale;    // pixels per point
uniform vec4 tint;
uniform float bend;
uniform float blur;
uniform vec3 light;
uniform float opacity;

float edge(vec2 p) {
    vec2 q = abs(p) - halves + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

vec3 look_up(vec2 p) { return TEXTURE(picture, clamp(p, low, high) / size).rgb; }

// Twenty-eight samples on a spiral, for an even blur without a second pass.
vec3 soft(vec2 p, vec2 shift) {
    if (blur < 0.01) {
        return vec3(look_up(p + shift * 0.94).r, look_up(p + shift).g, look_up(p + shift * 1.06).b);
    }
    vec3 sum = vec3(0.0);
    for (int i = 0; i < 28; i++) {
        float n = float(i);
        float a = n * 2.39996;
        vec2 o = vec2(cos(a), sin(a)) * sqrt((n + 0.5) / 28.0) * blur;
        // Glass splits colors a little where it bends most.
        sum += vec3(look_up(p + o + shift * 0.94).r, look_up(p + o + shift).g, look_up(p + o + shift * 1.06).b);
    }
    return sum / 28.0;
}

void main() {
    vec2 p = at * size;
    vec2 c = p - center;
    float d = edge(c);
    float inside = clamp(0.5 - d, 0.0, 1.0);
    // The shadow falls a little below the glass.
    float s = edge(c + vec2(0.0, 5.0 * scale));
    float shadow = 0.30 * exp(-max(s, 0.0) / (6.0 * scale)) * (1.0 - inside);
    shadow *= smoothstep(0.0, 6.0 * scale, min(min(p.x, size.x - p.x), min(p.y, size.y - p.y)));

    vec2 n = vec2(edge(c + vec2(1.0, 0.0)) - edge(c - vec2(1.0, 0.0)), edge(c + vec2(0.0, 1.0)) - edge(c - vec2(0.0, 1.0)));
    n /= max(length(n), 0.001);
    float rim = clamp(1.0 + d / (radius * 0.85), 0.0, 1.0);
    vec3 color = soft(p, -n * pow(rim, 2.2) * bend);
    float gray = dot(color, vec3(0.299, 0.587, 0.114));
    color = clamp(mix(vec3(gray), color, 1.45), 0.0, 1.0);
    color = mix(color, tint.rgb, tint.a);

    // Light from the upper left, with a weaker reflection opposite.
    float facing = dot(n, normalize(vec2(-0.6, 0.8)));
    float line = smoothstep(-1.8 * scale, -0.4 * scale, d);
    color += line * (0.10 + 0.55 * pow(max(facing, 0.0), 2.0) + 0.28 * pow(max(-facing, 0.0), 2.0));
    color += 0.05 * smoothstep(-halves.y, halves.y, c.y);
    vec2 l = (p - light.xy) / (52.0 * scale);
    color += light.z * 0.26 * exp(-dot(l, l));

    float alpha = (inside + shadow) * opacity;
    RESULT = vec4(clamp(color, 0.0, 1.0) * inside * opacity, alpha);
}
"#;

impl Renderer {
    fn new(gl: &glow::Context) -> Result<Self, String> {
        let version = ShaderVersion::get(gl);
        let modern = version.is_new_shader_interface();
        let head = format!("{}\n#ifdef GL_ES\nprecision highp float;\n#endif\n", version.version_declaration());
        let vertex = VERTEX
            .replace("IN ", if modern { "in " } else { "attribute " })
            .replace("OUT ", if modern { "out " } else { "varying " });
        let fragment = FRAGMENT
            .replace("IN ", if modern { "in " } else { "varying " })
            .replace("TEXTURE(", if modern { "texture(" } else { "texture2D(" })
            .replace("RESULT", if modern { "result" } else { "gl_FragColor" });
        let result = if modern { "out vec4 result;\n" } else { "" };
        // SAFETY: called with the window's context current, as eframe does.
        unsafe {
            let program = gl.create_program()?;
            let sources = [
                (glow::VERTEX_SHADER, format!("{head}{vertex}")),
                (glow::FRAGMENT_SHADER, format!("{head}{result}{fragment}")),
            ];
            for (kind, source) in sources {
                let shader = gl.create_shader(kind)?;
                gl.shader_source(shader, &source);
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    return Err(gl.get_shader_info_log(shader));
                }
                gl.attach_shader(program, shader);
                gl.delete_shader(shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            let corner = gl.get_attrib_location(program, "corner").ok_or("no corner input")?;
            let corners = gl.create_buffer()?;
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(corners));
            let quad: Vec<u8> =
                [-1.0f32, -1.0, 1.0, -1.0, -1.0, 1.0, 1.0, 1.0].iter().flat_map(|v| v.to_ne_bytes()).collect();
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &quad, glow::STATIC_DRAW);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            let picture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(picture));
            for (name, value) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, value as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            let array = if modern { gl.create_vertex_array().ok() } else { None };
            Ok(Self { program, corners, array, picture, corner })
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self, gl: &glow::Context, info: &egui::PaintCallbackInfo, outer: Rect, rect: Rect, radius: f32,
        look: Look, light: (Pos2, f32), opacity: f32,
    ) {
        let area = info.viewport_in_pixels();
        let (w, h) = (area.width_px, area.height_px);
        if w <= 0 || h <= 0 {
            return;
        }
        let scale = info.pixels_per_point;
        // OpenGL counts from the bottom.
        let place = |p: Pos2| ((p.x - outer.left()) * scale, h as f32 - (p.y - outer.top()) * scale);
        let center = place(rect.center());
        let shine = place(light.0);
        let screen = [info.screen_size_px[0] as i32, info.screen_size_px[1] as i32];
        let low = [(-area.left_px).max(0) as f32 + 0.5, (-area.from_bottom_px).max(0) as f32 + 0.5];
        let high = [
            (screen[0] - area.left_px).min(w) as f32 - 0.5,
            (screen[1] - area.from_bottom_px).min(h) as f32 - 0.5,
        ];
        // SAFETY: runs inside egui's painting, which restores its state after.
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.picture));
            // RGB, because the window may have no alpha to copy.
            gl.copy_tex_image_2d(glow::TEXTURE_2D, 0, glow::RGB, area.left_px, area.from_bottom_px, w, h, 0);
            gl.use_program(Some(self.program));
            let at = |name: &str| gl.get_uniform_location(self.program, name);
            gl.uniform_1_i32(at("picture").as_ref(), 0);
            gl.uniform_2_f32(at("size").as_ref(), w as f32, h as f32);
            gl.uniform_2_f32(at("low").as_ref(), low[0], low[1]);
            gl.uniform_2_f32(at("high").as_ref(), high[0], high[1]);
            gl.uniform_2_f32(at("center").as_ref(), center.0, center.1);
            gl.uniform_2_f32(at("halves").as_ref(), rect.width() / 2.0 * scale, rect.height() / 2.0 * scale);
            gl.uniform_1_f32(at("radius").as_ref(), radius.min(rect.height() / 2.0).min(rect.width() / 2.0) * scale);
            gl.uniform_1_f32(at("scale").as_ref(), scale);
            let t = look.tint;
            gl.uniform_4_f32(at("tint").as_ref(), t[0], t[1], t[2], t[3]);
            gl.uniform_1_f32(at("bend").as_ref(), look.bend * scale);
            gl.uniform_1_f32(at("blur").as_ref(), look.blur * scale);
            gl.uniform_3_f32(at("light").as_ref(), shine.0, shine.1, light.1);
            gl.uniform_1_f32(at("opacity").as_ref(), opacity);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            if self.array.is_some() {
                gl.bind_vertex_array(self.array);
            }
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.corners));
            gl.enable_vertex_attrib_array(self.corner);
            gl.vertex_attrib_pointer_f32(self.corner, 2, glow::FLOAT, false, 0, 0);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
            gl.disable_vertex_attrib_array(self.corner);
            gl.bind_buffer(glow::ARRAY_BUFFER, None);
            if self.array.is_some() {
                gl.bind_vertex_array(None);
            }
        }
    }
}
