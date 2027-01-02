//! How the quests are read, and those that the tests of the modules play.

use std::ops::RangeInclusive;
use std::path::PathBuf;

use packets::agent::job::Job;

use super::read::{means, times};
use super::*;
use crate::blue::tests::with_more_rows;
use crate::features::testing::row;
use crate::nest::NEST_FILES;
use crate::refdata::RefData;
use crate::trigger::Deed;
use crate::tsv;

const WEASELS: &str = "QNO_CH_SOLDIER_EA1_1";
const WOLVES: &str = "QNO_EU_CONS_5";
const TIGERS: &str = "QNO_CH_SPECIAL_1";

/// A list of these three, whose texts say all.
const THREE: &str =
    "QNO_CH_SOLDIER_EA1_1\t-\t-\t-\nQNO_CH_SPECIAL_1\t-\t-\t-\nQNO_EU_CONS_5\t-\t-\t-\n";

fn text(key: &str, english: &str) -> String {
    format!("1\t{key}\t\t\t\t\t\t\t\t{english}\n")
}

/// What an NPC says of the quest `code`, in texts with these `numbers`.
fn talk(code: &str, numbers: RangeInclusive<u8>) -> String {
    let texts = numbers.map(|number| text(&format!("SN_TALK_{code}_{number:02}"), "..."));
    texts.collect()
}

/// The tables of [`QUEST_FILES`] with three of the quests that are given, as the
/// user's data has them, and one that is not and has no texts here.
fn tables() -> [String; 8] {
    let quest = |id: u32, code: &str, level: u8| {
        let keys = format!("SN_{code}\tSN_PAY_{code}\txxx\tSN_PAYCON_{code}\tSN_NN_{code}");
        format!("1\t{id}\t{code}\t{level}\t<KOR>\t{keys}\tSN_NC_{code}\t\n")
    };
    let lines = |code: &str| {
        let none = ["xxx"; 7].join("\t");
        format!("{code}\t<KOR>\t0\txxx\t1\tSN_CON_{code}\t{none}\t0\txxx\txxx\t0\n")
    };
    let reward = |id: u32, code: &str, gives: &str| {
        format!("{id}\t{code}\t1\t1\t0\t0\t0\t0\t0\t0\t{gives}\t0\t0\txxx\t0\t0\t0\n")
    };
    let monster =
        |names: &str| format!("<strong><font>• Monster</font></strong><br>{names}<br><br><font>");
    let (weasels, wolves, tigers) = (WEASELS, WOLVES, TIGERS);
    [
        [
            quest(3, "QNO_CH_SMITH_1", 0),
            quest(5, weasels, 3),
            quest(48, tigers, 13),
            quest(154, wolves, 5),
        ]
        .concat(),
        [lines(weasels), lines(tigers), lines(wolves)].concat(),
        [
            reward(5, weasels, "1000\t2752\t0"),
            reward(48, tigers, "4400\t33660\t5000"),
            reward(154, wolves, "950\t4160\t1500"),
        ]
        .concat(),
        String::new(),
        [
            text(&format!("SN_CON_{weasels}"), "Hunt 14 Weasel (%d)"),
            text(&format!("SN_CON_{tigers}"), "Collect 7 Tiger's Molar (%d)"),
            text(&format!("SN_CON_{wolves}"), "Hunt 20 Baroi Wolves (%d)"),
        ]
        .concat(),
        [
            talk(weasels, 1..=6),
            talk(tigers, 2..=7),
            talk(wolves, 1..=6),
        ]
        .concat(),
        [
            text(
                &format!("SN_PAYCON_{weasels}"),
                &monster("Old Weasel/ Weasel"),
            ),
            text(
                &format!("SN_PAYCON_{tigers}"),
                &monster("Young Tiger/ Tiger"),
            ),
            text(&format!("SN_PAYCON_{wolves}"), &monster("Baroi Wolves")),
            text(
                &format!("SN_NN_{weasels}"),
                "Iyang, solider of Jangan's east gate",
            ),
            text(
                &format!("SN_NN_{tigers}"),
                "Jodaesan, specialities merchant of Jangan",
            ),
            text(
                &format!("SN_NN_{wolves}"),
                "Constantinople Specialty Trader Tina",
            ),
            text(&format!("SN_NC_{weasels}"), "Available 1 Time Only"),
            text(&format!("SN_NC_{tigers}"), "Available Once."),
            text(&format!("SN_NC_{wolves}"), "Available 1 Time Only"),
        ]
        .concat(),
        [
            text("SN_NPC_CH_SOLDIER_EA1", "Soldier Iyang"),
            text("SN_NPC_EU_SPECIAL", "Specialty Trader Tina"),
            text("SN_MOB_CH_GYO", "Weasel"),
            text("SN_MOB_CH_GYO_CLON", "Old Weasel"),
            text("SN_MOB_CH_TIGER", "Tiger"),
            text("SN_MOB_CH_TIGER_CLON", "Young Tiger"),
            text("SN_MOB_EU_BARUSWOLF_CLON", "Baroi Wolf"),
            text("SN_MOB_EVE_STRONG_EU_BARUSWOLF_CLON", "Baroi Wolf"),
        ]
        .concat(),
    ]
}

/// [`tables`] where the hunt for weasels gives 330 potions, too, in two rows, and
/// its NPC can say that the bag is full.
fn tables_with_potions() -> [String; 8] {
    let mut tables = tables();
    tables[3] += &gift("ITEM_ETC_HP_POTION_01", 200);
    tables[3] += &gift("ITEM_ETC_HP_POTION_01", 130);
    tables[5] += &talk(WEASELS, 7..=7);
    tables
}

/// The row that has the hunt for weasels give `count` pieces of `item`.
fn gift(item: &str, count: u32) -> String {
    format!("5\t{WEASELS}\t0\t{item}\txxx\txxx\t0\t{count}\t0\txxx\t0\txxx\t\n")
}

/// The same for who brings the molars.
fn gift_of_tigers(item: &str, count: u32) -> String {
    let (weasels, tigers) = (format!("5\t{WEASELS}\t"), format!("48\t{TIGERS}\t"));
    gift(item, count).replace(&weasels, &tigers)
}

/// The quests that are given where the hero chooses one of two items for the hunt for
/// weasels.
pub(crate) fn given_a_choice() -> RefData {
    let mut tables = tables();
    let pay = "1000\t2752\t0\t0\t0\txxx\t0\t0";
    tables[2] = tables[2].replace(&format!("{pay}\t0"), &format!("{pay}\t1"));
    tables[3] += &gift("ITEM_ETC_HP_POTION_01", 1);
    tables[3] += &gift("ITEM_QNO_CH_SOLDIER_EA1_1_02", 1);
    tables[5] += &talk(WEASELS, 7..=7);
    refdata(tables).unwrap()
}

/// The rings that [`given_rings`] has, one for each country.
pub(crate) const RINGS: [u32; 2] = [1828, 14688];

/// The quests that are given where the hunt for weasels gives the ring of the hero's country, with
/// two blue values.
pub(crate) fn given_rings() -> RefData {
    with_rings("x\tMATTR_LUCK 3+MATTR_ATHANASIA 3").unwrap()
}

/// The quests that are given where the hunt for weasels gives two rings, for which the list has
/// `gifts`.
fn with_rings(gifts: &str) -> Result<RefData, String> {
    let options = "
        49  MATTR_ATHANASIA 3 0,3 atha 65538 196612 327686 accessory
        61  MATTR_LUCK      3 0,3 luck 65538 196612 327686 accessory";
    let mut data = with_more_rows(known(), options);
    let mut tables = tables();
    for (id, country) in RINGS.iter().zip(["CH", "EU"]) {
        let (id, code) = (id.to_string(), format!("ITEM_{country}_RING_10_C"));
        let country = if country == "EU" { "1" } else { "0" };
        let kind = [(9, "3"), (10, "1"), (11, "5"), (12, "3"), (57, "1")];
        let ring = [&[(1, &*id), (2, &*code), (14, country)], &kind[..]].concat();
        data.add_items(&row(161, &ring)).unwrap();
        tables[3] += &gift(&code, 1);
    }
    tables[5] += &talk(WEASELS, 7..=7);
    let lists = Lists {
        quests: THREE,
        gifts: &format!("{WEASELS}\t{gifts}\n"),
        ..Lists::default()
    };
    with_quests(data, lists, tables)
}

/// The quests that are given, with their NPCs and monsters.
pub(crate) fn given() -> RefData {
    refdata(tables()).unwrap()
}

/// The same where the hunt for weasels gives 330 potions and no gold.
pub(crate) fn given_with_potions() -> RefData {
    let tables = tables_with_potions();
    refdata(tables.map(|table| table.replace("1000\t2752", "0\t2752"))).unwrap()
}

/// The same where the hunt for weasels can be done without an end, and its NPC
/// says the text 7 to one who has done it.
pub(crate) fn given_again() -> RefData {
    let tables = tables().map(|table| table.replace("Available 1 Time Only", "Can be repeat"));
    with_seven_texts(tables, "1,7,2,3,4,0,5,6,0,0")
}

/// The same where the hunt for weasels can be done once a day.
pub(crate) fn given_daily() -> RefData {
    let mut tables = tables().map(|table| table.replace("Available 1 Time Only", "Can be repeat"));
    let hunted = "Old Weasel/ Weasel";
    let daily = format!("{hunted}<br><br>Repeatable quest (Restricted to once per day)");
    tables[5] += &talk(WEASELS, 7..=7);
    tables[6] = tables[6].replace(hunted, &daily);
    refdata(tables).unwrap()
}

/// The talismans of the collection that [`given_collection`] has.
pub(crate) const TALISMANS: [u32; 2] = [33893, 33895];

/// The three where the soldier wants a collection of two talismans instead of weasels.
pub(crate) fn given_collection() -> RefData {
    with_collection("Complete the Weasels of Jangan collection").unwrap()
}

/// The three where the soldier's quest has the `line`. The collection book has one theme, with
/// the number 2.
fn with_collection(line: &str) -> Result<RefData, String> {
    let mut data = known();
    let kind = [(9, "3"), (10, "3"), (11, "12"), (12, "5")];
    for (id, code) in TALISMANS.iter().zip(["TEARS", "MASK"]) {
        let id = id.to_string();
        let talisman = [&[(1, &*id), (2, code)], &kind[..]].concat();
        data.add_items(&row(161, &talisman)).unwrap();
    }
    let book = [
        "1\t2\tTHEME\tx\tSN_THEME\tx\t2",
        "1\tTEARS\tx\tTHEME\t2\t1\tx\tx\n1\tMASK\tx\tTHEME\t2\t2\tx\tx",
    ];
    data.add_collection_book(book).unwrap();
    let mut tables = tables();
    tables[4] = tables[4].replace("Hunt 14 Weasel (%d)", line);
    // The monsters that have the talismans go by another title than those of a hunt.
    tables[6] = tables[6].replacen("• Monster<", "• Monsters<", 1);
    tables[7] += &text("SN_THEME", "Jangan - The Weasels of Jangan");
    let lists = Lists {
        quests: THREE,
        ..Lists::default()
    };
    with_quests(data, lists, tables)
}

/// The same where the hunt for weasels is for parties, as its NPC says with the text 7.
pub(crate) fn given_to_parties() -> RefData {
    with_seven_texts(tables(), "1,1,2,3,4,0,5,6,0,7")
}

/// The quests of `tables`, where the hunt for weasels has a text 7, too, and the list has
/// `texts` for it.
fn with_seven_texts(mut tables: [String; 8], texts: &str) -> RefData {
    tables[5] += &talk(WEASELS, 7..=7);
    let list = THREE.replacen("\t-\n", &format!("\t{texts}\n"), 1);
    listed(
        Lists {
            quests: &list,
            ..Lists::default()
        },
        tables,
    )
    .unwrap()
}

/// The same where the hunt for weasels asks for ordinary ones, and in a second
/// line for 5 champions.
pub(crate) fn given_apart() -> RefData {
    with_a_second_line("MOB_CH_GYO=normal/MOB_CH_GYO=champion").unwrap()
}

/// The three where the merchant wants two claws of tigers besides their molars, which these
/// drop as `drops` has it.
pub(crate) fn given_claws(drops: &str) -> RefData {
    let mut data = given();
    let claw = item("3956", "ITEM_QNO_CH_SPECIAL_1_02");
    data.add_items(&claw).unwrap();
    let drops = format!("{TIGERS}\t{drops}\n");
    with_quests(
        data,
        Lists {
            quests: THREE,
            drops: &drops,
            ..Lists::default()
        },
        claws(),
    )
    .unwrap()
}

fn claws() -> [String; 8] {
    let mut tables = tables();
    let (first, second) = (format!("SN_CON_{TIGERS}"), format!("SN_CON_{TIGERS}_2"));
    tables[1] = tables[1].replace(&format!("{first}\txxx"), &format!("{first}\t{second}"));
    tables[4] += &text(&second, "2 Tiger's Claw (%d)");
    tables[6] = tables[6].replace("Young Tiger/ Tiger", "Tiger");
    tables
}

/// The hunt for weasels has two lines, and the list has `monsters` for them.
fn with_a_second_line(monsters: &str) -> Result<RefData, String> {
    let mut tables = tables();
    let (first, second) = (format!("SN_CON_{WEASELS}"), format!("SN_CON_{WEASELS}_2"));
    tables[1] = tables[1].replace(&format!("{first}\txxx"), &format!("{first}\t{second}"));
    tables[4] += &text(&second, "Hunt 5 Champion Weasels (%d)");
    let list = THREE.replacen("\t-\t-\t-\n", &format!("\t-\t{monsters}\t-\n"), 1);
    listed(
        Lists {
            quests: &list,
            ..Lists::default()
        },
        tables,
    )
}

/// The three where the soldier sends to the trader Tina with a letter and a parcel
/// instead of hunting weasels. She pays for them.
pub(crate) fn given_errand() -> RefData {
    refdata(errand("Letter Delivery")).unwrap()
}

/// [`tables`] where the quest of the soldier names no monster but Tina, and its line is
/// `line`.
fn errand(line: &str) -> [String; 8] {
    let mut tables = tables();
    tables[4] = tables[4].replace("Hunt 14 Weasel (%d)", line);
    let monsters = "<strong><font>• Monster</font></strong><br>";
    let npcs = "<strong><font>• NPC</font></strong><br>Soldier Iyang / Specialty Trader Tina";
    tables[6] = tables[6].replace(
        &format!("{monsters}Old Weasel/ Weasel<br>"),
        &format!("{npcs}<br><br>{monsters}None<br>"),
    );
    tables
}

