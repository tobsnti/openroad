// The picture of the character in the creation, laid over the world as it is. What it is for is
// said in `client/src/scenes/intro_v2/char_preview.rs`.

import bevy_ui_render::ui_vertex_output::UiVertexOutput;

@group(1) @binding(0) var picture: texture_2d<f32>;
@group(1) @binding(1) var picture_sampler: sampler;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    // premultiplied, as the pipeline blends it
    return textureSample(picture, picture_sampler, in.uv);
}
