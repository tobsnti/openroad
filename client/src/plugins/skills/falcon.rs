//! The falcon of an archer: it sits over the head of its master, strikes whom the server
//! says (0x30D1), and comes back.
//!
//! Idea: it hangs on the buff that called it, like an aura ([`spawn_buff_auras`]), and the
//! server knows nothing of its flight. So the number of a blow waits until the falcon is
//! there and strikes. Speeds and distances are the original's [F OpenVSRO, e404152d5].
//!
//! [`spawn_buff_auras`]: super::status::spawn_buff_auras

use bevy::prelude::*;
use packets::agent::ingame::FalconStrike;

use super::cast::{spawn_impact_effect, EFFECT_MID_HEIGHT, SRO_MIRROR};
use super::flight::facing;
use super::status::ActiveBuffs;
use crate::commands::{AnimationLibrary, AnimationLibraryEntry};
use crate::core::animation::{resolve_clip, Act, AnimInput, GroupSel};
use crate::plugins::combat::{DamagePopup, Dying, Fallen, HitcountSet};
use crate::plugins::dynamic_resource_loader::{MirroredResource, UnloadedResource};
use crate::plugins::hud::head::Head;
use crate::plugins::net::entities::{NetworkEntities, RemoteEntity};
use crate::plugins::player::{BodyAnim, Player};

/// How far below the top of its master it sits.
const SITS: f32 = 1.0;
/// Where it strikes from: so far over the head of its target, and so far before it.
const OVER: f32 = 9.0;
const BEFORE: f32 = 10.0;
/// How fast it flies and turns, in units and radians a second. What is farther off than
/// `FAR` it reaches at once.
const FLIES: f32 = 100.0;
const TURNS: f32 = 5.0;
const FAR: f32 = 500.0;
/// The seconds from an order until it turns back.
const STAYS: f32 = 5.0;

/// A child of the body of its master.
#[derive(Component)]
pub(super) struct Falcon {
    /// Where it is, and how it looks.
    at: Vec3,
    facing: Quat,
    order: Option<Order>,
    /// What its blow looks like, a `particles://` path.
    impact: Option<String>,
}

/// To strike `target`.
struct Order {
    target: Entity,
    /// The number of the blow, until it deals it.
    blow: Option<DamagePopup>,
    /// The seconds until it turns back.
    left: f32,
}

/// A falcon with this `model` for who has the body `master`.
pub(super) fn call(
    model: &str,
    impact: Option<String>,
    master: Entity,
    asset_server: &AssetServer,
    commands: &mut Commands,
) -> Entity {
    let falcon = Falcon {
        // Nowhere yet, and so it is on its seat at once.
        at: Vec3::INFINITY,
        facing: Quat::IDENTITY,
        order: None,
        impact,
    };
    let model = UnloadedResource(asset_server.load(format!("data://{model}")));
    let place = (Transform::default(), Visibility::default(), ChildOf(master));
    let falcon = commands.spawn((Name::new("falcon"), falcon, model, MirroredResource, place));
    falcon.id()
}

/// The falcon of the buff is told whom to strike. If there is none, the number appears now.
pub(super) fn send(
    mut told: MessageReader<FalconStrike>,
    net: Res<NetworkEntities>,
    player: Query<(), With<Player>>,
    places: Query<&GlobalTransform>,
    buffs: Query<(Has<Player>, &ActiveBuffs)>,
    mut falcons: Query<&mut Falcon>,
    mut popups: MessageWriter<DamagePopup>,
) {
    for told in told.read() {
        let Some(target) = net.get(told.target) else {
            continue;
        };
        let caller = buffs.iter().find_map(|(own, active)| {
            let mut buffs = active.0.iter();
            let buff = buffs.find(|buff| buff.instance_id == Some(told.instance))?;
            Some((own, buff.loop_effects.as_slice()))
        });
        let (own, effects) = caller.unwrap_or_default();
        let place = places.get(target).map(|at| at.translation());
        let blow = DamagePopup {
            anchor: target,
            world: place.unwrap_or_default(),
            delay: 0.0,
            amount: u32::from(told.damage & !FalconStrike::KILLS),
            critical: false,
            blocked: false,
            resisted: false,
            killing_blow: told.damage & FalconStrike::KILLS != 0,
            set: HitcountSet::of(own, player.contains(target)),
            knockdown: None,
            blow: None,
        };
        let falcon = effects.iter().find(|effect| falcons.contains(**effect));
        let Some(mut falcon) = falcon.and_then(|falcon| falcons.get_mut(*falcon).ok()) else {
            popups.write(blow);
            continue;
        };
        let order = Order {
            target,
            blow: Some(blow),
            left: STAYS,
        };
        let last = falcon.order.replace(order);
        popups.write_batch(last.and_then(|order| order.blow));
    }
}