/// The same where Tina answers the letter, the parcel is for the merchant Jodaesan, and
/// the soldier pays when the hero is back from both.
pub(crate) fn given_round() -> RefData {
    let own = format!("ITEM_{WEASELS}");
    let answer = "ITEM_QNO_EU_SPECIAL_1_01/ITEM_QNO_EU_SPECIAL_1_02";
    let ways = [
        format!("NPC_EU_SPECIAL\t{own}_01\t{answer}\t11>0>12\t13\t14\t15"),
        format!("NPC_CH_SPECIAL\t{own}_02\t-\t16\t-\t-\t-"),
    ];
    with_ways(errand("Delivery"), "1>2>3,1,4,5,6,7,8,9,10,0", &ways)
}

/// The same where the letter is lost, and whichever of the two the hero asks last has it.
/// Both say something else from then on.
pub(crate) fn given_search() -> RefData {
    let way = |npc, says| format!("{npc}\t-\tITEM_{WEASELS}_01\t{says}\t9|13\t10\t-");
    let ways = [way("NPC_EU_SPECIAL", "7|8"), way("NPC_CH_SPECIAL", "11|12")];
    with_ways(errand("Search"), "1,1,2,3,4,0,5,6,0,0", &ways)
}

/// The same where the soldier only has something to tell, in two pages, and gives nothing.
/// The player reads the text 7 at the end.
pub(crate) fn given_tale() -> RefData {
    let tables = errand("Listen").map(|table| table.replace("1000\t2752\t0", "0\t0\t0"));
    let way = "NPC_CH_SOLDIER_EA1\t-\t-\t-\t-\t-\t7".to_owned();
    with_ways(tables, "1,1,2,3,4,0,5>0>6,0,0,0", &[way])
}

/// The same where the hero has the last word, and its berserk gets the second level for it.
pub(crate) fn given_pill() -> RefData {
    let (paid, risen) = ("1000\t2752\t0\t0\t0\txxx\t0", "0\t0\t0\t0\t0\txxx\t2");
    let tables = errand("Listen").map(|table| table.replace(paid, risen));
    let way = "NPC_CH_SOLDIER_EA1\t-\t-\t-\t-\t-\t-".to_owned();
    with_ways(tables, "1,1,2,3,4,0,5>0>6>7,0,0,0", &[way])
}

/// The same where the soldier waits for the hero to come back in a party.
pub(crate) fn given_muster() -> RefData {
    let way = "NPC_CH_SOLDIER_EA1\t-\t-\t-\t-\t-\t-".to_owned();
    with_ways(errand("Come back"), "1,1,2,3,4,0,6,0,0,7", &[way])
}

/// What Tina has for the hero of [`given_steps`], of which it gets one: gloves of cloth for a man and
/// for a woman, and light ones for a woman.
pub(crate) const GLOVES: [u32; 3] = [971, 1727, 1475];

/// The steps of [`given_steps`].
const STEPS: [&str; 4] = [
    "1>2\tNPC_EU_SPECIAL\t-\t-\texp=60/gold=200/\
     ITEM_CH_M_CLOTHES_01_AA_A|ITEM_CH_W_CLOTHES_01_AA_A|ITEM_CH_W_LIGHT_01_AA_A\t\
     7>0>8\t9\t10\tNPC_CH_SOLDIER_EA1=11",
    "1>3\tNPC_EU_SPECIAL\tITEM_CH_W_CLOTHES_01_AA_A\t-\t-\t12\t-\t-\tNPC_EU_SPECIAL=13",
    "2>4\tNPC_CH_SPECIAL\t-\tITEM_ETC_HP_POTION_01=2\t-\t14>0\t-\t-\t-",
    "3>1\t-\t-\t-\texp=350/ITEM_QNO_CH_SOLDIER_EA1_1_02\t-\t-\t-\tNPC_CH_SOLDIER_EA1=15>0>16",
];

/// The three where the soldier leads the hero step by step: to Tina, who has gloves for it, once
/// more to her when it wears them, to the merchant Jodaesan, who wants two potions, and then to the
/// weasels. The tables do not say what he gives for it.
pub(crate) fn given_steps() -> RefData {
    with_steps(&STEPS.join("\n")).unwrap()
}

/// The same with these `steps`, one in a line.
fn with_steps(steps: &str) -> Result<RefData, String> {
    let mut data = known();
    for (id, code, kind, sex) in [
        ("971", "ITEM_CH_M_CLOTHES_01_AA_A", "1", "1"),
        ("1727", "ITEM_CH_W_CLOTHES_01_AA_A", "1", "0"),
        ("1475", "ITEM_CH_W_LIGHT_01_AA_A", "2", "0"),
    ] {
        let type_ids = [(9, "3"), (10, "1"), (11, kind), (12, "5")];
        let glove = [&[(1, id), (2, code), (57, "1"), (58, sex)][..], &type_ids].concat();
        data.add_items(&row(161, &glove)).unwrap();
    }
    let mut tables = tables();
    let rewards = tables[2].lines();
    let others = rewards.filter(|reward| !reward.contains(WEASELS));
    tables[2] = others.map(|reward| format!("{reward}\n")).collect();
    for number in 2..=4 {
        tables[4] += &text(&format!("SN_CON_{WEASELS}_{number:02}"), "...");
    }
    tables[5] += &talk(WEASELS, 7..=16);
    let hunt = "\t-\tMOB_CH_GYO+MOB_CH_GYO_CLON\t1,1,2,3,0,4,5,6,0,0\n";
    let steps = steps.lines().map(|step| format!("{WEASELS}\t{step}\n"));
    let lists = Lists {
        quests: &THREE.replacen("\t-\t-\t-\n", hunt, 1),
        steps: &steps.collect::<String>(),
        ..Lists::default()
    };
    with_quests(data, lists, tables)
}

/// The three where nobody gives the quest of the soldier: it comes to the hero by itself on its
/// level, which is 3, and Tina and the merchant Jodaesan both pay 5 potions for it.
pub(crate) fn given_gift() -> RefData {
    let mut tables = errand("Talk with a trader");
    tables[3] += &gift("ITEM_ETC_HP_POTION_01", 5);
    let tables = tables.map(|table| table.replace("1000\t2752\t0", "0\t0\t0"));
    let comes = "\t0>NPC_EU_SPECIAL/NPC_CH_SPECIAL\t-\t0,0,0,0,0,2,1,0,3,0\n";
    let lists = Lists {
        quests: &THREE.replacen("\t-\t-\t-\n", comes, 1),
        ..Lists::default()
    };
    listed(lists, tables).unwrap()
}

/// The three where the soldier hands over a box that Tina takes and answers with a confirmation,
/// and wants 20 weasels besides, as the special traders of the user's data do. He pays 5 potions
/// and nothing else. He says another text where only the kills, only the errand or both are left,
/// and one where the bag is too full for the box, which is not the one for the reward.
pub(crate) fn given_trade() -> RefData {
    let mut tables = tables();
    let (first, second) = (format!("SN_CON_{WEASELS}"), format!("SN_CON_{WEASELS}_2"));
    tables[1] = tables[1].replace(&format!("{first}\txxx"), &format!("{first}\t{second}"));
    tables[4] = tables[4].replace("Hunt 14 Weasel (%d)", "Deliver the box to Tina");
    tables[4] += &text(&second, "Hunt 20 Weasel (%d)");
    tables[5] += &talk(WEASELS, 7..=13);
    tables[3] += &gift("ITEM_ETC_HP_POTION_01", 5);
    let tables = tables.map(|table| table.replace("1000\t2752\t0", "0\t0\t0"));
    let texts = "1,1,2,3,6,8,12,13,0,0,4,5,7";
    let list = THREE.replacen(
        "\t-\t-\t-\n",
        &format!("\t-\tMOB_CH_GYO+MOB_CH_GYO_CLON\t{texts}\n"),
        1,
    );
    let own = format!("ITEM_{WEASELS}");
    let tina = format!("{WEASELS}\t1\tNPC_EU_SPECIAL\t{own}_01\t{own}_02\t9\t10\t11\t-\n");
    listed(
        Lists {
            quests: &list,
            visits: &tina,
            ..Lists::default()
        },
        tables,
    )
    .unwrap()
}

/// The quests of `tables`, where the list has `texts` for the one of the soldier, and one
/// of `ways` for each of its lines.
fn with_ways(mut tables: [String; 8], texts: &str, ways: &[String]) -> RefData {
    if ways.len() == 2 {
        let line = format!("SN_CON_{WEASELS}");
        let two = format!("{line}\t{line}_2");
        tables[1] = tables[1].replace(&format!("{line}\txxx"), &two);
        tables[4] += &text(&format!("{line}_2"), "...");
    }
    tables[5] += &talk(WEASELS, 7..=16);
    let list = THREE.replacen("\t-\n", &format!("\t{texts}\n"), 1);
    let visits = (1..).zip(ways);
    let visits = visits.map(|(line, way)| format!("{WEASELS}\t{line}\t{way}\n"));
    listed(
        Lists {
            quests: &list,
            visits: &visits.collect::<String>(),
            ..Lists::default()
        },
        tables,
    )
    .unwrap()
}

/// A trial for the quest of the soldier, as the list has it: the wolf comes up after two
/// seconds, a weasel with it and one more every ten, and the hero has to live for a minute.
/// The soldier hands over the letter for it.
const TRIAL: &str = "QNO_CH_SOLDIER_EA1_1\t1\t2\t8\t9\t9\t2\t-\t\
    MOB_EU_BARUSWOLF_CLON 25000 900 0 1400 5 6\tMOB_CH_GYO 25000 900 0 1400 0 0\t10\t1\t\
    10\t11\t-\tITEM_QNO_CH_SOLDIER_EA1_1_01\t-\t-\t-\t-\n";

/// Another, where the wolf is a ghost. A scene comes first, and who kills the wolf in Berserk
/// has a skin instead of the letter.
const GHOST: &str = "QNO_CH_SOLDIER_EA1_1\t1\t2\t8\t-\t9\t2\tROC\t\
    MOB_EU_BARUSWOLF_CLON 25000 900 0 1400 0 0\t-\t0\t1\t10\t-\t11\t\
    ITEM_QNO_CH_SOLDIER_EA1_1_01\tITEM_QNO_CH_SOLDIER_EA1_1_02\t-\t-\t-\n";

/// One where there is nothing but a scene.
const SCENE: &str = "QNO_CH_SOLDIER_EA1_1\t1\t2\t8\t-\t-\t2\tROC\t-\t-\t0\t0\t-\t-\t-\t-\t-\t-\t\
    -\t-\n";

/// The three where the soldier sends the hero into that trial.
pub(crate) fn given_trial() -> RefData {
    with_trial(TRIAL).unwrap()
}

/// The three where he sends it to see something.
pub(crate) fn given_scene() -> RefData {
    with_trial(SCENE).unwrap()
}

/// The three where he sends it to the ghost.
pub(crate) fn given_ghost() -> RefData {
    with_trial(GHOST).unwrap()
}

/// The three where he hands over three snares for that trial, in which who steps into one
/// stands still for ten seconds.
pub(crate) fn given_snares() -> RefData {
    with_trial(&TRIAL.replace("_01\t-\t-\t", "_01=3\t-\t10\t")).unwrap()
}

fn with_trial(trial: &str) -> Result<RefData, String> {
    let mut tables = errand("Pass the test");
    tables[5] += &talk(WEASELS, 7..=11);
    let list = THREE.replacen("\t-\n", "\t1,1,2,3,4,5,6,7,0,0\n", 1);
    listed(
        Lists {
            quests: &list,
            trials: trial,
            ..Lists::default()
        },
        tables,
    )
}

/// The three where the soldier shows the hero something, and that leads into the trial of the
/// merchant: a friend comes, who brings it to one of two places, while two weasels come every
/// minute. There the friend says two things, and the hero is paid.
pub(crate) fn given_escort() -> RefData {
    with_escort(FRIEND, "paid").unwrap()
}

/// The same where the hero has to be at one place. Then it sees something more, and comes out
/// beside the merchant, who pays.
pub(crate) fn given_escort_out() -> RefData {
    let friend = FRIEND
        .replace("25000 1300 0 1400 50/", "")
        .replace("companion", "character")
        .replace("14+15\t-\t-", "-\tROC 3\t25000 500 0 1400");
    with_escort(&friend, "-").unwrap()
}

/// Who goes with the hero, as the list has it.
const FRIEND: &str = "QNO_CH_SPECIAL_1\tMOB_QT_01_DOWB_COS\t\
    25000 1300 0 1400 50/25000 900 0 1000 50\tcompanion\t10\t11\t12,13\t14+15\t-\t-\n";

fn with_escort(friend: &str, then: &str) -> Result<RefData, String> {
    let mut tables = errand("See what there is");
    tables[4] = tables[4].replace("Collect 7 Tiger's Molar (%d)", "Go with a friend");
    tables[5] += &talk(WEASELS, 7..=8);
    tables[5] += &talk(TIGERS, 8..=15);
    let list = THREE
        .replacen("\t-\n", "\t1,1,2,3,4,5,6,7,0,0\n", 1)
        .replacen("\t-\n", "\t0,0,0,0,5,0,6,7,0,0\n", 1);
    let scene = SCENE.replace("\t-\n", &format!("\t{TIGERS}\n"));
    let weasels = ["MOB_CH_GYO 90 100"; 2].join("+");
    let way = format!(
        "{TIGERS}\t1\t14\t-\t-\t-\t2\tROC\t-\t{weasels}\t60\t12\t-\t9\t-\t-\t-\t-\t\
         INS_FRIEND\t{then}\n"
    );
    let lists = Lists {
        quests: &list,
        trials: &(scene + &way),
        escorts: friend,
        takers: &format!("{TIGERS}\t-\t-\t-\t^{WEASELS}\n"),
        ..Lists::default()
    };
    listed(lists, tables)
}

/// The three where his trial is for a party. It gets in with his letter where he stands. Then the
/// wolf says something, and somebody answers.
pub(crate) fn given_company() -> RefData {
    with_company("").unwrap()
}

