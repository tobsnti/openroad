//! The capes of the free battle: which one each character wears, what is seen
//! of it, and the player's own change.
//!
//! A character that comes into view brings its cape in its record, the own one
//! in CHARACTER_DATA (`scenes/game_scene.rs`). 0x3041 begins a change, 0x3042
//! breaks it off and 0xB516 ends it, each for everyone who sees the character.
//! The panel (`hud/free_pvp.rs`) only draws [`CapeWish`] and raises a
//! [`CapeOrder`]; `hud/change_bar.rs` shows how long a change still takes.
//!
//! No frame of these packets is captured. What happens here is as the original
//! client does it [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;

use packets::agent::cape::{
    cape_error, Cape, CapeRequest, CapeResponse, OutfitChangeBegin, OutfitChangeCancel,
    OUTFIT_CAPE, OUTFIT_KIND_CAPE,
};

use crate::assets::textdata::characterdata::CharacterDataRow;
use crate::commands::outfit::Worn;
use crate::commands::SkeletonBinding;
use crate::net::out::NetOut;
use crate::plugins::combat::Fallen;
use crate::plugins::dynamic_resource_loader::{
    MirroredResource, PendingItemAttachment, UnloadedResource,
};
use crate::plugins::error_text::Refusal;
use crate::plugins::hud::death::PlayerDeath;
use crate::plugins::hud::inventory::model::{body_wrapper, remove_attached_item};
use crate::plugins::hud::system_message::model::SystemMessageLog;
use crate::plugins::net::entities::NetworkEntities;
use crate::plugins::player::Player;
use crate::plugins::textdata::Tables;
use crate::scenes::SceneState;

/// The cape a character wears. Who wears none has no such component.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct WornCape(pub Cape);

/// Whom the player may attack: who lives and wears another cape than it, or yellow like it
/// [F OpenVSRO, e404152d5]. That a foe is of its party or in a town, the server says.
#[derive(SystemParam)]
pub struct Foes<'w, 's> {
    own: Query<'w, 's, &'static WornCape, With<Player>>,
    others: Query<'w, 's, &'static WornCape, (Without<Player>, Without<Fallen>)>,
}

impl Foes<'_, '_> {
    pub fn contains(&self, who: Entity) -> bool {
        match (self.own.single(), self.others.get(who)) {
            (Ok(own), Ok(other)) => own != other || own.0 == Cape::Yellow,
            _ => false,
        }
    }
}

/// A character is changing its cape or its job suit.
#[derive(Component, Debug)]
pub struct OutfitChange {
    pub left: Timer,
    /// The cape it puts on. Only the own player is known to.
    to: Option<Cape>,
}

impl OutfitChange {
    pub fn new(seconds: u8, to: Option<Cape>) -> Self {
        let left = Timer::from_seconds(f32::from(seconds), TimerMode::Once);
        Self { left, to }
    }
}

/// Whether the cape of this player is cut for a man. Every player has one, so
/// that it can put on a cape whenever it likes.
#[derive(Component, Clone, Copy, Debug)]
pub struct CapeCut {
    man: bool,
}

impl CapeCut {
    pub fn of(character: &CharacterDataRow) -> Self {
        let man = character.gender() != Some("Woman");
        Self { man }
    }

    /// The models are those `charactervisualchange.txt` hangs on
    /// `SYSTEM_FREEPVP_*`, the same for both races.
    fn model(self, cape: Cape) -> String {
        let who = if self.man { "man" } else { "woman" };
        let letter = match cape {
            Cape::Red => 'c',
            Cape::Gray => 'd',
            Cape::Blue => 'a',
            Cape::White => 'b',
            Cape::Yellow => 'e',
        };
        format!("data://res/item/china/{who}_item/frpvp_voucher_{letter}.bsr")
    }
}

/// A click on the panel: on a cape, or with `None` on its button below them.
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapeOrder(pub Option<Cape>);

/// The player's own change, from its click to the server's last word.
#[derive(Resource, Default, Debug, PartialEq, Eq)]
pub struct CapeWish {
    asked: Option<Cape>,
    /// It asked to take its cape off, and no change ran then.
    taking_off: bool,
    /// The panel takes no click on a cape until the server has answered.
    pub locked: bool,
}

