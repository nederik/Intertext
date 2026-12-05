//! Passive checks and dice result cards: tag, condition and nodes stay in step.

use intertext_core::{check, passive};
use serde_json::{json, Value as Json};

fn project() -> Json {
    let v = |name: &str, value: i64, folder: &str| json!({ "name": name, "value": { "int": value }, "category": folder });
    let line = |t: &str| json!({ "speaker": { "kind": "none" }, "text": [{ "t": "text", "v": t }], "tags": [] });
    json!({
        "seq": 100, "start": "intro",
        "variables": [
            v("perception", 1, "Skills"), v("reasoning", 1, "Skills"), v("DC_MEDIUM", 9, "Difficulty"), v("DC_HARD", 11, "Difficulty"),
            { "name": "success", "value": { "bool": false } }, v("last_roll", 0, "Checks"), v("last_total", 0, "Checks")
        ],
        "nodes": [
            { "id": "intro", "name": "intro", "type": "block", "lines": [line("Morning.")], "choices": [], "includes": [], "next": "menu" },
            { "id": "menu", "name": "menu", "type": "block", "lines": [], "includes": [], "next": null,
              "choices": [ { "id": "c1", "shown": [{ "t": "text", "v": "Ask." }], "after": [], "to": null } ] },
            { "id": "fn_check", "name": "check", "type": "function", "params": [{ "name": "skill" }, { "name": "difficulty" }], "next": null },
            { "id": "fn_passive", "name": "passive", "type": "function", "params": [{ "name": "skill" }, { "name": "difficulty" }], "next": null }
        ]
    })
}

fn get<'a>(p: &'a Json, id: &str) -> &'a Json {
    p["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap_or_else(|| panic!("no node {id}"))
}

fn condition(p: &Json) -> &Json {
    p["nodes"].as_array().unwrap().iter().find(|n| n["type"] == "condition").expect("a condition")
}

fn count(p: &Json) -> usize {
    p["nodes"].as_array().unwrap().len()
}

fn write(p: &mut Json, id: &str, text: &str) {
    let n = p["nodes"].as_array_mut().unwrap().iter_mut().find(|n| n["id"] == id).unwrap();
    n["lines"][0]["text"] = json!([{ "t": "text", "v": text }]);
}

#[test]
fn spots_follow_what_the_block_allows() {
    let p = project();
    assert_eq!(passive::spots(&p, "intro"), Some(passive::Spots { before: false, after: true }), "the story starts there");
    assert_eq!(passive::spots(&p, "menu"), Some(passive::Spots { before: true, after: false }), "a menu has no 'after'");
}

#[test]
fn a_check_after_a_block_sits_on_its_way_out() {
    let mut p = project();
    let seen = passive::add(&mut p, "intro", false).unwrap();
    let c = condition(&p);
    assert_eq!(get(&p, "intro")["next"], c["id"]);
    assert_eq!(c["branches"][0]["to"], seen.as_str());
    assert_eq!(c["else"], "menu");
    assert_eq!(get(&p, &seen)["next"], "menu");
    assert_eq!(get(&p, &seen)["lines"][0]["text"][0]["v"], "[PERCEPTION · Passive] ");
    assert_eq!(c["title"], "Passive: Perception (Medium)");
    let found = passive::passives(&p, &seen);
    assert_eq!(found[0].1.difficulty.as_deref(), Some("DC_MEDIUM"));
    assert!(found[0].1.once);
    assert_eq!(found[0].1.text, json!([]));
}

#[test]
fn a_check_before_a_block_takes_over_its_arrows() {
    let mut p = project();
    let seen = passive::add(&mut p, "menu", true).unwrap();
    let c = condition(&p);
    assert_eq!(get(&p, "intro")["next"], c["id"]);
    assert_eq!(c["else"], "menu");
    assert_eq!(get(&p, &seen)["next"], "menu");
}