/// The three where he sends a party into his trial, which has three foes: the wolf, a tiger in the
/// same world, for which there is only the time that is left, and a weasel in another.
pub(crate) fn given_foes() -> RefData {
    with_foes(FOES, "8", LAST).unwrap()
}

/// The same where all three come in one world, with one time for them, and where the leader of the
/// party can say that it would rather not go.
pub(crate) fn given_generals() -> RefData {
    with_foes(FOES, "8>21", (0, "-")).unwrap()
}

/// How many minutes there are for the weasel, and its world.
const LAST: (u8, &str) = (1, "INS_FRIEND");

/// The parties for these foes, as the list has them.
const FOES: &str = "QNO_CH_SOLDIER_EA1_1\t-\t-\t-,9,10\t11\t13\t14,14\t15\t16\t-\t-\t-\n\
    QNO_CH_SOLDIER_EA1_1\t-\t-\t-,9,10\t12\t13\t14,14\t17\t18\t-\t-\t-\n\
    QNO_CH_SOLDIER_EA1_1\t-\t-\t-,9,10\t12\t13\t14,14\t19\t20\t-\t-\t-\n";

fn with_foes(parties: &str, enter: &str, last: (u8, &str)) -> Result<RefData, String> {
    let mut tables = errand("Pass the test");
    tables[5] += &talk(WEASELS, 7..=21);
    let list = THREE.replacen("\t-\n", "\t1,1,2,3,4,5,6,7,0,0\n", 1);
    let foe = |enter: &str, foe: &str, lasts: u8, things: &str, world: &str| {
        format!(
            "{WEASELS}\t1\t3\t{enter}\t-\t10\t2\t-\t{foe} 5 6\t-\t0\t{lasts}\t-\t-\t-\t\
             {things}\t-\t{world}\t-\n"
        )
    };
    let things = "ITEM_QNO_CH_SOLDIER_EA1_1_01\tITEM_QNO_CH_SOLDIER_EA1_1_02";
    let trials = [
        foe(enter, "MOB_EU_BARUSWOLF_CLON", 1, things, "-"),
        foe("-", "MOB_CH_TIGER", 0, "-\t-", "-"),
        foe("-", "MOB_CH_GYO", last.0, "-\t-", last.1),
    ];
    let lists = Lists {
        quests: &list,
        trials: &trials.concat(),
        parties,
        ..Lists::default()
    };
    listed(lists, tables)
}

/// The same where he hands over horns that call the wolf where he stands and a tiger elsewhere.
/// When one is dead everybody near it has its sign, and the blood of a weasel makes the letter of
/// both signs.
pub(crate) fn given_signs() -> RefData {
    with_company(SIGNS).unwrap()
}

const SIGNS: &str =
    "QNO_CH_SOLDIER_EA1_1\t1\tITEM_QNO_CH_SPECIAL_1_01=3\t-\t25000 350 0 1419 100\t\
    MOB_EU_BARUSWOLF_CLON\tITEM_QNO_EU_SPECIAL_1_01=1\tall\t-\t0\t8,0,0,0,0,0,0,9\t-\t12\t13\t14\n\
    QNO_CH_SOLDIER_EA1_1\t1\tITEM_QNO_CH_SPECIAL_1_01=0\t-\t25000 950 0 1419 100\t\
    MOB_CH_TIGER\tITEM_QNO_EU_SPECIAL_1_02=1\tall\t-\t0\t8,0,0,0,0,0,0,9\t-\t-\t-\t-\n\
    QNO_CH_SOLDIER_EA1_1\t1\t\
    ITEM_QNO_CH_SOLDIER_EA1_1_02+ITEM_QNO_EU_SPECIAL_1_01+ITEM_QNO_EU_SPECIAL_1_02\t\
    MOB_CH_GYO\t-\t-\tITEM_QNO_CH_SOLDIER_EA1_1_01=1\t100\t-\t0\t0,0,0,0,0\t-\t-\t-\t-\n";

fn with_company(tools: &str) -> Result<RefData, String> {
    let mut tables = errand("Pass the test");
    tables[5] += &talk(WEASELS, 7..=20);
    let list = THREE.replacen("\t-\n", "\t1,1,2,3,4,5,6,7,0,0\n", 1);
    let letter = "ITEM_QNO_CH_SOLDIER_EA1_1_01";
    let trial = format!(
        "{WEASELS}\t1\t2\t-\t-\t10\t2\t-\tMOB_EU_BARUSWOLF_CLON 5 6\t-\t0\t1\t-\t-\t-\t\
         {letter}\t-\t-\t-\t-\n"
    );
    let party = format!(
        "{WEASELS}\t{letter}\t25000 350 0 1419 100/25000 600 0 1419 100\t8,9,10\t11+12\t13\t\
         14,14\t15\t16\t17>18>19\t20\t4\n"
    );
    let lists = Lists {
        quests: &list,
        trials: &trial,
        parties: &party,
        tools,
        ..Lists::default()
    };
    listed(lists, tables)
}

/// A tool for the quest of the soldier, as the list has it: weasels drop it, and a hero that
/// works with it for ten seconds where the soldier stands has a skin or, now and then, a
/// rag.
pub(crate) const KNIFE: &str = "ITEM_QNO_CH_SOLDIER_EA1_1_01\tMOB_CH_GYO_CLON+MOB_CH_GYO\t\
    25000 350 0 1419 100/25001 1 2 3 40\t-\tITEM_QNO_CH_SOLDIER_EA1_1_02\t70\t\
    ITEM_QNO_EU_SPECIAL_1_01\t10\t8,9,0,11,10\t-\t-\t-\t-";

/// Another, which the soldier hands over, and once more to who has none left. It calls two
/// wolves that have a skin.
pub(crate) const HORN: &str = "ITEM_QNO_CH_SOLDIER_EA1_1_01\t-\t-\tMOB_EU_BARUSWOLF_CLON=2\t\
    ITEM_QNO_CH_SOLDIER_EA1_1_02\t100\t-\t0\t0,9,0,0,0\t-\t12\t13\t-";

/// One more, a snare: the soldier hands three over, and once more on another day. What steps
/// into it gives a skin 2 of 100 times and a rag 28 times.
pub(crate) const NET: &str = "ITEM_QNO_CH_SOLDIER_EA1_1_01=3\t-\t-\t-\t\
    ITEM_QNO_CH_SOLDIER_EA1_1_02\t2\tITEM_QNO_EU_SPECIAL_1_01=28\t0\t0,9,10,11,8\t-\t\
    12\t13\t14";

/// One more, a charm that weasels drop. The hero has a skin when it uses that on a wolf.
pub(crate) const CHARM: &str = "ITEM_QNO_CH_SOLDIER_EA1_1_01\tMOB_CH_GYO_CLON+MOB_CH_GYO\t\
    MOB_EU_BARUSWOLF_CLON 300\t-\tITEM_QNO_CH_SOLDIER_EA1_1_02\t100\t-\t0\t\
    8,9,0,0,0,10\t-\t-\t-\t-";

/// One more, a stone that turns into a skin when a wolf dies. The soldier hands three over.
pub(crate) const STONE: &str = "ITEM_QNO_CH_SOLDIER_EA1_1_01=3\t-\tMOB_EU_BARUSWOLF_CLON\t-\t\
    ITEM_QNO_CH_SOLDIER_EA1_1_02\t100\t-\t0\t0,9,0,11,0\t-\t-\t-\t-";

/// One more, a cage that takes a wolf alive and lies on the ground like the snare: the hero has a
/// wolf in it for 20 minutes, which one more comes to free every minute. It is less often that one
/// above the hero is caught. He uses it with others only.
pub(crate) const CAGE: &str = "ITEM_QNO_CH_SOLDIER_EA1_1_01=3\t-\t-\t-\t\
    ITEM_QNO_CH_SOLDIER_EA1_1_02\t50-3\t-\t0\t0,9,10,11,0,0,8,14\t\
    20 7,12,13,14 MOB_EU_BARUSWOLF_CLON\t12\t13\t-";

/// Two, of which the soldier hands over the first: who works with it for ten seconds where he stands
/// has a rag, one at most, and that calls a wolf that has a skin.
pub(crate) const SHEARS: &str = "ITEM_QNO_CH_SOLDIER_EA1_1_01=3\t-\t25000 350 0 1419 100\t-\t\
    ITEM_QNO_EU_SPECIAL_1_01=1\t100\t-\t10\t8,0,0,0,0\t-\t12\t13\t14\n\
    QNO_CH_SOLDIER_EA1_1\t1\tITEM_QNO_EU_SPECIAL_1_01=0\t-\t-\tMOB_EU_BARUSWOLF_CLON\t\
    ITEM_QNO_CH_SOLDIER_EA1_1_02\t100\t-\t0\t9,0,0,0,0\t-\t-\t-\t-";

/// The three where the soldier wants two skins, which the hero gets with the `tool`.
pub(crate) fn given_tool(tool: &str) -> RefData {
    with_tool(tool).unwrap()
}

fn with_tool(tool: &str) -> Result<RefData, String> {
    let mut tables = tables();
    tables[4] = tables[4].replace("Hunt 14 Weasel (%d)", "Collect 2 skins (%d)");
    tables[5] += &talk(WEASELS, 7..=14);
    let list = THREE.replacen("\t-\n", "\t1,1,2,3,4,5,6,7,0,0\n", 1);
    let tools = format!("{WEASELS}\t1\t{tool}\n");
    listed(
        Lists {
            quests: &list,
            tools: &tools,
            ..Lists::default()
        },
        tables,
    )
}

/// A trap for the quest of the soldier, as the list has it: he hands three over for a weasel,
/// and once more on another day.
pub(crate) const TRAP: &str =
    "ITEM_QNO_CH_SOLDIER_EA1_1_01=3\tMOB_CH_GYO\tMOB_QT_01_DOWB_COS\t20\t\
    8,9,10,11,12,13,14,15\t16\t17\t18";

/// The three where the soldier wants a weasel alive, which the hero catches with the `trap`.
pub(crate) fn given_catch(trap: &str) -> RefData {
    with_trap(trap).unwrap()
}

fn with_trap(trap: &str) -> Result<RefData, String> {
    let mut tables = errand("Capture Weasel");
    tables[5] += &talk(WEASELS, 7..=18);
    let list = THREE.replacen("\t-\n", "\t1,1,2,3,4,5,6,7,0,0\n", 1);
    let catches = format!("{WEASELS}\t1\t{trap}\n");
    listed(
        Lists {
            quests: &list,
            catches: &catches,
            ..Lists::default()
        },
        tables,
    )
}

/// The three where the lists have `answers` to the offer of the hunt for weasels. The merchant asks
/// from level 3 on, `after` other quests.
pub(crate) fn given_answers(texts: &str, answers: &str, after: &str) -> RefData {
    let takers = format!("{TIGERS}\t3\t-\t-\t{after}\n");
    let lists = Lists {
        takers: &takers,
        answers,
        ..Lists::default()
    };
    with_nine_texts(texts, lists).unwrap()
}

/// The three where the merchant asks for molars only while the hunt for weasels runs. He pays three
/// nets for them, and hands over as many again once a day of the world. The day on which he paid
/// counts if `paid` is x.
pub(crate) fn given_refill(paid: &str) -> RefData {
    let nets = "ITEM_QNO_CH_SOLDIER_EA1_1_01=3";
    with_refill('~', &format!("{nets}\t{paid}\t9\t10\t11\t12")).unwrap()
}

/// The same where he does both until the hunt for weasels is done, and hands over more to who has
/// some nets left, too.
pub(crate) fn given_refill_until() -> RefData {
    let nets = "ITEM_QNO_CH_SOLDIER_EA1_1_01=3";
    with_refill('<', &format!("{nets}\t-\t-\t10\t11\t12")).unwrap()
}

/// He does so as long as the hunt for weasels is as the sign `during` has it.
fn with_refill(during: char, refill: &str) -> Result<RefData, String> {
    let mut tables = tables();
    tables[3] += &gift_of_tigers("ITEM_QNO_CH_SOLDIER_EA1_1_01", 3);
    tables[5] += &talk(TIGERS, 8..=12);
    let texts = format!("{TIGERS}\t-\t-\t2,2,3,4,5,8,6,7,0,0");
    let quests = THREE.replace(&format!("{TIGERS}\t-\t-\t-"), &texts);
    let takers = format!("{TIGERS}\t3\t-\t-\t{during}{WEASELS}\n");
    let refills = format!("{TIGERS}\t{refill}\n");
    let lists = Lists {
        quests: &quests,
        takers: &takers,
        refills: &refills,
        ..Lists::default()
    };
    listed(lists, tables)
}

/// The three where the merchant drinks with who hunts weasels. He can take 50, and the first drink
/// is worth 20 to him and the other 30. Then he trades his ring for a seal or for 1000 gold.
pub(crate) fn given_game() -> RefData {
    with_game(GAME).unwrap()
}

const GAME: &str =
    "ITEM_QNO_CH_SOLDIER_EA1_1_01=20=4=5/ITEM_QNO_CH_SOLDIER_EA1_1_02=30=6=7\t50 50 10\t\
     8,9,10,11,12,13,14,15\tITEM_QNO_EU_SPECIAL_1_02 16,17,18/1000 19,20,21,22";

fn with_game(bet: &str) -> Result<RefData, String> {
    let ring = "ITEM_QNO_EU_SPECIAL_1_01";
    let drinks = "ITEM_QNO_CH_SOLDIER_EA1_1_01/ITEM_QNO_CH_SOLDIER_EA1_1_02";
    let mut tables = tables();
    tables[3] += &gift_of_tigers(ring, 1);
    tables[5] += &talk(TIGERS, 8..=22);
    let texts = format!("{TIGERS}\t-\t->{ring}\t2,2,0,0,0,3,0,0,0,0");
    let lists = Lists {
        quests: &THREE.replace(&format!("{TIGERS}\t-\t-\t-"), &texts),
        takers: &format!("{TIGERS}\t3\t-\t-\t~{WEASELS}+{drinks}\n"),
        bets: &format!("{TIGERS}\t{bet}\n"),
        ..Lists::default()
    };
    listed(lists, tables)
}

