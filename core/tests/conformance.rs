//! Runs every case in `Intertext/conformance/`. The game's C# runtime runs the same cases
//! (`tests/DialogueCore.Conformance`); both must match `expected.txt` exactly.

use std::fs;
use std::path::PathBuf;

#[test]
fn conformance_cases() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("conformance");
    let mut cases: Vec<PathBuf> = fs::read_dir(&dir).expect("conformance dir").map(|e| e.unwrap().path()).filter(|p| p.is_dir()).collect();
    cases.sort();
    assert!(!cases.is_empty());
    let mut failures = vec![];
    for case in &cases {
        let read = |f: &str| fs::read_to_string(case.join(f)).unwrap();
        let expected = read("expected.txt").replace("\r\n", "\n").trim_end_matches('\n').to_string();
        let actual = intertext_core::transcript::run_case(&read("bundle.json"), &read("run.json")).unwrap_or_else(|e| format!("EXCEPTION {e}"));
        if actual != expected {
            failures.push(format!("{}\n--- expected\n{expected}\n--- actual\n{actual}\n---", case.display()));
        }
    }
    assert!(failures.is_empty(), "{} of {} cases failed:\n{}", failures.len(), cases.len(), failures.join("\n"));
}