impl CapeWish {
    /// The request an order makes, or why it makes none.
    fn order(
        &mut self,
        order: Option<Cape>,
        worn: Option<Cape>,
        changing: bool,
    ) -> Result<CapeRequest, Refusal> {
        if let Some(cape) = order.filter(|cape| worn != Some(*cape)) {
            if changing {
                return Err(Refusal::Cape(cape_error::JOB_STATE));
            }
            self.asked = Some(cape);
            self.locked = true;
            return Ok(CapeRequest { cape: cape as u8 });
        }
        if worn.is_none() && self.asked.is_none() && !self.taking_off {
            return Err(Refusal::Cape(cape_error::OFF));
        }
        self.asked = None;
        self.taking_off |= !changing;
        self.locked = true;
        Ok(CapeRequest { cape: 0 })
    }

    /// The text for a change of the cape that is broken off, and its English.
    /// The first one says the opposite of what happened, in the original too.
    fn broken_off(&self, worn: Option<Cape>) -> (&'static str, &'static str) {
        if self.taking_off {
            let text = "You have exited the Free PvP mode.";
            ("UIIT_MGS_ERR_FRPVP_OFF_CANCEL", text)
        } else if worn.is_some() {
            let text = "Team change cancelled.";
            ("UIIT_MGS_ERR_FRPVP_CANCEL_CHANGE_TEAM", text)
        } else {
            let text = "Free PvP mode change aborted.";
            ("UIIT_MGS_ERR_FRPVP_ON_CANCEL", text)
        }
    }
}

/// What the dead read, whatever they click.
const DEAD: (&str, &str) = (
    "UIIT_MGS_ERR_CHAR_DEATH_CANT_ANITHING",
    "Cannot take this action while character is dead.",
);
const STRIP_CANCEL: (&str, &str) = ("UIIT_MSG_STRIP_CANCEL", "Unequiping item cancelled.");

#[allow(clippy::too_many_arguments)]
fn on_order(
    mut orders: MessageReader<CapeOrder>,
    player: Query<(Option<&WornCape>, Has<OutfitChange>), With<Player>>,
    death: Res<PlayerDeath>,
    tables: Res<Tables>,
    out: NetOut,
    mut wish: ResMut<CapeWish>,
    mut log: ResMut<SystemMessageLog>,
    mut refusals: MessageWriter<Refusal>,
) {
    for CapeOrder(order) in orders.read() {
        let Ok((worn, changing)) = player.single() else {
            continue;
        };
        if death.dead {
            log.tell(tables.ui_strings.get_or(DEAD.0, DEAD.1));
            continue;
        }
        match wish.order(*order, worn.map(|worn| worn.0), changing) {
            Ok(request) => {
                out.send(request);
            }
            Err(refusal) => {
                refusals.write(refusal);
            }
        }
    }
}

/// 0x3041 — a character begins to change.
fn on_begin(
    mut begins: MessageReader<OutfitChangeBegin>,
    index: Res<NetworkEntities>,
    player: Query<(), With<Player>>,
    wish: Res<CapeWish>,
    mut commands: Commands,
) {
    for begin in begins.read().filter(|begin| begin.kind == OUTFIT_KIND_CAPE) {
        let Some(who) = index.get(begin.unique_id) else {
            continue;
        };
        let own_cape = begin.outfit == OUTFIT_CAPE && player.contains(who);
        let to = wish.asked.filter(|_| own_cape);
        let change = OutfitChange::new(begin.seconds, to);
        commands.entity(who).try_insert(change);
    }
}

/// 0x3042 — a character breaks its change off.
fn on_cancel(
    mut cancels: MessageReader<OutfitChangeCancel>,
    index: Res<NetworkEntities>,
    player: Query<Option<&WornCape>, With<Player>>,
    tables: Res<Tables>,
    mut wish: ResMut<CapeWish>,
    mut log: ResMut<SystemMessageLog>,
    mut commands: Commands,
) {
    for cancel in cancels.read() {
        let Some(who) = index.get(cancel.unique_id) else {
            continue;
        };
        commands.entity(who).try_remove::<OutfitChange>();
        let Ok(worn) = player.get(who) else {
            continue;
        };
        let (key, text) = match cancel.kind {
            OUTFIT_KIND_CAPE => wish.broken_off(worn.map(|worn| worn.0)),
            _ => STRIP_CANCEL,
        };
        log.tell(tables.ui_strings.get_or(key, text));
        *wish = CapeWish::default();
    }
}

