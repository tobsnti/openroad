// From here on ours: `client/src/plugins/sharp_pictures.rs` appends this to
// Bevy's two shaders for interface pictures.

/// The weights of the four texels around a place `t` past the second one.
fn catmull_rom(t: f32) -> vec4<f32> {
    return vec4(
        t * (-0.5 + t * (1.0 - 0.5 * t)),
        1.0 + t * t * (-2.5 + 1.5 * t),
        t * (0.5 + t * (2.0 - 1.5 * t)),
        t * t * (-0.5 + 0.5 * t),
    );
}

/// The picture at `uv`, sharp where it is drawn larger than it is; anywhere else
/// it is `plain`, what the sampler gives.
///
/// Arguments:
///  - `pace`   -> How far `uv` moves from one pixel of the screen to the next.
///  - `a`, `b` -> Two opposite corners of the part that is drawn. No texel outside
///                of it is read, because a neighbour in the same picture may be there.
///  - `tiles`  -> Along this axis the part repeats, so its end goes on at its start.
fn sharp_picture(
    picture: texture_2d<f32>,
    plain: vec4<f32>,
    uv: vec2<f32>,
    pace: vec2<f32>,
    a: vec2<f32>,
    b: vec2<f32>,
    tiles: vec2<bool>,
) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(picture));
    let texels_per_pixel = pace * size;
    // text is drawn 1:1 and ends here
    if max(texels_per_pixel.x, texels_per_pixel.y) > 1.01
        || min(texels_per_pixel.x, texels_per_pixel.y) > 0.99 {
        return plain;
    }

    // the hundredth takes up the rounding of uv
    let first = vec2<i32>(floor(min(a, b) * size + 0.01));
    let last = max(first, vec2<i32>(ceil(max(a, b) * size - 0.01)) - 1);
    let count = last - first + 1;

    let place = uv * size - 0.5;
    let base = floor(place);
    let weights_x = catmull_rom(place.x - base.x);
    let weights_y = catmull_rom(place.y - base.y);

    // With premultiplied alpha, or the hidden colour of clear texels makes a rim.
    var sum = vec4(0.0);
    var low = vec4(1e9);
    var high = vec4(-1e9);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let wanted = vec2<i32>(base) + vec2(x - 1, y - 1);
            let held = clamp(wanted, first, last);
            // never below zero: a tile may be one texel wide
            let around = first + (wanted - first + 2 * count) % count;
            let texel = textureLoad(picture, select(held, around, tiles), 0);
            let color = vec4(texel.rgb * texel.a, texel.a);
            sum += color * weights_x[x] * weights_y[y];
            if (x == 1 || x == 2) && (y == 1 || y == 2) {
                low = min(low, color);
                high = max(high, color);
            }
        }
    }
    // no ringing beyond the four nearest texels
    let color = clamp(sum, low, high);
    return vec4(color.rgb / max(color.a, 1e-5), color.a);
}

/// How far `uv` moves from one pixel of the screen to the next, along its axes.
fn pace_of(uv: vec2<f32>) -> vec2<f32> {
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    return sqrt(dx * dx + dy * dy);
}

/// For `ui.wesl`, which knows the place in the node (`point`, from its middle) but
/// not which part of the picture the node shows. `uv` is linear in `point`, so the
/// corners of the node give the corners of the part.
fn sharp_node_picture(
    picture: texture_2d<f32>,
    picture_sampler: sampler,
    uv: vec2<f32>,
    point: vec2<f32>,
    node_size: vec2<f32>,
    textured: bool,
) -> vec4<f32> {
    let plain = textureSample(picture, picture_sampler, uv);
    let pace = pace_of(uv);
    let dx = dpdx(point);
    let dy = dpdy(point);
    let uv_dx = dpdx(uv);
    let uv_dy = dpdy(uv);
    let moved = dx * dx + dy * dy;
    // a glyph has no place in its node: `point` is 0 all over it
    if !textured || min(moved.x, moved.y) <= 0.0 {
        return plain;
    }
    let slope = (uv_dx * dx + uv_dy * dy) / moved;
    let middle = uv - slope * point;
    let half_part = slope * node_size * 0.5;
    return sharp_picture(
        picture, plain, uv, pace, middle - half_part, middle + half_part, vec2(false));
}

/// For `ui_texture_slice.wesl`, which is given the part.
fn sharp_slice_picture(
    picture: texture_2d<f32>,
    picture_sampler: sampler,
    uv: vec2<f32>,
    part: vec4<f32>,
    repeat: vec4<f32>,
) -> vec4<f32> {
    let plain = textureSample(picture, picture_sampler, uv);
    return sharp_picture(
        picture, plain, uv, pace_of(uv), part.xy, part.zw, repeat.zw > vec2(1.0));
}
