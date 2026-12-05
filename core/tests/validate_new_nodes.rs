//! Validation of Random / Wait for signal nodes, signal triggers and scene-local variables.

use intertext_core::validate::{validate, Severity};
use serde_json::json;

fn errors(p: &serde_json::Value) -> Vec<String> {
    validate(p).into_iter().filter(|x| x.severity == Severity::Error).map(|x| x.message).collect()
}

#[test]
fn new_node_rules() {
    let p = json!({
        "start": "n_shop",
        "gameSignals": [ { "name": "door_opened" } ],
        "variables": [
            { "name": "haggles", "value": {"int": 0}, "scene": "n_shop" },
            { "name": "gone", "value": {"int": 0}, "scene": "n_missing" }
        ],
        "nodes": [
            { "id": "n_shop", "type": "block", "next": "n_r", "trigger": "door_opened",
              "lines": [ { "text": [ {"t":"expr","e":{"var":"haggles"}} ] } ] },
            { "id": "n_r", "type": "random", "branches": [ { "weight": {"lit": {"int": 1}}, "to": "n_w" }, { "weight": {"lit": {"int": 1}}, "to": null } ] },
            { "id": "n_w", "type": "waitSignal", "signal": "bell", "next": null },
            { "id": "n_other", "type": "block", "trigger": "door_opened",
              "lines": [ { "text": [ {"t":"expr","e":{"var":"haggles"}}, {"t":"expr","e":{"signalCount":"nope"}} ] } ] },
            { "id": "n_mid", "type": "block", "trigger": "door_opened", "lines": [] },
            { "id": "n_to_mid", "type": "block", "next": "n_mid", "lines": [] }
        ]
    });
    let e = errors(&p);
    let has = |s: &str| e.iter().any(|m| m.contains(s));
    assert!(has("Branch 2 of 'n_r' is not connected"), "{e:?}");
    assert!(has("waits for unknown signal 'bell'"), "{e:?}");
    assert!(has("counts unknown signal 'nope'"), "{e:?}");
    assert!(has("'n_other' uses 'haggles', which only exists inside 'n_shop'"), "{e:?}");
    assert!(has("Signal 'door_opened' starts two scenes"), "{e:?}");
    assert!(has("'n_mid' is not a dialogue scene"), "{e:?}");
    assert!(has("Variable 'gone' belongs to a scene that no longer exists"), "{e:?}");
    // Used inside its own scene: fine.
    assert!(!e.iter().any(|m| m.contains("'n_shop' uses 'haggles'")), "{e:?}");
}

#[test]
fn manifest_has_signals_triggers_and_scene() {
    let p = json!({
        "start": "n_a",
        "gameSignals": [ "door_opened" ],
        "variables": [ { "name": "x", "value": {"int": 0}, "scene": "n_a" } ],
        "nodes": [ { "id": "n_a", "type": "block", "trigger": "door_opened", "lines": [] } ]
    });
    let m = &intertext_core::export::bundle(&p)["manifest"];
    assert_eq!(m["signals"], json!(["door_opened"]));
    assert_eq!(m["triggers"], json!([{ "signal": "door_opened", "node": "n_a" }]));
    assert_eq!(m["variables"][0]["scene"], json!("n_a"));
    assert!(!intertext_core::csharp::dialogue_vars(&p).contains(" X "), "scene-local variables are not in DialogueVars");
}
