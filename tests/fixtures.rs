//! The labelled paths of `data/`: `[title, episode, season, part, year, format]`, or "error" for a
//! file that is no episode.

use nafuda::parse_path;
use serde_json::{Map, Value, json};

fn read(text: &str) -> Map<String, Value> {
    serde_json::from_str(text).unwrap()
}

/// The paths that read differently than labelled.
fn failures(cases: &Map<String, Value>) -> Vec<String> {
    let read = |path: &str| {
        parse_path(path).map_or(json!("error"), |file| {
            let format = file.format.map(nafuda::Format::as_str);
            json!([
                file.title,
                file.episode,
                file.season,
                file.part,
                file.year,
                format
            ])
        })
    };
    cases
        .iter()
        .filter(|(path, expected)| read(path) != **expected)
        .map(|(path, expected)| format!("{path}\n  expected {expected}\n  got      {}", read(path)))
        .collect()
}

#[test]
fn file_names() {
    let failures = failures(&read(include_str!("data/filenames.json")));
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

/// One group per quirk of release names.
#[test]
fn quirks() {
    let mut report = Vec::new();
    for (quirk, cases) in read(include_str!("data/hacks.json")) {
        for failure in failures(cases.as_object().unwrap()) {
            report.push(format!("[{quirk}] {failure}"));
        }
    }
    assert!(report.is_empty(), "\n{}", report.join("\n"));
}
