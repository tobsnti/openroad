//! The run over the whole `textdata` folder (C-BESCHLUSS E-06): every file
//! decodes, every line splits, and each table with a row type loads whole,
//! its rows as wide as the type says; the tables a user exports from the
//! server's database only where they are there. `DungeonRow` is not in it: its
//! file is `Data.pk2:dungeon/dungeoninfo.txt`. It prints a data stamp: date,
//! commit, folder, files, rows, errors and time. Without
//! `OPENROAD_TEXTDATA_DIR` it says so and checks nothing.
//!
//! `OPENROAD_TEXTDATA_DIR=<textdata> cargo test -p sro_textdata --test data_run -- --nocapture`

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use sro_textdata::actionwnddata::ActionCommand;
use sro_textdata::characterdata::CharacterDataRow;
use sro_textdata::collectionbook::{CollectionItem, CollectionTheme};
use sro_textdata::drops::*;
use sro_textdata::effectsound::EffectSoundRow;
use sro_textdata::eventguide::HintRow;
use sro_textdata::gameguide::GuideRow;
use sro_textdata::gameworld::{EventZone, GameWorld, RefGameWorldNpc, Region, WorldSetting};
use sro_textdata::hwanleveldata::BerserkTitle;
use sro_textdata::itemdata::ItemDataRow;
use sro_textdata::itemkinds::ItemKindRow;
use sro_textdata::leveldata::Level;
use sro_textdata::levelgold::LevelGold;
use sro_textdata::magicoption::MagicOptionRow;
use sro_textdata::magicoptionassign::MagicOptionAssignRow;
use sro_textdata::mall::{Package, SalePeriod};
use sro_textdata::mallmenu::{MallDivision, MallTab};
use sro_textdata::masterydata::MasteryRow;
use sro_textdata::messagetip::TipRow;
use sro_textdata::nest::{
    RefAiSkill, RefHive, RefNest, RefObjChar, RefObjCharExtraSkill, RefObjCommon, RefTactics,
};
use sro_textdata::npcchat::NpcChatRow;
use sro_textdata::npcpos::NpcPos;
use sro_textdata::optionalteleport::OptionalTeleport;
use sro_textdata::quest::{QuestContentsRow, QuestDataRow};
use sro_textdata::questreward::{QuestRewardItemRow, QuestRewardRow};
use sro_textdata::regiontitles::RegionCodeRow;
use sro_textdata::setitem::{SetGift, SetRow};
use sro_textdata::shops::{
    PackageItemRow, PackagePriceRow, ShopGoodsRow, ShopGroupRow, ShopGroupStoreRow, ShopTabRow,
    StoreTabGroupRow,
};
use sro_textdata::siegefortress::{BattleRank, Fortress, FortressRewardRow};
use sro_textdata::skillchange::SkillChangeRow;
use sro_textdata::skilldata::SkillDataRow;
use sro_textdata::skilleffect::{CharacterInfoRow, SkillAniSetRow, SkillEffectSetRow};
use sro_textdata::skillgroup::SkillGroupRow;
use sro_textdata::structeffect::StructEffectRow;
use sro_textdata::teleport::{TeleportDataRow, TeleportLinkRow};
use sro_textdata::teleportbuilding::GateBuildingRow;
use sro_textdata::text::TextRow;
use sro_textdata::tradescale::TradeScaleStep;
use sro_textdata::visualchange::VisualChangeRow;
use sro_textdata::worldmap::{DungeonMapRow, LocalInfoRow, WorldMapRow};
use sro_textdata::zonesound::{EnvSoundRow, RegionInfoRow};
use sro_textdata::{decode_textdata, Fields, Row, Table};

/// The header of the skilldata the game ships encrypted: no text to decode.
const ENCRYPTED: [u8; 2] = [0xE2, 0xB0];

/// Above this the stamp warns. The wall clock varies with the machine's
/// load, so it is no failure; measured 223-321 ms (M1.10).
const SLOW: Duration = Duration::from_secs(1);

