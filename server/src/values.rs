//! Attack, defence, hit and parry: the part of a character's values (0x303D)
//! that its level, STR, INT, masteries and worn items give, by the rules of
//! the original server (re-team reading of its GameServer, 2026-12-14; studio
//! decision 0025 E8) [V original server]. Each worn item adds its PD, MD,
//! PDStr, MDInt, ER, HR and attack; a weapon also replaces the share of STR
//! and INT that bare hands attack with by its own PAStr and MAInt, and its
//! mastery grows the physical attack. The sums stay single-precision; only
//! that growth is reckoned in double and rounded once, and each field of the
//! frame is truncated.
//!
//! An item gives of each of its itemdata columns what its variance and its plus
//! make of it ([`stat_value`](sro_textdata::itemdata::ItemDataRow::stat_value)).
//! Every column is summed over every worn item; in the
//! user's itemdata (8650 equipment rows) only armour has ER, only armour and
//! shields have PD, MD, PDStr and MDInt, and only weapons have HR and attack,
//! and no plus raises ER or HR. A blue value raises the ER or HR of the item it is on by
//! some percent; the other blue values are [`Boosts`] ([`crate::blue`]).
//!
//! Against 22 captured pairs of 0x3013 and the 0x303D after it, these rules
//! give hit, parry and defence (22 of 22) and the attack without a weapon that
//! counts (5 of 5) [V capture, peer vSRO]; six of the parries also take a blue
//! value or a passive skill, which this server does not have yet. In 12 of the
//! pairs armour or a shield has a plus, and without what it adds none of their
//! defences is right; in 12 armour or a weapon has a variance, and without it
//! none of these has both the hit and the defences right. With a weapon, the attack the peer server sent differs
//! from what the rules give with the user's itemdata; why is [U]. This server
//! reckons with the user's data (ADR 0009).

use packets::agent::ingame::{CharacterStatsUpdate, EntityBarsUpdate, BARS_FLAG_HP, BARS_FLAG_MP};
use packets::Packet;
use sro_textdata::itemdata::StatRange;
use sro_textdata::leveldata::max_hp_or_mp;

use crate::blue;
use crate::boosts::{Boosts, Value};
use crate::durability::is_broken;
use crate::refdata::RefData;
use crate::sets;
use crate::store::{Character, Item};
use crate::world::World;

/// The inventory slot of the weapon, where the vSRO server's 0x3013 lists it
/// (24 characters with a weapon, all in slot 6) [V capture, peer vSRO].
pub(crate) const WEAPON_SLOT: u8 = 6;

/// And that of the shield.
pub(crate) const SHIELD_SLOT: u8 = 7;

/// Hit and parry before the items: 10 plus the level [V original server].
const HIT_AND_PARRY_BASE: f32 = 10.0;

/// The percent of STR (physical) and of INT (magical) bare hands attack with,
/// least and most [V original server].
const BARE_PHY_PERCENT: (f32, f32) = (30.6, 34.2);
const BARE_MAG_PERCENT: (f32, f32) = (49.0, 54.8);

/// A weapon's PAStr and MAInt and an armour's PDStr and MDInt are thousandths
/// of STR or INT [V original server].
const THOUSANDTHS: f32 = 1000.0;

/// The values the frame carries besides HP, MP, STR and INT, and CHR.
#[derive(Debug, PartialEq)]
pub(crate) struct Values {
    /// Not truncated: the frame truncates it.
    pub phy_attack: (f32, f32),
    /// The physical attack before the weapon's mastery grows it, which a hit
    /// takes whole and grows by its own skill's (`features/combat/damage.rs`).
    pub phy_base: (f32, f32),
    /// Not truncated either, and no weapon's mastery grows it.
    pub mag_attack: (f32, f32),
    /// Not truncated either: a hit on the character takes them whole.
    pub phy_defense: f32,
    pub mag_defense: f32,
    pub hit: u16,
    pub parry: u16,
    /// The items' CHR and what blue values add to it, truncated, which only a hit uses.
    pub critical: u16,
    /// What only a hit on the character uses: the items' absorption, in
    /// percent, and the shield's BR. That they add up as the rest does is [S].
    pub phy_absorption: f32,
    pub mag_absorption: f32,
    pub block: i32,
}

/// What the worn items add up to.
#[derive(Default)]
struct Worn {
    phy_defense: f32,
    mag_defense: f32,
    /// PDStr and MDInt, in thousandths.
    phy_defense_str: f32,
    mag_defense_int: f32,
    hit: f32,
    parry: f32,
    critical: f32,
    phy_absorption: f32,
    mag_absorption: f32,
    block: f32,
    phy_attack: (f32, f32),
    mag_attack: (f32, f32),
    weapon: Option<Weapon>,
}

/// The weapon's type (TypeID4), whose basic attack names its masteries, and
/// the percent of STR and INT it attacks with: its PAStr and MAInt, which the
/// original loads as thousandths and sets as percent.
struct Weapon {
    kind: u32,
    phy_percent: (f32, f32),
    mag_percent: (f32, f32),
}

