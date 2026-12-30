//! The tables of the pets, the transports and the mercenaries, and how they are read when the
//! server starts. What the pets and the transports carry is in the table of all items.

use super::mercenary::{Squad, Squads};
use super::pets::{Pet, Pets};
use super::potion::Potion;
use super::transport::{Transport, Transports};
use crate::persist::rows::{Reader, Rows, Table, Value};
use crate::persist::tables::{add_items, read_items, PET_BAG, TRANSPORT_BAG};
use crate::persist::{Persist, Record};
use crate::store::Store;

static PETS: Table = Table {
    name: "pets",
    key: 1,
    columns: &[
        "serial",
        "number",
        "ref_id",
        "name",
        "is_out",
        "ends",
        "settings",
        "hp",
        "exp",
        "hgp",
        "potion",
        "potion_ends",
    ],
    unique: &["number"],
};

impl Record<u64> for Pet {
    fn add_rows(&self, serial: u64, rows: &mut Rows) {
        let row = vec![
            serial.into(),
            self.number.into(),
            self.ref_id.into(),
            self.name.as_str().into(),
            self.is_out.into(),
            self.ends.unwrap_or(0).into(),
            self.settings.into(),
            self.hp.into(),
            self.exp.into(),
            self.hgp.into(),
            self.potion.map_or(0, |potion| potion.skill).into(),
            self.potion.map_or(0, |potion| potion.ends).into(),
        ];
        rows.add(&PETS, row);
        add_items(rows, (PET_BAG, self.number), &self.bag);
    }
}

impl Persist for Pets {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let rows = store.read(&PETS, &[])?;
        let pets = rows.iter().map(|row| {
            let mut row = Reader::new(&PETS, row);
            let serial: u64 = row.take()?;
            let number = row.take()?;
            let pet = Pet {
                number,
                ref_id: row.take()?,
                name: row.take()?,
                is_out: row.take()?,
                ends: Some(row.take()?).filter(|ends| *ends > 0),
                settings: row.take()?,
                hp: row.take()?,
                exp: row.take()?,
                hgp: row.take()?,
                potion: Some(Potion {
                    skill: row.take()?,
                    ends: row.take()?,
                    instance: 0,
                })
                .filter(|potion| potion.skill != 0),
                bag: read_items(store, (PET_BAG, number))?,
            };
            Ok((serial, pet))
        });
        pets.collect::<Result<_, String>>().map(Pets)
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

static TRANSPORTS: Table = Table {
    name: "transports",
    key: 1,
    columns: &["character_id", "ref_id", "hp"],
    unique: &[],
};

impl Record<u32> for Transport {
    fn add_rows(&self, owner: u32, rows: &mut Rows) {
        let row = vec![owner.into(), self.ref_id.into(), self.hp.into()];
        rows.add(&TRANSPORTS, row);
        add_items(rows, (TRANSPORT_BAG, owner), &self.bag);
    }
}

impl Persist for Transports {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let rows = store.read(&TRANSPORTS, &[])?;
        let transports = rows.iter().map(|row| {
            let mut row = Reader::new(&TRANSPORTS, row);
            let owner: u32 = row.take()?;
            let transport = Transport {
                ref_id: row.take()?,
                hp: row.take()?,
                bag: read_items(store, (TRANSPORT_BAG, owner))?,
            };
            Ok((owner, transport))
        });
        transports.collect::<Result<_, String>>().map(Transports)
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}

static SQUADS: Table = Table {
    name: "cos_squads",
    key: 1,
    columns: &["character_id", "ref_id", "ends", "locked_until", "away"],
    unique: &[],
};

impl Record<u32> for Squad {
    fn add_rows(&self, owner: u32, rows: &mut Rows) {
        let away = self.away.iter().map(|hp| i64::from(*hp)).collect();
        let row = vec![
            owner.into(),
            self.ref_id.into(),
            self.ends.unwrap_or(0).into(),
            self.locked_until.into(),
            Value::Ints(away),
        ];
        rows.add(&SQUADS, row);
    }
}

impl Persist for Squads {
    fn load(store: &dyn Store) -> Result<Self, String> {
        let rows = store.read(&SQUADS, &[])?;
        let squads = rows.iter().map(|row| {
            let mut fields = Reader::new(&SQUADS, row);
            let owner: u32 = fields.take()?;
            let ref_id = fields.take()?;
            let ends: u64 = fields.take()?;
            let locked_until = fields.take()?;
            let Some(Value::Ints(away)) = row.get(4) else {
                return Err(format!("{}: the soldiers away are no list", SQUADS.name));
            };
            let away: Result<Vec<u32>, _> = away.iter().map(|hp| u32::try_from(*hp)).collect();
            let squad = Squad {
                ref_id,
                ends: Some(ends).filter(|ends| *ends > 0),
                locked_until,
                away: away.map_err(|_| format!("{}: a soldier has no HP", SQUADS.name))?,
            };
            Ok((owner, squad))
        });
        squads.collect::<Result<_, String>>().map(Squads)
    }

    fn changed(&mut self, before: &mut Rows, after: &mut Rows) {
        self.0.changed(before, after);
    }
}
