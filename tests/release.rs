//! Every field of the names in `data/names.json`. A field that a row leaves out must be empty, and
//! without a "title" the title is the name.

use nafuda::{Format, parse_release};
use serde_json::{Map, Value};

fn read(file: &str) -> Value {
    let release = parse_release(file);
    let mut fields = Map::new();
    let mut set = |field: &str, value: Option<Value>| {
        if let Some(value) = value {
            fields.insert(field.to_owned(), value);
        }
    };
    set("file", Some(file.into()));
    if release.title != release.name {
        set("title", release.title.map(Value::from));
    }
    set("name", release.name.map(Value::from));
    set("season", release.season.map(Value::from));
    set("part", release.part.map(Value::from));
    set("year", release.year.map(Value::from));
    set("first", release.first_episode.map(Value::from));
    set("episode", release.episode.map(Value::from));
    set("version", release.version.map(Value::from));
    set("batch", release.batch.then_some(Value::from(true)));
    set(
        "format",
        release.format.map(Format::as_str).map(Value::from),
    );
    set("skip", release.skip.map(|skip| format!("{skip:?}").into()));
    set("group", release.group.map(Value::from));
    Value::Object(fields)
}

#[test]
fn names() {
    let rows: Vec<Value> = serde_json::from_str(include_str!("data/names.json")).unwrap();
    let failures: Vec<String> = rows
        .iter()
        .map(|expected| (expected, read(expected["file"].as_str().unwrap())))
        .filter(|(expected, got)| *expected != got)
        .map(|(expected, got)| format!("expected {expected}\ngot      {got}"))
        .collect();
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}