#[test]
fn changing_a_passive_check_rewrites_tag_and_condition() {
    let mut p = project();
    let seen = passive::add(&mut p, "menu", true).unwrap();
    write(&mut p, &seen, "[PERCEPTION · Passive] A cold cup.");
    passive::set(&mut p, &seen, 0, "reasoning", Some("DC_HARD"), false).unwrap();
    assert_eq!(get(&p, &seen)["lines"][0]["text"][0]["v"], "[REASONING · Passive] A cold cup.");
    assert_eq!(get(&p, &seen)["title"], "Passive: Reasoning notices");
    let c = condition(&p);
    assert_eq!(c["title"], "Passive: Reasoning (Hard)");
    assert_eq!(c["branches"][0]["cond"], json!({ "call": "fn_passive", "args": [{ "var": "reasoning" }, { "var": "DC_HARD" }] }));
    assert!(!passive::passives(&p, &seen)[0].1.once);
    passive::set(&mut p, &seen, 0, "reasoning", Some("DC_HARD"), true).unwrap();
    assert!(passive::passives(&p, &seen)[0].1.once);
}

#[test]
fn other_demands_on_the_branch_survive() {
    let mut p = project();
    let seen = passive::add(&mut p, "menu", true).unwrap();
    let flag = json!({ "var": "success" });
    let c = p["nodes"].as_array_mut().unwrap().iter_mut().find(|n| n["type"] == "condition").unwrap();
    let cond = c["branches"][0]["cond"].clone();
    c["branches"][0]["cond"] = json!({ "bin": "and", "a": cond, "b": flag });
    passive::set(&mut p, &seen, 0, "reasoning", Some("DC_HARD"), true).unwrap();
    assert_eq!(condition(&p)["branches"][0]["cond"]["b"], flag);
    passive::remove(&mut p, &seen, 0).unwrap();
    assert_eq!(condition(&p)["branches"][0]["cond"], flag);
}

#[test]
fn removing_an_empty_check_restores_the_story() {
    for (block, before) in [("menu", true), ("intro", false)] {
        let mut p = project();
        let seen = passive::add(&mut p, block, before).unwrap();
        passive::remove(&mut p, &seen, 0).unwrap();
        assert_eq!(p["nodes"], project()["nodes"]);
    }
}

#[test]
fn removing_a_written_check_keeps_the_line_in_the_story() {
    let mut p = project();
    let seen = passive::add(&mut p, "menu", true).unwrap();
    write(&mut p, &seen, "[PERCEPTION · Passive] A cold cup.");
    passive::remove(&mut p, &seen, 0).unwrap();
    assert_eq!(get(&p, "intro")["next"], seen.as_str());
    assert_eq!(get(&p, &seen)["next"], "menu");
    assert_eq!(get(&p, &seen)["lines"][0]["text"], json!([{ "t": "text", "v": "A cold cup." }]));
    assert_eq!(count(&p), count(&project()) + 1);
}

#[test]
fn a_typed_tag_without_a_condition_can_be_wired() {
    let mut p = project();
    write(&mut p, "intro", "[PERCEPTION · Passive] Rain.");
    assert_eq!(passive::passives(&p, "intro")[0].1.difficulty, None);
    passive::wire(&mut p, "intro", 0).unwrap();
    assert_eq!(condition(&p)["else"], "menu");
    assert_eq!(passive::passives(&p, "intro")[0].1.difficulty.as_deref(), Some("DC_MEDIUM"));
}

#[test]
fn the_dice_card_changes_roll_line_and_tag() {
    let mut p = project();
    check::set_check(&mut p, "menu", "c1", "perception", "DC_MEDIUM").unwrap();
    let roll = get(&p, "menu")["choices"][0]["to"].as_str().unwrap().to_string();
    let result = get(&p, &roll)["next"].as_str().unwrap().to_string();
    let (i, line) = check::dice_lines(&p, &result).remove(0);
    assert!(line.wired);
    assert_eq!(line.preview, "[PERCEPTION · Medium 9] Roll ‹dice› + ‹skill› = ‹total› → SUCCESS / FAILURE");
    check::set_dice(&mut p, &result, i, "reasoning", "DC_HARD").unwrap();
    assert_eq!(get(&p, "menu")["choices"][0]["shown"][0]["v"], "[Reasoning · Hard] Ask.");
    assert_eq!(get(&p, &roll)["ops"][0]["value"]["args"], json!([{ "var": "reasoning" }, { "var": "DC_HARD" }]));
    assert_eq!(check::dice_lines(&p, &result)[0].1.preview, "[REASONING · Hard 11] Roll ‹dice› + ‹skill› = ‹total› → SUCCESS / FAILURE");
}