/// 0xB516 — a character wears its new cape or none, or the player may not
/// change.
fn on_answer(
    mut answers: MessageReader<CapeResponse>,
    index: Res<NetworkEntities>,
    player: Query<(), With<Player>>,
    mut wish: ResMut<CapeWish>,
    mut refusals: MessageWriter<Refusal>,
    mut commands: Commands,
) {
    for answer in answers.read() {
        match *answer {
            CapeResponse::Worn { unique_id, cape } => {
                let Some(who) = index.get(unique_id) else {
                    continue;
                };
                wear(&mut commands, who, cape);
                commands.entity(who).try_remove::<OutfitChange>();
                if player.contains(who) {
                    *wish = CapeWish::default();
                }
            }
            CapeResponse::Refused { code } => {
                refusals.write(Refusal::Cape(code));
                *wish = CapeWish::default();
            }
        }
    }
}

/// Gives a character the cape of a wire byte, or takes its cape off.
pub fn wear(commands: &mut Commands, who: Entity, cape: u8) {
    let mut who = commands.entity(who);
    match Cape::from_wire(cape) {
        Some(cape) => who.try_insert(WornCape(cape)),
        None => who.try_remove::<WornCape>(),
    };
}

/// A change is over when its time is, whatever the server says.
fn run_out(
    time: Res<Time>,
    mut changes: Query<(Entity, &mut OutfitChange)>,
    mut commands: Commands,
) {
    for (who, mut change) in changes.iter_mut() {
        if change.left.tick(time.delta()).is_finished() {
            commands.entity(who).try_remove::<OutfitChange>();
        }
    }
}

/// What is seen of a cape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sign {
    Worn(Cape),
    /// The own player puts it on, and what it wore until then is not seen.
    Change(Cape),
}

impl Sign {
    fn of(worn: Option<&WornCape>, change: Option<&OutfitChange>) -> Option<Self> {
        let puts_on = change.and_then(|change| change.to).map(Self::Change);
        puts_on.or(worn.map(|worn| Self::Worn(worn.0)))
    }

    /// Its rows in `skilleffect.txt`.
    fn codename(self) -> String {
        let (change, cape) = match self {
            Self::Worn(cape) => ("", cape),
            Self::Change(cape) => ("CHANGE_", cape),
        };
        let color = match cape {
            Cape::Red => "RED",
            Cape::Gray => "GRAY",
            Cape::Blue => "BLUE",
            Cape::White => "WHITE",
            Cape::Yellow => "YELLOW",
        };
        format!("SYSTEM_FREEPVP_{change}{color}")
    }
}

/// The sign a character shows now.
#[derive(Component)]
struct ShownCape(Sign);

/// A glow of a sign, a child of its character.
#[derive(Component)]
struct CapeGlow;

type Caped<'a> = (
    Entity,
    &'a CapeCut,
    Option<&'a WornCape>,
    Option<&'a OutfitChange>,
    Option<&'a ShownCape>,
    Has<MirroredResource>,
);

/// The cape hangs on the body, and its glow stands with the character.
#[allow(clippy::too_many_arguments)]
fn show_capes(
    characters: Query<Caped>,
    children: Query<&Children>,
    bodies: Query<(), With<SkeletonBinding>>,
    pending: Query<(Entity, &PendingItemAttachment, &ChildOf)>,
    glows: Query<(Entity, &ChildOf), With<CapeGlow>>,
    tables: Res<Tables>,
    asset_server: Res<AssetServer>,
    mut commands: Commands,
) {
    for (who, cut, worn, change, shown, mirrored) in characters.iter() {
        let sign = Sign::of(worn, change);
        let shown = shown.map(|shown| shown.0);
        if sign == shown {
            continue;
        }
        // Until its body is there, nothing can hang on it.
        let Some(body) = body_wrapper(&children, &bodies, who) else {
            continue;
        };
        if let Some(Sign::Worn(cape)) = shown {
            let model = asset_server.load(cut.model(cape));
            remove_attached_item(&mut commands, &pending, who, body, model);
        }
        for (glow, _) in glows.iter().filter(|(_, at)| at.parent() == who) {
            commands.entity(glow).try_despawn();
        }
        let Some(sign) = sign else {
            commands.entity(who).try_remove::<ShownCape>();
            continue;
        };
        commands.entity(who).try_insert(ShownCape(sign));
        if let Sign::Worn(cape) = sign {
            commands.spawn((
                Name::from("cape"),
                PendingItemAttachment(asset_server.load(cut.model(cape))),
                Worn::Cape,
                ChildOf(who),
            ));
        }
        let rows = tables.skill_effects.get(&sign.codename());
        for row in rows.into_iter().flat_map(|rows| &rows.emissions) {
            let mut glow = commands.spawn((
                Name::from("cape glow"),
                CapeGlow,
                UnloadedResource(asset_server.load(format!("data://{}", row.efp_path))),
                Transform::from_translation(row.start_offset),
                Visibility::default(),
                ChildOf(who),
            ));
            if mirrored {
                glow.insert(MirroredResource);
            }
        }
    }
}