/// The three where a weasel and a tiger are for whom the list says in `share`.
pub(crate) fn given_shared(share: &str) -> Result<RefData, String> {
    let lists = Lists {
        quests: THREE,
        shares: &format!("{WEASELS}\t{share}\n{TIGERS}\t{share}\n"),
        ..Lists::default()
    };
    listed(lists, tables())
}

/// The three where the merchant asks from level 3 on what the list has in `after`.
pub(crate) fn given_after(after: &str) -> RefData {
    let lists = Lists {
        quests: THREE,
        takers: &format!("{TIGERS}\t3\t-\t-\t{after}\n"),
        ..Lists::default()
    };
    listed(lists, tables()).unwrap()
}

/// The three where the soldier hands over a knife with the hunt for weasels, which becomes another
/// with the last of them.
pub(crate) fn given_proof() -> RefData {
    let mut tables = tables();
    tables[5] += &talk(WEASELS, 7..=7);
    let knife = "ITEM_QNO_CH_SOLDIER_EA1_1";
    let proof = format!("0\t{knife}_01\t-\t-\t-\t{knife}_02\t100\t-\t0\t0,0,0,0,0\t-\t-\t-\t-");
    let lists = Lists {
        quests: &THREE.replacen("\t-\n", "\t1,1,2,3,4,7,5,6,0,0\n", 1),
        tools: &format!("{WEASELS}\t{proof}\n"),
        ..Lists::default()
    };
    listed(lists, tables).unwrap()
}

/// The three where the hunt for weasels has these `times` in the list for them.
pub(crate) fn given_times(times: &str) -> Result<RefData, String> {
    let lists = Lists {
        times: &format!("{WEASELS}\t{times}\n"),
        ..Lists::default()
    };
    with_nine_texts("1,1,2,3,4,0,5,6,0,0", lists)
}

/// The three where a molar of the tigers is there for a quarter of an hour, and then a claw.
pub(crate) fn given_molars_that_spoil() -> RefData {
    let mut data = given();
    let claw = item("3956", "ITEM_QNO_CH_SPECIAL_1_02");
    data.add_items(&claw).unwrap();
    let mut tables = tables();
    tables[5] += &talk(TIGERS, 7..=7);
    let lists = Lists {
        quests: THREE,
        times: &format!("{TIGERS}\t15\t7\tITEM_QNO_CH_SPECIAL_1_02\t-\t-\t-\n"),
        ..Lists::default()
    };
    with_quests(data, lists, tables).unwrap()
}

/// The three with these `lists`, where the hunt for weasels has three more texts and the list of
/// quests has `texts` for it.
fn with_nine_texts(texts: &str, lists: Lists) -> Result<RefData, String> {
    let mut tables = tables();
    tables[5] += &talk(WEASELS, 7..=9);
    let quests = THREE.replacen("\t-\n", &format!("\t{texts}\n"), 1);
    let quests = &quests;
    listed(Lists { quests, ..lists }, tables)
}

/// The three where the soldier gives his quest to who the list has as `taker`.
pub(crate) fn given_to(taker: &str) -> RefData {
    let takers = format!("{WEASELS}\t{taker}\t-\n");
    listed(
        Lists {
            quests: THREE,
            takers: &takers,
            ..Lists::default()
        },
        tables(),
    )
    .unwrap()
}

/// The same where the tables have `instead` for `said`.
pub(crate) fn given_with(said: &str, instead: &str) -> RefData {
    refdata(tables().map(|table| table.replace(said, instead))).unwrap()
}

/// The three where the hunts for weasels and for wolves have other code names. The soldier is
/// known by that of his quest, so the list names him.
pub(crate) fn given_named(weasels: &str, wolves: &str) -> RefData {
    let named = |text: &str| text.replace(WEASELS, weasels).replace(WOLVES, wolves);
    let quests = THREE.replacen("\t-", "\tNPC_CH_SOLDIER_EA1", 1);
    let lists = Lists {
        quests: &named(&quests),
        ..Lists::default()
    };
    listed(lists, tables().map(|table| named(&table))).unwrap()
}

/// The three where the soldier asks for traders and hunters instead of weasels.
pub(crate) fn given_a_war() -> RefData {
    let mut tables = tables();
    let line = "Executing 20 Hunters at Level 105 and Higher (%d)";
    tables[4] = tables[4].replace("Hunt 14 Weasel (%d)", line);
    let foes = "Trader and Hunter Union Members at Level 105 and Higher";
    tables[6] = tables[6].replace("Old Weasel/ Weasel", foes);
    refdata(tables).unwrap()
}

/// The three quests and [`HEARTS`], as the user's data has it.
pub(crate) fn given_hearts() -> RefData {
    let mut tables = tables();
    let keys = format!("SN_{HEARTS}\tSN_PAY_{HEARTS}\txxx\tSN_PAYCON_{HEARTS}\tSN_NN_{HEARTS}");
    tables[0] += &format!("1\t29\t{HEARTS}\t20\t<KOR>\t{keys}\tSN_NC_{HEARTS}\t\n");
    let none = ["xxx"; 7].join("\t");
    tables[1] += &format!("{HEARTS}\t<KOR>\t0\txxx\t1\tSN_CON_{HEARTS}\t{none}\t0\txxx\txxx\t0\n");
    refdata(tables).unwrap()
}

/// The row of what a trap turns a monster into, a companion of level 12.
fn captive_row() -> String {
    let model = [(1, "14903"), (2, "MOB_QT_01_DOWB_COS"), (9, "1"), (10, "2")];
    let kind = [(11, "3"), (12, "6"), (57, "12"), (59, "359"), (50, "20")];
    let speeds = [(46, "37"), (47, "55")];
    row(105, &[&model[..], &kind[..], &speeds[..]].concat())
}

/// The row of an item of which a slot holds 250.
fn item(id: &str, code: &str) -> String {
    item_by(id, code, "250")
}

/// The row of an item of which a slot holds `most`.
fn item_by(id: &str, code: &str, most: &str) -> String {
    let kind = [(9, "3"), (10, "3"), (11, "9")];
    let more = [(1, id), (2, code), (13, "180000"), (21, "1"), (57, most)];
    row(161, &[&kind[..], &more].concat())
}

fn refdata(tables: [String; 8]) -> Result<RefData, String> {
    listed(
        Lists {
            quests: THREE,
            ..Lists::default()
        },
        tables,
    )
}

/// The quests of `lists`, which are like [`LISTS`], in `tables`, over the monsters, NPCs
/// and items that they name. The wolf of an event has the name of the ordinary one.
fn listed(lists: Lists, tables: [String; 8]) -> Result<RefData, String> {
    with_quests(known(), lists, tables)
}

fn with_quests(mut data: RefData, lists: Lists, tables: [String; 8]) -> Result<RefData, String> {
    data.add_quests(lists, tables.each_ref().map(String::as_str))?;
    Ok(data)
}

/// The items, the NPCs and the monsters of the quests. None of them stands anywhere.
fn known() -> RefData {
    let mut data = RefData::default();
    for (id, code) in [
        ("4", "ITEM_ETC_HP_POTION_01"),
        ("3955", "ITEM_QNO_CH_SPECIAL_1_01"),
        ("3950", "ITEM_QNO_CH_SOLDIER_EA1_1_01"),
        ("3951", "ITEM_QNO_CH_SOLDIER_EA1_1_02"),
        ("3952", "ITEM_QNO_EU_SPECIAL_1_01"),
        ("3953", "ITEM_QNO_EU_SPECIAL_1_02"),
    ] {
        data.add_items(&item(id, code)).unwrap();
    }
    for (id, code, most) in [
        ("3673", "ITEM_QSP_ALL_POTION_1_01", "5"),
        ("3674", "ITEM_QSP_ALL_POTION_1_02", "50"),
    ] {
        data.add_items(&item_by(id, code, most)).unwrap();
    }
    for (id, code, kind) in [
        ("2010", "NPC_CH_SPECIAL", "2"),
        ("2033", "NPC_CH_SOLDIER_EA1", "2"),
        ("7500", "NPC_EU_SPECIAL", "2"),
        ("1936", "MOB_CH_GYO_CLON", "1"),
        ("1937", "MOB_CH_GYO", "1"),
        ("1946", "MOB_CH_TIGER_CLON", "1"),
        ("1947", "MOB_CH_TIGER", "1"),
        ("5854", "MOB_EU_BARUSWOLF_CLON", "1"),
        ("9000", "MOB_EVE_STRONG_EU_BARUSWOLF_CLON", "1"),
    ] {
        let name = format!("SN_{code}");
        let values = [
            (1, id),
            (2, code),
            (5, &*name),
            (9, "1"),
            (10, "2"),
            (11, kind),
            (59, "1"),
        ];
        data.add_characters(&row(105, &values)).unwrap();
    }
    data.add_characters(&captive_row()).unwrap();
    data
}

fn hunt(line: &str, monsters: &[u32], count: u32) -> Goal {
    Goal {
        line: line.to_owned(),
        first: Vec::new(),
        task: Task::Hunt {
            monsters: monsters.to_vec(),
            rarity: None,
        },
        count,
    }
}

fn pieces(line: &str, monsters: &[u32], count: u32, item: u32) -> Goal {
    let monsters = monsters.to_vec();
    Goal {
        line: line.to_owned(),
        first: Vec::new(),
        task: Task::Gather { monsters, item },
        count,
    }
}

/// What is said with the texts `numbers` of the quest `code`, 0 for "Next".
fn speech(code: &str, numbers: &[u8]) -> Speech {
    let key = |number: &u8| match number {
        0 => "SN_TALK_COMMON_NEXT".to_owned(),
        number => format!("SN_TALK_{code}_{number:02}"),
    };
    numbers.iter().map(key).collect()
}

/// Texts of the quest `code` that are said at once, by their numbers, 0 for none, and none of
/// the four that only some quests have.
fn said(code: &str, numbers: [u8; 10]) -> [Speech; 14] {
    let [a, b, c, d, e, f, g, h, i, j] = numbers;
    said_all(code, [a, b, c, d, e, f, g, h, i, j, 0, 0, 0, 0])
}

/// The same with those four.
fn said_all(code: &str, numbers: [u8; 14]) -> [Speech; 14] {
    numbers.map(|number| match number {
        0 => Speech::new(),
        number => speech(code, &[number]),
    })
}

fn the_three() -> [Quest; 3] {
    [
        Quest {
            id: 5,
            code: "QNO_CH_SOLDIER_EA1_1".to_owned(),
            level: 3,
            from: 0,
            country: None,
            suit: None,
            times: 1,
            once: false,
            after: Vec::new(),
            instead: BTreeSet::new(),
            during: None,
            until: BTreeSet::new(),
            holds: vec![],
            reopens: BTreeSet::new(),
            starts_over: BTreeSet::new(),
            share: Share::InTurn,
            proof: None,
            refill: None,
            bet: None,
            limit: None,
            places: None,
            npc: Some(2033),
            payers: vec![2033],
            texts: said(WEASELS, [1, 1, 2, 3, 4, 0, 5, 6, 0, 0]),
            answers: Vec::new(),
            goals: vec![hunt("SN_CON_QNO_CH_SOLDIER_EA1_1", &[1936, 1937], 14)],
            steps: Vec::new(),
            drops: Drops::default(),
            gold: 1000,
            exp: 2752,
            skill_exp: 0,
            skill_points: 0,
            shrine_points: None,
            berserk_level: 0,
            items: vec![],
            own_country: false,
            blue: BlueValues::NONE,
            choice: vec![],
            hidden: false,
        },
        Quest {
            id: 48,
            code: "QNO_CH_SPECIAL_1".to_owned(),
            level: 13,
            from: 3,
            country: None,
            suit: None,
            times: 1,
            once: false,
            after: Vec::new(),
            instead: BTreeSet::new(),
            during: None,
            until: BTreeSet::new(),
            holds: vec![],
            reopens: BTreeSet::new(),
            starts_over: BTreeSet::new(),
            share: Share::InTurn,
            proof: None,
            refill: None,
            bet: None,
            limit: None,
            places: None,
            npc: Some(2010),
            payers: vec![2010],
            texts: said(TIGERS, [2, 2, 3, 4, 5, 0, 6, 7, 0, 0]),
            answers: Vec::new(),
            goals: vec![pieces("SN_CON_QNO_CH_SPECIAL_1", &[1946, 1947], 7, 3955)],
            steps: Vec::new(),
            drops: Drops::default(),
            gold: 4400,
            exp: 33660,
            skill_exp: 5000,
            skill_points: 0,
            shrine_points: None,
            berserk_level: 0,
            items: vec![],
            own_country: false,
            blue: BlueValues::NONE,
            choice: vec![],
            hidden: false,
        },
        Quest {
            id: 154,
            code: "QNO_EU_CONS_5".to_owned(),
            level: 5,
            from: 0,
            country: None,
            suit: None,
            times: 1,
            once: false,
            after: Vec::new(),
            instead: BTreeSet::new(),
            during: None,
            until: BTreeSet::new(),
            holds: vec![],
            reopens: BTreeSet::new(),
            starts_over: BTreeSet::new(),
            share: Share::InTurn,
            proof: None,
            refill: None,
            bet: None,
            limit: None,
            places: None,
            npc: Some(7500),
            payers: vec![7500],
            texts: said(WOLVES, [1, 1, 2, 3, 4, 0, 5, 6, 0, 0]),
            answers: Vec::new(),
            goals: vec![hunt("SN_CON_QNO_EU_CONS_5", &[5854], 20)],
            steps: Vec::new(),
            drops: Drops::default(),
            gold: 950,
            exp: 4160,
            skill_exp: 1500,
            skill_points: 0,
            shrine_points: None,
            berserk_level: 0,
            items: vec![],
            own_country: false,
            blue: BlueValues::NONE,
            choice: vec![],
            hidden: false,
        },
    ]
}

#[test]
fn a_quest_is_what_its_texts_say() {
    assert_eq!(given().quests(), the_three());
}

