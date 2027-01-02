//! `shard_export` — tables of the user's own vSRO database backup as text
//! files the server reads (`docs/shard-export.md`).
//!
//! The original server keeps in its shard database what the client's
//! `textdata` lacks: where monsters come from, how they behave and what they
//! resist ([`sro_textdata::nest`]), what they drop ([`sro_textdata::drops`]),
//! what the weather is like ([`sro_textdata::climate`]), what a trade good is
//! worth in another town ([`sro_textdata::quotation`]), what the war for the
//! fortresses brings ([`sro_textdata::siegereward`]) and what happens in a
//! world when its monsters are dead ([`sro_textdata::trigger`]).
//! This tool reads a backup of that database as plain data ([`backup`]) and
//! writes those tables next to the `textdata` ones, so one reader serves
//! both. The files are the user's game data and never go into the repository.
//!
//! `cargo run -p shard_export -- <backup> <textdata folder>`

mod backup;

use std::fs;
use std::path::Path;
use std::process::ExitCode;

use backup::{Backup, Rows};
use sro_textdata::climate::RefClimate;
use sro_textdata::drops::*;
use sro_textdata::gameworld::{RefGameWorld, RefGameWorldNpc, RefStartPos, RefWorldGroup};
use sro_textdata::nest::{
    RefAiSkill, RefHive, RefNest, RefObjChar, RefObjCharExtraSkill, RefObjCommon, RefTactics,
};
use sro_textdata::quotation::ItemQuotation;
use sro_textdata::siegereward::{RefSiegeFortressReward, RefSiegeQuest, RefSiegeQuestReward};
use sro_textdata::trigger::*;
use sro_textdata::{Row, Table};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [backup, folder] = &args[..] else {
        eprintln!("usage: shard_export <backup> <textdata folder>");
        return ExitCode::from(2);
    };
    match run(Path::new(backup), Path::new(folder)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("shard_export: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: &Path, folder: &Path) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let backup = Backup::new(bytes)?;
    export::<RefNest>(&backup, "Tab_RefNest", folder)?;
    export::<RefHive>(&backup, "Tab_RefHive", folder)?;
    export::<RefTactics>(&backup, "Tab_RefTactics", folder)?;
    export::<RefAiSkill>(&backup, "Tab_RefAISkill", folder)?;
    export::<RefObjCharExtraSkill>(&backup, "_RefObjCharExtraSkill", folder)?;
    export::<RefObjChar>(&backup, "_RefObjChar", folder)?;
    // The client's own tables have the other columns of this one.
    let models = backup.table("_RefObjCommon")?.only(&["ID", "Link"])?;
    write::<RefObjCommon>("_RefObjCommon", &models, folder)?;
    export::<RefClimate>(&backup, "_RefClimate", folder)?;
    export::<RefGameWorld>(&backup, "_RefGame_World", folder)?;
    export::<RefStartPos>(&backup, "_RefInstance_World_Start_Pos", folder)?;
    export::<RefWorldGroup>(&backup, "_RefGameWorldBindGameWorldGroup", folder)?;
    export::<RefGameWorldNpc>(&backup, "_RefGameWorldNPC", folder)?;
    export::<RefGameWorldBindTriggerCategory>(&backup, "_RefGameWorldBindTriggerCategory", folder)?;
    export::<RefTriggerCategoryBindTrigger>(&backup, "_RefTriggerCategoryBindTrigger", folder)?;
    export::<RefTrigger>(&backup, "_RefTrigger", folder)?;
    export::<RefTriggerBindEvent>(&backup, "_RefTriggerBindEvent", folder)?;
    export::<RefTriggerBindCondition>(&backup, "_RefTriggerBindCondition", folder)?;
    export::<RefTriggerBindAction>(&backup, "_RefTriggerBindAction", folder)?;
    export::<RefTriggerEvent>(&backup, "_RefTriggerEvent", folder)?;
    export::<RefTriggerCondition>(&backup, "_RefTriggerCondition", folder)?;
    export::<RefTriggerAction>(&backup, "_RefTriggerAction", folder)?;
    export::<RefTriggerConditionParam>(&backup, "_RefTriggerConditionParam", folder)?;
    export::<RefTriggerActionParam>(&backup, "_RefTriggerActionParam", folder)?;
    export::<RefTriggerCommon>(&backup, "_RefTriggerCommon", folder)?;
    export::<ItemQuotation>(&backup, "_ItemQuotation", folder)?;
    export::<RefSiegeFortressReward>(&backup, "_RefSiegeFortressRewards", folder)?;
    export::<RefSiegeQuest>(&backup, "_RefSiegeQuest", folder)?;
    export::<RefSiegeQuestReward>(&backup, "_RefSiegeQuestReward", folder)?;
    export::<RefDropGold>(&backup, "_RefDropGold", folder)?;
    export::<RefDropOptLvlSel>(&backup, "_RefDropOptLvlSel", folder)?;
    export::<RefDropClassSelEquip>(&backup, "_RefDropClassSel_Equip", folder)?;
    export::<RefDropClassSelRareEquip>(&backup, "_RefDropClassSel_RareEquip", folder)?;
    export::<RefDropClassSelRecover>(&backup, "_RefDropClassSel_Recover", folder)?;
    export::<RefDropClassSelCure>(&backup, "_RefDropClassSel_Cure", folder)?;
    export::<RefDropClassSelAmmo>(&backup, "_RefDropClassSel_Ammo", folder)?;
    export::<RefDropClassSelScroll>(&backup, "_RefDropClassSel_Scroll", folder)?;
    export::<RefDropClassSelReinforce>(&backup, "_RefDropClassSel_Reinforce", folder)?;
    export::<RefDropClassSelAlchemyTablet>(&backup, "_RefDropClassSel_Alchemy_Tablet", folder)?;
    export::<RefDropClassSelAlchemyMagicStone>(
        &backup,
        "_RefDropClassSel_Alchemy_MagicStone",
        folder,
    )?;
    export::<RefDropClassSelAlchemyAttrStone>(
        &backup,
        "_RefDropClassSel_Alchemy_ATTRStone",
        folder,
    )?;
    export::<RefDropItemAssign>(&backup, "_RefDropItemAssign", folder)?;
    export::<RefDropItemGroup>(&backup, "_RefDropItemGroup", folder)?;
    export::<RefMonsterAssignedItemDrop>(&backup, "_RefMonster_AssignedItemDrop", folder)?;
    export::<RefMonsterAssignedItemRndDrop>(&backup, "_RefMonster_AssignedItemRndDrop", folder)?;
    export::<RefCustomizingReservedItemDropForMonster>(
        &backup,
        "_RefCustomizingReservedItemDropForMonster",
        folder,
    )
}

/// Writes the table `name` to the file `R` reads, and reads it back.
fn export<R: Row>(backup: &Backup, name: &str, folder: &Path) -> Result<(), String> {
    write::<R>(name, &backup.table(name)?, folder)
}

fn write<R: Row>(name: &str, table: &Rows, folder: &Path) -> Result<(), String> {
    let (width, rows) = (table.columns.len(), table.rows.len());
    if width != R::COLUMNS {
        let expected = R::COLUMNS;
        return Err(format!("{name} has {width} columns, not {expected}"));
    }
    // UTF-16 with its mark, as the game's own tables: the reader takes a file
    // without one for CP949.
    let mut text = format!("\u{FEFF}// {}\n", table.columns.join("\t"));
    for row in &table.rows {
        text += &row.join("\t");
        text.push('\n');
    }
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let file = folder.join(R::FILES[0]);
    fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    let read = Table::<R>::load(folder).map_err(|e| e.to_string())?;
    // The reader leaves out the rows that are out of service.
    let in_service = |row: &&Vec<String>| !R::SERVICE || row[0] != "0";
    let expected = table.rows.iter().filter(in_service).count();
    if read.len() != expected {
        return Err(format!("{name}: {expected} rows, {} read back", read.len()));
    }
    println!("{}: {rows} rows", file.display());
    Ok(())
}

#[cfg(test)]
mod tests;
