// The player's brightness, contrast and saturation over the finished picture of the world
// (`plugins/camera/picture.rs`, which says why this is a pass of its own).
//
// The sums are those of the CSS filters of the same names (W3C Filter Effects, `brightness()`,
// `contrast()`, `saturate()`): on the shown sRGB values, each clamped before the next. On linear
// light a contrast around 0.5 would push nearly everything but the brightest spots into black.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import bevy_render::color_operations::{linear_rgb_to_srgb, srgb_to_linear_rgb};

// Must match `PictureControls` in `plugins/camera/picture.rs`.
struct PictureControls {
    brightness: f32,
    contrast: f32,
    saturation: f32,
    pad: f32,
}

@group(0) @binding(0) var screen: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;
@group(0) @binding(2) var<uniform> controls: PictureControls;

// How bright each colour looks: the luma weights of ITU-R BT.709, whose primaries sRGB shares.
const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let color = textureSample(screen, screen_sampler, in.uv);
    var shown = linear_rgb_to_srgb(saturate(color.rgb));
    shown = saturate(shown * controls.brightness);
    shown = saturate((shown - 0.5) * controls.contrast + 0.5);
    shown = saturate(mix(vec3<f32>(dot(shown, LUMA)), shown, controls.saturation));
    return vec4<f32>(srgb_to_linear_rgb(shown), color.a);
}
