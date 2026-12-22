//! Reads release names from the standard input, one a line, and prints what each one says. Compare
//! the output from before and after a change to a rule to see every name it reads differently.

use std::io::{self, Write};

use nafuda::{Format, parse_release};

fn main() -> io::Result<()> {
    let mut out = io::stdout().lock();
    for name in io::stdin().lines() {
        let name = name?;
        let release = parse_release(&name);
        let mut said = vec![format!("{:?}", release.title.unwrap_or_default())];
        let mut say = |field: &str, value: Option<String>| {
            said.extend(value.map(|value| format!("{field}={value}")));
        };
        say("name", release.name.map(|name| format!("{name:?}")));
        say("season", release.season.map(|n| n.to_string()));
        say("part", release.part.map(|n| n.to_string()));
        say("first", release.first_episode.map(|n| n.to_string()));
        say("episode", release.episode.map(|n| n.to_string()));
        say("absolute", release.absolute.map(|n| n.to_string()));
        say("year", release.year.map(|n| n.to_string()));
        say("version", release.version.map(|n| n.to_string()));
        say("batch", release.batch.then(|| "yes".to_owned()));
        say(
            "format",
            release.format.map(|own| Format::as_str(own).to_owned()),
        );
        say("skip", release.skip.map(|skip| format!("{skip:?}")));
        say("group", release.group.map(|group| format!("{group:?}")));
        writeln!(out, "{name}\n    {}", said.join(" "))?;
    }
    Ok(())
}