/// The values of a character of `level` with STR and INT `stats`,
/// `masteries` (id, level) and the worn `equipment`.
/// With a weapon, its physical attack, and not its magical one, grows with
/// the weapon's mastery ([`mastery_factor`]), and with it what `boosts` adds
/// [F OpenVSRO, e404152d5].
pub(crate) fn of(
    level: u8,
    stats: (u16, u16),
    masteries: &[(u32, u8)],
    equipment: &[Item],
    boosts: &Boosts,
    refdata: &RefData,
) -> Values {
    let worn = worn(equipment, refdata);
    let (strength, intellect) = (f32::from(stats.0), f32::from(stats.1));
    let (phy_percent, mag_percent, factor) = match &worn.weapon {
        Some(w) => (
            w.phy_percent,
            w.mag_percent,
            mastery_factor(masteries, refdata, w.kind),
        ),
        None => (BARE_PHY_PERCENT, BARE_MAG_PERCENT, 1.0),
    };
    let attack = |value, flat: (f32, f32), stat: f32, percent: (f32, f32)| {
        (
            boosts.on(value, flat.0 + stat * percent.0 / 100.0),
            boosts.on(value, flat.1 + stat * percent.1 / 100.0),
        )
    };
    let phy = attack(Value::PhyAttack, worn.phy_attack, strength, phy_percent);
    let mag = attack(Value::MagAttack, worn.mag_attack, intellect, mag_percent);
    let phy_defense = worn.phy_defense + strength * worn.phy_defense_str / THOUSANDTHS;
    let mag_defense = worn.mag_defense + intellect * worn.mag_defense_int / THOUSANDTHS;
    let base = HIT_AND_PARRY_BASE + f32::from(level);
    Values {
        phy_attack: (grown(phy.0, factor), grown(phy.1, factor)),
        phy_base: phy,
        mag_attack: mag,
        phy_defense: boosts.on(Value::PhyDefense, phy_defense),
        mag_defense: boosts.on(Value::MagDefense, mag_defense),
        hit: boosts.on(Value::Hit, base + worn.hit) as u16,
        parry: boosts.on(Value::Parry, base + worn.parry) as u16,
        critical: boosts.on(Value::Critical, worn.critical) as u16,
        phy_absorption: worn.phy_absorption,
        mag_absorption: worn.mag_absorption,
        block: worn.block as i32,
    }
}

/// The STR and INT of `c` with `boosts`, which all but learning a skill goes by.
pub(crate) fn stats(c: &Character, boosts: &Boosts) -> (u16, u16) {
    let on = |value, stat| boosts.on(value, f32::from(stat)) as u16;
    (
        on(Value::Strength, c.strength),
        on(Value::Intellect, c.intellect),
    )
}

/// The maximum HP and MP of `c` ([`max_hp_or_mp`]) with `boosts`.
pub(crate) fn maxima(c: &Character, boosts: &Boosts) -> (u32, u32) {
    let max = |stat, value| boosts.on(value, max_hp_or_mp(c.level, stat) as f32) as u32;
    let (strength, intellect) = stats(c, boosts);
    (max(strength, Value::MaxHp), max(intellect, Value::MaxMp))
}

/// The values of the character `uid`, which is in the game, now: by its level, stats,
/// masteries, items and [`Boosts`] ([`of`]).
pub(crate) fn now(world: &World, uid: u32) -> Values {
    let c = &world.player(uid).expect("it is in the game").character;
    let (boosts, refdata) = (world.boosts(uid), world.refdata());
    let stats = stats(c, &boosts);
    of(c.level, stats, &c.masteries, &c.equipment, &boosts, refdata)
}

/// The client of the character `uid`, which is in the game, is told its values
/// (0x303D). The vSRO server sends them after the entry (388 frames)
/// [V capture, peer vSRO]; without them the original client shows its HP and MP
/// as 0/0. Attack, defence, hit and parry are those it has [`now`].
pub(crate) fn tell(world: &mut World, uid: u32) {
    let player = world.player(uid).expect("it is in the game");
    let (session, c) = (player.session, &player.character);
    let boosts = world.boosts(uid);
    let (max_hp, max_mp) = maxima(c, &boosts);
    let (strength, intelligence) = stats(c, &boosts);
    let v = now(world, uid);
    let values = CharacterStatsUpdate {
        phys_attack_min: v.phy_attack.0 as u32,
        phys_attack_max: v.phy_attack.1 as u32,
        mag_attack_min: v.mag_attack.0 as u32,
        mag_attack_max: v.mag_attack.1 as u32,
        phys_defense: v.phy_defense as u16,
        mag_defense: v.mag_defense as u16,
        hit_rate: v.hit,
        parry_rate: v.parry,
        max_hp,
        max_mp,
        strength,
        intelligence,
    };
    world.send(session, Packet::CharacterStatsUpdate(values));
}

/// The STR balance of a character with `strength` whose highest level is
/// `max_level`: STR plus 16 plus 2 a level past the first, over 6/7 of 56 plus
/// 7 a level past the first, 1.2 at most.
pub(crate) fn str_balance(strength: f32, max_level: u8) -> f32 {
    let past = f32::from(max_level) - 1.0;
    let due = (past * 7.0 + 56.0) * (6.0 / 7.0);
    ((strength + 16.0 + 2.0 * past) / due).clamp(0.0, 1.2)
}

/// The INT balance of a character with `intellect` whose highest level is
/// `max_level`: INT over 4/5 of 40 plus 5 a level past the first, 1.2 at most
/// [F OpenVSRO, e404152d5].
pub(crate) fn int_balance(intellect: f32, max_level: u8) -> f32 {
    let due = ((f32::from(max_level) - 1.0) * 5.0 + 40.0) * 0.8;
    (intellect / due).clamp(0.0, 1.2)
}

