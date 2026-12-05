//! Skill checks on choices: the tag and the dice nodes stay in step.

use intertext_core::check::*;
use serde_json::{json, Value as Json};

fn project(to: Json) -> Json {
    let v = |name: &str, value: i64, folder: &str| json!({ "name": name, "value": { "int": value }, "category": folder });
    json!({
        "seq": 100, "start": "menu",
        "variables": [
            v("perception", 1, "Skills"), v("knowledge_skill", 1, "Skills"),
            v("DC_HARD", 11, "Difficulty"), v("DC_MEDIUM", 9, "Difficulty"), v("DC_VERY_HARD", 13, "Difficulty"),
            { "name": "success", "value": { "bool": false } }, v("last_roll", 0, "Checks"), v("last_total", 0, "Checks")
        ],
        "nodes": [
            { "id": "menu", "name": "menu", "type": "block", "lines": [], "includes": [], "next": null, "ui": { "dx": 5, "dy": -40 },
              "choices": [ { "id": "c1", "shown": [{ "t": "text", "v": "Ask." }], "after": [], "to": to } ] },
            { "id": "answer", "name": "answer", "type": "block", "lines": [], "choices": [], "includes": [], "next": null },
            { "id": "fn_check", "name": "check", "type": "function", "params": [{ "name": "skill" }, { "name": "difficulty" }], "next": null }
        ]
    })
}

fn get<'a>(p: &'a Json, id: &str) -> &'a Json {
    p["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap_or_else(|| panic!("no node {id}"))
}

fn follow<'a>(p: &'a Json, at: &Json) -> &'a Json {
    get(p, at.as_str().unwrap())
}

fn shown(p: &Json) -> &str {
    get(p, "menu")["choices"][0]["shown"][0]["v"].as_str().unwrap()
}

#[test]
fn options_come_from_the_project() {
    let o = options(&project(Json::Null)).unwrap();
    assert_eq!(o.skills.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["Perception", "Knowledge"]);
    assert_eq!(o.difficulties.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), ["Medium", "Hard", "Very Hard"]);
    assert!(options(&json!({ "nodes": [], "variables": [] })).is_none());
}

#[test]
fn a_new_check_builds_the_dice_and_the_old_target_follows_success() {
    let mut p = project(json!("answer"));
    set_check(&mut p, "menu", "c1", "perception", "DC_MEDIUM").unwrap();
    assert_eq!(shown(&p), "[Perception · Medium] Ask.");
    let roll = follow(&p, &get(&p, "menu")["choices"][0]["to"]);
    assert_eq!(roll["ops"][0]["value"], json!({ "call": "fn_check", "args": [{ "var": "perception" }, { "var": "DC_MEDIUM" }] }));
    assert_eq!(roll["ui"], get(&p, "menu")["ui"], "stays next to a moved menu");
    let result = follow(&p, &roll["next"]);
    assert_eq!(result["lines"][0]["text"][0]["v"], "[PERCEPTION · Medium ");
    let condition = follow(&p, &result["next"]);
    assert_eq!(condition["branches"][0]["to"], "answer");
    let failure = follow(&p, &condition["else"]);
    assert_eq!(failure["next"], "menu");
    assert_eq!(p["nodes"].as_array().unwrap().len(), 7);

    let seen = checks(&p, "menu");
    assert!(seen[0].1.wired);
    assert_eq!(seen[0].1.text, json!([{ "t": "text", "v": "Ask." }]));
    assert_eq!(seen[0].1.prefix, "[Perception · Medium] ");
}

#[test]
fn changing_a_check_rewrites_the_same_nodes() {
    let mut p = project(Json::Null);
    set_check(&mut p, "menu", "c1", "perception", "DC_MEDIUM").unwrap();
    let count = p["nodes"].as_array().unwrap().len();
    set_check(&mut p, "menu", "c1", "knowledge_skill", "DC_VERY_HARD").unwrap();
    assert_eq!(p["nodes"].as_array().unwrap().len(), count);
    assert_eq!(shown(&p), "[Knowledge · Very Hard] Ask.");
    let roll = follow(&p, &get(&p, "menu")["choices"][0]["to"]);
    assert_eq!(roll["title"], "Knowledge check (Very Hard)");
    assert_eq!(roll["ops"][0]["value"]["args"], json!([{ "var": "knowledge_skill" }, { "var": "DC_VERY_HARD" }]));
    let line = &follow(&p, &roll["next"])["lines"][0]["text"];
    assert_eq!(line[0]["v"], "[KNOWLEDGE · Very Hard ");
    assert_eq!(line[1]["e"]["var"], "DC_VERY_HARD");
    assert_eq!(line[5]["e"]["var"], "knowledge_skill");
    let titles: Vec<&str> = p["nodes"].as_array().unwrap().iter().filter_map(|n| n["title"].as_str()).collect();
    assert!(titles.contains(&"Knowledge: success") && titles.contains(&"Knowledge: failure"), "{titles:?}");
}

#[test]
fn choices_sharing_the_dice_change_together() {
    let mut p = project(Json::Null);
    set_check(&mut p, "menu", "c1", "perception", "DC_MEDIUM").unwrap();
    let mut second = p["nodes"][0]["choices"][0].clone();
    second["id"] = json!("c2");
    p["nodes"][0]["choices"].as_array_mut().unwrap().push(second);
    set_check(&mut p, "menu", "c2", "perception", "DC_HARD").unwrap();
    assert_eq!(shown(&p), "[Perception · Hard] Ask.");
}

#[test]
fn removing_a_check_cleans_up_what_it_built() {
    for to in [json!("answer"), Json::Null, json!("@back")] {
        let mut p = project(to.clone());
        set_check(&mut p, "menu", "c1", "perception", "DC_HARD").unwrap();
        remove_check(&mut p, "menu", "c1").unwrap();
        assert_eq!(shown(&p), "Ask.");
        assert_eq!(get(&p, "menu")["choices"][0]["to"], to, "back to where it led");
        assert_eq!(p["nodes"].as_array().unwrap().len(), 3);
    }
}

#[test]
fn removing_a_check_keeps_written_blocks() {
    let mut p = project(Json::Null);
    set_check(&mut p, "menu", "c1", "perception", "DC_HARD").unwrap();
    let nodes = p["nodes"].as_array_mut().unwrap();
    let failure = nodes.iter_mut().find(|n| n["title"] == "Perception: failure").unwrap();
    failure["lines"][0]["text"] = json!([{ "t": "text", "v": "Nothing." }]);
    remove_check(&mut p, "menu", "c1").unwrap();
    assert!(p["nodes"].as_array().unwrap().iter().any(|n| n["title"] == "Perception: failure"));
    assert_eq!(p["nodes"].as_array().unwrap().len(), 4);
}

#[test]
fn a_question_before_the_dice_is_part_of_the_road() {
    let mut p = project(Json::Null);
    set_check(&mut p, "menu", "c1", "perception", "DC_HARD").unwrap();
    let roll = get(&p, "menu")["choices"][0]["to"].clone();
    p["nodes"].as_array_mut().unwrap().push(json!({ "id": "ask", "name": "ask", "type": "call", "target": "answer", "args": [], "next": roll }));
    p["nodes"][0]["choices"][0]["to"] = json!("ask");
    assert!(checks(&p, "menu")[0].1.wired);
    set_check(&mut p, "menu", "c1", "knowledge_skill", "DC_HARD").unwrap();
    assert_eq!(get(&p, "menu")["choices"][0]["to"], "ask");
    assert_eq!(follow(&p, &roll)["ops"][0]["value"]["args"][0]["var"], "knowledge_skill");
}
