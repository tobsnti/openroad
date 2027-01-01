# Client rendering

How the client draws the world: what happens between a file of the game and a pixel, and which file of the repository
does it. The client uses Bevy's renderer. Its own part is data loading, materials, a few render passes and the rules
for what is drawn at all.

Read first: [ADR 0009](../adrs/adr-0009-clone-not-replica.md) (the original is the reference, a deviation needs a
reason) and [ADR 0011](../adrs/adr-0011-gpu-capability-baseline.md) (what a GPU must offer).

## The way of a frame

```mermaid
flowchart TD
    load["Stream the world<br/>map/terrain, map/objects"] --> env["Light of the hour, fog, sky<br/>environment"]
    env --> sim["Animation, effects"]
    sim --> vis["Visibility<br/>distance culls, frustum, LOD"]
    vis --> shadow["Shadow maps of the Sun<br/>not in vanilla"]
    shadow --> pre["Depth prepass<br/>graphics.depth_prepass"]
    pre --> opaque["Opaque and cut-out<br/>ground, buildings, figures"]
    opaque --> trans["Transmissive<br/>high tier water"]
    trans --> blend["Transparent<br/>sky first, clouds, effects, low tier water"]
    blend --> post["Post-processing<br/>bloom, curve, edges, sharpening, picture"]
    post --> ui["UI camera<br/>windows and HUD"]
```

The first four steps run in the main world, in the schedules `Update` and `PostUpdate`. The rest runs in Bevy's render
world.

- **Cameras.** [camera.rs](../../client/src/plugins/camera.rs) spawns the 3D camera of the world and the 2D camera of
  the UI. Each picture of its own (portrait, paper doll, character creation) has a camera and a render layer
  (`CameraLayers`).
- **One sample count.** All cameras on the window must agree on MSAA and on the texture format. Otherwise Bevy gives
  one of them a texture of its own and the UI covers the world. `apply_window_camera_msaa` and `attach_bloom` keep
  them equal.
- **Render scale.** `graphics.render_scale` draws the world into an image of another size, which a sprite lays under
  the UI (`apply_render_scale`). The HUD always has the resolution of the window.
  [dynamic_resolution.rs](../../client/src/plugins/dynamic_resolution.rs) moves the scale with the frame time, but
  only while the GPU is the bottleneck.
- **World origin.** Coordinates of the game are too large for exact `f32` skinning. The scene is drawn relative to an
  origin near the player ([ADR 0006](../adrs/adr-0006-floating-world-origin.md)).

## Ground

The world is a grid of regions, 1920 units wide. A region has 6 x 6 blocks of 320 units, a block has 17 x 17 vertices.
`load_terrain_dynamically` keeps a ring of regions around the camera. `load_terrain_system` turns each one into a
single mesh and a single material ([terrain/mod.rs](../../client/src/plugins/map/terrain/mod.rs)).

```mermaid
stateDiagram-v2
    [*] --> None: camera comes near
    None --> BuildingMeshes: heights and lightmap are read
    BuildingMeshes --> LoadedMeshes: ground mesh merged
    LoadedMeshes --> Completed: all objects placed
    Completed --> LoadedMeshes: a neighbour leaves, place shared objects again
    Completed --> RegionUnloading: outside the ring
    RegionUnloading --> [*]: torn down in slices
```

- **Budgets.** Building, placing and tearing down have a limit per frame (`graphics.streaming`), so that crossing a
  region line does not stop the picture. Uploads to the GPU have one too (`UPLOAD_BYTES_PER_FRAME` in
  [main.rs](../../client/src/main.rs)). A mesh that arrives late is picked up by
  [late_meshes.rs](../../client/src/plugins/late_meshes.rs).
- **Coming back.** Regions unload one ring further out than they load. Their files stay decoded for a while
  ([asset_residency.rs](../../client/src/plugins/asset_residency.rs)).
- **Objects** (houses, trees, lamps) come from the region's object list through
  [map/objects.rs](../../client/src/plugins/map/objects.rs). Equal models share meshes and materials, which lets Bevy
  draw them together.