/// The HP that `percent` of the weapon of the character `uid` heals, and how much less it
/// lets one threaten a monster: of the middle of the magical attack it has without the INT of
/// who holds it, times their INT balance. Bare hands do nothing [F OpenVSRO, e404152d5].
pub(crate) fn weapon_magic(world: &World, uid: u32, percent: u32) -> u32 {
    let c = &world.player(uid).expect("a player").character;
    let (_, intellect) = stats(c, &world.boosts(uid));
    let balance = int_balance(f32::from(intellect), c.max_level);
    of_weapon(
        worn(&c.equipment, world.refdata()).mag_attack,
        balance,
        percent,
    )
}

/// What `percent` of that weapon threatens a monster with: the same of its physical attack,
/// with their STR balance [F OpenVSRO, e404152d5].
pub(crate) fn weapon_threat(world: &World, uid: u32, percent: u32) -> u32 {
    let c = &world.player(uid).expect("a player").character;
    let (strength, _) = stats(c, &world.boosts(uid));
    let balance = str_balance(f32::from(strength), c.max_level);
    of_weapon(
        worn(&c.equipment, world.refdata()).phy_attack,
        balance,
        percent,
    )
}

fn of_weapon((least, most): (f32, f32), balance: f32, percent: u32) -> u32 {
    ((least + most) / 2.0 * balance * percent as f32 / 100.0) as u32
}

/// Adds `hp` and `mp` to `uid`'s, less what a state takes off them, up to its maxima, and tells
/// whoever sees it what changed, as 0x3057 from `source`.
pub(crate) fn heal(world: &mut World, uid: u32, (hp, mp): (u32, u32), source: u16) {
    if (hp, mp) == (0, 0) {
        return;
    }
    let boosts = world.boosts(uid);
    let hp = boosts.on(Value::HpRegained, hp as f32) as u32;
    let mp = boosts.on(Value::MpRegained, mp as f32) as u32;
    let c = &world.player(uid).expect("a player").character;
    let (max_hp, max_mp) = maxima(c, &boosts);
    let (has_hp, has_mp) = world.vitals_mut(uid).expect("just seen");
    let mut flag = 0;
    if raise(has_hp, hp, max_hp) {
        flag |= BARS_FLAG_HP;
    }
    if raise(has_mp, mp, max_mp) {
        flag |= BARS_FLAG_MP;
    }
    if flag != 0 {
        tell_bars(world, uid, source, flag);
    }
}

/// Takes `hp` and `mp` off `uid`, but never its last HP, and tells whoever sees it what is
/// left, as 0x3057 from `source`.
pub(crate) fn consume(world: &mut World, uid: u32, (hp, mp): (u32, u32), source: u16) {
    let (has_hp, has_mp) = world.vitals_mut(uid).expect("a player");
    let (hp, mp) = (hp.min(has_hp.saturating_sub(1)), mp.min(*has_mp));
    *has_hp -= hp;
    *has_mp -= mp;
    let mut flag = 0;
    if hp > 0 {
        flag |= BARS_FLAG_HP;
    }
    if mp > 0 {
        flag |= BARS_FLAG_MP;
    }
    if flag != 0 {
        tell_bars(world, uid, source, flag);
    }
}

/// Tells whoever sees `uid` of its HP and MP, by `flag`, as 0x3057 from `source`.
fn tell_bars(world: &mut World, uid: u32, source: u16, flag: u8) {
    let c = &world.player(uid).expect("a player").character;
    let bars = EntityBarsUpdate {
        unique_id: uid,
        source,
        flag,
        hp: (flag & BARS_FLAG_HP != 0).then_some(c.hp),
        mp: (flag & BARS_FLAG_MP != 0).then_some(c.mp),
        unknown16: None,
        bad_status: None,
        bad_status_levels: Vec::new(),
    };
    let observers = world.observers(uid);
    world.broadcast(&observers, Packet::EntityBarsUpdate(bars));
}

/// Raises `value` by `by` up to `max`; true if it changed. If it is above, since a
/// buff that raised the maximum ended, it falls to it [F OpenVSRO, e404152d5].
fn raise(value: &mut u32, by: u32, max: u32) -> bool {
    let old = *value;
    if by > 0 {
        *value = max.min(old.saturating_add(by));
    }
    *value != old
}

/// The weapon `c` holds, `None` for bare hands.
pub(crate) fn weapon(c: &Character) -> Option<u32> {
    let mut worn = c.equipment.iter();
    worn.find(|item| item.slot == WEAPON_SLOT)
        .map(|item| item.ref_id)
}

/// The physical defense that the shield of `uid` gives, 0 without one.
pub(crate) fn shield_defense(world: &World, uid: u32) -> f32 {
    let equipment = world.player(uid).map(|player| &player.character.equipment);
    let mut items = equipment.into_iter().flatten();
    let shield = items.find(|item| item.slot == SHIELD_SLOT);
    shield.map_or(0.0, |item| {
        worn(std::slice::from_ref(item), world.refdata()).phy_defense
    })
}