/// The whole list against the user's own files: none of its quests follows one
/// that is not in it, and each has its NPCs and its monsters in the world.
#[test]
#[ignore = "needs OPENROAD_TEXTDATA_DIR, the user's textdata folder"]
fn the_users_quests_can_be_given() {
    let dir = PathBuf::from(std::env::var("OPENROAD_TEXTDATA_DIR").unwrap());
    let data = RefData::load(&dir).unwrap();
    // Some monsters are only in worlds of which there are copies.
    let copied = data.worlds.values().flat_map(|world| &world.nests);
    let nests: Vec<_> = data.nests.iter().chain(copied).collect();
    let placed = |model: &u32| nests.iter().any(|nest| nest.ref_id == *model);
    // Others come up when something happens in such a world.
    let sent = |model: &u32| {
        let triggers = data.triggers.values().flatten();
        let mut deeds = triggers.flat_map(|trigger| &trigger.deeds);
        deeds.any(|deed| matches!(deed, Deed::Send { ref_id, .. } if ref_id == model))
    };

    let quests = data.quests();
    let champions = dir.join(NEST_FILES[0]).exists();
    let apart = ["=normal", "=champion", "=giant"];
    let tells_apart = |line: &&str| apart.iter().any(|rarity| line.contains(rarity));
    let listed = tsv::lines(LISTS.quests).filter(|line| champions || !tells_apart(line));
    let (hearts, others): (Vec<_>, Vec<_>) = quests.iter().partition(|quest| quest.code == HEARTS);
    assert_eq!((hearts.len(), others.len()), (1, listed.count()));
    let handed = |item: u32| {
        quests.iter().any(|quest| {
            let more = quest.refill.iter().flat_map(|refill| &refill.supply.things);
            let mut things = quest.parcel().into_iter().chain(more.copied());
            things.any(|(ref_id, _)| ref_id == item)
        })
    };
    for quest in others {
        let code = quest.code.as_str();
        let given = |id: &u32| quests.iter().any(|quest| quest.id == *id);
        let mut before = quest.after.iter().flat_map(BTreeMap::keys);
        assert!(before.all(given), "{code} follows another");
        assert!(
            quest.instead.iter().all(given),
            "{code} is there instead of another"
        );
        for answer in &quest.answers {
            assert!(given(&answer.closes), "an answer to {code} closes another");
        }
        let meanwhile = quest.steps.iter().flat_map(|step| &step.meanwhile);
        let others = quest.payers.iter().chain(meanwhile.map(|(npc, _)| npc));
        let mut npcs = quest.npc.iter().chain(others);
        assert!(npcs.all(placed), "{code} has an NPC that is nowhere");
        // A tool can call monsters that nobody meets elsewhere, and so can a captive.
        let called = |monster: &u32| {
            quest.tools().any(|tool| {
                let guard = tool.captive.as_ref().and_then(|captive| captive.guard);
                let mut calls = tool.calls.iter().map(|(called, _)| *called).chain(guard);
                calls.any(|called| called == *monster)
            })
        };
        for goal in &quest.goals {
            for tool in goal.tools().filter(|tool| tool.monsters.is_empty()) {
                let made = goal.first.iter().any(|first| first.piece == tool.item);
                assert!(made || handed(tool.item), "{code} has no tool");
            }
            let (monsters, rarity) = match &goal.task {
                Task::Hunt { monsters, rarity } => (monsters, rarity.unwrap_or(0)),
                // What nobody drops is from another quest, or the character had it before.
                Task::Gather { monsters, item } if monsters.is_empty() => {
                    let mut paid = quests.iter().flat_map(|quest| &quest.items);
                    let paid = paid.any(|(paid, _)| paid == item);
                    let mut brought = quest.holds.iter().flatten();
                    let there = paid || brought.any(|held| held == item);
                    assert!(there, "{code} has no item");
                    continue;
                }
                Task::Gather { monsters, .. } => (monsters, 0),
                Task::Slay { .. } | Task::Collection(_) => continue,
                Task::Visit(visit) => {
                    assert!(placed(&visit.npc), "{code} sends to nobody");
                    continue;
                }
                Task::Trial(trial) => {
                    let mut worlds = data.worlds.values();
                    let there = worlds.any(|world| world.name == trial.world);
                    assert!(there || data.worlds.is_empty(), "{code} has no world");
                    for trial in (0..).map_while(|others| trial.after(others)) {
                        let mut foes = trial.foe.iter().chain(&trial.helpers);
                        let comes_up = |foe: &Foe| data.monster(foe.model).is_some();
                        assert!(foes.all(comes_up), "{code} has no foe");
                        let goes_along =
                            |escort: &Escort| data.companion(escort.companion).is_some();
                        assert!(
                            trial.escort.iter().all(goes_along),
                            "nobody goes along in {code}"
                        );
                    }
                    continue;
                }
                Task::Tool(tool) if tool.monsters.is_empty() => continue,
                Task::Tool(tool) => (&tool.monsters, 0),
                Task::Catch(trap) => {
                    assert!(placed(&trap.monster), "{code} has no monster");
                    assert!(data.companion(trap.captive).is_some(), "{code}");
                    continue;
                }
            };
            let comes = |monster: &u32| placed(monster) || sent(monster) || called(monster);
            assert!(monsters.iter().any(comes), "{code} has no monsters");
            let mut nests = nests.iter().filter(|nest| monsters.contains(&nest.ref_id));
            let special = nests.any(|nest| nest.champions.is_some_and(|(share, _)| share > 0));
            assert!(special || rarity == 0, "{code} has no champions");
            let row = goal.item().and_then(|item| data.item(item));
            assert!(row.is_none_or(|row| row.can_pick()), "{code}");
        }
    }
    assert!(the_three().iter().all(|quest| quests.contains(quest)));
}

#[test]
fn of_two_lines_each_has_its_own_monster() {
    let mut tables = tables();
    tables[1] = tables[1].replace(
        "SN_CON_QNO_EU_CONS_5\txxx",
        "SN_CON_QNO_EU_CONS_5\tSN_CON_QNO_EU_CONS_5_2",
    );
    tables[4] += &text("SN_CON_QNO_EU_CONS_5_2", "Hunt 7 Weasels (%d)");
    tables[6] = tables[6].replace("Baroi Wolves", "Baroi Wolves / Weasel");
    let goals = [
        hunt("SN_CON_QNO_EU_CONS_5", &[5854], 20),
        hunt("SN_CON_QNO_EU_CONS_5_2", &[1937], 7),
    ];
    assert_eq!(refdata(tables).unwrap().quests()[2].goals, goals);
}

/// Both lines ask for something that the tigers drop. With an item for only one
/// of them it is an error. A line alone asks for the item with its number, too,
/// and for one piece if it says no more.
#[test]
fn a_monster_can_drop_something_for_each_line() {
    let mut tables = claws();
    assert!(refdata(tables.clone()).is_err());

    let mut data = given_claws("-\t-");
    let goals = [
        pieces("SN_CON_QNO_CH_SPECIAL_1", &[1947], 7, 3955),
        pieces("SN_CON_QNO_CH_SPECIAL_1_2", &[1947], 2, 3956),
    ];
    assert_eq!(data.quests()[1].goals, goals);

    tables[1] = tables[1].replace("SN_CON_QNO_CH_SPECIAL_1\tSN", "SN");
    tables[1] = tables[1].replace("SPECIAL_1_2\txxx", "SPECIAL_1_2\txxx\txxx");
    tables[4] = tables[4].replace("2 Tiger's Claw", "Tiger's Claw");
    data.add_quests(
        Lists {
            quests: THREE,
            ..Lists::default()
        },
        tables.each_ref().map(String::as_str),
    )
    .unwrap();
    let claw = pieces("SN_CON_QNO_CH_SPECIAL_1_2", &[1947], 1, 3956);
    assert_eq!(data.quests()[1].goals, [claw]);
}

/// A quest without an item of its own asks for one of another.
#[test]
fn the_list_says_what_a_monster_drops() {
    let list = THREE.replacen(
        "QNO_CH_SPECIAL_1\t-\t-\t-\n",
        "QNO_CH_SPECIAL_1\t-\tMOB_CH_TIGER>ITEM_QNO_EU_SPECIAL_1_01\t-\n",
        1,
    );
    let read = |list: &str| {
        listed(
            Lists {
                quests: list,
                ..Lists::default()
            },
            tables(),
        )
    };
    let data = read(&list).unwrap();
    let claw = pieces("SN_CON_QNO_CH_SPECIAL_1", &[1947], 7, 3952);
    assert_eq!(data.quests()[1].goals, [claw]);
    assert!(read(&list.replace("EU_SPECIAL_1_01", "EU_SPECIAL_1_09")).is_err());
}

/// The pieces of both rows count together, and fill a slot and a part of another.
#[test]
fn a_quest_can_give_items() {
    let data = given_with_potions();
    let items = data.quests().iter().map(|quest| quest.items.as_slice());
    let potions: &[(u32, u16)] = &[(4, 250), (4, 80)];
    assert_eq!(items.collect::<Vec<_>>(), [potions, &[], &[]]);
}

/// Only a shrine that the sides of the jobs fight for gets points.
#[test]
fn a_quest_can_give_points_for_a_shrine() {
    let gives = |points: &str| {
        let (said, instead) = ("2752\t0\t0\t0\txxx", format!("2752\t0\t0\t{points}"));
        let tables = tables().map(|table| table.replace(said, &instead));
        refdata(tables).map(|data| data.quests()[0].shrine_points)
    };
    assert_eq!(gives("0\txxx"), Ok(None));
    let points = [
        ("100\tTEMPLE_ANUBIS", (Shrine::Anubis, 100)),
        ("300\tTEMPLE_HAROERIS", (Shrine::Haroeris, 300)),
    ];
    for (row, points) in points {
        assert_eq!(gives(row), Ok(Some(points)));
    }
    assert!(gives("100\tTEMPLE_SELKIS").is_err());
}

#[test]
fn a_quest_can_leave_its_items_to_choose_from() {
    let data = given_a_choice();
    let quest = &data.quests()[0];
    assert!(quest.items.is_empty());
    assert_eq!(quest.choice, [(4, 1), (3951, 1)]);
}

/// Behind the name is which degree of it, and how much. Nobody can have one that is not there.
#[test]
fn the_items_of_a_quest_can_have_blue_values() {
    let data = given_rings();
    let quest = &data.quests()[0];
    assert!(quest.own_country);
    let blue = quest.blue.iter().map(|value| (value.option, value.amount));
    assert_eq!(Vec::from_iter(blue), [(61, 3), (49, 3)]);

    let data = with_rings("-\t-").unwrap();
    let quest = &data.quests()[0];
    assert_eq!((quest.own_country, quest.blue), (false, BlueValues::NONE));
    for wrong in ["MATTR_LUCK", "MATTR_LUCK 4", "MATTR_LUK 3"] {
        assert!(with_rings(&format!("-\t{wrong}")).is_err(), "{wrong}");
    }
}

/// With two numbers, with a monster nobody is called or an item there is not,
/// with one monster for two lines, with an NPC that is not there or does not say
/// all, or for more times than the client can be told. A quest that gives items
/// needs a text for the full bag, too, and lets the character choose one of them at
/// most.
#[test]
fn a_quest_whose_texts_leave_something_open_is_an_error() {
    for (said, instead) in [
        ("Hunt 14 Weasel (%d)", "Hunt 14 Weasel of 20 (%d)"),
        ("Old Weasel/ Weasel", "Old Weasel/ Marten"),
        ("Hunt 20 Baroi Wolves", "Collect 20 Baroi Wolves"),
        (
            "SN_CON_QNO_EU_CONS_5\txxx",
            "SN_CON_QNO_EU_CONS_5\tSN_CON_QNO_EU_CONS_5",
        ),
        (
            "Constantinople Specialty Trader Tina",
            "Specialty Trader Marta",
        ),
        ("SN_TALK_QNO_EU_CONS_5_04", "SN_TALK_QNO_EU_CONS_6_04"),
        ("Available 1 Time Only", "Available 16 Times"),
        ("ITEM_ETC_HP_POTION_01", "ITEM_ETC_HP_POTION_02"),
        (
            "SN_TALK_QNO_CH_SOLDIER_EA1_1_07",
            "SN_TALK_QNO_CH_SOLDIER_EA1_2_07",
        ),
    ] {
        let tables = tables_with_potions();
        assert!(tables.concat().contains(said), "{said}");
        let tables = tables.map(|table| table.replace(said, instead));
        assert!(refdata(tables).is_err(), "{instead}");
    }
}

/// A quest without a level for that is given from ten levels below its own on.
#[test]
fn the_files_or_the_list_say_from_which_level_on_a_quest_is_given() {
    let from = |file: &str, list: &str| {
        let mut tables = tables();
        let keys = format!("SN_CON_{TIGERS}\t{}\t0\t", ["xxx"; 7].join("\t"));
        tables[1] = tables[1].replace(&format!("{keys}xxx"), &format!("{keys}{file}"));
        let takers = format!("{TIGERS}\t{list}\t-\t-\t-\n");
        let lists = Lists {
            quests: THREE,
            takers: &takers,
            ..Lists::default()
        };
        listed(lists, tables).unwrap().quests()[1].from
    };
    assert_eq!(from("xxx", "-"), 3);
    assert_eq!(from("5", "-"), 5);
    assert_eq!(from("5", "4"), 4);
}

/// The suit of one job, or anything but that.
#[test]
fn the_list_says_what_to_wear_for_a_quest() {
    let read = |column: &str| {
        let takers = format!("{WEASELS}\t5\t-\t{column}\t-\n");
        let data = listed(
            Lists {
                quests: THREE,
                takers: &takers,
                ..Lists::default()
            },
            tables(),
        )?;
        Ok::<_, String>(data.quests()[0].suit)
    };
    for (column, suit) in [
        ("-", None),
        ("trader", Some(Suit::Of(Job::Trader))),
        ("thief", Some(Suit::Of(Job::Thief))),
        ("hunter", Some(Suit::Of(Job::Hunter))),
        ("!thief", Some(Suit::NotOf(Job::Thief))),
    ] {
        assert_eq!(read(column), Ok(suit), "{column}");
    }
    assert!(read("smith").is_err());
}