/// Each frame: the falcons fly, strike, and sit.
pub(super) fn fly(
    time: Res<Time>,
    asset_server: Res<AssetServer>,
    mut falcons: Query<(Entity, &mut Falcon, &mut Transform, Option<&Children>)>,
    parents: Query<&ChildOf>,
    places: Query<&GlobalTransform>,
    characters: Query<(Head, Has<Dying>, Has<Fallen>), Or<(With<Player>, With<RemoteEntity>)>>,
    mut bodies: Query<(BodyAnim, &AnimationLibrary)>,
    mut popups: MessageWriter<DamagePopup>,
    mut commands: Commands,
) {
    let secs = time.delta_secs();
    for (entity, mut falcon, mut transform, children) in &mut falcons {
        let falcon = &mut *falcon;
        let mut above = parents.iter_ancestors(entity);
        let master = above.find_map(|at| characters.get(at).ok());
        let body = parents.get(entity).and_then(|at| places.get(at.parent()));
        let (Some((master, ..)), Ok(body)) = (master, body) else {
            continue;
        };
        let mut children = children.into_iter().flatten();
        let animated = children.find(|child| bodies.contains(**child));
        let clips = animated.and_then(|child| bodies.get_mut(*child).ok());
        let strikes = clips.as_ref().is_some_and(|(anim, library)| {
            let strike = clip(library, Act::Strike).and_then(|clip| anim.animation(clip.node));
            strike.is_some_and(|strike| !strike.is_finished())
        });

        let done = falcon.order.take_if(|order| {
            order.left -= secs;
            let Ok((_, dying, fallen)) = characters.get(order.target) else {
                return true;
            };
            let idle = order.blow.is_none() && !strikes;
            idle && (order.left <= 0.0 || dying || fallen)
        });
        // Who is gone before it came has its number now.
        popups.write_batch(done.and_then(|order| order.blow));

        let target = falcon.order.as_ref().map(|order| order.target);
        let target = target.and_then(|target| characters.get(target).ok());
        let seat = master.over(-SITS);
        let goal = target.as_ref().map_or(seat, |(target, ..)| {
            let over = target.over(OVER);
            over + (seat - over).with_y(0.0).normalize_or_zero() * BEFORE
        });
        let way = goal - falcon.at;
        let there = way.length() <= FLIES * secs || way.length() > FAR;
        let ahead = |from: Vec3, to: Vec3| facing((to - from).with_y(0.0));
        let looks = match &target {
            None if there => master.feet.rotation(),
            Some((target, ..)) if there => ahead(goal, target.feet.translation()),
            _ => ahead(falcon.at, goal),
        };
        falcon.facing = falcon.facing.rotate_towards(looks, TURNS * secs);
        falcon.at = if there {
            goal
        } else {
            falcon.at + way.normalize() * FLIES * secs
        };
        let place = Transform {
            translation: falcon.at,
            rotation: falcon.facing,
            scale: SRO_MIRROR,
        };
        *transform = GlobalTransform::from(place).reparented_to(body);

        let order = falcon.order.as_mut().filter(|_| there);
        let mut blow = order.and_then(|order| order.blow.take());
        if let Some((mut anim, library)) = clips {
            if let (Some(blow), Some(strike)) = (&mut blow, clip(library, Act::Strike)) {
                let hit = strike.hit_events().first().copied().unwrap_or_default();
                blow.delay = hit as f32 / 1000.0;
                anim.switch_to(strike.node);
            } else if !strikes {
                let act = if there { Act::Stand } else { Act::Run };
                let next = clip(library, act).map(|clip| clip.node);
                if let Some(next) = next.filter(|next| !anim.is_playing_animation(*next)) {
                    anim.switch_to(next).repeat();
                }
            }
        }
        if let (Some(blow), Some((target, ..))) = (blow, &target) {
            if let Some(impact) = &falcon.impact {
                let (looks, delay) = (falcon.facing, blow.delay);
                let at = target.feet.translation() + Vec3::Y * EFFECT_MID_HEIGHT;
                spawn_impact_effect(&mut commands, &asset_server, impact, looks, at, delay);
            }
            popups.write(blow);
        }
    }
}

