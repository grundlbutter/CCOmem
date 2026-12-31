//! Prints the table of numbers per game build as JSON: one document, one
//! build per line, the keys always in the same order.
//!
//! ```text
//! cargo run -p ccomem-core --example buildsdump
//! ```
//!
//! It is for people who want to look at the table, or to compare it with
//! numbers they measured themselves. CCOmem itself never reads this output.

use ccomem_core::builds::{
    self, BagFields, Build, CharacterFields, Field, Grade, ItemFields, MapFields, WORN_PLACES,
};

fn main() {
    let all = builds::all();
    println!(
        "{{\"serial\":{},\"image_base\":{},\"builds\":[",
        builds::SERIAL,
        builds::IMAGE_BASE
    );
    for (index, build) in all.iter().enumerate() {
        let comma = if index + 1 < all.len() { "," } else { "" };
        println!("{}{comma}", build_json(build));
    }
    println!("]}}");
}

/// One build as a JSON object on one line.
///
/// The patterns in this file name every member, so a member added to the
/// table and forgotten here does not compile. A build's name is its number
/// and a worn place's name is plain words (tests of the table hold both), so
/// no text here needs escaping.
fn build_json(build: &Build) -> String {
    let Build {
        name,
        image,
        tell,
        root,
        self_ptrs,
        character,
        map,
        bag,
        item,
        worn,
    } = build;
    let self_ptrs: Vec<String> = self_ptrs.iter().map(u32::to_string).collect();
    let null = || "null".to_string();
    let image_json = |(stamp, size)| format!("{{\"stamp\":{stamp},\"size\":{size}}}");
    format!(
        "{{\"name\":\"{name}\",\"image\":{},\"tell\":{tell},\"root\":{root},\"self_ptrs\":[{}],\
         \"character\":{},\"map\":{},\"bag\":{},\"item\":{},\"worn\":{}}}",
        image.map_or_else(null, image_json),
        self_ptrs.join(","),
        character_json(character),
        map_json(map),
        bag.as_ref().map_or_else(null, bag_json),
        item.as_ref().map_or_else(null, item_json),
        worn.as_ref().map_or_else(null, worn_json),
    )
}

fn character_json(character: &CharacterFields) -> String {
    let CharacterFields {
        uid,
        name,
        level,
        silver,
    } = character;
    format!(
        "{{\"uid\":{},\"name\":{},\"level\":{},\"silver\":{}}}",
        field_json(uid),
        field_json(name),
        field_json(level),
        field_json(silver),
    )
}

fn map_json(map: &MapFields) -> String {
    let MapFields { object, tell, id } = map;
    let id = field_json(id);
    format!("{{\"object\":{object},\"tell\":{tell},\"id\":{id}}}")
}

fn bag_json(bag: &BagFields) -> String {
    let BagFields {
        list,
        list_len,
        first,
        count,
    } = bag;
    format!(
        "{{\"list\":{},\"list_len\":{},\"first\":{},\"count\":{}}}",
        field_json(list),
        field_json(list_len),
        field_json(first),
        field_json(count),
    )
}

fn item_json(item: &ItemFields) -> String {
    let ItemFields {
        tell,
        uid,
        type_id,
        plus,
        dura,
        max_dura,
        socket1,
        socket2,
        enchant,
        legendary_mark,
        legendary,
        effect,
    } = item;
    format!(
        "{{\"tell\":{tell},\"uid\":{},\"type_id\":{},\"plus\":{},\"dura\":{},\"max_dura\":{},\
         \"socket1\":{},\"socket2\":{},\"enchant\":{},\"legendary_mark\":{},\"legendary\":{},\
         \"effect\":{}}}",
        field_json(uid),
        field_json(type_id),
        field_json(plus),
        field_json(dura),
        field_json(max_dura),
        field_json(socket1),
        field_json(socket2),
        field_json(enchant),
        field_json(legendary_mark),
        field_json(legendary),
        field_json(effect),
    )
}

/// The eight worn places as a JSON list, each with the place's name first.
fn worn_json(worn: &[Field; 8]) -> String {
    let places: Vec<String> = WORN_PLACES
        .iter()
        .zip(worn)
        .map(|(place, field)| format!("{{\"place\":\"{place}\",{}}}", members(field)))
        .collect();
    format!("[{}]", places.join(","))
}

fn field_json(field: &Field) -> String {
    format!("{{{}}}", members(field))
}

/// The three members of a field, without the braces around them.
fn members(field: &Field) -> String {
    let Field {
        offset,
        size,
        grade,
    } = field;
    let grade = match grade {
        Grade::Checked => "checked",
        Grade::Likely => "likely",
        Grade::Guess => "guess",
    };
    format!("\"offset\":{offset},\"size\":{size},\"grade\":\"{grade}\"")
}
