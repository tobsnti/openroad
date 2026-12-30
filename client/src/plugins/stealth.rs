//! What the player sees of who is hidden: a game master, a rogue in stealth or whom a wizard
//! made invisible. The server goes on telling about them, and each client decides by itself
//! whether to draw them [F OpenVSRO, e404152d5].

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use packets::agent::prelude::{
    BODY_STATE_GM_INVISIBLE, BODY_STATE_INVISIBLE, BODY_STATE_STEALTH,
};

use crate::assets::textdata::skilldata::{SkillDataRow, Veil};
use crate::plugins::gm::GmState;
use crate::plugins::net::entities::{BodyState, DisplayName};
use crate::plugins::net::party::PartyRoster;
use crate::plugins::player::Player;
use crate::plugins::skills::status::ActiveBuffs;
use crate::plugins::textdata::Tables;

/// How much the player sees of a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Whole,
    /// It is translucent.
    Ghost,
    /// It is as good as not there: not drawn, without a name, and no click finds it.
    Nothing,
}

#[derive(SystemParam)]
pub struct Stealth<'w, 's> {
    gm: Res<'w, GmState>,
    party: Res<'w, PartyRoster>,
    tables: Res<'w, Tables>,
    own: Query<'w, 's, (&'static GlobalTransform, Option<&'static ActiveBuffs>), With<Player>>,
    others: Query<'w, 's, Other, Without<Player>>,
}

type Other = (
    &'static BodyState,
    &'static GlobalTransform,
    Option<&'static DisplayName>,
    Option<&'static ActiveBuffs>,
);

/// Whether a character in this state hides by a skill.
pub fn hides(body: BodyState) -> bool {
    matches!(body.0, BODY_STATE_STEALTH | BODY_STATE_INVISIBLE)
}

impl Stealth<'_, '_> {
    /// Only another game master sees one who is invisible. Who hides by a skill is seen by its
    /// party, by who can detect it from where he stands, and by all once a skill on it shows it
    /// [F OpenVSRO, e404152d5].
    pub fn look(&self, who: Entity) -> Look {
        let Ok((body, at, name, buffs)) = self.others.get(who) else {
            return Look::Whole;
        };
        let is_seen = if body.0 == BODY_STATE_GM_INVISIBLE {
            self.gm.is_gm
        } else {
            let hiding = buffs.filter(|_| hides(*body));
            let Some((_, veil)) = self.veils(hiding, "hide").next() else {
                return Look::Whole;
            };
            let mut shown = self.veils(buffs, "dttp");
            self.is_comrade(name)
                || shown.any(|(_, shows)| shows.covers(veil))
                || self.detects(veil, at.translation())
        };
        if is_seen {
            Look::Ghost
        } else {
            Look::Nothing
        }
    }

    fn is_comrade(&self, name: Option<&DisplayName>) -> bool {
        let name = name.map(|name| name.0.as_str());
        let mut members = self.party.members.iter();
        name.is_some() && members.any(|member| member.name.as_deref() == name)
    }

    /// Whether the player sees through `veil` at `at`: as far as the skill says.
    fn detects(&self, veil: Veil, at: Vec3) -> bool {
        self.own.single().is_ok_and(|(own, buffs)| {
            self.veils(buffs, "dtt").any(|(row, sees)| {
                let reach = match row.param("efr") {
                    Some(&[2, 1, reach, ..]) => reach as f32,
                    _ => f32::INFINITY,
                };
                sees.covers(veil) && own.translation().distance(at) <= reach
            })
        })
    }

    /// The veils that `buffs` have under `key`, see [`SkillDataRow::veil`].
    fn veils<'a>(
        &'a self,
        buffs: Option<&'a ActiveBuffs>,
        key: &'a str,
    ) -> impl Iterator<Item = (&'a SkillDataRow, Veil)> {
        let buffs = buffs.into_iter().flat_map(|buffs| &buffs.0);
        buffs.filter_map(move |buff| {
            let row = self.tables.skill_data.get(&(buff.skill_id? as i32))?;
            Some((row, row.veil(key)?))
        })
    }
}
