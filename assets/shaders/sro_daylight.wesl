// A part of a building in the light of the hour (`plugins/environment/daylight.rs`).
//
// The original adds the light up in the colour values of its files (`shader/vss0.c` in
// Data.pk2, `VS_LIGHT_SKIN0_DIRECT`): the light of the sky on every side, and the light of the
// sun where it falls on one, white at most. The texture and the light picture then take their
// share of it. Here that sum becomes linear light and joins the light of our lamps after their
// exposure.
import bevy_pbr::render::forward_io::{VertexOutput, FragmentOutput};
import bevy_pbr::render::pbr_fragment::pbr_input_from_standard_material;
import bevy_pbr::render::pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing};
import bevy_render::color_operations::srgb_to_linear_rgb;
import package::shaders::baked_shade::baked_shade;

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

// Must match `Daylight::to_buffer` in `plugins/environment/daylight.rs`.
struct Daylight {
    // rgb: on every side; a: 1 with light pictures, 0 without
    sky: vec4<f32>,
    // rgb: where the sun falls straight on a side
    sun: vec4<f32>,
    // xyz: the way to the sun
    to_sun: vec4<f32>,
    // x: how much snow has settled (`TerrainSnowCover`), 0 = none, as in the original, up to 1
    snow: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var light_picture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var light_picture_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(102)
var<storage, read> daylight: Daylight;
// The ground's tile array; the snow tile is its layer `snow_layer` (`TerrainTileArrays`).
@group(constants::MATERIAL_BIND_GROUP) @binding(103)
var snow_array: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104)
var snow_tile_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(105)
var<uniform> snow_layer: u32;

// Snow lies as on the ground (`terrain_splat.wesl`): its tile repeats once per 80 units (splat
// code 16), and it thins out with the slope until none is left at 60 degrees (`SLOPE_START`).
const SNOW_REPEAT: f32 = 80.0;
const SLOPE_START: f32 = 0.5;

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    // LOD crossfade, see `sro_uv_scroll.wesl`
    @if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color,
    );

    // Snow cover (`environment::snow_cover`): what faces up turns towards the snow tile, laid on
    // from above. In the base colour, so it shows in both render modes and the light picture's
    // shadows lie on it too. The derivatives are taken here, in uniform control flow.
    let ground = vec2(-in.world_position.x, in.world_position.z) / SNOW_REPEAT;
    let dground_dx = dpdx(ground);
    let dground_dy = dpdy(ground);
    if daylight.snow.x > 0.0 {
        let up = normalize(in.world_normal).y;
        let cover = daylight.snow.x * saturate((up - SLOPE_START) / (1.0 - SLOPE_START));
        let white = textureSampleGrad(
            snow_array, snow_tile_sampler, ground, snow_layer, dground_dx, dground_dy
        );
        let base = pbr_input.material.base_color;
        pbr_input.material.base_color = vec4<f32>(mix(base.rgb, white.rgb, cover), base.a);
    }

    let baked = textureSample(light_picture, light_picture_sampler, in.uv_b).rgb;
    var shown = vec3<f32>(0.0);
    if daylight.sky.a > 0.5 {
        // The normal of the file and not the one towards the camera: the original lights both
        // sides of a flag alike.
        let facing = max(dot(normalize(in.world_normal), daylight.to_sun.xyz), 0.0);
        let light = min(daylight.sky.rgb + daylight.sun.rgb * facing, vec3<f32>(1.0));
        let color = pbr_input.material.base_color.rgb * baked;
        // The shadow of a character dims the light of the hour only, not that of our lamps.
        let shaded = baked_shade(
            baked, daylight.sky.rgb, daylight.sun.rgb,
            in.world_position, in.world_normal, in.position.xy,
        );
        shown = pbr_input.material.base_color.rgb * shaded
            * srgb_to_linear_rgb(light) * pbr_input.diffuse_occlusion;
        pbr_input.material.base_color = vec4<f32>(color, pbr_input.material.base_color.a);
        // Bevy would add the light of the sky once more.
        pbr_input.diffuse_occlusion = vec3<f32>(0.0);
    }

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color += vec4<f32>(shown, 0.0);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
