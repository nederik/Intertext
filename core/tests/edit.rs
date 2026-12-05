//! The editing rules shared by the Intertext window (through WASM) and the MCP server.

use intertext_core::edit::*;
use serde_json::{json, Value as Json};

fn project() -> Json {
    json!({
        "seq": 10,
        "start": "a",
        "gameSignals": [{ "name": "door_opened" }],
        "variables": [{ "name": "gold", "value": { "int": 0 } }],
        "lists": [{ "name": "items", "items": ["sword"], "initial": [] }],
        "groups": [{ "id": "g_1", "name": "G", "nodes": ["a", "b"] }],
        "nodes": [
            { "id": "a", "name": "opening", "title": "Opening", "type": "block", "ui": { "x": 1 }, "trigger": "t",
              "lines": [{ "speaker": { "kind": "var", "name": "gold" }, "text": [{ "t": "vary", "key": "v_1", "mode": "once", "items": [[{ "t": "text", "v": "x" }], [{ "t": "expr", "e": { "var": "gold" } }]] }], "tags": [] }],
              "choices": [{ "id": "c_1", "shown": [], "after": [], "to": "b" }, { "id": "c_2", "shown": [], "after": [], "to": "z" }],
              "includes": ["b"], "next": "b", "params": [] },
            { "id": "b", "name": "check", "type": "condition",
              "branches": [{ "cond": { "bin": ">", "a": { "var": "gold" }, "b": { "visits": "a" } }, "to": "a" }], "else": "z" },
            { "id": "s", "name": "pay", "type": "set", "ops": [{ "target": "gold", "op": "+=", "value": { "lit": { "list": ["items.sword"] } } }], "next": null },
            { "id": "e", "name": "ev", "type": "event", "commands": [{ "name": "give", "args": [{ "var": "gold" }], "wait": false }], "next": "a" },
            { "id": "j", "name": "jump", "type": "jumpVar", "var": "gold" },
            { "id": "z", "name": "end", "type": "end" }
        ]
    })
}

fn node<'a>(p: &'a Json, id: &str) -> &'a Json {
    p["nodes"].as_array().unwrap().iter().find(|n| n["id"] == id).unwrap()
}

#[test]
fn ids_and_names() {
    let mut p = project();
    assert_eq!(new_id(&mut p, "n"), "n_b");
    assert_eq!(p["seq"], 11);
    assert_eq!(unique_name(&p, "opening", None), "opening_2");
    assert_eq!(unique_name(&p, "opening", Some("a")), "opening");
    assert_eq!(unique_name(&p, "", None), "node");
}

#[test]
fn new_nodes_with_and_without_starter_content() {
    let mut p = project();
    let b = make_node(&mut p, "block", "Café by the door", None, true).unwrap();
    assert_eq!(b["name"], "cafe_by_the_door");
    assert_eq!(b["title"], "Café by the door");
    assert_eq!(b["lines"].as_array().unwrap().len(), 1);
    let r = make_node(&mut p, "random", "", None, true).unwrap();
    assert_eq!(r["name"], "random");
    assert_eq!(r["branches"].as_array().unwrap().len(), 2);
    assert!(r.get("title").is_none());
    let w = make_node(&mut p, "waitSignal", "", None, true).unwrap();
    assert_eq!(w["signal"], "door_opened");
    let ev = make_node(&mut p, "event", "", None, true).unwrap();
    assert_eq!(ev["commands"].as_array().unwrap().len(), 1);

    let b = make_node(&mut p, "block", "", Some("Opening"), false).unwrap();
    assert_eq!(b["name"], "opening_2");
    assert_eq!(b["lines"], json!([]));
    assert_eq!(make_node(&mut p, "random", "", None, false).unwrap()["branches"], json!([]));
    assert_eq!(make_node(&mut p, "waitSignal", "", None, false).unwrap()["signal"], "");
    assert!(make_node(&mut p, "nope", "", None, true).is_err());

    let c = new_choice(&mut p, "Leave");
    assert_eq!(c["shown"], json!([{ "t": "text", "v": "Leave" }]));
    assert!(c["id"].as_str().unwrap().starts_with("c_"));
}

#[test]
fn ports() {
    let mut p = project();
    let n = &mut p["nodes"][1];
    set_port(n, "else", json!("a")).unwrap();
    set_port(n, "b:0", Json::Null).unwrap();
    assert_eq!(get_port(n, "else"), json!("a"));
    assert_eq!(get_port(n, "b:0"), Json::Null);
    assert!(set_port(n, "b:5", json!("a")).is_err());
    assert!(set_port(n, "timeout", json!("a")).is_err());
    let a = &mut p["nodes"][0];
    set_port(a, "c:c_2", json!("a")).unwrap();
    assert_eq!(a["choices"][1]["to"], "a");
}

#[test]
fn copies_follow_each_other_and_lose_the_rest() {
    let mut p = project();
    let src = vec![node(&p, "a").clone(), node(&p, "b").clone()];
    let ids = copy_nodes(&mut p, &src);
    assert_eq!(ids.len(), 2);
    let (na, nb) = (ids[0].1.clone(), ids[1].1.clone());
    let a = node(&p, &na);
    assert_eq!(a["name"], "opening_copy");
    assert_eq!(a["title"], "Opening (copy)");
    assert!(a.get("ui").is_none() && a.get("trigger").is_none());
    assert_eq!(a["choices"][0]["to"], json!(nb));
    assert_eq!(a["choices"][1]["to"], Json::Null, "leads outside the copy");
    assert_eq!(a["includes"], json!([nb]));
    assert_eq!(a["next"], json!(nb), "hidden next follows too");
    assert_ne!(a["lines"][0]["text"][0]["key"], "v_1", "fresh variation key");
    let b = node(&p, &nb);
    assert_eq!(b["branches"][0]["to"], json!(na));
    assert_eq!(b["branches"][0]["cond"]["b"]["visits"], json!(na), "expression follows the copy");
    assert_eq!(b["else"], Json::Null);
    // Copying again picks the next free name.
    let src = vec![node(&p, "a").clone()];
    let ids = copy_nodes(&mut p, &src);
    assert_eq!(node(&p, &ids[0].1)["name"], "opening_copy_2");
}

