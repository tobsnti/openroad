//! Floating name labels over players, NPCs and monsters.
//!
//! Idea: each frame we project every named entity's head point into the
//! viewport with the game (3D follow) camera and drive a fixed pool of
//! absolute-positioned text nodes — the same "iterate world entities → move
//! pooled UI nodes, toggle Visibility" structure the minimap uses for its dots
//! ([`super::minimap::update_minimap_dots`]). Entity transforms are already in
//! render space (what the camera projects), so unlike the minimap there is no
//! world-origin conversion here. The label source is the uniform [`DisplayName`]
//! component, set at spawn for players (packet name) and NPCs/monsters
//! (localized characterdata name).
//!
//! In a crowd larger than the pool the own name, the target's and those next to the
//! own character are shown, the first two over the others. Who is shown keeps his
//! node, whoever comes and goes. With `scenes.soft_transitions` a name fades in and
//! out, and who went keeps his node until his name has faded.
//!
//! A player's guild stands over the name. For the others it is the
//! [`GuildTag`] on them, for the own character the [`GuildRoster`]. Over both
//! stands the title of an open stall ([`StallOwner`]), which stays when the names
//! are switched off [F OpenVSRO, e404152d5]. A beginner has a sprout left of its name
//! ([`NameFlags`]), and who wears the suit of a job has the mark of it right of the name
//! ([`WornSuit`]) and no guild over it. The own plate says the alias of the job then, in
//! place of the name [F OpenVSRO, e404152d5]. Without a suit, a character with a level of the
//! berserk has its title before the name ([`BerserkLevel`]).

use bevy::ecs::entity::{EntityHashMap, EntityHashSet};
use bevy::ecs::system::SystemParam;
use bevy::light::NotShadowCaster;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::picking::mesh_picking::ray_cast::{MeshRayCast, MeshRayCastSettings};
use bevy::prelude::*;
use bevy::ui::{UiTransform, Val2};

use crate::assets::crb::CREST_SIDE;
use crate::assets::FontAssets;
use crate::core::keys::{KeyAction, KeyActionsHeld, KeyAppExt};
use crate::plugins::camera::PlayerCamera;
use crate::plugins::config::nameplates::NameplateColors;
use crate::plugins::cos::{CosEntity, CosOwner, RiderOf};
use crate::plugins::cursor::interactions::entity_select::{HoveredEntity, SelectedEntity};
use crate::plugins::foes::{Foes, Standing, WornSuit};
use crate::plugins::hud::game_window::abs_node;
use crate::plugins::hud::head::{Head, Rides};
use crate::plugins::hud::layer;
use crate::plugins::hud::world_anchor::{move_ui_node, spawn_world_anchor_root, WorldAnchorRoot};
use crate::plugins::murder::Marked;
use crate::plugins::net::berserk::BerserkLevel;
use crate::plugins::net::character_info::CharacterInfo;
use crate::plugins::net::entities::{
    CharacterRef, DisplayName, DropRarity, NetworkEntities, RemoteEntity, SealDrop, UniqueMonster,
};
use crate::plugins::net::guild::crest::{CrestPictures, Crests};
use crate::plugins::net::guild::GuildRoster;
use crate::plugins::net::name_flags::NameFlags;
use crate::plugins::net::stall::StallOwner;
use crate::plugins::player::Player;
use crate::plugins::settings::keymap::KEY_VIEW_DROP_ITEM;
use crate::plugins::settings::options::GameOptions;
use crate::plugins::textdata::Tables;
use crate::plugins::unseen::Unseen;
use packets::agent::job::Job;
use packets::agent::murder::Mark;
use packets::agent::spawn_reader::GuildTag;
use sro_ui::fade::FadeTo;

/// Pooled nameplate nodes: this many labels are on screen at once, see
/// [`Label::rank`] for who has one in a larger crowd.
const POOL_SIZE: usize = 96;
/// Who has a slot counts as this much nearer than he is. Two who run side by
/// side would otherwise take it from each other every frame.
const KEEPS_SLOT: f32 = 0.9;
/// How far over the top of a character its name hangs, in world units [F OpenVSRO,
/// e404152d5].
pub(super) const NAME_GAP: f32 = 2.0;
/// Label anchor above a ground item (a small pile, not a standing body).
const ITEM_OFFSET: f32 = 8.0;
/// Names farther than this from the own character are not drawn; only the one
/// under the cursor is, and party members are not excepted [F OpenVSRO, e404152d5:
/// CICharactor::DrawNameLabels, CIItem::Render]. Ours: the target is excepted too,
/// so that it can be found on screen.
const MAX_DISTANCE: f32 = 300.0;
/// How long an entity's line-of-sight verdict is reused before it is cast
/// again. Each verdict costs a `MeshRayCast` against the whole streamed static
/// world (an AABB broadphase plus per-triangle tests), and re-casting every
/// label every frame made the cost scale with crowd size — exactly when the
/// client can least afford it. A label reacting to cover ~0.15 s late is not
/// perceptible; a stutter in a crowded town is.
const OCCLUSION_REFRESH_SECS: f32 = 0.15;
/// Most line-of-sight checks in one frame. A full pool at 60 frames a second
/// is checked every 0.2 s with it, and a larger crowd costs no more.
const CHECKS_PER_FRAME: usize = 8;
/// How long a name takes to come or go with `scenes.soft_transitions`: as long
/// as a line-of-sight verdict holds, so a name that the edge of a pillar hides
/// for one verdict dims instead of blinking. A stated deviation (ADR 0009): the
/// original draws a name whole or not at all
/// [F OpenVSRO, e404152d5: CICharactor::DrawNameLabels].
const NAME_FADE_SECS: f32 = OCCLUSION_REFRESH_SECS;
/// The same with the switch off: shorter than any frame, so that a name which
/// was fading comes and goes at once, and `FadeTo` still gives its colours back.
const NO_FADE_SECS: f32 = 1e-6;

/// Per-entity line-of-sight verdicts and when each is next due for a re-cast.
#[derive(Default)]
pub struct OcclusionCache {
    /// entity -> (occluded, earliest time to cast again)
    verdicts: std::collections::HashMap<Entity, (bool, f32)>,
}

/// The line-of-sight machinery, bundled because `update_nameplates` sits at
/// Bevy's 16-system-parameter ceiling and these three always travel together.
#[derive(SystemParam)]
pub struct Occlusion<'w, 's> {
    raycast: MeshRayCast<'w, 's>,
    occluders: Occluders<'w, 's>,
    cache: Local<'s, OcclusionCache>,
}

/// What hides a label behind it.
#[derive(SystemParam)]
pub struct Occluders<'w, 's> {
    /// Characters (skinned meshes) and non-solid art (decals, effects, skybox —
    /// all `NotShadowCaster`) never do.
    non_occluders: Query<'w, 's, (), Or<(With<NotShadowCaster>, With<SkinnedMesh>)>>,
    parents: Query<'w, 's, &'static ChildOf>,
    named: Query<'w, 's, (), With<DisplayName>>,
}

impl Occluders<'_, '_> {
    /// What stands with a character, as the sign of a stall, hides no more than he does.
    fn contains(&self, part: Entity) -> bool {
        let mut above = self.parents.iter_ancestors(part);
        !self.non_occluders.contains(part) && !above.any(|entity| self.named.contains(entity))
    }
}

impl OcclusionCache {
    /// Whose line of sight is checked at `now`: of those who may get a slot,
    /// who has waited longest. `labels` stand in the order of their rank.
    fn due(&self, labels: &[Label], now: f32) -> Vec<(Entity, Vec3)> {
        let mut slots = POOL_SIZE;
        let mut due = Vec::new();
        for label in labels {
            let verdict = self.verdicts.get(&label.entity).copied();
            let (occluded, since) = verdict.unwrap_or((false, f32::MIN));
            if since <= now {
                due.push((since, label.entity, label.head));
            }
            slots -= usize::from(!occluded);
            if slots == 0 {
                break;
            }
        }
        due.sort_by(|(a, ..), (b, ..)| a.total_cmp(b));
        due.truncate(CHECKS_PER_FRAME);
        due.into_iter()
            .map(|(_, entity, head)| (entity, head))
            .collect()
    }
}
const FONT_SIZE: f32 = 13.0;
/// How far a line over the name stands over the one below it, which is what the
/// original has for the guild [F OpenVSRO, e404152d5].
const LINE_RISE: f32 = 20.0;
/// The sprout of a beginner, 16x16, and how far left of the name it begins
/// [F OpenVSRO, e404152d5].
const SPROUT_DDJ: &str = "media://icon/etc/icon_rudiment.ddj";
const SPROUT_LEFT: f32 = -20.0;
/// How far left of the guild its crest is, and that of its union [F OpenVSRO, e404152d5].
const CREST_LEFT: [f32; 2] = [-20.0, -36.0];
/// The mark of a job is 16x16 as well, and begins 4 px right of the name
/// [F OpenVSRO, e404152d5].
const JOB_MARK_GAP: f32 = 4.0;
/// The colour of a title, and how far after its last blank the name begins
/// [F OpenVSRO, e404152d5].
const TITLE_COLOR: Color = Color::srgb_u8(255, 230, 91);
const TITLE_GAP: f32 = 2.0;