/// The quests before one, how often each has to be done, and those that have to be closed. The
/// user's files have the first ones for most.
#[test]
fn the_list_says_what_comes_before_a_quest() {
    let read = |after: &str| {
        let takers = format!("{WOLVES}\t5\t-\t-\t{after}\n");
        let lists = Lists {
            quests: THREE,
            takers: &takers,
            ..Lists::default()
        };
        let data = listed(lists, tables())?;
        let wolves = &data.quests()[2];
        Ok::<_, String>((wolves.after.clone(), wolves.instead.clone()))
    };
    let none = BTreeSet::new();
    assert_eq!(read("-"), Ok((Vec::new(), none.clone())));
    let thrice = vec![BTreeMap::from([(48, 3)])];
    assert_eq!(read(&format!("{TIGERS}=3")), Ok((thrice, none.clone())));
    let once = |quest| BTreeMap::from([(quest, 1)]);
    let closed = (vec![once(48)], BTreeSet::from([5]));
    assert_eq!(read(&format!("{TIGERS}+!{WEASELS}")), Ok(closed));
    let both = vec![once(48), once(5)];
    assert_eq!(
        read(&format!("{TIGERS}+{WEASELS}")),
        Ok((both, none.clone()))
    );
    let either = vec![BTreeMap::from([(48, 1), (5, 2)])];
    assert_eq!(read(&format!("{TIGERS}/{WEASELS}=2")), Ok((either, none)));
    for wrong in [
        "QNO_NOBODY",
        "!QNO_NOBODY",
        "~QNO_NOBODY",
        "<QNO_NOBODY",
        "ITEM_NONE",
        "ITEM_ETC_HP_POTION_01/ITEM_NONE",
        "QNO_CH_SPECIAL_1=often",
    ] {
        assert!(read(wrong).is_err(), "{wrong}");
    }
}

/// The quest that one is for, and what its NPC has more of.
#[test]
fn the_lists_say_what_there_is_more_of_for_another_quest() {
    let says = |number| speech(TIGERS, &[number]);
    for (column, paid) in [("x", true), ("-", false)] {
        let data = given_refill(column);
        let tigers = &data.quests()[1];
        let refill = Refill {
            supply: Supply {
                things: vec![(3950, 3)],
                again: says(10),
                full: says(11),
                tomorrow: says(12),
            },
            left: says(9),
            paid,
        };
        assert_eq!((tigers.during, &tigers.refill), (Some(5), &Some(refill)));
        assert!(tigers.after.is_empty());
    }
    for wrong in [
        "ITEM_NONE\t-\t9\t10\t11\t12",
        "ITEM_QNO_CH_SOLDIER_EA1_1_01\t-\t13\t10\t11\t12",
        "ITEM_QNO_CH_SOLDIER_EA1_1_01\t-\t9\t10\t-\t12",
    ] {
        assert!(with_refill('~', wrong).is_err(), "{wrong}");
    }
    let data = given_refill_until();
    let tigers = &data.quests()[1];
    assert_eq!(tigers.during, None);
    assert_eq!(tigers.until, BTreeSet::from([5]));
    assert!(tigers.refill.as_ref().unwrap().left.is_empty());
}

/// What an NPC is treated to and how much of it it can take, what is said, and what it wants in the
/// end. The quest is for who has a drink, and no monster drops what it gives.
#[test]
fn the_list_says_what_a_game_is() {
    let key = |number: u8| format!("SN_TALK_{TIGERS}_{number:02}");
    let drink = |item, worth, offered| Drink {
        item,
        worth,
        offered: key(offered),
        said: key(offered + 1),
    };
    let price = |wants, says, poor: Option<u8>| Price {
        wants,
        says: key(says),
        pays: key(says + 1),
        refuses: key(says + 2),
        poor: poor.map(key),
    };
    let game = Bet {
        drinks: vec![drink(3950, 20, 4), drink(3951, 30, 6)],
        limit: [50, 50, 10],
        first: key(8),
        enough: key(9),
        much: key(10),
        asks: key(11),
        early: key(12),
        won: key(13),
        told: key(14),
        lost: key(15),
        prices: vec![
            price(Wants::Item(3953), 16, None),
            price(Wants::Gold(1000), 19, Some(22)),
        ],
    };
    let data = given_game();
    let tigers = &data.quests()[1];
    assert_eq!(tigers.bet, Some(game));
    assert_eq!(tigers.holds, [[3950, 3951]]);
    let ring = pieces("SN_CON_QNO_CH_SPECIAL_1", &[], 7, 3952);
    assert_eq!(
        (&tigers.goals, &tigers.items),
        (&vec![ring], &vec![(3952, 1)])
    );
    for (right, wrong) in [
        ("SOLDIER_EA1_1_02=", "NOBODY="),
        ("=20=", "=much="),
        ("=20=4", "=20"),
        ("=7", "=23"),
        ("50 50 10", "60 50 10"),
        ("50 50 10", "50 60 0"),
        ("50 50 10", "50 60"),
        (",15", ""),
        ("SPECIAL_1_02 ", "NOBODY "),
        (" 16,17,18", " 16,17"),
        ("1000 ", "- "),
    ] {
        let bet = GAME.replacen(right, wrong, 1);
        assert_ne!(bet, GAME, "{right}");
        assert!(with_game(&bet).is_err(), "{bet}");
    }
}

/// The time that a character has for a quest, and the part of the day in which how many can take it.
#[test]
fn the_list_says_what_is_given_for_a_time_and_to_a_few() {
    let read = |times: &str| {
        let data = given_times(times)?;
        let weasels = &data.quests()[0];
        Ok::<_, String>((weasels.limit.clone(), weasels.places.clone()))
    };
    let text = |number: u8| format!("SN_TALK_{WEASELS}_{number:02}");
    let limit = Limit {
        minutes: 120,
        over: text(7),
        spoils: None,
    };
    assert_eq!(read("120\t7\t-\t-\t-\t-"), Ok((Some(limit), None)));
    let places = Places {
        hours: Hours::Night,
        most: 20,
        full: vec![text(8)],
    };
    assert_eq!(read("-\t-\t-\tnight\t20\t8"), Ok((None, Some(places))));
    for wrong in [
        "long\t7\t-\t-\t-\t-",
        "120\t10\t-\t-\t-\t-",
        "-\t-\t-\tnoon\t20\t8",
        "-\t-\t-\tday\t20\t10",
    ] {
        assert!(read(wrong).is_err(), "{wrong}");
    }
}

/// By the clock of the world.
#[test]
fn the_night_is_from_eight_to_four() {
    let nights = (0..24).filter(|&hour| Hours::of(hour) == Hours::Night);
    assert_eq!(nights.collect::<Vec<u8>>(), [0, 1, 2, 3, 20, 21, 22, 23]);
}

/// Its NPC, its monsters, and which of its texts is for what. What the list names
/// has to be there.
#[test]
fn the_list_says_what_the_texts_leave_open() {
    let mut tables = tables();
    tables[5] += &talk(WEASELS, 7..=9);
    let read = |npc: &str, monsters: &str, texts: &str| {
        let list = format!("{WEASELS}\t{npc}\t{monsters}\t{texts}\n");
        listed(
            Lists {
                quests: &list,
                ..Lists::default()
            },
            tables.clone(),
        )
    };
    assert!(read("-", "-", "-").is_err());

    let (npc, tigers) = ("NPC_EU_SPECIAL", "MOB_CH_TIGER/MOB_CH_TIGER_CLON");
    let data = read(npc, tigers, "1,2,4,5,6,8,7,9,0,0").unwrap();
    let [quest] = data.quests() else {
        panic!("one quest");
    };
    assert_eq!((quest.npc, &quest.payers[..]), (Some(7500), &[7500][..]));
    let line = format!("SN_CON_{WEASELS}");
    assert_eq!(quest.goals, [hunt(&line, &[1947, 1946], 14)]);
    assert_eq!(quest.texts, said(WEASELS, [1, 2, 4, 5, 6, 8, 7, 9, 0, 0]));
    let data = read("->NPC_EU_SPECIAL", tigers, "1>2>4,2,4,5,6,8,7,9,0,0").unwrap();
    let quest = &data.quests()[0];
    assert_eq!((quest.npc, &quest.payers[..]), (Some(2033), &[7500][..]));
    assert_eq!(quest.text(Text::Offer), &speech(WEASELS, &[1, 2, 4]));
    let data = read(npc, tigers, "1,2,4,5,6,8,7>9,0,0,0").unwrap();
    let paid = data.quests()[0].text(Text::Reward);
    assert_eq!(paid, &speech(WEASELS, &[7, 9]));
    let other = "SN_TALK_QNO_EU_CONS_5_01,2,4,5,6,8,7,9,0,0";
    let data = read(npc, tigers, other).unwrap();
    assert_eq!(data.quests()[0].text(Text::Offer), &speech(WOLVES, &[1]));

    for (npc, monsters, texts) in [
        ("NPC_EU_NOBODY", tigers, "1,2,4,5,6,8,7,9,0,0"),
        ("->NPC_EU_NOBODY", tigers, "1,2,4,5,6,8,7,9,0,0"),
        (npc, "MOB_CH_NOBODY", "1,2,4,5,6,8,7,9,0,0"),
        (npc, tigers, "1,2,4,5,6,8,7,10,0,0"),
        (npc, tigers, "1>2,2,4,5,6,8,7,9,0,0"),
        (npc, tigers, "SN_TALK_NOBODY,2,4,5,6,8,7,9,0,0"),
        (npc, tigers, "1,2,4,5,6,8,7,9,0"),
    ] {
        assert!(read(npc, monsters, texts).is_err());
    }
}

/// The line has the level of the characters too, behind how many have to die.
#[test]
fn a_quest_can_be_for_kills_of_characters() {
    let goal = Goal {
        line: format!("SN_CON_{WEASELS}"),
        first: Vec::new(),
        task: Task::Slay {
            jobs: vec![Job::Trader, Job::Hunter],
            level: 105,
        },
        count: 20,
    };
    assert_eq!(given_a_war().quests()[0].goals, [goal]);
}

/// Which monsters are in the shrines is in no text. It follows from where they stand.
#[test]
fn a_quest_can_be_for_all_monsters_of_the_shrines() {
    let mut data = known();
    let (tiger, weasel, soldier) = (1946, 1937, 2033);
    for (model, region) in [(tiger, 0x800A), (weasel, 25000), (soldier, 0x8010)] {
        let region = u16::cast_signed(region);
        let row = format!("{model}\t{region}\t0\t0\t0");
        data.add_npcs(&row).unwrap();
    }
    let all = "All Monsters in the Shrine";
    let tables = tables().map(|table| table.replace("Old Weasel/ Weasel", all));
    let data = with_quests(
        data,
        Lists {
            quests: THREE,
            ..Lists::default()
        },
        tables,
    )
    .unwrap();
    let goal = hunt(&format!("SN_CON_{WEASELS}"), &[tiger], 14);
    assert_eq!(data.quests()[0].goals, [goal]);
}

/// As for each of the seven guards of the roc.
#[test]
fn a_hunt_without_a_number_is_for_one() {
    let data = given_with("Hunt 14 Weasel (%d)", "Hunt the Weasel (%d)");
    assert_eq!(data.quests()[0].goals[0].count, 1);
}

#[test]
fn a_line_can_count_several_monsters() {
    let monsters = "MOB_CH_GYO+MOB_CH_GYO_CLON/MOB_CH_GYO_CLON";
    let line = format!("SN_CON_{WEASELS}");
    let goals = [
        hunt(&line, &[1937, 1936], 14),
        hunt(&format!("{line}_2"), &[1936], 5),
    ];
    let data = with_a_second_line(monsters).unwrap();
    assert_eq!(data.quests()[0].goals, goals);
}

#[test]
fn the_list_tells_champions_and_giants_from_ordinary_monsters() {
    let rarities = |monsters: &str| {
        let data = with_a_second_line(monsters)?;
        let goals = data.quests()[0].goals.iter();
        let rarities = goals.map(|goal| match goal.task {
            Task::Hunt { rarity, .. } => rarity,
            _ => panic!("it is a hunt"),
        });
        Ok::<_, String>(rarities.collect::<Vec<_>>())
    };
    let apart = rarities("MOB_CH_GYO=normal/MOB_CH_GYO=champion").unwrap();
    assert_eq!(apart, [Some(0), Some(1)]);
    let apart = rarities("MOB_CH_GYO/MOB_CH_GYO=giant").unwrap();
    assert_eq!(apart, [None, Some(4)]);
    assert!(rarities("MOB_CH_GYO/MOB_CH_GYO=big").is_err());
}

/// Without the tables that are exported for them, no nest has champions.
#[test]
fn a_quest_for_champions_is_not_given_where_none_comes_up() {
    let mut data = given_apart();
    assert_eq!(data.quests().len(), 3);
    data.add_nests([""; 4]).unwrap();
    assert_eq!(data.quests().len(), 2);
}

#[test]
fn an_npc_can_say_that_the_bag_is_full() {
    let mut tables = tables();
    tables[5] += &talk(WEASELS, 7..=7);
    let data = refdata(tables).unwrap();
    let texts = said(WEASELS, [1, 1, 2, 3, 4, 5, 6, 7, 0, 0]);
    assert_eq!(data.quests()[0].texts, texts);
}

/// The list has the usual ten texts, and after them the three that only some quests have, but no
/// other number of them.
#[test]
fn a_list_has_ten_texts_or_thirteen() {
    let mut tables = tables();
    tables[5] += &talk(WEASELS, 7..=9);
    let read = |texts: &str| {
        let list = format!("{WEASELS}\t-\t-\t{texts}\n");
        listed(
            Lists {
                quests: &list,
                ..Lists::default()
            },
            tables.clone(),
        )
    };
    let usual = read("1,1,2,3,4,0,5,6,0,0").unwrap();
    assert_eq!(
        usual.quests()[0].texts,
        said(WEASELS, [1, 1, 2, 3, 4, 0, 5, 6, 0, 0])
    );
    let more = read("1,1,2,3,4,0,5,6,0,0,7,8,9").unwrap();
    let texts = said_all(WEASELS, [1, 1, 2, 3, 4, 0, 5, 6, 0, 0, 7, 8, 9, 0]);
    assert_eq!(more.quests()[0].texts, texts);
    for texts in [
        "1,1,2,3,4,0,5,6,0,0,7",
        "1,1,2,3,4,0,5,6,0,0,7,8",
        "1,1,2,3,4,0,5,6,0,0,7,8,9,9",
    ] {
        assert!(read(texts).is_err(), "{texts}");
    }
}