/// The sums over the items of `equipment`; the one in the weapon's slot is
/// the weapon. A broken item adds nothing. With a broken weapon STR and INT count
/// as with bare hands, but its mastery still grows the attack [V capture, peer
/// vSRO]. That the original lets an item of too high a level not count either is
/// not modelled [S].
fn worn(equipment: &[Item], refdata: &RefData) -> Worn {
    let mut worn = Worn::default();
    let plus = sets::plus(equipment, refdata);
    for item in equipment {
        let row = i32::try_from(item.ref_id)
            .ok()
            .and_then(|id| refdata.items().get(&id));
        let Some(row) = row else { continue };
        let broken = is_broken(item, refdata);
        let value = |stat| match row.stat_value(stat, item.variance, plus(item)) {
            Some(value) if !broken => value,
            _ => 0.0,
        };
        let raised =
            |stat, tag| value(stat) * (100 + blue::percent(item, tag, refdata)) as f32 / 100.0;
        worn.phy_defense += value(StatRange::Defense);
        worn.mag_defense += value(StatRange::MagDefense);
        worn.phy_defense_str += value(StatRange::ArmorPhyReinforce);
        worn.mag_defense_int += value(StatRange::ArmorMagReinforce);
        worn.hit += raised(StatRange::AttackRate, blue::HIT);
        worn.parry += raised(StatRange::Evasion, blue::PARRY);
        worn.critical += value(StatRange::Critical);
        worn.phy_absorption += value(StatRange::PhyAbsorb);
        worn.mag_absorption += value(StatRange::MagAbsorb);
        worn.block += value(StatRange::BlockRate);
        worn.phy_attack.0 += value(StatRange::PhyAtkMin);
        worn.phy_attack.1 += value(StatRange::PhyAtkMax);
        worn.mag_attack.0 += value(StatRange::MagAtkMin);
        worn.mag_attack.1 += value(StatRange::MagAtkMax);
        if item.slot == WEAPON_SLOT {
            let percent = |least, most| {
                let percent = |stat| value(stat) / THOUSANDTHS * 100.0;
                (percent(least), percent(most))
            };
            let (phy_percent, mag_percent) = if broken {
                (BARE_PHY_PERCENT, BARE_MAG_PERCENT)
            } else {
                (
                    percent(StatRange::PhyReinforceMin, StatRange::PhyReinforceMax),
                    percent(StatRange::MagReinforceMin, StatRange::MagReinforceMax),
                )
            };
            worn.weapon = Some(Weapon {
                kind: row.type_ids().map_or(0, |(_, _, _, tid4)| tid4),
                phy_percent,
                mag_percent,
            });
        }
    }
    worn
}

/// What a weapon of type `kind` multiplies the physical attack by: 1 plus
/// 1 % per level of the higher of the two masteries of its basic attack
/// ([`RefData::weapon_masteries`]), in double [V original server]. A mastery
/// id of 0 counts as level 1, and no basic attack of the user's data names a
/// second mastery, so a weapon whose basic attack carries 'MAAT' grows the
/// attack by 1 % at least. The original also asks that the character has that basic attack;
/// no captured 0x3013 lists one, yet the growth shows, so the server is taken
/// to hold it without sending it [S].
fn mastery_factor(masteries: &[(u32, u8)], refdata: &RefData, kind: u32) -> f64 {
    let pair = u8::try_from(kind).map(|k| refdata.weapon_masteries(k));
    let Ok(Some(pair)) = pair else {
        return 1.0;
    };
    growth(masteries, pair)
}

/// What the masteries `pair` grow an attack by, as [`mastery_factor`] says.
pub(crate) fn growth(masteries: &[(u32, u8)], (first, second): (u32, u32)) -> f64 {
    let level = |id: u32| match id {
        0 => 1,
        _ => masteries
            .iter()
            .find(|(m, _)| *m == id)
            .map_or(0, |(_, level)| *level),
    };
    1.0 + f64::from(level(first).max(level(second))) / 100.0
}

/// `attack` grown by `factor`: the product in double, rounded once to single
/// precision [V original server]. In single precision 1.05 falls short, and
/// 60 at level 5 would truncate to 62 instead of 63.
pub(crate) fn grown(attack: f32, factor: f64) -> f32 {
    (f64::from(attack) * factor) as f32
}