/// The picture of the mark of a job [V PK2, interface\ifcommon\com_job_merchant.ddj].
fn job_mark_ddj(job: Job) -> &'static str {
    match job {
        Job::Trader => "media://interface/ifcommon/com_job_merchant.ddj",
        Job::Thief => "media://interface/ifcommon/com_job_thief.ddj",
        Job::Hunter => "media://interface/ifcommon/com_job_hunter.ddj",
    }
}

/// `SROptionSet` display toggles that gate the plates (docs/formats/sroptionset.md,
/// `UIIT_STT_*_SIGN`): own name, other players, monsters, NPCs — and the guild
/// line. An id we have never received defaults to **enabled** (§9-U3: the
/// NAMEVIEW tab has 6 rows but only 5 known ids).
const OPT_OWN_NAME: u16 = 2010;
const OPT_OTHER_NAME: u16 = 2011;
const OPT_MONSTER_NAME: u16 = 2012;
const OPT_NPC_NAME: u16 = 2013;
const OPT_GUILD_NAME: u16 = 2014;

/// One slot of the nameplate pool: the text with the name.
#[derive(Component)]
pub struct Nameplate {
    /// Whose name it is. He keeps the slot while his name is shown: one that
    /// changes hands has to lay out its texts again.
    of: Option<Entity>,
    /// What moves with the head.
    anchor: Entity,
    /// The texts over the name, the lowest first.
    above: [Entity; 2],
    /// Left of the guild, its crest and that of its union.
    crests: [Entity; 2],
    title: Entity,
    sprout: Entity,
    job_mark: Entity,
}

/// A text of a plate over the name. It is a text of its own because it has its
/// own colour and stays when the name is switched off.
#[derive(Component)]
pub struct NameplateAbove;

/// A crest on a plate, hidden without a picture.
#[derive(Component)]
pub struct NameplateCrest;

/// The title of a character on a plate, which has no room without one.
#[derive(Component)]
pub struct NameplateTitle;

/// The sprout of a beginner on a plate, hidden for everybody else.
#[derive(Component)]
pub struct NameplateSprout;

/// The mark of the job of a suit on a plate, hidden for everybody else. It keeps the job whose
/// picture it has, none before the first, so that the picture is asked for when the job of the
/// plate changes and not in every frame.
#[derive(Component, Default)]
pub struct NameplateJobMark(Option<Job>);

/// What a slot shows this frame.
struct Label {
    entity: Entity,
    /// How far it is from the own character, and 0 for the own name, the
    /// target's and the one under the cursor. The lowest ranks have the slots.
    rank: f32,
    /// The point in the world it hangs at.
    head: Vec3,
    /// In pixels of the viewport.
    at: Vec2,
    name: String,
    color: Color,
    underlined: bool,
    /// The lines over the name, the lowest first: [`guild_line`], [`stall_line`] or that of a
    /// pet, [`owner_line`].
    above: Vec<(String, Color)>,
    crests: Crests,
    title: String,
    beginner: bool,
    job: Option<Job>,
}

/// Whether a display toggle is on. Ids we have never been told about default to
/// enabled, so a stock client shows everything (docs/re/ui/hud-nameplates.md §9-U3).
fn toggle_on(options: &GameOptions, id: u16) -> bool {
    options.gameplay.toggles.get(&id).copied().unwrap_or(true)
}

/// The toggle gating an entity kind's plate.
fn plate_toggle(kind: RemoteEntity, is_pet: bool) -> Option<u16> {
    match kind {
        RemoteEntity::Player => Some(OPT_OTHER_NAME),
        RemoteEntity::Npc if !is_pet => Some(OPT_NPC_NAME),
        // [F OpenVSRO, e404152d5]
        RemoteEntity::Monster | RemoteEntity::Npc => Some(OPT_MONSTER_NAME),
        // ground items are governed by the KeyViewDropItem binding (id 3012),
        // not by a _SIGN toggle
        RemoteEntity::Item => None,
    }
}

/// Resources [`update_nameplates`] reads, bundled into one `SystemParam`: as
/// loose arguments they would exceed Bevy's 16.
#[derive(SystemParam)]
pub struct NameplateInput<'w, 's> {
    held: Res<'w, KeyActionsHeld>,
    config: Res<'w, crate::plugins::config::ClientConfig>,
    time: Res<'w, Time>,
    roster: Res<'w, GuildRoster>,
    tables: Res<'w, Tables>,
    foes: Foes<'w, 's>,
    entities: Res<'w, NetworkEntities>,
}

/// The texts of a plate besides the name. The filters keep them apart from the
/// names and from each other.
#[derive(SystemParam)]
pub struct NameplateLines<'w, 's> {
    above: Query<
        'w,
        's,
        (&'static mut Text, &'static mut TextColor),
        (With<NameplateAbove>, Without<Nameplate>),
    >,
    titles: Query<
        'w,
        's,
        (&'static mut Text, &'static mut Node),
        (
            With<NameplateTitle>,
            Without<Nameplate>,
            Without<NameplateAbove>,
        ),
    >,
    sprouts: Query<
        'w,
        's,
        &'static mut Visibility,
        (
            With<NameplateSprout>,
            Without<Nameplate>,
            Without<NameplateJobMark>,
        ),
    >,
    job_marks: Query<
        'w,
        's,
        (
            &'static mut NameplateJobMark,
            &'static mut ImageNode,
            &'static mut Visibility,
        ),
        (Without<Nameplate>, Without<NameplateSprout>),
    >,
    crests: Query<
        'w,
        's,
        (&'static mut ImageNode, &'static mut Visibility),
        (
            With<NameplateCrest>,
            Without<Nameplate>,
            Without<NameplateSprout>,
            Without<NameplateJobMark>,
        ),
    >,
    pictures: Res<'w, CrestPictures>,
    assets: Res<'w, AssetServer>,
}

impl NameplateLines<'_, '_> {
    fn show_above(&mut self, texts: [Entity; 2], lines: Vec<(String, Color)>) {
        let mut lines = lines.into_iter();
        for text in texts {
            let (line, color) = lines.next().unwrap_or_default();
            let Ok((mut text, mut text_color)) = self.above.get_mut(text) else {
                continue;
            };
            if text.0 != line {
                text.0 = line;
            }
            text_color.set_if_neq(TextColor(color));
        }
    }

    fn show_crests(&mut self, places: [Entity; 2], crests: Crests) {
        for (place, picture) in places.into_iter().zip(self.pictures.of(crests)) {
            let Ok((mut image, mut visibility)) = self.crests.get_mut(place) else {
                continue;
            };
            let Some(picture) = picture else {
                visibility.set_if_neq(Visibility::Hidden);
                continue;
            };
            if image.image != *picture {
                image.image = picture.clone();
            }
            visibility.set_if_neq(Visibility::Inherited);
        }
    }

    fn show_title(&mut self, text: Entity, title: String) {
        let Ok((mut text, mut node)) = self.titles.get_mut(text) else {
            return;
        };
        let display = if title.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
        if text.0 != title {
            text.0 = title;
        }
    }