#[test]
fn delete_clears_every_reference() {
    let mut p = project();
    delete_nodes(&mut p, &["b".to_string()]);
    let a = node(&p, "a");
    assert_eq!(a["choices"][0]["to"], Json::Null);
    assert_eq!(a["includes"], json!([]));
    assert_eq!(a["next"], Json::Null, "hidden next is cleared too");
    assert_eq!(p["groups"][0]["nodes"], json!(["a"]));
    delete_nodes(&mut p, &["a".to_string()]);
    assert_eq!(p["start"], Json::Null);
    assert_eq!(node(&p, "e")["next"], Json::Null);
}

#[test]
fn queries() {
    let p = project();
    let mut r = references_to(&p, "a");
    r.sort();
    assert_eq!(r, vec!["b", "e"]);
    let mut u = nodes_using_variable(&p, "gold");
    u.sort();
    assert_eq!(u, vec!["a", "b", "e", "j", "s"]);
    assert_eq!(nodes_using_variable(&p, "items"), vec!["s"]);
    assert!(nodes_using_variable(&p, "gol").is_empty());
}

#[test]
fn rename_reaches_every_use() {
    let mut p = project();
    rename_variable(&mut p, "gold", "coins");
    assert_eq!(node(&p, "a")["lines"][0]["speaker"]["name"], "coins");
    assert_eq!(node(&p, "a")["lines"][0]["text"][0]["items"][1][0]["e"]["var"], "coins");
    assert_eq!(node(&p, "b")["branches"][0]["cond"]["a"]["var"], "coins");
    assert_eq!(node(&p, "s")["ops"][0]["target"], "coins");
    assert_eq!(node(&p, "e")["commands"][0]["args"][0]["var"], "coins");
    assert_eq!(node(&p, "j")["var"], "coins");
    assert_eq!(p["variables"][0]["name"], "gold", "the entry itself is the caller's");
    rename_variable(&mut p, "items", "bag");
    assert_eq!(node(&p, "s")["ops"][0]["value"]["lit"]["list"], json!(["bag.sword"]));
}

#[test]
fn normalize_fills_missing_fields() {
    let mut p = json!({ "nodes": [
        { "id": "a", "name": "a", "type": "block", "lines": [{ "text": [] }], "choices": [{ "id": "c" }] },
        { "id": "r", "name": "r", "type": "random", "branches": [{ "to": "a" }] },
        { "id": "w", "name": "w", "type": "waitSignal", "timeout": "soon" }
    ] });
    normalize_project(&mut p);
    assert_eq!(p["generator"], "Intertext");
    assert_eq!(p["start"], Json::Null);
    assert_eq!(p["seq"], 3);
    assert_eq!(p["exportManifest"], json!({ "files": [], "assets": [] }));
    let a = node(&p, "a");
    assert_eq!(a["lines"][0]["speaker"], json!({ "kind": "none" }));
    assert_eq!(a["choices"][0]["to"], Json::Null);
    assert_eq!(a["includes"], json!([]));
    assert_eq!(node(&p, "r")["branches"][0]["weight"], json!({ "lit": { "int": 1 } }));
    assert_eq!(node(&p, "r")["noRepeat"], false);
    assert_eq!(node(&p, "w")["timeout"], Json::Null);
    assert_eq!(node(&p, "w")["signal"], "");
    // A complete project stays the same.
    let before = p.clone();
    normalize_project(&mut p);
    assert_eq!(p, before);
}

#[test]
fn regions_say_what_they_are() {
    let p = json!({ "start": "a", "characters": [], "nodes": [
        { "id": "a", "name": "a", "type": "block", "lines": [], "choices": [], "includes": [], "next": "b" },
        { "id": "b", "name": "b", "type": "end" },
        { "id": "f", "name": "f", "type": "function", "params": [], "next": null },
        { "id": "k", "name": "k", "type": "block", "character": "bob", "lines": [], "choices": [], "includes": [], "next": null }
    ] });
    let r = intertext_core::project::story_regions_with_kind(&p);
    let kinds: Vec<(&str, &str)> = r.iter().map(|r| (r.root.as_str(), r.kind)).collect();
    assert_eq!(kinds, vec![("a", "scene"), ("k", "conversation"), ("f", "function")]);
    assert_eq!(r[0].nodes, vec!["a", "b"]);
}

#[test]
fn a_new_node_follows_a_moved_one() {
    let mut p = json!({ "nodes": [
        { "id": "a", "type": "block", "ui": { "dx": 371, "dy": -4886 } },
        { "id": "b", "type": "block" },
        { "id": "c", "type": "end", "ui": { "dx": 1, "dy": 2 } },
        { "id": "d", "type": "end" }
    ] });
    follow_placement(&mut p, "a", "b");
    follow_placement(&mut p, "a", "c");
    follow_placement(&mut p, "d", "d");
    assert_eq!(p["nodes"][1]["ui"], json!({ "dx": 371, "dy": -4886 }));
    assert_eq!(p["nodes"][2]["ui"], json!({ "dx": 1, "dy": 2 }));
    assert!(p["nodes"][3].get("ui").is_none());
}
