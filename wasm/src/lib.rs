//! The Intertext window's way into `intertext_core::edit`: two functions that take and give JSON text.
//! `src/model/core.ts` wraps them with types and fits the result into the undo history.
//! Build with `npm run build:wasm` (scripts/build-wasm.mjs).

use intertext_core::{check, edit, flow, passive, project, slug};
use serde_json::{json, Value as Json};
use wasm_bindgen::prelude::*;

fn parse(s: &str, what: &str) -> Result<Json, String> {
    serde_json::from_str(s).map_err(|e| format!("{what}: {e}"))
}

fn s<'a>(op: &'a Json, key: &str) -> &'a str {
    op[key].as_str().unwrap_or("")
}

fn index(op: &Json, key: &str) -> usize {
    op[key].as_u64().unwrap_or(0) as usize
}

fn strings(v: &Json) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()
}

/// Runs one edit on the project. Returns `{ project, value }`: the whole changed project and what the
/// edit gives back (a new node, a new choice, the copies' ids, …).
pub fn run_edit(project: &str, op: &str) -> Result<String, String> {
    let mut p = parse(project, "project")?;
    let op = parse(op, "edit")?;
    let value = match s(&op, "op") {
        "makeNode" => edit::make_node(&mut p, s(&op, "type"), s(&op, "title"), None, true)?,
        "newChoice" => edit::new_choice(&mut p, op["label"].as_str().unwrap_or("New choice")),
        "newId" => json!(edit::new_id(&mut p, op["prefix"].as_str().unwrap_or("n"))),
        "copyNodes" => {
            let src = op["nodes"].as_array().cloned().unwrap_or_default();
            json!(edit::copy_nodes(&mut p, &src))
        }
        "deleteNodes" => {
            edit::delete_nodes(&mut p, &strings(&op["ids"]));
            Json::Null
        }
        "followPlacement" => {
            edit::follow_placement(&mut p, s(&op, "leader"), s(&op, "follower"));
            Json::Null
        }
        "setCheck" => {
            check::set_check(&mut p, s(&op, "node"), s(&op, "choice"), s(&op, "skill"), s(&op, "difficulty"))?;
            Json::Null
        }
        "removeCheck" => {
            check::remove_check(&mut p, s(&op, "node"), s(&op, "choice"))?;
            Json::Null
        }
        "setDice" => {
            check::set_dice(&mut p, s(&op, "node"), index(&op, "line"), s(&op, "skill"), s(&op, "difficulty"))?;
            Json::Null
        }
        "addPassive" => json!(passive::add(&mut p, s(&op, "node"), op["before"].as_bool().unwrap_or(false))?),
        "wirePassive" => {
            passive::wire(&mut p, s(&op, "node"), index(&op, "line"))?;
            Json::Null
        }
        "setPassive" => {
            passive::set(&mut p, s(&op, "node"), index(&op, "line"), s(&op, "skill"), op["difficulty"].as_str(), op["once"].as_bool().unwrap_or(true))?;
            Json::Null
        }
        "removePassive" => {
            passive::remove(&mut p, s(&op, "node"), index(&op, "line"))?;
            Json::Null
        }
        "setPort" => {
            let id = s(&op, "node");
            let n = p["nodes"].as_array_mut().and_then(|ns| ns.iter_mut().find(|n| n["id"] == id)).ok_or_else(|| format!("no node {id}"))?;
            edit::set_port(n, s(&op, "port"), op.get("to").cloned().unwrap_or(Json::Null))?;
            Json::Null
        }
        "renameVariable" => {
            edit::rename_variable(&mut p, s(&op, "from"), s(&op, "to"));
            Json::Null
        }
        "normalize" => {
            edit::normalize_project(&mut p);
            Json::Null
        }
        other => return Err(format!("unknown edit '{other}'")),
    };
    Ok(json!({ "project": p, "value": value }).to_string())
}

/// Answers a question about the project without changing it.
pub fn run_query(project: &str, q: &str) -> Result<String, String> {
    let q = parse(q, "query")?;
    // Questions that do not need the project.
    if s(&q, "q") == "slug" {
        return Ok(json!(slug::slug(s(&q, "text"))).to_string());
    }
    let p = parse(project, "project")?;
    let value = match s(&q, "q") {
        "uniqueName" => json!(edit::unique_name(&p, s(&q, "base"), q["except"].as_str())),
        "storyRegions" => json!(project::story_regions_with_kind(&p)),
        "dialogueScenes" => json!(project::dialogue_scenes(&p).iter().map(|n| project::node_id(n)).collect::<Vec<_>>()),
        "nodesUsingVariable" => json!(edit::nodes_using_variable(&p, s(&q, "name"))),
        "referencesTo" => json!(edit::references_to(&p, s(&q, "id"))),
        "joinsOnward" => json!(flow::joins_onward(&p, s(&q, "id"))),
        "checkOptions" => json!(check::options(&p)),
        "checks" => json!(check::checks(&p, s(&q, "id")).into_iter().collect::<std::collections::HashMap<_, _>>()),
        "diceLines" => json!(check::dice_lines(&p, s(&q, "id")).into_iter().collect::<std::collections::HashMap<_, _>>()),
        "passiveOptions" => json!(passive::options(&p)),
        "passiveSpots" => json!(passive::spots(&p, s(&q, "id"))),
        "passives" => json!(passive::passives(&p, s(&q, "id")).into_iter().collect::<std::collections::HashMap<_, _>>()),
        other => return Err(format!("unknown query '{other}'")),
    };
    Ok(value.to_string())
}

#[wasm_bindgen]
pub fn edit(project: &str, op: &str) -> Result<String, JsError> {
    run_edit(project, op).map_err(|e| JsError::new(&e))
}

#[wasm_bindgen]
pub fn query(project: &str, q: &str) -> Result<String, JsError> {
    run_query(project, q).map_err(|e| JsError::new(&e))
}