    fn show_sprout(&mut self, sprout: Entity, beginner: bool) {
        if let Ok(mut visibility) = self.sprouts.get_mut(sprout) {
            visibility.set_if_neq(if beginner {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        }
    }

    fn show_job_mark(&mut self, mark: Entity, job: Option<Job>) {
        let Ok((mut has, mut image, mut visibility)) = self.job_marks.get_mut(mark) else {
            return;
        };
        let Some(job) = job else {
            visibility.set_if_neq(Visibility::Hidden);
            return;
        };
        if has.0 != Some(job) {
            has.0 = Some(job);
            image.image = self.assets.load(job_mark_ddj(job));
        }
        visibility.set_if_neq(Visibility::Inherited);
    }
}

/// The **held** `KeyViewDropItem` binding (id 3012) labels every dropped item
/// in range at once — the original's bulk read, so a player can take in a whole
/// drop pile in one look (`docs/re/ui/hud-nameplates.md` §1 — the tooltip is
/// "Dropped items' names can be checked by clicking corresponding button").
///
/// This is the *additional* mode, not the only one: a drop under the cursor is
/// always labelled (`update_nameplates` ORs the two).
const VIEW_DROP_ITEM: KeyAction = KeyAction {
    option: KEY_VIEW_DROP_ITEM,
};

/// The guild over a head, `[Guild]` or `[Guild * Nickname]`, and its colour, which says
/// whether it is that of the player, one of its union or an enemy
/// [F OpenVSRO, e404152d5].
fn guild_line(tag: &GuildTag, roster: &GuildRoster, colors: &NameplateColors) -> (String, Color) {
    let line = match tag.granted_nick.as_str() {
        "" => format!("[{}]", tag.name),
        nickname => format!("[{} * {nickname}]", tag.name),
    };
    let mut allies = roster.union.iter().flat_map(|union| &union.guilds);
    let color = if is_own_guild(tag, roster) {
        colors.own_guild
    } else if allies.any(|guild| guild.name == tag.name) {
        colors.allied_guild
    } else if roster.is_enemy(&tag.name) {
        colors.enemy_guild
    } else {
        colors.guild
    };
    (line, color)
}

fn is_own_guild(tag: &GuildTag, roster: &GuildRoster) -> bool {
    let own = roster.data.as_ref();
    own.is_some_and(|guild| guild.name == tag.name)
}

/// The title over who keeps a stall, `[Title]`, and its colour [F OpenVSRO,
/// e404152d5].
fn stall_line(stall: &StallOwner, colors: &NameplateColors) -> Option<(String, Color)> {
    let title = &stall.title;
    (!title.trim().is_empty()).then(|| (format!("[{title}]"), colors.stall))
}

/// The owner of a pet over its name, with a star in the suit of a job [F OpenVSRO, e404152d5].
fn owner_line(owner: &CosOwner, suit: Option<&WornSuit>) -> String {
    let star = if suit.is_some() { "*" } else { "" };
    format!("{star}{}", owner.0)
}

/// The label colour per entity kind, from the configurable [`NameplateColors`].
///
/// Ground drops follow the same precedence the inventory tooltip uses for an
/// item's name (`inventory/tooltip.rs`): gold for Seal-grade, else blue when
/// the drop carries magic ("blue") options, else plain. The two inputs come
/// from different places because a drop record has no item body —
/// [`SealDrop`] is itemdata-derived (the `_RARE` code-name suffix, which also
/// drives the sparkle pillar), [`DropRarity`] is the spawn packet's rarity
/// byte.
fn label_color(
    colors: &NameplateColors,
    kind: RemoteEntity,
    unique: bool,
    standing: Standing,
    drop: Option<&DropRarity>,
    seal: bool,
) -> Color {
    match kind {
        RemoteEntity::Monster if unique => colors.unique_monster,
        RemoteEntity::Monster => colors.monster,
        RemoteEntity::Npc => colors.npc,
        RemoteEntity::Player => player_color(colors, standing),
        RemoteEntity::Item if seal => colors.item_rare,
        RemoteEntity::Item if drop.is_some_and(DropRarity::has_options) => colors.item_magic,
        RemoteEntity::Item => colors.item,
    }
}

fn player_color(colors: &NameplateColors, standing: Standing) -> Color {
    match standing {
        Standing::Foe => colors.enemy,
        Standing::Outlaw(mark) => mark_color(colors, mark),
        Standing::Friend | Standing::Stranger => colors.player,
    }
}

/// The colour of who struck or killed somebody that did nothing [F OpenVSRO, e404152d5].
fn mark_color(colors: &NameplateColors, mark: Mark) -> Color {
    match mark {
        Mark::Murderer => colors.enemy,
        Mark::Assaulter | Mark::None => colors.assaulter,
    }
}

pub fn spawn_nameplate_pool(
    mut commands: Commands,
    fonts: Res<FontAssets>,
    asset_server: Res<AssetServer>,
    cam_query: Query<Entity, With<Camera2d>>,
) {
    let Some(camera) = cam_query.iter().next() else {
        warn!("no 2d camera found for nameplates");
        return;
    };

    let font = TextFont {
        font: fonts.nine.clone().into(),
        font_size: FontSize::Px(FONT_SIZE),
        ..default()
    };
    // a 1px dark drop shadow keeps light text legible over the 3d scene
    let shadow = TextShadow {
        offset: Vec2::splat(1.0),
        color: Color::BLACK,
    };
    // the anchor is 0 wide, so a line that may break does at every space
    let layout = TextLayout::new(Justify::Center, LineBreak::NoWrap);
    for _ in 0..POOL_SIZE {
        // moved by its UiTransform, never by its own Node (world_anchor)
        let anchor = spawn_world_anchor_root(&mut commands, camera);
        commands.entity(anchor).insert(layer::NAMEPLATE);
        let above: [Entity; 2] = std::array::from_fn(|_| {
            let text = (
                NameplateAbove,
                Text::default(),
                font.clone(),
                layout,
                shadow,
                Node {
                    height: Val::Px(LINE_RISE),
                    ..default()
                },
                Pickable::IGNORE,
            );
            commands.spawn(text).id()
        });
        let crests = CREST_LEFT.map(|left| {
            let crest = (
                NameplateCrest,
                ImageNode::default(),
                abs_node((left, 0.0, CREST_SIDE as f32, CREST_SIDE as f32), 1.0),
                Visibility::Hidden,
                Pickable::IGNORE,
            );
            commands.spawn(crest).id()
        });
        let guild = commands
            .spawn((Node::default(), Pickable::IGNORE))
            .add_child(above[0])
            .add_children(&crests)
            .id();
        let title = (
            NameplateTitle,
            Text::default(),
            font.clone(),
            TextColor(TITLE_COLOR),
            layout,
            shadow,
            Node {
                display: Display::None,
                margin: UiRect::right(px(TITLE_GAP)),
                ..default()
            },
            Pickable::IGNORE,
        );
        let title = commands.spawn(title).id();
        let sprout = (
            NameplateSprout,
            ImageNode::new(asset_server.load(SPROUT_DDJ)),
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(SPROUT_LEFT),
                ..default()
            },
            Visibility::Hidden,
            Pickable::IGNORE,
        );
        let sprout = commands.spawn(sprout).id();
        let job_mark = (
            NameplateJobMark::default(),
            ImageNode::default(),
            Node {
                position_type: PositionType::Absolute,
                left: percent(100),
                margin: UiRect::left(px(JOB_MARK_GAP)),
                ..default()
            },
            Visibility::Hidden,
            Pickable::IGNORE,
        );
        let job_mark = commands.spawn(job_mark).id();
        let name = commands
            .spawn((
                Nameplate {
                    of: None,
                    anchor,
                    above,
                    crests,
                    title,
                    sprout,
                    job_mark,
                },
                Text::default(),
                font.clone(),
                layout,
                shadow,
                Visibility::Hidden,
                Pickable::IGNORE,
            ))
            .id();
        let name = commands
            .spawn((Node::default(), Pickable::IGNORE))
            .add_children(&[title, name, sprout, job_mark])
            .id();
        commands
            .spawn((
                ChildOf(anchor),
                Node {
                    position_type: PositionType::Absolute,
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    ..default()
                },
                // anchor the plate's bottom-centre on the projected head point:
                // shift left by half its width and up by its full height
                UiTransform::from_translation(Val2::new(Val::Percent(-50.0), Val::Percent(-100.0))),
                Pickable::IGNORE,
            ))
            .add_children(&[above[1], guild, name]);
    }
}

pub fn cleanup_nameplates(mut commands: Commands, plates: Query<&Nameplate>) {
    // each anchor, and the plate with it
    for plate in plates.iter() {
        commands.entity(plate.anchor).despawn();
    }
}

/// Project each labelled entity's head into the viewport and drive the pool:
/// on-screen, in-range labels take a slot in the order of their rank; the
/// remainder are hidden.
pub fn update_nameplates(
    colors: Res<NameplateColors>,
    options: Res<GameOptions>,
    hovered: Res<HoveredEntity>,
    selected: Res<SelectedEntity>,
    input: NameplateInput,
    fonts: Res<FontAssets>,
    camera: Query<(&Camera, &GlobalTransform), With<PlayerCamera>>,
    remotes: Query<
        (
            Entity,
            Head,
            &DisplayName,
            &RemoteEntity,
            Has<UniqueMonster>,
            Option<&GuildTag>,
            Option<&Crests>,
            Option<&StallOwner>,
            Option<(&CosEntity, Option<&CosOwner>)>,
            Option<&DropRarity>,
            Has<SealDrop>,
            Option<&NameFlags>,
            Option<&WornSuit>,
            (Option<&BerserkLevel>, Option<&CharacterRef>),
        ),
        Without<Unseen>,
    >,
    local: Query<
        (
            Entity,
            Head,
            &DisplayName,
            Option<&StallOwner>,
            Option<&Marked>,
            Option<&NameFlags>,
            Option<&WornSuit>,
            Option<&CharacterInfo>,
            Option<&BerserkLevel>,
        ),
        With<Player>,
    >,
    riders: Query<&RiderOf>,
    rides: Rides,
    mut lines: NameplateLines,
    occlusion: Occlusion,
    mut plates: Query<(
        Entity,
        &mut Nameplate,
        &mut Text,
        &mut TextFont,
        &mut TextColor,
        &mut Visibility,
        Has<Underline>,
    )>,
    mut roots: Query<
        (
            &mut UiTransform,
            &mut GlobalZIndex,
            &mut ZIndex,
            Option<(&mut FadeTo, &Visibility)>,
        ),
        (
            With<WorldAnchorRoot>,
            Without<Nameplate>,
            Without<NameplateSprout>,
            Without<NameplateJobMark>,
            Without<NameplateCrest>,
        ),
    >,
    mut commands: Commands,
) {
    // The World dev sandbox spawns both PlayerCamera and DebugCamera; only one
    // is active, so project with whichever is currently rendering.
    let Some((camera, cam_gt)) = camera.iter().find(|(c, _)| c.is_active) else {
        return;
    };
    let cam_pos = cam_gt.translation();
    let viewport = camera.logical_viewport_size().unwrap_or(Vec2::ZERO);

    // World head point → viewport px, or None if behind the camera or off-screen.
    let project = |world: Vec3| -> Option<Vec2> {
        let px = camera.world_to_viewport(cam_gt, world).ok()?;
        (px.x >= 0.0 && px.x <= viewport.x && px.y >= 0.0 && px.y <= viewport.y).then_some(px)
    };

    // Line-of-sight test against the static world (terrain, buildings, walls).
    // Characters (skinned meshes) and non-solid art (decals, effects, skybox —
    // all NotShadowCaster) never hide a label, so the label's own model and a
    // crowd in front don't flicker it, and the cast can early-exit on the
    // first solid hit.
    let Occlusion {
        mut raycast,
        occluders,
        cache: mut occlusion,
    } = occlusion;
    let occluder = |entity: Entity| occluders.contains(entity);
    let now = input.time.elapsed_secs();
    // Entities that despawn are simply never queried again, so their entries go
    // stale rather than being removed at despawn time. Sweep whenever the map
    // outgrows what could plausibly be on screen; a stale entry's deadline is by
    // definition far in the past.
    if occlusion.verdicts.len() > POOL_SIZE * 4 {
        occlusion
            .verdicts
            .retain(|_, (_, due)| *due > now - OCCLUSION_REFRESH_SECS * 10.0);
    }
    let mut occluded = |world: Vec3| -> bool {
        let delta = world - cam_pos;
        let distance = delta.length();
        let Ok(direction) = Dir3::new(delta) else {
            return false;
        };
        let settings = MeshRayCastSettings::default().with_filter(&occluder);
        raycast
            .cast_ray(Ray3d::new(cam_pos, direction), &settings)
            .first()
            .is_some_and(|(_, hit)| hit.distance + 1.0 < distance)
    };

    // Underline the hovered and selected entities' labels.
    let underlined = |entity: Entity| hovered.0 == Some(entity) || selected.0 == Some(entity);

    let have_slot: EntityHashSet = plates
        .iter()
        .filter_map(|(_, plate, ..)| plate.of)
        .collect();
    // The camera can be far from the own character, and the names are for those
    // around him.
    let middle = local
        .single()
        .map_or(cam_pos, |(_, head, ..)| head.over(NAME_GAP));
    let rank = |entity: Entity, world: Vec3| {
        let distance = world.distance(middle);
        match have_slot.contains(&entity) {
            _ if underlined(entity) => 0.0,
            true => distance * KEEPS_SLOT,
            false => distance,
        }
    };

    let show_guild = toggle_on(&options, OPT_GUILD_NAME);
    let show_dropped_items = input.held.holds(VIEW_DROP_ITEM);
    let hover_bold = input.config.nameplates.hover_bold;

    // No mount is named while somebody rides it [F OpenVSRO, e404152d5].
    let ridden: EntityHashSet = riders.iter().map(|rider| rider.0).collect();

    let lines_above = |tag: Option<&GuildTag>, stall: Option<&StallOwner>| -> Vec<_> {
        let tag = tag.filter(|_| show_guild);
        let guild = tag.map(|tag| guild_line(tag, &input.roster, &colors));
        let stall = stall.and_then(|stall| stall_line(stall, &colors));
        guild.into_iter().chain(stall).collect()
    };
    let crests_of = |tag: Option<&GuildTag>, seen: Option<&Crests>| {
        let tag = tag.filter(|_| show_guild);
        let seen = seen.copied().unwrap_or_default();
        tag.map_or(Crests::default(), |tag| {
            input.roster.crests(&tag.name, seen)
        })
    };

    let own_color = |marked: Option<&Marked>| {
        marked.map_or(colors.local_player, |marked| mark_color(&colors, marked.0))
    };
    // The owner of a pet has the colour of his own name there, and white out of sight
    // [F OpenVSRO, e404152d5].
    let owner_color = |owner: Option<u32>| {
        let Some(owner) = owner.and_then(|uid| input.entities.get(uid)) else {
            return Color::WHITE;
        };
        match local.get(owner) {
            Ok((_, _, _, _, marked, ..)) => own_color(marked),
            Err(_) => player_color(&colors, input.foes.standing(owner)),
        }
    };
    let title_of = |level: Option<&BerserkLevel>, model: Option<u32>| {
        let title = level.zip(model);
        let title = title.and_then(|(level, model)| input.tables.berserk_title(level.0, model));
        title.map_or(String::new(), |title| format!("{title} "))
    };

    let is_beginner = |flags: Option<&NameFlags>| flags.is_some_and(|flags| flags.beginner());
    let mut labels: Vec<Label> = Vec::new();
    for (
        entity,
        head,
        name,
        kind,
        unique,
        guild,
        crests,
        stall,
        cos,
        drop,
        seal,
        flags,
        suit,
        (level, model),
    ) in remotes.iter()
    {
        if ridden.contains(&entity) {
            continue;
        }
        // The pet of a suit wears the suit of its owner too (`WornSuit`), and has no mark.
        let worn = suit.filter(|_| matches!(kind, RemoteEntity::Player));
        let guild = guild.filter(|_| worn.is_none());
        let toggle = plate_toggle(*kind, cos.is_some());
        let is_on = toggle.is_none_or(|id| toggle_on(&options, id));
        // Whoever is under the cursor shows his name, and with the guild lines so do all the
        // members of the own guild [F OpenVSRO, e404152d5].
        let is_member = show_guild && guild.is_some_and(|tag| is_own_guild(tag, &input.roster));
        let shows_name = is_on || is_member || hovered.0 == Some(entity);
        let level = level.filter(|_| shows_name && worn.is_none());
        let owner = cos.filter(|_| is_on).and_then(|(pet, owner)| {
            let line = owner_line(owner?, suit);
            Some((line, owner_color(pet.owner_uid)))
        });
        let mut above = lines_above(guild, stall);
        above.extend(owner);
        if !shows_name && above.is_empty() {
            continue;
        }
        // Ground items label under the cursor, and — while the KeyViewDropItem
        // key is held — all of them at once (see `VIEW_DROP_ITEM`).
        // Anchored just above the pile.
        let world = if matches!(kind, RemoteEntity::Item) {
            if !show_dropped_items && hovered.0 != Some(entity) {
                continue;
            }
            head.feet.translation() + Vec3::Y * ITEM_OFFSET
        } else {
            rides.label(&head, NAME_GAP)
        };
        if world.distance(middle) > MAX_DISTANCE && !underlined(entity) {
            continue;
        }
        let Some(at) = project(world) else {
            continue;
        };
        let name = if shows_name {
            name.0.clone()
        } else {
            String::new()
        };
        let color = if cos.is_some() {
            colors.pet
        } else {
            let standing = input.foes.standing(entity);
            label_color(&colors, *kind, unique, standing, drop, seal)
        };
        labels.push(Label {
            entity,
            rank: rank(entity, world),
            head: world,
            at,
            name,
            color,
            underlined: underlined(entity),
            above,
            crests: crests_of(guild, crests),
            title: title_of(level, model.map(|model| model.0)),
            beginner: shows_name && is_beginner(flags),
            job: worn.filter(|_| shows_name).map(|suit| suit.0),
        });
    }
    // our own character's plate (never a hover target)
    if let Ok((entity, head, name, stall, marked, flags, suit, info, level)) = local.single() {
        let guild = input.roster.tag(&name.0).filter(|_| suit.is_none());
        let above = lines_above(guild.as_ref(), stall);
        let alias = info
            .and_then(|info| info.job.as_ref())
            .map(|job| job.job_name.as_str())
            .filter(|alias| !alias.is_empty());
        let shows_name = toggle_on(&options, OPT_OWN_NAME);
        let name = match (shows_name, suit, alias) {
            (false, ..) => String::new(),
            (true, Some(_), Some(alias)) => alias.to_owned(),
            (true, ..) => name.0.clone(),
        };
        let level = level.filter(|_| shows_name && suit.is_none());
        let stats = info.and_then(|info| info.stats);
        let world = rides.label(&head, NAME_GAP);
        let at = project(world).filter(|_| !(name.is_empty() && above.is_empty()));
        if let Some(at) = at {
            labels.push(Label {
                entity,
                rank: 0.0,
                head: world,
                at,
                name,
                color: own_color(marked),
                underlined: false,
                above,
                crests: crests_of(guild.as_ref(), None),
                title: title_of(level, stats.map(|stats| stats.ref_id)),
                beginner: shows_name && is_beginner(flags),
                job: suit.filter(|_| shows_name).map(|suit| suit.0),
            });
        }
    }

    labels.sort_by(|a, b| a.rank.total_cmp(&b.rank));
    for (entity, head) in occlusion.due(&labels, now) {
        let verdict = (occluded(head), now + OCCLUSION_REFRESH_SECS);
        occlusion.verdicts.insert(entity, verdict);
    }
    // who was never looked at waits for his turn
    labels.retain(|label| matches!(occlusion.verdicts.get(&label.entity), Some((false, _))));
    labels.truncate(POOL_SIZE);

    let (kept, new): (Vec<_>, Vec<_>) = labels
        .into_iter()
        .map(|label| (label.entity, label))
        .partition(|(entity, _)| have_slot.contains(entity));
    let mut kept: EntityHashMap<Label> = kept.into_iter().collect();
    let mut new = new.into_iter().map(|(_, label)| label);
    let soft = input.config.scenes.soft_transitions;
    let secs = if soft { NAME_FADE_SECS } else { NO_FADE_SECS };
    for (slot, mut plate, mut text, mut font, mut color, mut visibility, has_underline) in
        plates.iter_mut()
    {
        let label = plate.of.and_then(|entity| kept.remove(&entity));
        let mut fade = roots.get_mut(plate.anchor).ok().and_then(|(.., fade)| fade);
        // Who went keeps his slot while his name fades out: in its place, with its
        // text, and no other name comes up in it meanwhile.
        if let Some((fade, root)) = &mut fade {
            if soft && label.is_none() && plate.of.is_some() && **root != Visibility::Hidden {
                fade.set_if_neq(FadeTo { shown: false, secs });
                continue;
            }
        }
        let label = label.or_else(|| new.next());
        plate.of = label.as_ref().map(|label| label.entity);
        let goal = FadeTo {
            shown: label.is_some(),
            secs,
        };
        if let Some((fade, _)) = &mut fade {
            fade.set_if_neq(goal);
        } else if soft {
            commands.entity(plate.anchor).insert(goal);
        }
        let Some(label) = label else {
            visibility.set_if_neq(Visibility::Hidden);
            if has_underline {
                commands.entity(slot).remove::<Underline>();
            }
            // a freed slot must not keep what else the previous entity had
            lines.show_above(plate.above, Vec::new());
            lines.show_crests(plate.crests, Crests::default());
            lines.show_title(plate.title, String::new());
            lines.show_sprout(plate.sprout, false);
            lines.show_job_mark(plate.job_mark, None);
            continue;
        };
        if let Ok((mut transform, mut z, mut order, _)) = roots.get_mut(plate.anchor) {
            move_ui_node(&mut transform, label.at);
            let first = label.rank == 0.0;
            z.set_if_neq(if first {
                layer::OWN_NAMEPLATE
            } else {
                layer::NAMEPLATE
            });
            // The nearer name lies on top: Bevy stacks the roots of one layer by
            // their `ZIndex`. Ours; the order in the original is [U].
            order.set_if_neq(ZIndex(-(label.rank as i32)));
        }
        if text.0 != label.name {
            text.0 = label.name;
        }
        color.set_if_neq(TextColor(label.color));
        visibility.set_if_neq(Visibility::Inherited);
        if label.underlined && !has_underline {
            commands.entity(slot).insert(Underline);
        } else if !label.underlined && has_underline {
            commands.entity(slot).remove::<Underline>();
        }
        // Deviation from the original: hovered/selected labels read
        // bold. It is a readability improvement, config-gated per ADR
        // 0009 (`nameplates.hover_bold`, default on). The underline in
        // the same block is original-shaped and needs no flag.
        //
        // The weight rides the UI face's own `wght` axis rather than a
        // second font file — the bundled Arimo is variable, so bold no
        // longer means "a different typeface appears" (it used to swap
        // to Fira Sans Bold beside a non-Fira body face). A PK2 face
        // with no variable axis simply renders both states at its own
        // single weight, which is the original's look anyway.
        let wanted = if label.underlined && hover_bold {
            FontWeight::BOLD
        } else {
            FontWeight::NORMAL
        };
        if font.weight != wanted {
            font.weight = wanted;
        }
        let face: FontSource = fonts.nine.clone().into();
        if font.font != face {
            font.font = face;
        }
        lines.show_above(plate.above, label.above);
        lines.show_crests(plate.crests, label.crests);
        lines.show_title(plate.title, label.title);
        lines.show_sprout(plate.sprout, label.beginner);
        lines.show_job_mark(plate.job_mark, label.job);
    }
}

/// Self-registration for the entity nameplates (#558). The HUD registry holds one line per
/// window, so two windows landing in the same lap no longer collide on it.
pub struct NameplatesPlugin;

impl Plugin for NameplatesPlugin {
    fn build(&self, app: &mut App) {
        use crate::scenes::SceneState;

        app.add_key_action(VIEW_DROP_ITEM)
            .init_resource::<crate::plugins::config::nameplates::NameplateColors>()
            .init_resource::<CrestPictures>()
            .add_systems(
                PreUpdate,
                apply_nameplate_colors.run_if(crate::plugins::settings::live::config_changed),
            )
            .add_systems(OnEnter(SceneState::GameWorld), spawn_nameplate_pool)
            .add_systems(OnExit(SceneState::GameWorld), cleanup_nameplates)
            .add_systems(Update, update_nameplates.run_if(super::hud_scenes));
    }
}

/// Re-resolves the per-kind nameplate palette from `config.yaml`
/// ([`crate::plugins::settings::live`]).
pub fn apply_nameplate_colors(
    config: Res<crate::plugins::config::ClientConfig>,
    mut colors: ResMut<crate::plugins::config::nameplates::NameplateColors>,
) {
    *colors = config.nameplates.colors.resolved();
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::camera::primitives::Aabb;
    use bevy::camera::{ComputedCameraValues, RenderTargetInfo};
    use bevy::ecs::system::RunSystemOnce;
    use bevy::math::proj;
    use bevy::time::TimeUpdateStrategy;
    use packets::agent::character_data::{CharacterStats, JobInfo};
    use packets::agent::guild_union::UnionData;
    use packets::agent::pet::CosKind;
    use packets::agent::prelude::NAME_FLAG_BEGINNER;
    use sro_textdata::Table;

    use super::*;
    use crate::assets::textdata::characterdata::CharacterData;
    use crate::assets::textdata::test_row;
    use crate::plugins::config::nameplates::NameplateSettings;
    use crate::plugins::hud::community::guild::test::record;
    use crate::plugins::hud::window_smoke::hud_app;
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::net::guild::crest::tests::picture_of;
    use crate::plugins::net::guild::union::tests::guild;
    use crate::plugins::net::guild::war::War;
    use crate::plugins::textdata::{ClientCharacterData, ClientUiStrings};

    /// The HUD with a camera that looks along -z, 50 ms a frame, and names that
    /// come and go at once.
    fn app() -> App {
        let mut app = hud_app();
        let mut config = app
            .world_mut()
            .resource_mut::<crate::plugins::config::ClientConfig>();
        config.scenes.soft_transitions = false;
        app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            50,
        )));
        app.world_mut().spawn((
            PlayerCamera,
            Camera {
                computed: ComputedCameraValues {
                    clip_from_view: proj::perspective_infinite_reverse(1.0, 1.0, 0.1),
                    target_info: Some(RenderTargetInfo {
                        physical_size: UVec2::splat(1000),
                        scale_factor: 1.0,
                    }),
                    ..default()
                },
                ..default()
            },
            GlobalTransform::default(),
        ));
        app
    }

    /// Somebody this far in front of the camera.
    fn stand(app: &mut App, name: &str, distance: usize) -> Entity {
        let at = GlobalTransform::from_translation(Vec3::NEG_Z * distance as f32);
        let who = (RemoteEntity::Player, DisplayName(name.into()), at);
        app.world_mut().spawn(who).id()
    }

    /// The names on screen, and the slot each of them is in.
    fn names(app: &mut App) -> std::collections::BTreeMap<String, Entity> {
        let world = app.world_mut();
        let mut plates = world.query_filtered::<(&Text, Entity, &Visibility), With<Nameplate>>();
        let shown = plates
            .iter(world)
            .filter(|(.., visibility)| **visibility != Visibility::Hidden);
        shown
            .map(|(text, slot, _)| (text.0.clone(), slot))
            .collect()
    }

    /// The sign of a stall hid the names behind it.
    #[test]
    fn what_stands_with_a_character_hides_no_name() {
        let mut world = World::new();
        let [wall, sign] = [(); 2].map(|()| world.spawn_empty().id());
        let stall = world.spawn_empty().add_child(sign).id();
        world.spawn(DisplayName("Jinhai".into())).add_child(stall);

        let hides = world
            .run_system_once(move |occluders: Occluders| {
                [wall, sign].map(|part| occluders.contains(part))
            })
            .unwrap();
        assert_eq!(hides, [true, false]);
    }

    #[test]
    fn who_is_shown_keeps_his_plate() {
        let mut app = app();
        let first = stand(&mut app, "first", 100);
        stand(&mut app, "second", 110);
        app.update();
        let plate = names(&mut app)["second"];

        app.world_mut().entity_mut(first).despawn();
        app.update();
        let shown = names(&mut app);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown["second"], plate);
    }

    /// With soft transitions a name fades in and out. Who went keeps his slot until
    /// his name has faded, and nobody else's name comes up in it meanwhile.
    #[test]
    fn with_soft_transitions_a_name_fades_out_in_its_slot() {
        let mut app = app();
        let mut config = app
            .world_mut()
            .resource_mut::<crate::plugins::config::ClientConfig>();
        config.scenes.soft_transitions = true;
        let first = stand(&mut app, "first", 100);
        // by then the free slots have faded out
        for _ in 0..4 {
            app.update();
        }
        let slot = names(&mut app)["first"];
        let alpha = |app: &App, slot| app.world().get::<TextColor>(slot).unwrap().0.alpha();
        let full = alpha(&app, slot);

        app.world_mut().entity_mut(first).despawn();
        stand(&mut app, "second", 110);
        app.update();
        let shown = names(&mut app);
        assert_eq!(shown["first"], slot);
        assert_ne!(shown["second"], slot);
        let out = alpha(&app, slot);
        assert!(0.0 < out && out < full, "fades out: {out}");
        assert!(alpha(&app, shown["second"]) < full, "fades in");

        // NAME_FADE_SECS is three frames of 50 ms
        for _ in 0..3 {
            app.update();
        }
        assert!(names(&mut app).into_keys().eq(["second"]));
        assert_eq!(alpha(&app, shown["second"]), full);
    }

    /// The camera looks over the whole crowd at the character, who stands behind
    /// it. The names around him are shown, not those next to the camera, and none
    /// lies over his own and the target's.
    #[test]
    fn in_a_crowd_the_own_name_the_targets_and_the_nearest_are_shown() {
        let mut app = app();
        let crowd = POOL_SIZE + 4;
        let everyone: Vec<Entity> = (0..crowd)
            .map(|i| stand(&mut app, &format!("{i}"), 100 + i))
            .collect();
        let at = GlobalTransform::from_translation(Vec3::NEG_Z * 300.0);
        let own = (Player, DisplayName("own".into()), at);
        app.world_mut().spawn(own);
        app.world_mut().resource_mut::<SelectedEntity>().0 = everyone.first().copied();

        for _ in 0..crowd {
            app.update();
        }
        let shown = names(&mut app);
        assert_eq!(shown.len(), POOL_SIZE);
        let z = |name: &str| {
            let plate = app.world().get::<Nameplate>(shown[name]).unwrap();
            app.world().get::<GlobalZIndex>(plate.anchor).unwrap().0
        };
        for first in ["own", "0"] {
            assert_eq!(z(first), layer::OWN_NAMEPLATE.0, "{first}");
        }
        for nearest in crowd - (POOL_SIZE - 2)..crowd {
            assert_eq!(z(&format!("{nearest}")), layer::NAMEPLATE.0);
        }
    }

    /// Far from the own character only the one under the cursor and the target
    /// keep their names.
    #[test]
    fn a_far_name_shows_under_the_cursor_or_as_the_target() {
        let mut app = app();
        stand(&mut app, "near", 250);
        let far = stand(&mut app, "far", 350);
        let target = stand(&mut app, "target", 360);
        app.update();
        assert!(names(&mut app).into_keys().eq(["near"]));

        app.insert_resource(HoveredEntity(Some(far)));
        app.world_mut().resource_mut::<SelectedEntity>().0 = Some(target);
        app.update();
        assert!(names(&mut app).into_keys().eq(["far", "near", "target"]));
    }

    /// Of two names on one spot the nearer lies on top.
    #[test]
    fn the_nearer_name_lies_on_top() {
        let mut app = app();
        stand(&mut app, "near", 100);
        stand(&mut app, "far", 200);
        app.update();
        let shown = names(&mut app);
        let order = |name: &str| {
            let plate = app.world().get::<Nameplate>(shown[name]).unwrap();
            app.world().get::<ZIndex>(plate.anchor).unwrap().0
        };
        assert!(order("near") > order("far"));
    }

    /// Two who run side by side at the edge do not take the last slot from each
    /// other in turn.
    #[test]
    fn a_step_ahead_does_not_take_the_slot() {
        let mut app = app();
        for i in 0..POOL_SIZE {
            stand(&mut app, &format!("{i}"), 100 + i);
        }
        for _ in 0..POOL_SIZE {
            app.update();
        }
        // nearer than two who have a slot: "much nearer" takes one of them
        stand(&mut app, "a step ahead", 100 + POOL_SIZE - 3);
        stand(&mut app, "much nearer", 50);
        for _ in 0..POOL_SIZE {
            app.update();
        }
        let shown = names(&mut app);
        assert!(!shown.contains_key("a step ahead"));
        assert!(shown.contains_key("much nearer"));
    }

    /// However many there are, a frame checks [`CHECKS_PER_FRAME`] of them, and
    /// everyone gets his turn: behind a wall no name is left.
    #[test]
    fn a_crowd_is_checked_in_turns() {
        let mut app = app();
        let crowd = 5 * CHECKS_PER_FRAME;
        for i in 0..crowd {
            stand(&mut app, &format!("{i}"), 100 + i);
        }
        for turn in 1..=5 {
            app.update();
            assert_eq!(names(&mut app).len(), turn * CHECKS_PER_FRAME);
        }

        let wall = Cuboid::new(500.0, 500.0, 1.0);
        let mesh = app.world_mut().resource_mut::<Assets<Mesh>>().add(wall);
        app.world_mut().spawn((
            Mesh3d(mesh),
            Aabb::from_min_max(-wall.half_size, wall.half_size),
            GlobalTransform::from_translation(Vec3::NEG_Z * 50.0),
            InheritedVisibility::VISIBLE,
            ViewVisibility::VISIBLE,
        ));
        for _ in 0..2 * 5 {
            app.update();
        }
        assert_eq!(names(&mut app).len(), 0);
    }

    /// The bold hover face is a stated deviation (no bold cut in the PK2), so
    /// it must be reachable from config — and default to on.
    #[test]
    fn hover_bold_is_config_reachable_and_defaults_on() {
        assert!(NameplateSettings::default().hover_bold);
        let off: NameplateSettings =
            serde_yaml::from_str("hover_bold: false").expect("nameplate settings parse");
        assert!(!off.hover_bold);
        assert_eq!(
            off.colors.player,
            NameplateSettings::default().colors.player
        );
    }

    /// Every name on screen with the lines over it, the lowest first.
    fn plates(app: &mut App) -> Vec<(String, [(String, Color); 2])> {
        let shown = names(app);
        let world = app.world();
        let line = |text: Entity| {
            let text = world.entity(text);
            let color = text.get::<TextColor>().expect("a colour").0;
            (text.get::<Text>().expect("a text").0.clone(), color)
        };
        let above = |slot| world.get::<Nameplate>(slot).expect("a plate").above;
        shown
            .into_iter()
            .map(|(name, slot)| (name, above(slot).map(line)))
            .collect()
    }

    #[test]
    fn the_title_of_a_stall_is_over_the_guild_and_stays_without_the_names() {
        let mut app = app();
        let stall = |title: &str| StallOwner {
            title: title.to_owned(),
            decoration_id: 0,
        };
        let guild = GuildTag {
            name: "Dawn".to_owned(),
            granted_nick: String::new(),
        };
        let trader = stand(&mut app, "trader", 100);
        let of_the_trader = (guild, stall("Cheap elixirs"));
        app.world_mut().entity_mut(trader).insert(of_the_trader);
        let at = GlobalTransform::from_translation(Vec3::NEG_Z * 150.0);
        let own = (Player, DisplayName("own".into()), at, stall("Bows"));
        let own = app.world_mut().spawn(own).id();
        app.update();

        let colors = NameplateColors::default();
        let none = (String::new(), Color::WHITE);
        let bows = ("[Bows]".to_owned(), colors.stall);
        let elixirs = ("[Cheap elixirs]".to_owned(), colors.stall);
        let dawn = ("[Dawn]".to_owned(), colors.guild);
        let expected = [
            ("own".to_owned(), [bows, none.clone()]),
            ("trader".to_owned(), [dawn, elixirs.clone()]),
        ];
        assert_eq!(plates(&mut app), expected);

        let mut options = app.world_mut().resource_mut::<GameOptions>();
        for id in [OPT_OWN_NAME, OPT_OTHER_NAME, OPT_GUILD_NAME] {
            options.gameplay.toggles.insert(id, false);
        }
        app.world_mut().entity_mut(own).remove::<StallOwner>();
        app.update();
        assert_eq!(plates(&mut app), [(String::new(), [elixirs, none])]);
    }

    /// The names on screen with a sprout by them.
    fn sprouts(app: &mut App) -> Vec<String> {
        let mut shown = names(app);
        let world = app.world();
        shown.retain(|_, slot| {
            let sprout = world.get::<Nameplate>(*slot).expect("a plate").sprout;
            world.get::<Visibility>(sprout) == Some(&Visibility::Inherited)
        });
        shown.into_keys().collect()
    }

    #[test]
    fn a_beginner_has_a_sprout_by_its_name() {
        let mut app = app();
        let beginner = NameFlags(NAME_FLAG_BEGINNER);
        let other = stand(&mut app, "other", 100);
        app.world_mut().entity_mut(other).insert(beginner);
        stand(&mut app, "veteran", 110);
        let at = GlobalTransform::from_translation(Vec3::NEG_Z * 150.0);
        let stall = StallOwner {
            title: "Bows".to_owned(),
            decoration_id: 0,
        };
        let own = (Player, DisplayName("own".into()), at, stall, beginner);
        app.world_mut().spawn(own);
        app.update();
        assert_eq!(sprouts(&mut app), ["other", "own"]);

        // the other one took its mark off, and of the own plate only the stall is left
        app.world_mut().entity_mut(other).insert(NameFlags(0));
        let mut options = app.world_mut().resource_mut::<GameOptions>();
        options.gameplay.toggles.insert(OPT_OWN_NAME, false);
        app.update();
        assert!(sprouts(&mut app).is_empty());
    }

    /// The names on screen that have a title.
    fn titles(app: &mut App) -> Vec<(String, String)> {
        let shown = names(app).into_iter();
        let world = app.world();
        let titled = shown.filter_map(|(name, slot)| {
            let title = world.get::<Nameplate>(slot).expect("a plate").title;
            let (text, node) = world
                .entity(title)
                .get_components::<(&Text, &Node)>()
                .ok()?;
            (node.display != Display::None).then(|| (text.0.clone(), name))
        });
        titled.collect()
    }

    #[test]
    fn a_title_goes_by_the_level_and_the_country_and_a_suit_hides_it() {
        let mut app = app();
        let body = |country: &str| {
            let mut row = vec![String::from("0"); 105];
            row[14] = country.to_owned();
            test_row(row)
        };
        let bodies = [(1907, body("0")), (14875, body("1"))];
        app.insert_resource(Tables {
            character_data: ClientCharacterData::from_table(CharacterData(bodies.into())),
            berserk_titles: Table::parse("0\txxx\txxx\n1\tCH\tEU").unwrap(),
            ui_strings: ClientUiStrings::from_rows(&[("CH", "Captain"), ("EU", "Knight")]),
            ..default()
        });
        let others = [
            ("captain", 1907, 1),
            ("knight", 14875, 1),
            ("novice", 1907, 0),
        ];
        let [captain, ..] = others.map(|(name, model, level)| {
            let who = stand(&mut app, name, 100);
            let berserk = (CharacterRef(model), BerserkLevel(level));
            app.world_mut().entity_mut(who).insert(berserk).id()
        });
        let empty = bytes::Bytes::from_static(&[0; 60]);
        let mut stats = CharacterStats::try_from(empty).unwrap();
        stats.ref_id = 14875;
        let info = CharacterInfo {
            stats: Some(stats),
            ..default()
        };
        let at = GlobalTransform::from_translation(Vec3::NEG_Z * 150.0);
        let own = (Player, DisplayName("own".into()), at, info, BerserkLevel(1));
        app.world_mut().spawn(own);
        app.update();
        let titled = |title: &str, name: &str| (title.to_owned(), name.to_owned());
        let mut expected = vec![
            titled("Captain ", "captain"),
            titled("Knight ", "knight"),
            titled("Knight ", "own"),
        ];
        assert_eq!(titles(&mut app), expected);

        let suit = WornSuit(Job::Thief);
        app.world_mut().entity_mut(captain).insert(suit);
        app.update();
        expected.remove(0);
        assert_eq!(titles(&mut app), expected);
    }

    #[test]
    fn a_guild_has_its_crests_beside_it_as_soon_as_there_are_pictures() {
        let mut app = app();
        let other = stand(&mut app, "other", 100);
        let tag = GuildTag {
            name: "Dawn".into(),
            granted_nick: String::new(),
        };
        let crests = Crests {
            guild: Some(8),
            union: Some(9),
        };
        app.world_mut().entity_mut(other).insert((tag, crests));
        let drawn = |app: &mut App| {
            app.update();
            let slot = names(app)["other"];
            let plate = app.world().get::<Nameplate>(slot).expect("a plate");
            let shown =
                |crest| app.world().get::<Visibility>(crest) == Some(&Visibility::Inherited);
            plate.crests.map(shown)
        };
        assert_eq!(drawn(&mut app), [false, false]);
        app.insert_resource(picture_of(8));
        assert_eq!(drawn(&mut app), [true, false]);

        let mut options = app.world_mut().resource_mut::<GameOptions>();
        options.gameplay.toggles.insert(OPT_GUILD_NAME, false);
        assert_eq!(drawn(&mut app), [false, false]);
    }

    #[test]
    fn in_a_suit_the_guild_is_gone_and_the_own_plate_has_the_alias() {
        let mut app = app();
        app.world_mut().resource_mut::<GuildRoster>().data = Some(record());
        let guild = GuildTag {
            name: "Dawn".to_owned(),
            granted_nick: String::new(),
        };
        let suited = stand(&mut app, "suited", 100);
        app.world_mut().entity_mut(suited).insert(guild.clone());
        let other = stand(&mut app, "other", 110);
        app.world_mut().entity_mut(other).insert(guild);
        let at = GlobalTransform::from_translation(Vec3::NEG_Z * 150.0);
        let job = JobInfo {
            job_name: "Fox".into(),
            job_type: 2,
            job_level: 1,
            job_exp: 0,
            job_contribution: 0,
            job_reward: 0,
        };
        let info = CharacterInfo {
            job: Some(job),
            ..default()
        };
        let own = (Player, DisplayName("Grunt".into()), at, info);
        let own = app.world_mut().spawn(own).id();
        app.update();

        let colors = NameplateColors::default();
        let none = (String::new(), Color::WHITE);
        let dawn = ("[Dawn]".to_owned(), colors.guild);
        let roadmen = ("[Roadmen]".to_owned(), colors.own_guild);
        let expected = [
            ("Grunt".to_owned(), [roadmen, none.clone()]),
            ("other".to_owned(), [dawn.clone(), none.clone()]),
            ("suited".to_owned(), [dawn, none.clone()]),
        ];
        assert_eq!(plates(&mut app), expected);

        app.world_mut().entity_mut(own).insert(WornSuit(Job::Thief));
        app.world_mut()
            .entity_mut(suited)
            .insert(WornSuit(Job::Trader));
        app.update();
        let in_suit = |name: &str, line| (name.to_owned(), [line, none.clone()]);
        let dawn = ("[Dawn]".to_owned(), colors.guild);
        let expected = [
            in_suit("Fox", none.clone()),
            in_suit("other", dawn),
            in_suit("suited", none.clone()),
        ];
        assert_eq!(plates(&mut app), expected);
    }

    /// The names on screen with the mark of a job by them, and the picture of each.
    fn job_marks(app: &mut App) -> Vec<(String, Handle<Image>)> {
        let mut shown = names(app);
        let world = app.world();
        let mark_of = |slot: Entity| world.get::<Nameplate>(slot).expect("a plate").job_mark;
        shown.retain(|_, slot| {
            world.get::<Visibility>(mark_of(*slot)) == Some(&Visibility::Inherited)
        });
        let art = |slot: Entity| {
            world
                .get::<ImageNode>(mark_of(slot))
                .expect("a mark")
                .image
                .clone()
        };
        shown
            .into_iter()
            .map(|(name, slot)| (name, art(slot)))
            .collect()
    }

    #[test]
    fn a_suit_has_the_mark_of_its_job_by_its_name() {
        let mut app = app();
        let trader = stand(&mut app, "trader", 100);
        app.world_mut()
            .entity_mut(trader)
            .insert(WornSuit(Job::Trader));
        let thief = stand(&mut app, "thief", 110);
        app.world_mut()
            .entity_mut(thief)
            .insert(WornSuit(Job::Thief));
        stand(&mut app, "civilian", 120);
        let at = GlobalTransform::from_translation(Vec3::NEG_Z * 150.0);
        let own = (Player, DisplayName("own".into()), at, WornSuit(Job::Hunter));
        app.world_mut().spawn(own);
        let at = GlobalTransform::from_translation(Vec3::NEG_Z * 130.0);
        let pet = (
            RemoteEntity::Npc,
            DisplayName("pet".into()),
            at,
            WornSuit(Job::Thief),
        );
        app.world_mut().spawn(pet);
        app.update();
        let marks = job_marks(&mut app);
        let art = |job| {
            app.world()
                .resource::<AssetServer>()
                .load(job_mark_ddj(job))
        };
        let wanted = [
            (Job::Hunter, "own"),
            (Job::Thief, "thief"),
            (Job::Trader, "trader"),
        ];
        let wanted: Vec<_> = wanted
            .map(|(job, name)| (name.to_string(), art(job)))
            .into();
        assert_eq!(marks, wanted);

        // the trader took its suit off, and the own name is switched off
        app.world_mut().entity_mut(trader).remove::<WornSuit>();
        let mut options = app.world_mut().resource_mut::<GameOptions>();
        options.gameplay.toggles.insert(OPT_OWN_NAME, false);
        app.update();
        let shown: Vec<_> = job_marks(&mut app)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(shown, ["thief"]);
    }

    #[test]
    fn a_guild_shows_its_nickname_and_whose_it_is() {
        let colors = NameplateColors::default();
        let mut roster = GuildRoster::default();
        roster.data = Some(record());
        roster.union = Some(UnionData {
            union_id: 7,
            crest: 0,
            master_guild: 7,
            guilds: vec![guild(7, "Roadmen", 3), guild(8, "Dawn", 2)],
        });
        let wolves = War {
            enemy: "Wolves".into(),
            ..default()
        };
        roster.wars.insert(1, wolves);
        for (roster, name, nickname, line, color) in [
            (&GuildRoster::default(), "Dawn", "", "[Dawn]", colors.guild),
            (&roster, "Roadmen", "", "[Roadmen]", colors.own_guild),
            (
                &roster,
                "Dawn",
                "Smith",
                "[Dawn * Smith]",
                colors.allied_guild,
            ),
            (&roster, "Wolves", "", "[Wolves]", colors.enemy_guild),
            (&roster, "Dusk", "", "[Dusk]", colors.guild),
        ] {
            let tag = GuildTag {
                name: name.to_string(),
                granted_nick: nickname.to_string(),
            };
            let shown = guild_line(&tag, roster, &colors);
            assert_eq!(shown, (line.to_string(), color));
        }
    }

    #[test]
    fn a_name_says_what_its_bearer_is_to_the_player() {
        let colors = NameplateColors::default();
        let [assaulter, murderer] = [Mark::Assaulter, Mark::Murderer].map(Standing::Outlaw);
        for (standing, color) in [
            (Standing::Stranger, colors.player),
            (Standing::Foe, colors.enemy),
            (assaulter, colors.assaulter),
            (murderer, colors.enemy),
        ] {
            let shown = label_color(&colors, RemoteEntity::Player, false, standing, None, false);
            assert_eq!(shown, color, "{standing:?}");
        }
    }

    #[test]
    fn a_blank_stall_title_adds_no_line() {
        let blank = StallOwner {
            title: "   ".to_string(),
            decoration_id: 3,
        };
        assert_eq!(stall_line(&blank, &NameplateColors::default()), None);
    }

    /// [F OpenVSRO, e404152d5]
    #[test]
    fn a_pet_is_yellow_under_its_owner_and_has_no_name_while_somebody_rides_it() {
        let mut app = app();
        let roland = stand(&mut app, "Roland", 100);
        app.world_mut().entity_mut(roland).insert(NetworkId(7));
        let pet = |app: &mut App, name: &str, owner_uid, owner: &str| {
            let pet = stand(app, name, 110);
            let cos = CosEntity {
                kind: CosKind::GrowthPet,
                owner_uid: Some(owner_uid),
            };
            let body = (RemoteEntity::Npc, cos, CosOwner(owner.into()));
            app.world_mut().entity_mut(pet).insert(body);
            pet
        };
        let fang = pet(&mut app, "Fang", 7, "Roland");
        let paw = pet(&mut app, "Paw", 8, "somebody out of sight");
        app.world_mut()
            .entity_mut(paw)
            .insert(WornSuit(Job::Trader));
        app.update();

        let colors = NameplateColors::default();
        let none = (String::new(), Color::WHITE);
        let of_roland = ("Roland".to_owned(), colors.player);
        let of_the_other = ("*somebody out of sight".to_owned(), Color::WHITE);
        let paw_shown = ("Paw".to_owned(), [of_the_other, none.clone()]);
        let expected = [
            ("Fang".to_owned(), [of_roland, none.clone()]),
            paw_shown.clone(),
            ("Roland".to_owned(), [none.clone(), none.clone()]),
        ];
        assert_eq!(plates(&mut app), expected);
        let slot = names(&mut app)["Fang"];
        let color = app.world().get::<TextColor>(slot).expect("a colour");
        assert_eq!(color.0, colors.pet);

        app.world_mut().entity_mut(roland).insert(RiderOf(fang));
        app.update();
        let roland_shown = ("Roland".to_owned(), [none.clone(), none]);
        assert_eq!(plates(&mut app), [paw_shown, roland_shown.clone()]);

        let mut options = app.world_mut().resource_mut::<GameOptions>();
        options.gameplay.toggles.insert(OPT_MONSTER_NAME, false);
        app.update();
        assert_eq!(plates(&mut app), [roland_shown]);
    }

    /// [F OpenVSRO, e404152d5]
    #[test]
    fn with_the_names_off_the_cursor_and_the_own_guild_still_show_theirs() {
        let mut app = app();
        app.world_mut().resource_mut::<GuildRoster>().data = Some(record());
        let member = stand(&mut app, "member", 100);
        let tag = GuildTag {
            name: "Roadmen".to_owned(),
            granted_nick: String::new(),
        };
        app.world_mut().entity_mut(member).insert(tag);
        let stranger = stand(&mut app, "stranger", 110);
        let mut options = app.world_mut().resource_mut::<GameOptions>();
        options.gameplay.toggles.insert(OPT_OTHER_NAME, false);
        app.update();
        assert!(names(&mut app).into_keys().eq(["member"]));

        app.insert_resource(HoveredEntity(Some(stranger)));
        app.update();
        assert!(names(&mut app).into_keys().eq(["member", "stranger"]));
    }
}