/// The way of the errand, with what the soldier hands over for it.
fn way(takes: &[Stack]) -> Goal {
    Goal {
        line: format!("SN_CON_{WEASELS}"),
        first: Vec::new(),
        task: Task::Visit(Visit {
            npc: 7500,
            takes: takes.to_vec(),
            ..Default::default()
        }),
        count: 1,
    }
}

/// Its texts are in another order than those of a hunt. The last of seven is read when
/// the quest is taken.
#[test]
fn a_quest_without_a_monster_sends_to_an_npc() {
    let letter_and_parcel = [(3950, 1), (3951, 1)];
    for (texts, order) in [
        (6, [1, 1, 2, 3, 4, 5, 6, 0, 0, 0]),
        (7, [1, 1, 2, 3, 4, 5, 6, 0, 7, 0]),
    ] {
        let mut tables = errand("Letter Delivery");
        tables[5] += &talk(WEASELS, 7..=texts);
        let data = refdata(tables).unwrap();
        let quest = &data.quests()[0];
        assert_eq!((quest.npc, &quest.payers[..]), (Some(2033), &[7500][..]));
        assert_eq!(quest.goals, [way(&letter_and_parcel)]);
        assert_eq!(quest.parcel(), letter_and_parcel);
        assert_eq!(quest.texts, said(WEASELS, order));
    }
    let mut tables = errand("Letter Delivery");
    tables[6] = tables[6].replace("Specialty Trader Tina<br>", "Specialty Trader Marta<br>");
    assert!(refdata(tables).is_err());
}

/// The soldier hands over the box that Tina takes, and she gives the confirmation. The errand is
/// the first line, the kills are the second, and the texts of the list are in the order of
/// [`Text`], the last three after the usual ten.
#[test]
fn a_quest_can_send_with_a_box_and_ask_for_kills_besides() {
    let data = given_trade();
    let quest = &data.quests()[0];
    assert_eq!(quest.parcel(), [(3950, 1)]);
    assert!(quest.owns(3951));
    let tina = Visit {
        npc: 7500,
        takes: vec![(3950, 1)],
        gives: vec![(3951, 1)],
        says: speech(WEASELS, &[9]),
        again: speech(WEASELS, &[10]),
        after: speech(WEASELS, &[10]),
        no_room: speech(WEASELS, &[11]),
        ..Default::default()
    };
    let line = |end: &str| format!("SN_CON_{WEASELS}{end}");
    let errand = Goal {
        line: line(""),
        first: Vec::new(),
        task: Task::Visit(tina),
        count: 1,
    };
    let kills = hunt(&line("_2"), &[1937, 1936], 20);
    assert_eq!(quest.goals, [errand, kills]);
    let texts = said_all(WEASELS, [1, 1, 2, 3, 6, 8, 12, 13, 0, 0, 4, 5, 7, 0]);
    assert_eq!(quest.texts, texts);
    assert_eq!(quest.items, [(4, 5)]);
}

/// The list names each way with what is said there, and the NPC hands over what is taken
/// from the hero on the way and not given there.
#[test]
fn the_list_says_where_a_quest_sends() {
    let data = given_round();
    let quest = &data.quests()[0];
    assert_eq!((quest.npc, &quest.payers[..]), (Some(2033), &[2033][..]));
    assert_eq!(quest.parcel(), [(3950, 1), (3951, 1)]);
    let ways: Vec<&Visit> = quest.visits().collect();
    let to_tina = Visit {
        npc: 7500,
        takes: vec![(3950, 1)],
        gives: vec![(3952, 1), (3953, 1)],
        says: speech(WEASELS, &[11, 0, 12]),
        again: speech(WEASELS, &[13]),
        after: speech(WEASELS, &[13]),
        no_room: speech(WEASELS, &[14]),
        told: speech(WEASELS, &[15]),
        ..Default::default()
    };
    let to_jodaesan = Visit {
        npc: 2010,
        takes: vec![(3951, 1)],
        says: speech(WEASELS, &[16]),
        ..Default::default()
    };
    assert_eq!(ways, [&to_tina, &to_jodaesan]);

    let own = "ITEM_QNO_CH_SOLDIER_EA1_1";
    for row in [
        "2\tNPC_EU_SPECIAL\t-\t-\t1\t-\t-\t-".to_owned(),
        "1\tNPC_EU_NOBODY\t-\t-\t1\t-\t-\t-".to_owned(),
        "1\tNPC_EU_SPECIAL\t-\t-\t9\t-\t-\t-".to_owned(),
        format!("1\tNPC_EU_SPECIAL\t{own}_03\t-\t1\t-\t-\t-"),
        format!("1\tNPC_EU_SPECIAL\t-\t{own}_01\t1\t-\t-\t-"),
    ] {
        let visits = format!("{WEASELS}\t{row}\n");
        let list = THREE.replacen("\t-\n", "\t1,1,2,3,4,5,6,0,0,0\n", 1);
        let read = listed(
            Lists {
                quests: &list,
                visits: &visits,
                ..Lists::default()
            },
            errand("Letter Delivery"),
        );
        assert!(read.is_err(), "{row}");
    }
}

/// The world goes by the quest, the texts go by their numbers, and what the trial takes
/// comes with the quest.
#[test]
fn the_list_says_what_a_trial_is() {
    let data = given_trial();
    let quest = &data.quests()[0];
    assert_eq!(quest.parcel(), [(3950, 1)]);
    assert!(quest.owns(3950));
    let text = |number| speech(WEASELS, &[number]).concat();
    let foe = |model, away| Foe {
        model,
        place: Some(Position::at(25000, 900.0, 0.0, 1400.0)),
        away,
    };
    let trial = Trial {
        world: "INS_QNO_CH_SOLDIER_EA1_1".to_owned(),
        open: 120_000,
        enter: Some(text(8)),
        stays: None,
        suit: Some(text(9)),
        cargo: Some(text(9)),
        waits: 2,
        scene: None,
        foe: Some(foe(5854, [5.0, 6.0])),
        helpers: vec![foe(1937, [0.0, 0.0])],
        every: 10,
        lasts: 60,
        half: Some(text(10)),
        lost: Some(text(11)),
        calm: None,
        supply: Supply {
            things: vec![(3950, 1)],
            ..Supply::default()
        },
        gives: Vec::new(),
        stands: 0,
        party: None,
        escort: None,
        then: Then::Npc,
        next: Vec::new(),
    };
    assert_eq!(quest.trial(), Some((1, &trial)));

    for (said, instead) in [
        ("\t1\t2\t8\t", "\t2\t2\t8\t"),
        ("\t10\t11\t", "\t10\t12\t"),
        ("MOB_CH_GYO 25000", "MOB_CH_NOBODY 25000"),
        ("1400 5 6", "1400 5"),
        ("\t-\t-\t-\t-\n", "\t-\tten\t-\t-\n"),
        ("\t-\t-\n", "\t-\tQNO_NOBODY\n"),
    ] {
        assert!(TRIAL.contains(said), "{said}");
        let read = with_trial(&TRIAL.replace(said, instead));
        assert!(read.is_err(), "{instead}");
    }
}

/// What it gives belongs to the quest like what it takes.
#[test]
fn the_list_says_what_a_ghost_is() {
    let data = given_ghost();
    let quest = &data.quests()[0];
    let (_, trial) = quest.trial().unwrap();
    let text = |number| Some(speech(WEASELS, &[number]).concat());
    assert!(trial.suit.is_none() && trial.helpers.is_empty() && trial.lost.is_none());
    assert_eq!([&trial.cargo, &trial.calm], [&text(9), &text(11)]);
    assert_eq!(trial.scene.as_deref(), Some("ROC"));
    assert_eq!(trial.gives, [(3951, 1)]);
    assert!(quest.owns(3950) && quest.owns(3951));
}

/// A trial can lead to the next, and somebody can go with the hero there.
#[test]
fn the_list_says_who_goes_with_the_hero() {
    let data = given_escort();
    let trials = data.quests().iter().filter_map(|quest| quest.trial());
    let [(1, scene), (1, way)] = trials.collect::<Vec<_>>()[..] else {
        panic!("two quests have one");
    };
    assert_eq!([scene.then, way.then], [Then::Next(48), Then::Paid]);
    assert_eq!(way.world, "INS_FRIEND");
    assert_eq!(way.helpers.len(), 2);
    let text = |number| speech(TIGERS, &[number]).concat();
    let at = |x, z| (Position::at(25000, x, 0.0, z), 50.0);
    let friend = Escort {
        companion: 14903,
        ends: vec![at(1300.0, 1400.0), at(900.0, 1000.0)],
        brings: true,
        greets: Some(text(10)),
        begins: text(11),
        late: [text(12), text(13)],
        says: vec![text(14), text(15)],
        scene: None,
        out: None,
    };
    assert_eq!(way.escort.as_ref(), Some(&friend));

    let data = given_escort_out();
    let friend = data.quests()[1].trial().unwrap().1.escort.as_ref().unwrap();
    assert!(!friend.brings && friend.says.is_empty());
    assert_eq!(friend.scene, Some(("ROC".to_owned(), 3)));
    assert_eq!(friend.out, Some(Position::at(25000, 500.0, 0.0, 1400.0)));

    for (said, instead) in [
        ("DOWB_COS", "NOBODY_COS"),
        ("1400 50", "1400"),
        ("companion", "nobody"),
        ("\t11\t", "\t-\t"),
        ("12,13", "12"),
        ("14+15", "14+16"),
        ("\t-\t-\n", "\tROC\t-\n"),
        ("\t-\t-\n", "\t-\t25000 1 2\n"),
    ] {
        assert!(FRIEND.contains(said), "{said}");
        let read = with_escort(&FRIEND.replace(said, instead), "paid");
        assert!(read.is_err(), "{instead}");
    }
}

/// Each foe of a party has a row in both lists, and without a key the NPC sends it.
#[test]
fn a_party_can_have_one_foe_after_the_other() {
    let data = given_foes();
    let quest = data.quests().iter().find(|quest| quest.trial().is_some());
    let (_, trial) = quest.unwrap().trial().unwrap();
    let others = [1, 2].map(|others| trial.after(others).unwrap());
    let each = [trial, others[0], others[1]];
    let of = |trial: &Trial| (trial.foe.as_ref().unwrap().model, trial.lasts);
    assert_eq!(each.map(of), [(5854, 60), (1947, 0), (1937, 60)]);
    assert_eq!(others[0].world, trial.world);
    assert_eq!(others[1].world, "INS_FRIEND");
    assert_eq!(trial.after(3), None);
    let dies = each.map(|trial| trial.party.as_ref().unwrap().dies.clone());
    assert_eq!(dies, [16, 18, 20].map(|n| speech(WEASELS, &[n]).concat()));
    assert_eq!(trial.party.as_ref().unwrap().key, None);

    let (_, two) = FOES.split_once('\n').unwrap();
    for parties in [
        two,
        &FOES.replace("-,9,10", "9,10"),
        &FOES.replace("14,14", "14"),
    ] {
        assert!(with_foes(parties, "8", LAST).is_err(), "{parties}");
    }
}

/// The line says how many pieces the quest asks for. What only an NPC has comes with the
/// quest.
#[test]
fn the_list_says_what_a_tool_does() {
    let text = |number| Some(speech(WEASELS, &[number]).concat());
    let place = Position::at(25000, 350.0, 0.0, 1419.0);
    let knife = Tool {
        item: 3950,
        takes: vec![],
        monsters: vec![1936, 1937],
        rarity: None,
        supply: Supply::default(),
        places: vec![(place, 100.0), (Position::at(25001, 1.0, 2.0, 3.0), 40.0)],
        on: None,
        slain: vec![],
        calls: vec![],
        shared: false,
        piece: 3951,
        most: None,
        captive: None,
        chance: 70,
        harder: 0,
        bad: Some(Bad {
            item: 3952,
            chance: 30,
            told: text(10),
        }),
        seconds: 10,
        elsewhere: text(8),
        enough: text(9),
        failed: None,
        no_room: text(11),
        found: None,
        gained: None,
        alone: None,
    };
    let horn = Tool {
        monsters: vec![],
        supply: Supply {
            things: vec![(3950, 1)],
            again: speech(WEASELS, &[12]),
            full: speech(WEASELS, &[13]),
            tomorrow: vec![],
        },
        places: vec![],
        calls: vec![(5854, 2)],
        chance: 100,
        bad: None,
        seconds: 0,
        elsewhere: None,
        no_room: None,
        ..knife.clone()
    };
    let net = Tool {
        supply: Supply {
            things: vec![(3950, 3)],
            tomorrow: speech(WEASELS, &[14]),
            ..horn.supply.clone()
        },
        calls: vec![],
        chance: 2,
        bad: Some(Bad {
            item: 3952,
            chance: 28,
            told: text(8),
        }),
        failed: text(10),
        no_room: text(11),
        ..horn.clone()
    };
    let charm = Tool {
        places: vec![],
        on: Some((vec![5854], 300.0)),
        chance: 100,
        bad: None,
        seconds: 0,
        no_room: None,
        found: text(10),
        ..knife.clone()
    };
    let said = |number| speech(WEASELS, &[number]).concat();
    let cage = Tool {
        supply: Supply {
            tomorrow: vec![],
            ..net.supply.clone()
        },
        captive: Some(Captive {
            minutes: 20,
            ten: said(7),
            five: said(12),
            over: said(13),
            owner_died: said(14),
            guard: Some(5854),
        }),
        chance: 50,
        harder: 3,
        bad: None,
        gained: text(8),
        alone: text(14),
        ..net.clone()
    };
    let champion = KNIFE.replace("+MOB_CH_GYO\t", "+MOB_CH_GYO=champion\t");
    let of_champions = Tool {
        rarity: Some(1),
        ..knife.clone()
    };
    for (row, tool) in [
        (KNIFE, knife),
        (champion.as_str(), of_champions),
        (HORN, horn),
        (NET, net),
        (CHARM, charm),
        (CAGE, cage),
    ] {
        let data = given_tool(row);
        let quest = &data.quests()[0];
        assert_eq!(quest.parcel(), tool.supply.things);
        let bad = tool.bad.iter().map(|bad| bad.item);
        let mut of_it = [tool.item, tool.piece].into_iter().chain(bad);
        assert!(of_it.all(|item| quest.owns(item)));
        let goal = &quest.goals[0];
        assert_eq!((goal.count, goal.item()), (2, Some(3951)));
        assert!(goal.tools().eq([&tool]));
    }

    for (tool, said, instead) in [
        (KNIFE, "+MOB_CH_GYO\t", "+MOB_CH_NOBODY\t"),
        (KNIFE, "3 40", "3"),
        (KNIFE, "\t70\t", "\t-\t"),
        (KNIFE, "8,9,0,11,10", "8,9,0,11"),
        (KNIFE, "8,9,0,11,10", "8,9,0,11,15"),
        (KNIFE, "SPECIAL_1_01", "SPECIAL_1_01=x"),
        (HORN, "\t12\t13", "\t12\t-"),
        (CHARM, " 300", " x"),
        (CHARM, "BARUSWOLF", "NOBODY"),
        (CHARM, "0,10\t", "0,15\t"),
        (STONE, "_CLON\t", "_CLON=boss\t"),
        (CAGE, "50-3", "50-x"),
        (CAGE, "20 7,", "7,"),
        (CAGE, "7,12,13,14 ", "7,12,13 "),
        (CAGE, " MOB_EU_BARUSWOLF", " MOB_EU_NOBODY"),
    ] {
        assert!(tool.contains(said), "{said}");
        let read = with_tool(&tool.replace(said, instead));
        assert!(read.is_err(), "{instead}");
    }
}

