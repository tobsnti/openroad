//! A character searches the goods of all accounts (0x750C) and looks at one of them
//! closer (0x7506), until it closes its window (0x7507).

use std::collections::HashMap;

use packets::agent::consignment::{
    consignment_page, consignment_search, consignment_state, ConsignmentCloseRequest,
    ConsignmentCloseResponse, ConsignmentItemRequest, ConsignmentItemResponse,
    ConsignmentSearchRequest, ConsignmentSearchResponse, FoundGood, GoodItem,
};
use packets::Packet;
use sro_textdata::itemdata::ItemDataRow;

use super::goods::{now, Good, Goods};
use super::{account, at_merchant, NOT_THERE};
use crate::held::held_item;
use crate::world::{Reason, SessionId, World};

const NO_SUCH_STEP: u16 = 2;
/// The search names no kind of item, or there was none whose page is asked for.
const NOT_SEARCHED: u16 = 0x701B;

const MOST_FOUND: usize = 500;
const ON_A_PAGE: usize = 10;

/// The numbers of the goods that the last search of each character found.
#[derive(Default)]
pub(super) struct Found(HashMap<u32, Vec<u32>>);

impl Found {
    /// Whether the character `uid` found the good `id`. Only then can it buy it.
    pub fn has(&self, uid: u32, id: u32) -> bool {
        self.0.get(&uid).is_some_and(|found| found.contains(&id))
    }
}

/// The character `uid` closed the window, or left the world.
pub(super) fn forget(world: &mut World, uid: u32) {
    world.state_mut::<Found>().0.remove(&uid);
}

/// To the original a character is busy until it closes the window: it neither walks nor
/// opens a stall [F OpenVSRO, e404152d5]. Here only what it found is forgotten.
pub(super) fn close(
    world: &mut World,
    session: SessionId,
    _: ConsignmentCloseRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    forget(world, uid);
    let answer = ConsignmentCloseResponse::Closed;
    world.send(session, Packet::ConsignmentCloseResponse(answer));
    Ok(())
}

pub(super) fn search(
    world: &mut World,
    session: SessionId,
    request: ConsignmentSearchRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let answer = at_merchant(world, uid).and_then(|()| found(world, uid, &request));
    let answer = answer.unwrap_or_else(|code| ConsignmentSearchResponse::Refused { code });
    world.send(session, Packet::ConsignmentSearchResponse(answer));
    Ok(())
}

fn found(
    world: &mut World,
    uid: u32,
    request: &ConsignmentSearchRequest,
) -> Result<ConsignmentSearchResponse, u16> {
    match request.step {
        consignment_search::FIRST | consignment_search::AGAIN => {
            if request.page > 0 || request.kind == 0 {
                return Err(NOT_SEARCHED);
            }
            let found = newest(world, request.kind, request.grade);
            world.state_mut::<Found>().0.insert(uid, found);
        }
        consignment_search::PAGE => {}
        _ => return Err(NO_SUCH_STEP),
    }
    page(world, uid, request.page)
}

/// The goods for sale of this kind and, unless it is 0, of this grade, the newest
/// first.
fn newest(world: &World, kind: u32, grade: u8) -> Vec<u32> {
    let refdata = world.refdata();
    let now = now();
    let is_meant = |good: &Good| {
        let of_grade = || refdata.item(good.ref_id).and_then(ItemDataRow::grade);
        good.state == consignment_state::FOR_SALE
            && good.ends > now
            && refdata.kind(good.ref_id) == Some(kind)
            && (grade == 0 || of_grade() == Some(grade.into()))
    };
    let goods = world.state::<Goods>().0.iter();
    let meant = goods.filter(|(_, good)| is_meant(good));
    let mut found: Vec<u32> = meant.map(|(id, _)| id).collect();
    found.reverse();
    found.truncate(MOST_FOUND);
    found
}

/// A page of what the character `uid` found. It lacks what was sold or taken back
/// since, and the other pages stay as they were.
fn page(world: &World, uid: u32, page: u8) -> Result<ConsignmentSearchResponse, u16> {
    let found = world.state::<Found>().0.get(&uid).ok_or(NOT_SEARCHED)?;
    let mut pages = found.chunks(ON_A_PAGE);
    let count = pages.len();
    let on_page = pages.nth(page.into()).unwrap_or_default();
    let goods = &world.state::<Goods>().0;
    let there = on_page.iter().filter_map(|id| Some((*id, goods.get(*id)?)));
    let for_sale = there.filter(|(_, good)| good.state == consignment_state::FOR_SALE);
    let goods: Vec<FoundGood> = for_sale.map(|(id, good)| good.found(id)).collect();
    Ok(ConsignmentSearchResponse::Found {
        count: goods.len().try_into().expect("a page has ten goods"),
        pages: count.try_into().expect("a search finds 50 pages"),
        goods,
    })
}

pub(super) fn look(
    world: &mut World,
    session: SessionId,
    request: ConsignmentItemRequest,
) -> Result<(), Reason> {
    let uid = world.uid(session)?;
    let item = at_merchant(world, uid).map(|()| item(world, uid, &request));
    let answer = item.and_then(|item| item.ok_or(NOT_THERE));
    let answer = answer.unwrap_or_else(|code| ConsignmentItemResponse::Refused { code });
    world.send(session, Packet::ConsignmentItemResponse(answer));
    Ok(())
}

/// The item of a good that the character `uid` found, or that its account has here.
fn item(
    world: &World,
    uid: u32,
    request: &ConsignmentItemRequest,
) -> Option<ConsignmentItemResponse> {
    let good = world.state::<Goods>().0.get(request.id)?;
    let sees = match request.page {
        consignment_page::FOUND => {
            world.state::<Found>().has(uid, request.id) && good.seller == request.seller
        }
        consignment_page::OWN => good.account == account(world, uid),
        _ => false,
    };
    let item = good
        .item
        .filter(|_| sees && good.ref_id == request.ref_id)?;
    let shown = GoodItem {
        id: request.id,
        item: held_item(&item, world)?,
    };
    let seller = good.seller.clone();
    ConsignmentItemResponse::item(request.page, seller, &shown, world.refdata().items())
}