pub struct CapesPlugin;

impl Plugin for CapesPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CapeWish>()
            .add_message::<CapeOrder>()
            .add_systems(
                OnExit(SceneState::GameWorld),
                |mut wish: ResMut<CapeWish>| {
                    *wish = CapeWish::default();
                },
            )
            .add_systems(
                Update,
                (
                    on_order, on_begin, on_cancel, on_answer, run_out, show_capes,
                )
                    .chain()
                    .run_if(in_state(SceneState::GameWorld)),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::bsr::resource::SroResource;
    use crate::plugins::net::entities::{NetworkEntitiesPlugin, NetworkId};
    use bevy::state::app::StatesPlugin;

    #[test]
    fn a_click_asks_for_a_cape_or_for_none() {
        let refused = |code| Err(Refusal::Cape(code));
        let asks = |cape| Ok(CapeRequest { cape });
        let (red, blue) = (Some(Cape::Red), Some(Cape::Blue));

        let mut wish = CapeWish::default();
        assert_eq!(wish.order(None, None, false), refused(cape_error::OFF));
        assert_eq!(wish.order(red, None, true), refused(cape_error::JOB_STATE));
        assert_eq!(wish, CapeWish::default());

        // the first cape, called off
        assert_eq!(wish.order(red, None, false), asks(1));
        assert!(wish.locked);
        assert_eq!(wish.order(None, None, true), asks(0));
        assert_eq!(wish.broken_off(None).0, "UIIT_MGS_ERR_FRPVP_ON_CANCEL");

        // another one, called off
        let mut wish = CapeWish::default();
        assert_eq!(wish.order(blue, red, false), asks(3));
        let key = "UIIT_MGS_ERR_FRPVP_CANCEL_CHANGE_TEAM";
        assert_eq!(wish.broken_off(red).0, key);

        // a click on the worn one takes it off, like the button
        for order in [red, None] {
            let mut wish = CapeWish::default();
            assert_eq!(wish.order(order, red, false), asks(0));
            assert_eq!(wish.broken_off(red).0, "UIIT_MGS_ERR_FRPVP_OFF_CANCEL");
        }
    }

    #[test]
    fn a_cape_is_put_on_hung_on_the_body_and_taken_off() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            StatesPlugin,
            AssetPlugin::default(),
            NetworkEntitiesPlugin,
            CapesPlugin,
        ))
        .insert_state(SceneState::GameWorld)
        .init_asset::<SroResource>()
        .init_resource::<Tables>()
        .init_resource::<PlayerDeath>()
        .init_resource::<SystemMessageLog>()
        .add_message::<Refusal>()
        .add_message::<OutfitChangeBegin>()
        .add_message::<OutfitChangeCancel>()
        .add_message::<CapeResponse>();
        let (unique_id, kind) = (7, OUTFIT_KIND_CAPE);
        let who = (NetworkId(unique_id), CapeCut { man: true });
        let who = app.world_mut().spawn(who).id();
        let body = SkeletonBinding {
            bones: default(),
            bind_poses: default(),
        };
        app.world_mut().spawn((body, ChildOf(who)));
        let changes = |app: &App| app.world().get::<OutfitChange>(who).is_some();
        let capes = |app: &mut App| {
            let mut hung = app.world_mut().query::<&PendingItemAttachment>();
            let worn = app.world().get::<WornCape>(who).map(|worn| worn.0);
            (worn, hung.iter(app.world()).count())
        };
        let begins = OutfitChangeBegin {
            unique_id,
            kind,
            outfit: OUTFIT_CAPE,
            seconds: 10,
        };

        app.world_mut().write_message(begins.clone());
        app.update();
        assert!(changes(&app));
        let broken_off = OutfitChangeCancel { unique_id, kind };
        app.world_mut().write_message(broken_off);
        app.update();
        assert!(!changes(&app));

        app.world_mut().write_message(begins);
        app.update();
        let worn = |cape| CapeResponse::Worn { unique_id, cape };
        app.world_mut().write_message(worn(Cape::Blue as u8));
        app.update();
        assert!(!changes(&app));
        assert_eq!(capes(&mut app), (Some(Cape::Blue), 1));
        app.world_mut().write_message(worn(0));
        app.update();
        assert_eq!(capes(&mut app), (None, 0));
    }
}
