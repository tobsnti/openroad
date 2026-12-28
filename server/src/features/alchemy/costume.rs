//! A smith gives a costume one of the blue values that its kind can have (0x34A9). That
//! costs nothing and always succeeds. No capture has it, so the checks, their order and
//! their codes are the original's; it does not look for a smith either
//! [F OpenVSRO, e404152d5].

use packets::agent::magic_option::{MagicOptionGrantRequest, MagicOptionGrantResponse};
use packets::Packet;

use super::codes::{NOTHING_THERE, NO_ROOM};
use super::stuff::SLOTS;
use crate::blue::{places_taken, BlueValue};
use crate::features::inventory::api as inventory;
use crate::held::held_item;
use crate::refdata::RefData;
use crate::store::Item;
use crate::world::{Reason, SessionId, World};

const NO_COSTUME: u16 = 8;
const OUTSIDE_THE_BAG: u16 = 9;
/// There is no such option, or none for this kind of costume.
const NOT_FOR_IT: u16 = 10;

/// 0x34A9: the costume in the named slot of the bag gets the named option.
pub(super) fn grant(
    world: &mut World,
    session: SessionId,
    request: MagicOptionGrantRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let bag = &world.player(uid).ok_or(Reason::NotHandled)?.character.bag;
    let answer = match granted(&request, bag, world.refdata()) {
        Ok(costume) => {
            let bag = &mut world.player_mut(uid).expect("found above").character.bag;
            let held = bag.iter_mut().find(|item| item.slot == costume.slot);
            *held.expect("it was found there") = costume;
            let shown = held_item(&costume, world).expect("it has a row");
            let told = MagicOptionGrantResponse::granted(&shown, world.refdata().items());
            told.expect("its record is that of its class")
        }
        Err(code) => MagicOptionGrantResponse::Refused { code },
    };
    world.send(session, Packet::MagicOptionGrantResponse(answer));
    Ok(())
}

/// The costume that `request` names in `bag` with the option, or the code of the refusal.
/// One that it has already takes no other place.
fn granted(
    request: &MagicOptionGrantRequest,
    bag: &[Item],
    refdata: &RefData,
) -> Result<Item, u16> {
    if !SLOTS.contains(&request.slot) {
        return Err(OUTSIDE_THE_BAG);
    }
    let mut costume = inventory::in_slot(bag, request.slot).ok_or(NOTHING_THERE)?;
    let row = refdata.item(costume.ref_id);
    let row = row.filter(|row| matches!(row.type_ids(), Some((3, 1, 13, _))));
    let row = row.ok_or(NO_COSTUME)?;
    let options = refdata.magic_options().degrees(&request.option);
    let option = options.into_iter().find(|option| option.fits(row));
    let option = option.ok_or(NOT_FOR_IT)?;
    if costume.blue.iter().any(|value| value.option == option.id) {
        return Ok(costume);
    }
    if places_taken(&costume) >= row.most_magic_options.into() {
        return Err(NO_ROOM);
    }
    let value = BlueValue {
        option: option.id,
        amount: option.of_a_costume(),
    };
    costume.blue = costume.blue.and(value).ok_or(NO_ROOM)?;
    Ok(costume)
}
