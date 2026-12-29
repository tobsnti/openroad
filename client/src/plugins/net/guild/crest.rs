//! The crests of guilds and unions, as the server tells of them. Each has a number, that
//! of its guild or its union, and a revision, which is 0 where there is no crest.

use std::collections::HashMap;

use bevy::prelude::*;
use packets::agent::guild_crest::{CrestPicture, CrestUpdate};
use packets::agent::spawn_reader::GuildTag;

use super::GuildRoster;
use crate::assets::crb;

/// The crests beside the guild of a player: the numbers of the guild and of its union,
/// each as long as it has a crest.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Crests {
    pub guild: Option<u32>,
    pub union: Option<u32>,
}

impl Crests {
    /// Of the guild in a spawn record: its number, and what stands behind the nickname
    /// [F OpenVSRO, e404152d5].
    pub fn of_record(guild_id: u32, tail: &[u8; 14]) -> Self {
        let field = |at: usize| u32::from_le_bytes(std::array::from_fn(|byte| tail[at + byte]));
        Self {
            guild: worn(guild_id, field(0)),
            union: worn(field(4), field(8)),
        }
    }
}

/// The number, if there is a crest.
pub fn worn(number: u32, revision: u32) -> Option<u32> {
    (revision != 0).then_some(number)
}

/// The pictures of the crests, by the numbers of the guilds and of the unions.
#[derive(Resource, Default)]
pub struct CrestPictures {
    guilds: HashMap<u32, Handle<Image>>,
    unions: HashMap<u32, Handle<Image>>,
}

impl CrestPictures {
    /// The picture of the guild's crest and that of its union's. No other server than ours
    /// sends any.
    pub fn of(&self, crests: Crests) -> [Option<&Handle<Image>>; 2] {
        let guild = crests.guild.and_then(|number| self.guilds.get(&number));
        let union = crests.union.and_then(|number| self.unions.get(&number));
        [guild, union]
    }
}

impl GuildRoster {
    /// The crests of the guild of this name. The record knows the player's own guild and its
    /// union better than `seen`, which is what one of the guild wore when he came in sight.
    pub fn crests(&self, guild: &str, seen: Crests) -> Crests {
        let own = self.data.as_ref().filter(|own| own.name == guild);
        let union = self.union.as_ref();
        let allied = union.filter(|union| union.guilds.iter().any(|ally| ally.name == guild));
        let left = |number| union.is_some_and(|union| union.union_id == number);
        Crests {
            guild: match own {
                Some(own) => worn(own.guild_id, own.crest),
                None => seen.guild,
            },
            union: match allied {
                Some(union) => worn(union.union_id, union.crest),
                None if own.is_some() => None,
                None => seen.union.filter(|number| !left(*number)),
            },
        }
    }
}

/// 0x3257: what a crest looks like, or that a guild or a union has another one or none.
pub fn on_crest_updates(
    mut updates: MessageReader<CrestUpdate>,
    mut pictures: ResMut<CrestPictures>,
    mut images: ResMut<Assets<Image>>,
    mut roster: ResMut<GuildRoster>,
    mut players: Query<(&GuildTag, &mut Crests)>,
) {
    for update in updates.read() {
        match update {
            CrestUpdate::GuildPicture { guild_id, picture } => {
                let picture = images.add(image(picture));
                pictures.guilds.insert(*guild_id, picture);
            }
            CrestUpdate::UnionPicture { union_id, picture } => {
                let picture = images.add(image(picture));
                pictures.unions.insert(*union_id, picture);
            }
            CrestUpdate::Guild {
                guild_id,
                guild_name,
                revision,
            } => {
                for (tag, mut crests) in &mut players {
                    if tag.name == *guild_name {
                        crests.guild = worn(*guild_id, *revision);
                    }
                }
                let own = roster.data.as_mut();
                if let Some(own) = own.filter(|own| own.guild_id == *guild_id) {
                    own.crest = *revision;
                }
            }
            CrestUpdate::Union {
                union_id,
                guild_names,
                revision,
            } => {
                for (tag, mut crests) in &mut players {
                    if guild_names.contains(&tag.name) {
                        crests.union = worn(*union_id, *revision);
                    }
                }
                let own = roster.union.as_mut();
                if let Some(own) = own.filter(|own| own.union_id == *union_id) {
                    own.crest = *revision;
                }
            }
        }
    }
}