#[test]
fn a_tool_can_get_the_character_another() {
    let data = given_tool(SHEARS);
    let quest = &data.quests()[0];
    let goal = &quest.goals[0];
    let tools = goal.tools().map(|tool| (tool.item, tool.piece, tool.most));
    assert!(tools.eq([(3950, 3952, Some(1)), (3952, 3951, None)]));
    assert_eq!(goal.item(), Some(3951));
    assert_eq!(quest.parcel(), [(3950, 3)]);
    assert!([3950, 3951, 3952].iter().all(|item| quest.owns(*item)));

    let nowhere = format!("{SHEARS}\n{WEASELS}\t2\t{}", SHEARS.replace("=3", ""));
    assert!(with_tool(&nowhere).is_err());
}

/// The soldier hands over the horns, but not the letter that they lead to.
#[test]
fn a_tool_can_need_others_and_be_for_a_whole_party() {
    let data = given_signs();
    let quest = &data.quests()[0];
    let goal = &quest.goals[0];
    let tools = goal
        .tools()
        .map(|tool| (tool.item, &tool.takes[..], tool.shared));
    assert!(tools.eq([
        (3955, &[][..], true),
        (3955, &[], true),
        (3951, &[3952, 3953], false)
    ]));
    let party = goal.trial().unwrap().party.as_ref().unwrap();
    assert_eq!(party.key.as_ref().unwrap().item, 3950);
    assert_eq!(quest.parcel(), [(3955, 3)]);

    for (said, instead) in [("+ITEM_QNO_EU", "+ITEM_QNO_NO"), ("all", "some")] {
        assert!(with_company(&SIGNS.replace(said, instead)).is_err());
    }
}

#[test]
fn the_list_says_how_monsters_drop_something() {
    let read = |drops: &str| {
        let drops = format!("{TIGERS}\t{drops}\n");
        listed(
            Lists {
                quests: THREE,
                drops: &drops,
                ..Lists::default()
            },
            tables(),
        )
    };
    let data = read("MOB_CH_TIGER_CLON=40+MOB_CH_TIGER=1.5\tx").unwrap();
    let drops = Drops {
        chances: vec![(1946, 40.0), (1947, 1.5)],
        others: None,
        several: true,
    };
    assert_eq!(data.quests()[1].drops, drops);
    assert_eq!(data.quests()[0].drops, Drops::default());
    let data = read("MOB_CH_TIGER=40+1.5\t-").unwrap();
    let drops = &data.quests()[1].drops;
    assert_eq!(
        (&drops.chances[..], drops.others),
        (&[(1947, 40.0)][..], Some(1.5))
    );
    for wrong in ["MOB_CH_TIGER", "MOB_CH_TIGER=x", "MOB_CH_NOBODY=1"] {
        assert!(read(&format!("{wrong}\t-")).is_err(), "{wrong}");
    }
}

/// The traps come with the quest and go with it.
#[test]
fn the_list_says_what_a_trap_does() {
    let data = given_catch(TRAP);
    let quest = &data.quests()[0];
    assert_eq!(quest.parcel(), [(3950, 3)]);
    assert!(quest.owns(3950));
    let text = |number| speech(WEASELS, &[number]).concat();
    let trap = Trap {
        supply: Supply {
            things: vec![(3950, 3)],
            again: speech(WEASELS, &[16]),
            full: speech(WEASELS, &[17]),
            tomorrow: speech(WEASELS, &[18]),
        },
        monster: 1937,
        captive: 14903,
        minutes: 20,
        escaped: text(8),
        has_one: text(9),
        other: text(10),
        ten: text(11),
        five: text(12),
        over: text(13),
        died: text(14),
        owner_died: text(15),
    };
    let goal = &quest.goals[0];
    assert_eq!((goal.count, goal.trap()), (1, Some(&trap)));

    for (said, instead) in [
        ("MOB_CH_GYO", "MOB_CH_NOBODY"),
        ("DOWB_COS", "NOBODY_COS"),
        ("\t20\t", "\t-\t"),
        ("14,15", "14"),
        ("14,15", "14,19"),
        ("\t17\t", "\t-\t"),
    ] {
        assert!(TRAP.contains(said), "{said}");
        let read = with_trap(&TRAP.replace(said, instead));
        assert!(read.is_err(), "{instead}");
    }
}

/// The line has the last part of what the book calls it.
#[test]
fn a_quest_can_ask_for_a_collection() {
    let data = given_collection();
    let goal = &data.quests()[0].goals[0];
    assert_eq!((&goal.task, goal.count), (&Task::Collection(2), 1));
    assert!(with_collection("Complete the Wolves of Jangan collection").is_err());
}

/// In the user's data some lines have a number in the one table that the other lacks.
#[test]
fn a_line_has_its_text_without_its_number_too() {
    let mut tables = tables();
    tables[1] = tables[1].replace("SN_CON_QNO_EU_CONS_5", "SN_CON_QNO_EU_CONS_5_01");
    let data = refdata(tables).unwrap();
    assert_eq!(data.quests()[2].goals[0].line, "SN_CON_QNO_EU_CONS_5");
}

/// It has no item of its own, so it asks for more of the same.
#[test]
fn a_quest_can_follow_another() {
    let mut tables = tables();
    let row = |next: &str| format!("{TIGERS}\t<KOR>\t0\t{next}\t");
    tables[1] = tables[1].replace(&row("xxx"), &row(WOLVES));
    tables[4] = tables[4].replace("Hunt 20", "Collect 20");
    let data = refdata(tables).unwrap();
    let wolves = &data.quests()[2];
    assert_eq!(wolves.after, [BTreeMap::from([(48, 1)])]);
    assert_eq!(wolves.goals[0].item(), Some(3955));
}

#[test]
fn a_text_says_how_often_a_quest_can_be_done() {
    for (text, often) in [
        ("Available Once", Some(1)),
        ("Available Once. Link (2 Quests)", Some(1)),
        ("Available once", Some(1)),
        ("Repetition available. Link (2 Quests)", Some(1)),
        ("Available 1 Time Only", Some(1)),
        ("1 time only. Connective (Higher Zenith)", Some(1)),
        ("Available 3 Times", Some(3)),
        ("Available twice", Some(2)),
        ("Can be repeat", Some(0)),
        ("Hunt 14 Weasels", None),
    ] {
        assert_eq!(times(text), often, "{text}");
    }
    let weasels = "Old Weasel/ Weasel<br>";
    let data = given_with(weasels, &format!("{weasels}Available 3 times<br>"));
    assert_eq!(data.quests()[0].times, 3);
}

/// The steps are its goals, and what the last one pays is the reward, which the client cannot show.
#[test]
fn a_quest_can_lead_step_by_step() {
    let data = given_steps();
    let quest = &data.quests()[0];
    let line = |number: &str| format!("SN_CON_{WEASELS}{number}");
    let says = |numbers: &[u8]| speech(WEASELS, numbers);
    let visit = |number, visit| Goal {
        line: line(number),
        first: Vec::new(),
        task: Task::Visit(visit),
        count: 1,
    };
    let gloves = Visit {
        npc: 7500,
        pays: Pay {
            gold: 200,
            exp: 60,
            items: vec![GLOVES.to_vec()],
        },
        says: says(&[7, 0, 8]),
        no_room: says(&[9]),
        told: says(&[10]),
        ..Visit::default()
    };
    let worn = Visit {
        npc: 7500,
        shows: vec![(GLOVES[1], 1)],
        says: says(&[12]),
        ..Visit::default()
    };
    let potions = Visit {
        npc: 2010,
        wants: vec![(4, 2)],
        says: says(&[14, 0]),
        ..Visit::default()
    };
    let goals = [
        visit("_02", gloves),
        visit("_03", worn),
        visit("_04", potions),
        hunt(&line(""), &[1937, 1936], 14),
    ];
    assert_eq!(quest.goals, goals);

    let step = |line, meanwhile| Step { line, meanwhile };
    let steps = [
        step(1, vec![(2033, says(&[11]))]),
        step(1, vec![(7500, says(&[13]))]),
        step(2, vec![]),
        step(3, vec![(2033, says(&[15, 0, 16]))]),
    ];
    assert_eq!(quest.steps, steps);
    assert_eq!(
        (quest.gold, quest.exp, &quest.items[..]),
        (0, 350, &[(3951, 1)][..])
    );
    assert!(quest.hidden && !data.quests()[1].hidden);
}

#[test]
fn a_step_has_to_be_whole() {
    for (said, instead) in [
        ("\t9\t10\t", "\t-\t10\t"),
        ("NPC_CH_SOLDIER_EA1=11", "NPC_CH_SOLDIER_EA1"),
        ("gold=200", "gold=much"),
        ("NPC_CH_SPECIAL", "NPC_CH_NOBODY"),
        ("ITEM_ETC_HP_POTION_01", "ITEM_ETC_NOTHING"),
        ("3>1\t", "3>5\t"),
        ("\t14>0\t", "\t-\t"),
    ] {
        let steps = STEPS.join("\n");
        assert!(steps.contains(said), "{said}");
        assert!(
            with_steps(&steps.replace(said, instead)).is_err(),
            "{instead}"
        );
    }
}

/// Both pay for it, and it is on the level of the quest: nobody offers it earlier.
#[test]
fn a_quest_can_come_by_itself_and_be_paid_by_several() {
    let data = given_gift();
    let quest = &data.quests()[0];
    assert_eq!((quest.npc, &quest.payers[..]), (None, &[7500, 2010][..]));
    assert_eq!((quest.from, quest.level), (3, 3));
    assert!(quest.comes() && !data.quests()[1].comes());
    assert_eq!(quest.items, [(4, 5)]);
}

#[test]
fn a_text_may_call_a_monster_in_the_plural() {
    for (text, name, same) in [
        ("Baroi Wolves", "Baroi Wolf", true),
        ("Desert Bugs", "Desert Bug", true),
        ("Sand Worm", "Sandworm", true),
        ("Weasel", "Old Weasel", false),
    ] {
        assert_eq!(means(text, name), same, "{text}");
    }
}

/// The list says whom a kill counts for, or an NPC that has words for who is alone.
#[test]
fn a_kill_can_count_for_everyone_near() {
    let share = |data: RefData| data.quests()[0].share;
    assert_eq!(share(given()), Share::InTurn);
    assert_eq!(given_shared("near").map(share), Ok(Share::Near));
    assert_eq!(given_shared("party").map(share), Ok(Share::Party));
    assert_eq!(share(given_to_parties()), Share::Party);
    assert!(given_shared("all").is_err());
}

/// What the character has to have before is its own: the merchant takes seven of its molars, and
/// none of them goes with the quest. Those that it only hunts for him do.
#[test]
fn what_it_has_before_stays_its_own() {
    let (hunted, brought) = (given(), given_after("ITEM_QNO_CH_SPECIAL_1_01"));
    let tigers = &hunted.quests()[1];
    let molar = tigers.goals[0].item().unwrap();
    assert!(tigers.owns(molar) && tigers.trades().is_empty());
    let tigers = &brought.quests()[1];
    assert_eq!(tigers.holds, [[molar]]);
    assert!(!tigers.owns(molar));
    assert_eq!(tigers.trades(), [(molar, 7)]);
}

/// A quest can have those before it done again when it is given up, and with itself once it is paid.
#[test]
fn a_quest_can_open_those_before_it_again() {
    for (sign, over) in [("", false), ("^", false), ("^^", true)] {
        let data = given_after(&format!("{sign}{WEASELS}"));
        let [weasels, tigers] = &data.quests()[..2] else {
            panic!("there are three");
        };
        assert_eq!(tigers.after, [BTreeMap::from([(weasels.id, 1)])]);
        assert_eq!(tigers.reopens.contains(&weasels.id), !sign.is_empty());
        let both = BTreeSet::from([weasels.id, tigers.id]);
        assert_eq!(tigers.starts_over == both, over);
    }
}

/// What the NPC hands over and what that becomes go with the quest, and it is no tool.
#[test]
fn a_hunt_can_have_a_proof() {
    let data = given_proof();
    let weasels = &data.quests()[0];
    assert_eq!(weasels.proof, Some([(3950, 1), (3951, 1)]));
    assert_eq!(weasels.parcel(), [(3950, 1)]);
    assert!(weasels.owns(3950) && weasels.owns(3951));
    assert_eq!(weasels.tools().count(), 0);
}

/// Where the list has more monsters than the contents have lines, the texts have the others.
#[test]
fn a_hunt_can_have_more_lines_than_its_contents() {
    let mut tables = tables();
    let second = format!("SN_CON_{WEASELS}_02");
    tables[4] += &text(&second, "Hunt the Old Weasel(%d)");
    let lists = Lists {
        quests: &THREE.replacen("\t-\t-\t-\n", "\t-\tMOB_CH_GYO/MOB_CH_GYO_CLON\t-\n", 1),
        ..Lists::default()
    };
    let data = listed(lists, tables).unwrap();
    let goals = &data.quests()[0].goals;
    assert_eq!(goals.len(), 2);
    assert_eq!((goals[1].line.as_str(), goals[1].count), (&*second, 1));
}