/// The clip in which it does `act`. A falcon brings clips of its own and has no weapon
/// class to prefer.
fn clip(library: &AnimationLibrary, act: Act) -> Option<&AnimationLibraryEntry> {
    let input = AnimInput {
        group: GroupSel::Any,
        act,
    };
    resolve_clip(library, &input)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::app::TaskPoolPlugin;
    use bevy::asset::AssetPlugin;

    use super::*;
    use crate::assets::bsr::resource::ANIM_TYPE_ATTACKS;
    use crate::commands::{AnimEvent, ANIM_EVENT_HIT};
    use crate::plugins::net::entities::NetworkId;
    use crate::plugins::skills::status::BuffInstance;

    /// The monster, and the buff that called the falcon.
    const MONSTER: u32 = 7;
    const CALL: u32 = 40;

    /// The steps of a tenth of a second that `run` takes, and the numbers they show.
    fn run(app: &mut App, steps: usize) -> Vec<DamagePopup> {
        for _ in 0..steps {
            let mut time = app.world_mut().resource_mut::<Time>();
            time.advance_by(Duration::from_millis(100));
            app.update();
        }
        let mut shown = app.world_mut().resource_mut::<Messages<DamagePopup>>();
        shown.drain().collect()
    }

    /// An archer whose falcon has a clip that strikes after 400 ms, and a monster 110 units
    /// off: the falcon and the monster.
    fn hunt() -> (App, Entity, Entity) {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AssetPlugin::default()))
            .init_resource::<Time>()
            .init_resource::<NetworkEntities>()
            .add_message::<FalconStrike>()
            .add_message::<DamagePopup>()
            .add_systems(Update, (send, fly).chain());
        let world = app.world_mut();
        let there = GlobalTransform::from_xyz(0.0, 0.0, 110.0);
        let monster = (NetworkId(MONSTER), RemoteEntity::Monster, there);
        let monster = world.spawn(monster).id();
        let archer = world.spawn((Player, GlobalTransform::IDENTITY)).id();
        let falcon = Falcon {
            at: Vec3::INFINITY,
            facing: Quat::IDENTITY,
            order: None,
            impact: None,
        };
        let falcon = (falcon, Transform::default(), ChildOf(archer));
        let falcon = world.spawn(falcon).id();
        let strike = AnimationLibraryEntry {
            group: "default".into(),
            anim_type: ANIM_TYPE_ATTACKS[0],
            label: String::new(),
            node: AnimationNodeIndex::new(1),
            events: vec![AnimEvent {
                key_time: 400,
                typ: ANIM_EVENT_HIT,
                ..default()
            }],
        };
        let library = AnimationLibrary {
            entries: vec![strike],
        };
        world.spawn((AnimationPlayer::default(), library, ChildOf(falcon)));
        let buff = BuffInstance {
            codename: "SKILL_CH_BOW_CALL_B".into(),
            timer: Timer::from_seconds(456.0, TimerMode::Once),
            loop_effects: vec![falcon],
            icon: None,
            instance_id: Some(CALL),
            skill_id: None,
            partner: None,
        };
        world.entity_mut(archer).insert(ActiveBuffs(vec![buff]));
        (app, falcon, monster)
    }

    fn blow(instance: u32) -> FalconStrike {
        FalconStrike {
            instance,
            target: MONSTER,
            damage: 255 | FalconStrike::KILLS,
        }
    }

    /// The number of a blow waits until the falcon is there, a second later, and for the
    /// moment at which its clip strikes. 5 s after the order it flies home.
    #[test]
    fn a_falcon_brings_its_blow() {
        let (mut app, falcon, monster) = hunt();
        let seat = Vec3::Y * (crate::plugins::hud::head::MAN - SITS);
        assert!(run(&mut app, 1).is_empty());
        let at = |app: &App| app.world().get::<Falcon>(falcon).unwrap().at;
        assert_eq!(at(&app), seat);
        app.world_mut().write_message(blow(CALL));
        assert!(run(&mut app, 10).is_empty());
        let shown = run(&mut app, 1);
        let shown: Vec<_> = shown
            .iter()
            .map(|blow| (blow.anchor, blow.amount, blow.set, blow.delay))
            .collect();
        assert_eq!(shown, [(monster, 255, HitcountSet::Dealt, 0.4)]);
        assert_eq!(at(&app).z, 110.0 - BEFORE);

        let mut clips = app.world_mut().query::<&mut AnimationPlayer>();
        let mut clips = clips.single_mut(app.world_mut()).unwrap();
        clips.stop_all();
        run(&mut app, 30);
        assert_eq!(at(&app).z, 110.0 - BEFORE);
        run(&mut app, 25);
        assert_eq!(at(&app), seat);
    }

    /// Who does not know the falcon sees the number at once.
    #[test]
    fn a_blow_without_a_falcon_shows_at_once() {
        let (mut app, ..) = hunt();
        app.world_mut().write_message(blow(CALL + 1));
        let shown = run(&mut app, 1);
        let shown: Vec<_> = shown.iter().map(|blow| (blow.set, blow.delay)).collect();
        assert_eq!(shown, [(HitcountSet::Other, 0.0)]);
    }
}