/// The percent of an MP cost that a character wearing `equipment` pays: 80
/// in a full set of garments or robes, 90 of protectors or light armour, 100
/// otherwise. A full set is the armour slots 0 to 5 all worn, none of it broken,
/// of one TypeID3 [V original server]; the vSRO server took 46, 17 and 28 MP of a
/// protector set's wearer for skills that cost 52, 19 and 32 [V capture,
/// peer vSRO].
pub(crate) fn mp_percent(equipment: &[Item], refdata: &RefData) -> u32 {
    let kind = |slot: u8| {
        let item = equipment.iter().find(|item| item.slot == slot)?;
        if is_broken(item, refdata) {
            return None;
        }
        let row = refdata.items().get(&i32::try_from(item.ref_id).ok()?)?;
        row.type_ids().map(|(_, _, tid3, _)| tid3)
    };
    let kinds: Option<Vec<u32>> = (0..6).map(kind).collect();
    match kinds.as_deref() {
        Some([first, rest @ ..]) if rest.iter().all(|k| k == first) => match *first {
            1 | 9 => 80,
            2 | 10 => 90,
            _ => 100,
        },
        _ => 100,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blue::tests::{blue, with_rows};
    use crate::features::testing::character;

    /// One point, so that a wear of 1 breaks any of the items.
    const DURABILITY: [(usize, &str); 1] = [(63, "1")];

    /// `items` by slot and itemdata ref, as worn.
    fn wearing(items: &[(u8, u32)]) -> Vec<Item> {
        let items = items.iter();
        items.map(|&(slot, id)| Item::one(slot, id)).collect()
    }

    /// An itemdata row of `id` and type `tid`, its `columns` set, 0 elsewhere.
    fn row(id: u32, tid: [u32; 4], columns: &[(usize, &str)]) -> String {
        let mut cells = vec![String::from("0"); 161];
        cells[1] = id.to_string();
        for (at, part) in (9..13).zip(tid) {
            cells[at] = part.to_string();
        }
        for &(at, value) in columns {
            cells[at] = value.to_owned();
        }
        cells.join("\t")
    }

    /// An armour or shield row: PD, ER, MD, PDStr and MDInt.
    fn armour(id: u32, tid3: u32, [pd, er, md, pd_str, md_int]: [&str; 5]) -> String {
        let columns = [(65, pd), (68, er), (76, md), (82, pd_str), (84, md_int)];
        row(id, [3, 1, tid3, 1], &[&columns[..], &DURABILITY].concat())
    }

    /// Six garments cost 80 % of the MP, six protectors 90 %, six armours
    /// all of it, and so does a set of two kinds, one short of a piece or one
    /// with a broken piece.
    #[test]
    fn a_full_light_set_lowers_the_mp_cost() {
        let mut refdata = RefData::default();
        for tid3 in [1, 2, 3] {
            refdata.add_items(&armour(tid3, tid3, ["0"; 5])).unwrap();
        }
        let set = |item| (0..6).map(|slot| Item::one(slot, item)).collect::<Vec<_>>();
        let pays = |worn: &[Item]| mp_percent(worn, &refdata);
        assert_eq!((pays(&set(1)), pays(&set(2)), pays(&set(3))), (80, 90, 100));
        let mut mixed = set(2);
        mixed[5].ref_id = 1;
        assert_eq!((pays(&mixed), pays(&set(2)[1..])), (100, 100));
        let mut broken = set(1);
        broken[3].wear = 1;
        assert_eq!(pays(&broken), 100);
    }

    /// The plus that a set adds makes its pieces better.
    #[test]
    fn a_set_raises_the_defense_of_its_pieces() {
        let refdata = sets::tests::refdata();
        let defense = |pieces| {
            let equipment = vec![Item::one(0, sets::tests::HELMET); pieces];
            worn(&equipment, &refdata).phy_defense
        };
        assert_eq!([1, 2, 6].map(defense), [200.0, 420.0, 1320.0]);
    }

    /// A weapon row: HR, PAtk, MAtk, PAStr and MAInt, each the least and the
    /// most but HR.
    fn weapon(
        id: u32,
        tid4: u32,
        hr: &str,
        [pa, pa2, ma, ma2, ps, ps2, mi, mi2]: [&str; 8],
    ) -> String {
        let columns = [(113, hr), (95, pa), (97, pa2), (100, ma), (102, ma2)];
        let more = [(105, ps), (107, ps2), (109, mi), (111, mi2)];
        row(
            id,
            [3, 1, 6, tid4],
            &[&columns[..], &more[..], &DURABILITY].concat(),
        )
    }

    /// A basic attack's skilldata row: level 1, cast, out of the skill book,
    /// its cast `weapons`, its two `masteries` and, if `maat`, `'getv'
    /// 'MAAT'`.
    fn basic(id: u32, code: &str, [w1, w2]: [u32; 2], [m1, m2]: [u32; 2], maat: bool) -> String {
        let mut cells = vec![String::from("0"); 119];
        cells[1] = id.to_string();
        cells[3] = code.to_owned();
        let columns = [(7, 1), (8, 2), (57, 255)];
        let more = [(34, m1), (35, m2), (50, w1), (51, w2)];
        for (at, value) in columns.into_iter().chain(more) {
            cells[at] = value.to_string();
        }
        if maat {
            cells[69] = String::from("1734702198");
            cells[70] = String::from("1296122196");
        }
        cells.join("\t")
    }

    /// The columns the values read of the user's rows for the items two
    /// captured characters wore and for the bench's sword
    /// (`itemdata_5000.txt`, the lines by each), three made-up weapons of 60
    /// physical attack without PAStr, and the basic attacks of the Chinese
    /// sword, the European sword and the European staff
    /// (`skilldata_5000.txt:2`, `skilldata_10000.txt:2483` and `:3823`; the
    /// staff's second mastery is made up, no basic attack has one).
    fn refdata() -> RefData {
        let mut refdata = RefData::default();
        let rows = [
            // ITEM_CH_M_CLOTHES_01_HA_A to _FA_A, :655 :747 :716 :809 :778 :840
            armour(791, 1, ["1.5", "4", "3.3", "32", "69"]),
            armour(899, 1, ["2", "5", "4.3", "42", "89"]),
            armour(863, 1, ["1.3", "3", "2.7", "27", "57"]),
            armour(971, 1, ["1.2", "3", "2.5", "25", "53"]),
            armour(935, 1, ["1.6", "4", "3.5", "34", "73"]),
            armour(1007, 1, ["1.5", "4", "3.1", "30", "65"]),
            // ITEM_CH_W_HEAVY_01_HA_A to _FA_A, :871 :963 :932 :1025 :994 :1056
            armour(1043, 3, ["1.9", "4", "2.5", "39", "52"]),
            armour(1151, 3, ["2.5", "5", "3.2", "51", "67"]),
            armour(1115, 3, ["1.6", "3", "2", "33", "43"]),
            armour(1223, 3, ["1.5", "3", "1.9", "30", "40"]),
            armour(1187, 3, ["2", "4", "2.6", "42", "55"]),
            armour(1259, 3, ["1.8", "4", "2.3", "37", "49"]),
            // ITEM_CH_SHIELD_01_A, :192
            armour(251, 4, ["2", "0", "3.2", "42", "71"]),
            // ITEM_CH_BLADE_01_A, :68
            weapon(
                107,
                3,
                "24",
                ["16", "18", "24", "26", "324", "369", "490", "548"],
            ),
            // ITEM_CH_SWORD_01_A_DEF, :1683
            weapon(
                3632,
                2,
                "24",
                ["15", "16", "25", "28", "306", "342", "519", "591"],
            ),
            weapon(9002, 2, "0", ["60", "60", "0", "0", "0", "0", "0", "0"]),
            weapon(9007, 7, "0", ["60", "60", "0", "0", "0", "0", "0", "0"]),
            weapon(9011, 11, "0", ["60", "60", "0", "0", "0", "0", "0", "0"]),
        ];
        refdata.add_items(&rows.join("\n")).unwrap();
        let skills = [
            basic(2, "SKILL_CH_SWORD_BASE_01", [2, 3], [257, 0], true),
            basic(8419, "SKILL_EU_SWORD_BASE_01", [7, 255], [513, 0], false),
            basic(9944, "SKILL_EU_STAFF_BASE_01", [11, 255], [514, 515], true),
        ];
        refdata.add_skills(&skills.join("\n")).unwrap();
        refdata
    }

    /// Two characters the vSRO server sent, their items without plus and
    /// variance (`packet_dump/0x3013.log:4` and `:8`, their 0x303D at
    /// `0x303d.log:6` and `:25`): level 1 with STR and INT 20 in men's
    /// clothes with a blade and a shield, and level 5 with 36 and 24 in
    /// women's heavy armour with a blade. The accessories both wear add none
    /// of these values.
    #[test]
    fn hit_parry_and_defence_are_the_vsro_server_s() {
        let refdata = refdata();
        let four = |v: Values| {
            let defense = (v.phy_defense as u16, v.mag_defense as u16);
            (v.hit, v.parry, defense.0, defense.1)
        };
        let clothes = [
            (0, 791),
            (1, 899),
            (2, 863),
            (3, 971),
            (4, 935),
            (5, 1007),
            (6, 107),
            (7, 251),
        ];
        assert_eq!(
            four(of(
                1,
                (20, 20),
                &[],
                &wearing(&clothes),
                &Boosts::default(),
                &refdata
            )),
            (35, 34, 15, 32)
        );
        let heavy = [
            (0, 1043),
            (1, 1151),
            (2, 1115),
            (3, 1223),
            (4, 1187),
            (5, 1259),
            (6, 107),
        ];
        let masteries = [(257, 5), (275, 5)];
        assert_eq!(
            four(of(
                5,
                (36, 24),
                &masteries,
                &wearing(&heavy),
                &Boosts::default(),
                &refdata
            )),
            (39, 38, 19, 21)
        );
    }

    /// A character the vSRO server sent at level 68 with STR and INT 91 and 134
    /// (`packet_dump/0x3013.log`, 2026-08-25T08:29:37, and the 0x303D after it):
    /// women's clothes of the third degree without plus and variance, a shield
    /// on +7 and a blade on +8. Without the shield's plus the defence would be 90
    /// and 211. A blade's plus raises both ends of its attack and not its hit.
    /// The accessories add none of these values, and of the parry of 144 the
    /// peer sent, 9 come from a passive skill, which this server does not have.
    #[test]
    fn a_plus_raises_defence_and_attack() {
        let mut refdata = RefData::default();
        let [durability] = DURABILITY;
        let blade = [
            durability,
            (95, "549"),
            (97, "631"),
            (99, "20.5"),
            (100, "825"),
            (102, "930"),
            (104, "30.5"),
            (113, "135"),
        ];
        let shield = [
            durability,
            (65, "17.4"),
            (67, "0.9"),
            (76, "27.9"),
            (78, "1.5"),
            (82, "76"),
            (84, "128"),
        ];
        let rows = [
            // ITEM_CH_W_CLOTHES_03_CA_A to _FA_A, `itemdata_5000.txt:1340`
            // :1401 :1370 :1463 :1432 :1494
            armour(1589, 1, ["7.2", "10", "15.3", "46", "98"]),
            armour(1661, 1, ["10.4", "13", "22.2", "62", "132"]),
            armour(1625, 1, ["5.3", "7", "11.2", "37", "78"]),
            armour(1733, 1, ["4.6", "7", "9.8", "33", "71"]),
            armour(1697, 1, ["8.1", "11", "17.2", "50", "106"]),
            armour(1769, 1, ["6.4", "9", "13.6", "43", "91"]),
            // ITEM_CH_BLADE_08_B and ITEM_CH_SHIELD_03_C_RARE, :90 :2138
            row(129, [3, 1, 6, 3], &blade),
            row(4202, [3, 1, 4, 1], &shield),
        ];
        refdata.add_items(&rows.join("\n")).unwrap();
        let clothes = [(0, 1589), (1, 1661), (2, 1625), (3, 1733), (4, 1697)];
        let mut worn = wearing(&[&clothes[..], &[(5, 1769), (6, 129), (7, 4202)]].concat());
        let values = |worn: &[Item]| of(68, (91, 134), &[], worn, &Boosts::default(), &refdata);
        let defence = |v: &Values| whole((v.phy_defense, v.mag_defense));
        let plain = values(&worn);
        assert_eq!(
            (defence(&plain), plain.hit, plain.parry),
            ((90, 211), 213, 135)
        );
        worn[6].plus = 8;
        worn[7].plus = 7;
        let raised = values(&worn);
        assert_eq!(
            (defence(&raised), raised.hit, raised.parry),
            ((97, 222), 213, 135)
        );
        let by = |now: (f32, f32), before: (f32, f32)| whole((now.0 - before.0, now.1 - before.1));
        assert_eq!(by(raised.phy_base, plain.phy_base), (164, 164));
        assert_eq!(by(raised.mag_attack, plain.mag_attack), (244, 244));
    }

    /// A character the vSRO server sent at level 9 with STR and INT 49 and 28
    /// (`packet_dump/0x3013.log:73` and the 0x303D after it): women's light armour
    /// of the first degree, three pieces of it with a variance, and a shield and a
    /// blade without. The lower bounds alone would give 24 and 32 defence.
    #[test]
    fn the_variance_of_worn_items_counts() {
        // `itemdata_5000.txt:1087 :1179 :1148 :1241 :1210 :1272`, the bounds and
        // the growth of PD, ER, MD, PDStr and MDInt, and the shield's.
        const ROWS: &str = "
            1295 2 1.7 2.1 0.3  4 5  2.9 3.5 0.5  36 44  60 74
            1403 2 2.2 2.7 0.4  5 7  3.7 4.6 0.6  46 57  78 95
            1367 2 1.4 1.7 0.2  3 4  2.4 2.9 0.4  30 36  50 61
            1475 2 1.3 1.6 0.2  3 4  2.2 2.7 0.4  27 34  46 56
            1439 2 1.8 2.2 0.3  4 5  3.1 3.7 0.5  38 46  64 78
            1511 2 1.6 2.0 0.3  4 5  2.7 3.3 0.4  34 41  57 69
            251  4 2.0 2.5 0.3  0 0  3.2 4.0 0.5  42 52  71 87";
        let mut refdata = RefData::default();
        for line in ROWS.trim().lines() {
            let mut cells = line.split_whitespace();
            let mut number = || cells.next().unwrap().parse::<u32>().unwrap();
            let (id, tid3) = (number(), number());
            let columns = [65, 66, 67, 68, 69, 76, 77, 78, 82, 83, 84, 85];
            let columns: Vec<_> = columns.into_iter().zip(cells).chain(DURABILITY).collect();
            refdata
                .add_items(&row(id, [3, 1, tid3, 1], &columns))
                .unwrap();
        }
        let blade = [(113, "24"), (114, "30"), (63, "1")];
        refdata.add_items(&row(107, [3, 1, 6, 3], &blade)).unwrap();
        let armour = [(0, 1295), (1, 1403), (2, 1367), (3, 1475), (4, 1439)];
        let mut worn = wearing(&[&armour[..], &[(5, 1511), (6, 107), (7, 251)]].concat());
        worn[1].plus = 1;
        worn[1].variance = 0x1081_bd42;
        worn[3].variance = 0x1247_84c3;
        worn[4].variance = 0x08a1_09e2;
        let v = of(9, (49, 28), &[], &worn, &Boosts::default(), &refdata);
        assert_eq!((v.hit, v.parry), (43, 42));
        assert_eq!(whole((v.phy_defense, v.mag_defense)), (25, 33));
    }

    /// A character the vSRO server sent at level 29 with STR and INT 129 and 48 of its
    /// own (`packet_dump/0x3013.log:97` and the 0x303D after it) in women's heavy armour,
    /// three pieces of which have blue values: 10 and 5 percent of the parry, 1 STR and 2
    /// INT. Without the percents the parry would be 80. A broken piece keeps its STR and
    /// loses its parry.
    #[test]
    fn the_blue_values_of_worn_items_count() {
        // The bounds of ER in `itemdata_5000.txt`.
        let mut refdata = with_rows(RefData::default());
        for (id, least, most) in [
            (1043, "4", "5"),
            (1156, "12", "15"),
            (1122, "8", "10"),
            (1223, "3", "4"),
            (1187, "4", "5"),
            (1266, "9", "11"),
        ] {
            let columns = [&[(68, least), (69, most)][..], &DURABILITY].concat();
            refdata.add_items(&row(id, [3, 1, 3, 1], &columns)).unwrap();
        }
        let mut worn = vec![
            Item::one(0, 1043),
            blue(1, 1156, &[(80, 60)]),
            blue(2, 1122, &[(11, 1), (128, 10)]),
            Item::one(3, 1223),
            Item::one(4, 1187),
            blue(5, 1266, &[(128, 5), (5, 2), (80, 20)]),
        ];
        for (at, variance) in [(1, 37_784_844), (2, 784_385_320), (5, 172_006_842)] {
            worn[at].variance = variance;
        }
        let c = Character {
            level: 29,
            strength: 129,
            intellect: 48,
            ..character("Hero", 969.0, 1419.0)
        };
        let values = |worn: &[Item]| {
            let boosts = blue::boosts(worn, &refdata);
            let stats = stats(&c, &boosts);
            let parry = of(c.level, stats, &[], worn, &boosts, &refdata).parry;
            (stats, maxima(&c, &boosts), parry)
        };
        assert_eq!(values(&worn), ((130, 50), (2263, 870), 82));
        worn[2].wear = 1;
        assert_eq!(values(&worn), ((130, 50), (2263, 870), 71));
    }

    /// Three characters the vSRO server sent without a weapon, at levels 24, 9
    /// and 68 with STR and INT 50 and 91, 49 and 28, 94 and 135, and Bicheon
    /// on 16, 7 and 66, which bare hands do not use (`0x3013.log:7`, `:72`,
    /// `admin5/0x3013.log:1`; their 0x303D at `0x303d.log:23`, `:117`,
    /// `admin5/0x303d.log:1`).
    #[test]
    fn without_a_weapon_the_attack_is_a_share_of_str_and_int() {
        let refdata = refdata();
        let attack = |level, stats, bicheon| {
            let v = of(
                level,
                stats,
                &[(257, bicheon)],
                &[],
                &Boosts::default(),
                &refdata,
            );
            (whole(v.phy_attack), whole(v.mag_attack))
        };
        assert_eq!(attack(24, (50, 91), 16), ((15, 17), (44, 49)));
        assert_eq!(attack(9, (49, 28), 7), ((14, 16), (13, 15)));
        assert_eq!(attack(68, (94, 135), 66), ((28, 32), (66, 73)));
    }

    /// The bench's character, STR and INT 20, with its sword in the weapon's
    /// slot and a shield beside it: 15 + 20 * 30.6 % to 16 + 20 * 34.2 % and
    /// 25 + 20 * 51.9 % to 28 + 20 * 59.1 %, and HR 24. Bicheon, the mastery of
    /// the sword's basic attack, on 5 takes the physical attack 5 % higher.
    /// Without it, or with Pacheon, the bow's, it is still 1 % higher: the
    /// basic attack names no second mastery, and that counts as level 1.
    #[test]
    fn a_weapon_gives_its_attack_and_its_mastery_one_percent_per_level() {
        let refdata = refdata();
        let armed = |masteries: &[(u32, u8)]| {
            let worn = wearing(&[(6, 3632), (7, 251)]);
            let v = of(10, (20, 20), masteries, &worn, &Boosts::default(), &refdata);
            (whole(v.phy_attack), whole(v.mag_attack), v.hit)
        };
        assert_eq!(armed(&[]), ((21, 23), (35, 39), 44));
        assert_eq!(armed(&[(257, 5), (259, 9)]), ((22, 23), (35, 39), 44));
        assert_eq!(armed(&[(259, 9)]), ((21, 23), (35, 39), 44));
    }

    /// A blade broke in the hand of a character of the vSRO server at level 9,
    /// with STR and INT 49 and 28 and Bicheon on 7 (`admin4/0x303d.log`,
    /// 2026-08-19T13:54:14): its hit fell from 43 to 19, defence and parry
    /// stayed, and of bare hands' attack the least physical, 16, still had the 7 %
    /// of the mastery. The original confuses two of the shares of STR and INT
    /// there, 34.2 and 49.0 %; this server does not.
    #[test]
    fn a_broken_weapon_counts_as_bare_hands_with_its_mastery() {
        let refdata = refdata();
        let mut worn = wearing(&[(6, 107), (7, 251)]);
        let values =
            |worn: &[Item]| of(9, (49, 28), &[(257, 7)], worn, &Boosts::default(), &refdata);
        let whole_blade = values(&worn);
        worn[0].wear = 1;
        let broken = values(&worn);
        assert_eq!((whole_blade.hit, broken.hit), (43, 19));
        let attack = (whole(broken.phy_attack), whole(broken.mag_attack));
        assert_eq!(attack, ((16, 17), (13, 15)));
        let others = |v: &Values| (v.parry, whole((v.phy_defense, v.mag_defense)), v.block);
        assert_eq!(others(&broken), others(&whole_blade));
        worn[1].wear = 1;
        assert_eq!(
            others(&values(&worn)),
            (19, (0, 0), 0),
            "nor a broken shield"
        );
    }

    /// The made-up weapons of 60, so that the mastery's growth shows alone:
    /// 60 at level 5 is 63, which takes double precision; the European
    /// sword's basic attack does not carry 'MAAT', so mastery 513 leaves it
    /// at 60; and the higher of two masteries counts.
    #[test]
    fn the_basic_attack_decides_which_mastery_grows_the_attack() {
        let refdata = refdata();
        let phy = |weapon, masteries: &[(u32, u8)]| {
            let worn = wearing(&[(6, weapon)]);
            whole(of(10, (20, 20), masteries, &worn, &Boosts::default(), &refdata).phy_attack)
        };
        assert_eq!(phy(9002, &[(257, 5)]), (63, 63));
        assert_eq!(phy(9007, &[(513, 5)]), (60, 60));
        assert_eq!(phy(9011, &[(514, 2), (515, 7)]), (64, 64));
    }

    /// The bench's character as qa-lab's fixture holds it (level 10, STR and
    /// INT 20, Bicheon on 5, the sword, the shield and three pieces of heavy
    /// armour of the _DEF set), with the user's textdata.
    #[test]
    #[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
    fn the_benchs_character_with_the_users_data() {
        let dir = std::env::var("OPENROAD_TEXTDATA_DIR").unwrap();
        let refdata = RefData::load(std::path::Path::new(&dir)).unwrap();
        let worn = [
            (6, "ITEM_CH_SWORD_01_A_DEF"),
            (7, "ITEM_CH_SHIELD_01_A_DEF"),
            (1, "ITEM_CH_M_HEAVY_01_BA_A_DEF"),
            (4, "ITEM_CH_M_HEAVY_01_LA_A_DEF"),
            (5, "ITEM_CH_M_HEAVY_01_FA_A_DEF"),
        ];
        let equipment: Vec<Item> = worn
            .iter()
            .map(|&(slot, code)| Item::one(slot, refdata.item_named(code).unwrap()))
            .collect();
        let v = of(
            10,
            (20, 20),
            &[(257, 5)],
            &equipment,
            &Boosts::default(),
            &refdata,
        );
        let defense = whole((v.phy_defense, v.mag_defense));
        assert_eq!(
            (whole(v.phy_attack), whole(v.mag_attack), defense),
            ((22, 23), (35, 39), (11, 16))
        );
        assert_eq!((v.hit, v.parry, v.critical), (44, 33, 3));
    }

    /// A pair of values as the frame carries them.
    fn whole((a, b): (f32, f32)) -> (u32, u32) {
        (a as u32, b as u32)
    }
}