#[test]
fn every_textdata_file_reads() {
    let Ok(dir) = std::env::var("OPENROAD_TEXTDATA_DIR") else {
        println!("data run skipped: OPENROAD_TEXTDATA_DIR is not set");
        return;
    };
    let dir = Path::new(&dir);
    let start = Instant::now();
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .expect("the textdata folder")
        .map(|entry| entry.expect("a folder entry").path())
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    let (mut errors, mut encrypted) = (Vec::new(), Vec::new());
    let (mut rows, mut cells) = (0, 0);
    for path in &paths {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(path).expect("a textdata file");
        if bytes.starts_with(&ENCRYPTED) {
            encrypted.push(name);
            continue;
        }
        let text = decode_textdata(&bytes);
        if text.contains('\u{FFFD}') {
            errors.push(format!("{name}: does not decode"));
        }
        for line in text.lines().filter(|line| is_row(line)) {
            rows += 1;
            cells += Fields::new(line).len();
        }
    }
    let mut tables: Vec<fn(&Path, &mut Vec<String>)> = vec![
        check::<NpcPos>,
        check::<Fortress>,
        check::<EventZone>,
        check::<Region>,
        check::<GameWorld>,
        check::<WorldSetting>,
        check::<Level>,
        check::<TeleportDataRow>,
        check::<TeleportLinkRow>,
        check::<GateBuildingRow>,
        check::<SkillDataRow>,
        check::<CharacterDataRow>,
        check::<ItemDataRow>,
        check::<ItemKindRow>,
        check::<ShopGroupRow>,
        check::<ShopGroupStoreRow>,
        check::<StoreTabGroupRow>,
        check::<ShopTabRow>,
        check::<ShopGoodsRow>,
        check::<PackageItemRow>,
        check::<PackagePriceRow>,
        check::<TextRow>,
        check::<VisualChangeRow>,
        check::<SetRow>,
        check::<SetGift>,
        check::<SkillChangeRow>,
        check::<NpcChatRow>,
        check::<OptionalTeleport>,
        check::<ActionCommand>,
        check::<MasteryRow>,
        check::<TipRow>,
        check::<MagicOptionRow>,
        check::<MagicOptionAssignRow>,
        check::<MallTab>,
        check::<Package>,
        check::<SalePeriod>,
        check::<MallDivision>,
        check::<CollectionTheme>,
        check::<CollectionItem>,
        check::<GuideRow>,
        check::<HintRow>,
        check::<BattleRank>,
        check::<QuestRewardRow>,
        check::<QuestRewardItemRow>,
        check::<QuestDataRow>,
        check::<QuestContentsRow>,
        check::<EffectSoundRow>,
        check::<RegionInfoRow>,
        check::<RegionCodeRow>,
        check::<EnvSoundRow>,
        check::<LevelGold>,
        check::<BerserkTitle>,
        check::<TradeScaleStep>,
        check::<SkillGroupRow>,
        check::<FortressRewardRow>,
        check::<WorldMapRow>,
        check::<DungeonMapRow>,
        check::<LocalInfoRow>,
        check::<CharacterInfoRow>,
        check::<SkillAniSetRow>,
        check::<SkillEffectSetRow>,
        check::<StructEffectRow>,
    ];
    if dir.join(RefNest::FILES[0]).exists() {
        tables.extend([check::<RefNest>, check::<RefHive>, check::<RefTactics>]);
        tables.push(check::<RefAiSkill>);
    }
    if dir.join(RefObjCharExtraSkill::FILES[0]).exists() {
        tables.extend([check::<RefObjCharExtraSkill>, check::<RefGameWorldNpc>]);
    }
    if dir.join(RefObjChar::FILES[0]).exists() {
        tables.extend([check::<RefObjChar>, check::<RefObjCommon>]);
    }
    if dir.join(RefDropGold::FILES[0]).exists() {
        tables.extend([check::<RefDropGold>, check::<RefDropOptLvlSel>]);
        tables.extend([
            check::<RefDropClassSelEquip>,
            check::<RefDropClassSelRareEquip>,
            check::<RefDropClassSelRecover>,
            check::<RefDropClassSelCure>,
            check::<RefDropClassSelAmmo>,
            check::<RefDropClassSelScroll>,
            check::<RefDropClassSelReinforce>,
            check::<RefDropClassSelAlchemyTablet>,
            check::<RefDropClassSelAlchemyMagicStone>,
            check::<RefDropClassSelAlchemyAttrStone>,
        ]);
        tables.extend([
            check::<RefDropItemAssign>,
            check::<RefDropItemGroup>,
            check::<RefMonsterAssignedItemDrop>,
            check::<RefMonsterAssignedItemRndDrop>,
            check::<RefCustomizingReservedItemDropForMonster>,
        ]);
    }
    for check in &tables {
        check(dir, &mut errors);
    }
    let elapsed = start.elapsed();

    println!(
        "data stamp: date {} commit {} folder {}\n  files {} (encrypted, not read: {} {:?})\n  \
         rows {rows} cells {cells} tables with a row type {}\n  errors {} time {} ms",
        output("date", &["+%F %T"]),
        output("git", &["rev-parse", "--short", "HEAD"]),
        dir.display(),
        paths.len(),
        encrypted.len(),
        encrypted,
        tables.len(),
        errors.len(),
        elapsed.as_millis(),
    );
    if elapsed > SLOW {
        println!("  warning: slower than {} ms", SLOW.as_millis());
    }
    for error in &errors {
        println!("  {error}");
    }
    assert!(errors.is_empty(), "{} errors", errors.len());
}

fn is_row(line: &str) -> bool {
    !line.trim().is_empty() && !line.starts_with("//")
}

/// The table loads whole, and none of its rows has a filled column past
/// `R::COLUMNS`; a row that ends early fails the load where a field misses.
fn check<R: Row>(dir: &Path, errors: &mut Vec<String>) {
    if let Err(error) = Table::<R>::load(dir) {
        errors.push(error.to_string());
    }
    for file in R::FILES {
        let text = decode_textdata(&std::fs::read(dir.join(file)).unwrap_or_default());
        for (line, row) in Table::<R>::row_lines(&text) {
            let mut fields = Fields::new(row);
            let width = fields.len();
            fields.skip(R::COLUMNS);
            let filled = |_| matches!(fields.read::<Option<String>>(), Ok(Some(_)));
            if (R::COLUMNS..width).any(filled) {
                errors.push(format!(
                    "{file}:{line}: {width} columns, the row type has {}",
                    R::COLUMNS
                ));
            }
        }
    }
}

fn output(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_else(|_| String::from("?"))
}
