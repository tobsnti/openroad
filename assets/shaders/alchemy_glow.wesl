// One picture of a sheet, on what is behind it or added to it. What it is for is said in
// `client/src/plugins/hud/alchemy/glow.rs`.

import bevy_ui_render::ui_vertex_output::UiVertexOutput;

struct Glow {
    // the corners of the picture on the sheet in pixels, min and max
    picture: vec4<f32>,
    // 1 covers what is behind the picture as far as this is opaque, 0 is added to it
    cover: f32,
}

@group(1) @binding(0) var<uniform> glow: Glow;
@group(1) @binding(1) var sheet: texture_2d<f32>;
@group(1) @binding(2) var sheet_sampler: sampler;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let low = glow.picture.xy;
    let high = glow.picture.zw;
    // half a pixel off its edge, or the picture beside it shows
    let pixel = clamp(mix(low, high, in.uv), low + 0.5, high - 0.5);
    let color = textureSample(sheet, sheet_sampler, pixel / vec2<f32>(textureDimensions(sheet)));
    // premultiplied, as the pipeline blends it
    return vec4(color.rgb * color.a, color.a * glow.cover);
}
