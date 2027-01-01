// The shadow of a character on what the original lit beforehand (`RenderMode::Hybrid`).
//
// The baked picture of the ground (`terrain_splat.wesl`) and of a building (`sro_daylight.wesl`)
// already holds the shadows of everything that stands still, so a shadow map must not multiply
// into it: a character in the shade of a house would darken it twice. Instead the picture is
// capped at the share of the hour's light that the sky alone gives. What is darker already stays
// as it is. At night the sun gives next to nothing, the share nears 1, and the shadow fades.
//
// The switch is the light's own flag: without shadow maps (vanilla, a dungeon, shadows off) the
// picture comes back untouched, for the price of a uniform branch.
import bevy_pbr::render::mesh_view_bindings::{lights, view};
import bevy_pbr::render::mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT;
import bevy_pbr::render::shadows::fetch_directional_shadow;
import bevy_render::color_operations::srgb_to_linear_rgb;

// Keeps the share at 1 where an hour has no light at all; far below the darkest profile colour.
const NO_LIGHT: f32 = 1e-4;

// `sky` and `sun` are the profile's colour values (`Daylight` in `environment/daylight.rs`), added
// up as the original does: on every side, plus where the sun falls, white at most. The Sun is the
// only directional light, so it is number 0.
fn baked_shade(
    baked: vec3<f32>,
    sky: vec3<f32>,
    sun: vec3<f32>,
    world_position: vec4<f32>,
    world_normal: vec3<f32>,
    frag_coord: vec2<f32>,
) -> vec3<f32> {
    if lights.n_directional_lights == 0u
        || (lights.directional_lights[0].flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) == 0u {
        return baked;
    }
    let normal = normalize(world_normal);
    let view_z = dot(vec4<f32>(
        view.view_from_world[0].z,
        view.view_from_world[1].z,
        view.view_from_world[2].z,
        view.view_from_world[3].z,
    ), world_position);
    let lit = fetch_directional_shadow(0u, world_position, normal, view_z, frag_coord);

    let facing = max(dot(normal, lights.directional_lights[0].direction_to_light), 0.0);
    let without_sun = srgb_to_linear_rgb(min(sky, vec3<f32>(1.0)));
    let with_sun = srgb_to_linear_rgb(min(sky + sun * facing, vec3<f32>(1.0)));
    let share = (without_sun + NO_LIGHT) / (with_sun + NO_LIGHT);
    return mix(min(baked, share), baked, lit);
}