fn image(picture: &CrestPicture) -> Image {
    let crest = crb::decode(picture).expect("a picture has the length of a crest");
    crest.to_image()
}

#[cfg(test)]
pub(crate) mod tests {
    use packets::agent::guild_union::UnionData;

    use super::super::tests::{app, record};
    use super::super::union::tests::guild;
    use super::*;

    /// Of the crest of this guild and of no other.
    pub fn picture_of(guild: u32) -> CrestPictures {
        CrestPictures {
            guilds: [(guild, Handle::default())].into(),
            ..default()
        }
    }

    /// Of the crests of this guild and of this union.
    pub fn pictures_of(guild: (u32, Handle<Image>), union: (u32, Handle<Image>)) -> CrestPictures {
        CrestPictures {
            guilds: [guild].into(),
            unions: [union].into(),
        }
    }

    fn player(app: &mut App, guild: &str, crests: Crests) -> Entity {
        let tag = GuildTag {
            name: guild.into(),
            granted_nick: String::new(),
        };
        app.world_mut().spawn((tag, crests)).id()
    }

    fn told(app: &mut App, update: CrestUpdate) {
        app.world_mut().write_message(update);
        app.update();
    }

    #[test]
    fn a_new_crest_is_worn_by_its_whole_guild() {
        let mut app = app();
        let red = player(&mut app, "Red", Crests::default());
        let other = Crests {
            guild: Some(8),
            union: None,
        };
        let blue = player(&mut app, "Blue", other);
        let new = |revision| CrestUpdate::Guild {
            guild_id: 7,
            guild_name: "Red".into(),
            revision,
        };
        told(&mut app, new(3));
        let crest = |app: &App, player| app.world().get::<Crests>(player).unwrap().guild;
        assert_eq!(crest(&app, red), Some(7));
        assert_eq!(crest(&app, blue), Some(8));
        told(&mut app, new(0));
        assert_eq!(crest(&app, red), None);
    }

    #[test]
    fn the_record_follows_its_crests_and_knows_who_left_the_union() {
        let mut app = app();
        app.insert_resource(GuildRoster {
            data: Some(record(5, vec![])),
            union: Some(UnionData {
                union_id: 4,
                crest: 0,
                master_guild: 42,
                guilds: vec![guild(42, "Wanderers", 5), guild(7, "Red", 5)],
            }),
            ..default()
        });
        let red = player(&mut app, "Red", Crests::default());
        told(
            &mut app,
            CrestUpdate::Guild {
                guild_id: 42,
                guild_name: "Wanderers".into(),
                revision: 2,
            },
        );
        told(
            &mut app,
            CrestUpdate::Union {
                union_id: 4,
                guild_names: vec!["Wanderers".into(), "Red".into()],
                revision: 1,
            },
        );
        let seen = *app.world().get::<Crests>(red).unwrap();
        assert_eq!(seen.union, Some(4));
        let mut roster = app.world_mut().resource_mut::<GuildRoster>();
        let own = Crests {
            guild: Some(42),
            union: Some(4),
        };
        assert_eq!(roster.crests("Wanderers", Crests::default()), own);
        assert_eq!(roster.crests("Red", seen), seen);
        roster.union.as_mut().unwrap().guilds.pop();
        assert_eq!(roster.crests("Red", seen).union, None);
    }

    #[test]
    fn a_crest_is_drawn_once_its_picture_is_there() {
        let mut app = app();
        let crests = Crests {
            guild: Some(7),
            union: Some(7),
        };
        let shown = |app: &App| {
            let pictures = app.world().resource::<CrestPictures>();
            pictures.of(crests).map(|picture| picture.cloned())
        };
        assert_eq!(shown(&app), [None, None]);
        let drawn = |color| CrestUpdate::GuildPicture {
            guild_id: 7,
            picture: [color; 256],
        };
        told(&mut app, drawn(1));
        let [first, union] = shown(&app);
        assert!(first.is_some() && union.is_none());
        told(&mut app, drawn(2));
        assert_ne!(shown(&app)[0], first);
    }
}