The colour of the ground is made in [terrain_splat.wesl](../../assets/shaders/terrain_splat.wesl), layer by layer:

```mermaid
flowchart LR
    map["Tile map of the region<br/>102 x 102: tile id, scale"] --> mix["Mix of the 4 tiles<br/>at the corners"]
    arrays["4 texture arrays<br/>all ground tiles"] --> mix
    mix --> snow["Snow cover"]
    snow --> lm["Times the baked lightmap"]
    lm --> sh["Shadow of characters<br/>hybrid only"]
    sh --> fog["Fog"]
```

- The tiles lie in `texture_2d_array`s, because old GPUs cannot index single textures per pixel.
  [tile_layers.rs](../../client/src/assets/tile_layers.rs) brings them to one size.
- On steep ground `graphics.terrain.slope_sampling` also samples from the side.
- `graphics.terrain.pipeline` picks one of two draw paths: Bevy's `Material` (default) or
  [terrain/render](../../client/src/plugins/map/terrain/render/mod.rs), which binds the shared data once. Both use the
  same shader.

## Light

`environment.ifo` holds profiles. A profile is a set of curves over the day: light of the sky, light of the sun, fog,
sky, clouds and water. Each block of the ground names a profile.

```mermaid
flowchart LR
    tod["TimeOfDay"] --> sample["Sample the profile<br/>of the camera's block"]
    weather["Weather"] --> sample
    sample --> smooth["Smooth towards it"]
    smooth --> day["Daylight<br/>ground, buildings"]
    smooth --> amb["Ambient light<br/>figures, objects"]
    smooth --> sun["Sun entity"]
    smooth --> fog["DistanceFog and clear colour"]
    smooth --> sky["Sky, clouds, water"]
```

`apply_environment` in [environment/mod.rs](../../client/src/plugins/environment/mod.rs) does this every frame. In a
dungeon, [dungeon/atmosphere.rs](../../client/src/plugins/dungeon/atmosphere.rs) takes over: fog and ambient come from
the room, and a room shows its own light picture.

**Baked light.** The files of the game bring the shadows of everything that stands still. The ground has one lightmap
per region. Nearly every part of a building has a light picture
([environment/daylight.rs](../../client/src/plugins/environment/daylight.rs)).

`graphics.render_mode` decides how much of it is used. `apply_render_mode` switches it, live with the developer key N.

| | `vanilla` (default) | `hybrid` | `pbr` |
|---|---|---|---|
| Ground | tile x lightmap | the same, darker under characters | lit by the Sun and ambient, no lightmap |
| Buildings | texture x light picture x light of the hour | the same, darker under characters | lit by the Sun and ambient |
| Figures, plain objects | ambient light | ambient light | Sun and ambient |
| Sun entity | hidden | illuminance 0, stands where the baked shadows say | lit, follows the hour |
| Shadow maps | none | the ten characters nearest to the player | every caster |
| Extra cost | none | shadow maps of a few figures, a light in every lit pixel | shadow maps of the scene, a full light in every lit pixel |
| Choose it for | the look of the original | that look with real figure shadows | dynamic light, not the original's look |

No preset and no style sets the mode. Costs that are measured stand in [perf-remote.md](../perf-remote.md).

## Shadows

- **Circles.** While no light casts shadow maps, the ten visible characters nearest to the player get a round shadow,
  as in the original ([shadow_circle.rs](../../client/src/plugins/shadow_circle.rs)). It is a grid laid on the
  walkable ground.
- **Shadow maps.** In `hybrid` and `pbr` they replace the circles if `graphics.shadows.enabled` is on. The cascades
  are measured from the character, not from the camera, and follow the zoom
  ([sun_shadow.rs](../../client/src/plugins/map/sun_shadow.rs)).
- **Hybrid.** The list of casters is cut down to the same ten characters (`cast_chosen`).
  [baked_shade.wesl](../../assets/shaders/baked_shade.wesl) caps the baked light at the share of the sky. A spot that
  is already dark does not get darker. In a dungeon the circles stay.

## Figures

A model is a `.bsr` file that names meshes, materials, a skeleton and animations ([formats](../formats/)).
`SpawnResource` in [commands/mod.rs](../../client/src/commands/mod.rs) builds the entities from it.

- **Skin meshes.** Meshes, bind poses and animation clips are shared by all figures of the same kind (caches in
  `map/objects.rs`).
- **Equipment** is a model of its own. It waits as `PendingItemAttachment` until the body stands, then hangs on its
  skeleton and hides the body parts it replaces
  ([dynamic_resource_loader.rs](../../client/src/plugins/dynamic_resource_loader.rs)).
- **Material by kind.** `PreparedMeshGroups` picks Bevy's `StandardMaterial` or an extension of it: daylight for parts
  with a light picture, rim for figures and what the pointer marks, sheen for metal, UV scroll for waterfalls. The
  [table of shaders](#all-shaders) names them.
- **Coming and going.** Bodies fade by leaving out pixels. The share travels in the mesh tag, so the materials stay
  shared ([player/fade.rs](../../client/src/plugins/player/fade.rs)). With a depth prepass they come and go at once.

## Effects

Effects are trees of emitters, read from the game's `.efp` files. The CPU runs them: emission, programs and curves in
[effects](../../client/src/plugins/effects/mod.rs).

- Each particle is an entity, but not a draw call. [instanced.rs](../../client/src/plugins/effects/instanced.rs) packs
  the visible ones into one buffer and draws equal mesh and material together, in the original's order.
- Bands (blood, arrow tails) are meshes of their own ([trail.rs](../../client/src/plugins/effects/trail.rs)).
- The blend factors of the file are used as they are. Additive light saturates as in an 8-bit picture, so that stacked
  glows do not burn out.
- `graphics.effect_quality` limits the particles, `graphics.effect_soft_fade` softens the edge at the ground and needs
  the depth prepass.

## Water, sky and weather

| Part | How | Where |
|---|---|---|
| Water, high | refraction, ripples, reflection march, soft shore | [water_hq_material.rs](../../client/src/plugins/map/water_hq_material.rs) |
| Water, low | a scrolling texture with alpha blending | [water_material.rs](../../client/src/plugins/map/water_material.rs) |
| Below the water | the fog takes the colour of the water | [underwater.rs](../../client/src/plugins/environment/underwater.rs) |
| Sky | a cube around the camera, drawn first of the transparent things, gradient from horizon to zenith, stars | [skybox.rs](../../client/src/plugins/skybox.rs) |
| Clouds | one disc above the camera, scrolling | `skybox.rs` |
| Sun, moon, lens flare | additive quads | [celestial.rs](../../client/src/plugins/environment/celestial.rs), [lens_flare.rs](../../client/src/plugins/environment/lens_flare.rs) |
| Fog | Bevy's `DistanceFog`, linear, colour and planes of the profile | `environment/mod.rs` |
| Rain, snowfall | one mesh per texture, written anew each frame | [precipitation.rs](../../client/src/plugins/environment/precipitation.rs) |
| Snow cover | flat ground and roofs blend towards the snow tile | [snow_cover.rs](../../client/src/plugins/environment/snow_cover.rs) |
| Grass | tufts of a block merged into one mesh per material; off by default | [foliage](../../client/src/plugins/map/foliage/mod.rs) |

The sky ends in the fog colour at the horizon, so that fogged ground meets it without a line.

## What far away means

`graphics.view` is turned into one resource, `ViewRange`
([view_range.rs](../../client/src/plugins/map/view_range.rs)). Everything reads it.

| What | Far away | Setting |
|---|---|---|
| Region, map object | hidden behind the full fog | `view.fog_cull_distance` |
| Part of an object | dithers out by its size | `objects.factor`, `objects.min_distance` |
| Trees and flowers | own limit; can be thinned | `objects.nature_view_distance`, `nature_density` |
| Ground mesh | half, then quarter grid, with skirts at the edge | `view.terrain_lod` |
| Characters | hidden, back at 90 % of the distance | `view.character_distance` |
| Animation | bones posed every 2nd or 4th frame, clock keeps running | [animation_lod.rs](../../client/src/plugins/animation_lod.rs) |
| Animation behind the fog | stops | [animation_culling.rs](../../client/src/plugins/animation_culling.rs) |
| Effects behind the fog | simulation stops | `cull_effect_simulation` |

## Pipelines behind the loading picture

Bevy builds a render pipeline when a camera first sees a mesh that needs it. That costs a hitch. The loading picture
therefore stays until the ground, the player's body and the models around him stand
(`dismiss_loading_overlay_when_ready` in [game_scene.rs](../../client/src/scenes/game_scene.rs)). In the frame in
which it goes, the camera's frustum holds everything for one visibility check
([look_round.rs](../../client/src/scenes/look_round.rs)). So the pipelines for what stands behind the player are
requested too. What appears later still brings its own.

## After the scene is drawn

The order is: bloom, tonemapping, edge smoothing, sharpening, picture controls.

- `graphics.bloom` also makes the target HDR. Without it the tonemapping curve runs inside each material.
- `graphics.edge_smoothing` is off, FXAA or SMAA, never two at once.
- `graphics.picture` (brightness, contrast, saturation) is one pass over the finished world
  ([camera/picture.rs](../../client/src/plugins/camera/picture.rs)). Neutral values cost nothing. The UI is drawn
  later and keeps its colours.

## Defaults

A **preset** says what a machine can carry, a **style** says how the client looks. The keys and their order are in
[ADR 0012](../adrs/adr-0012-graphics-presets-and-view-range.md) and
[config/style.rs](../../client/src/plugins/config/style.rs). `auto` picks the preset from the GPU. What applies live:
[settings-live-apply.md](../settings-live-apply.md). The rows of the options window: [options.md](../options.md).

## All shaders

They are written in WESL and lie in [assets/shaders](../../assets/shaders).

| File | What it draws | Bound in |
|---|---|---|
| `terrain_splat.wesl` | the ground | [block_splat_material.rs](../../client/src/assets/m/block_splat_material.rs), `terrain/render` |
| `baked_shade.wesl` | shadow of a character on baked light, imported by two others | `terrain_splat.wesl`, `sro_daylight.wesl` |
| `sro_daylight.wesl` | a building in the light of the hour | [bmt/daylight.rs](../../client/src/assets/bmt/daylight.rs) |
| `sro_rim.wesl` | bright edge of figures and of what is selected | [bmt/rim.rs](../../client/src/assets/bmt/rim.rs) |
| `sro_sheen.wesl` | metal and the glow of enhanced items | [bmt/sheen.rs](../../client/src/assets/bmt/sheen.rs) |
| `sro_uv_scroll.wesl` | textures that flow | [bmt/uv_scroll.rs](../../client/src/assets/bmt/uv_scroll.rs) |
| `sro_effect.wesl` | bands of effects | [effects/material.rs](../../client/src/plugins/effects/material.rs) |
| `sro_effect_instanced.wesl` | particles of effects | `effects/instanced.rs` |
| `water_hq.wesl` | water, high tier | `map/water_hq_material.rs` |
| `water.wesl` | water, low tier | `map/water_material.rs` |
| `sky_gradient.wesl` | sky and stars | `skybox.rs` |
| `cloud_layer.wesl` | clouds | `skybox.rs` |
| `picture_controls.wesl` | brightness, contrast, saturation | `camera/picture.rs` |
| `loading_backdrop.wesl` | blurred edge around the loading picture | [loading_screen.rs](../../client/src/scenes/loading_screen.rs) |
| `char_preview.wesl` | the character in the creation, over the world | [char_preview.rs](../../client/src/scenes/intro_v2/char_preview.rs) |
| `alchemy_glow.wesl` | glow in the alchemy window | [alchemy/glow.rs](../../client/src/plugins/hud/alchemy/glow.rs) |
