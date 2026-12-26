# nafuda

Reads anime release names, and finds which AniList entry and episode a file is. 名札 (*nafuda*) is a name tag.

[Kisetsu](https://github.com/AzuredBlue/kisetsu) reads names of the same kind from its feeds, which is where part of the tests come from. The rules started in [mpv-anilist-updater](https://github.com/AzuredBlue/mpv-anilist-updater).

```toml
[dependencies]
nafuda = { git = "https://github.com/AzuredBlue/nafuda", tag = "v0.2.2" }
```

## Reading a name

`parse_release` reads one file or torrent name, `parse_folder` a folder's.

```rust
let release = nafuda::parse_release("[SubsPlease] Ao Ashi S2 - 05v2 (1080p) [6DCF3E95].mkv");
assert_eq!(release.title.as_deref(), Some("Ao Ashi"));
assert_eq!(release.name.as_deref(), Some("Ao Ashi S2"));
assert_eq!((release.season, release.episode), (Some(2), Some(5)));
assert_eq!(release.version, Some(2));
assert_eq!(release.group.as_deref(), Some("SubsPlease"));
```

`skip` says why a name is no episode: an opening or trailer, a recap between two episodes, season 0 or episode 0.

`parse_path` reads a whole path, where the folders fill in what the file name leaves out:

```rust
let file = nafuda::parse_path("Ao Ashi/Season 2/05.mkv").unwrap();
assert_eq!((file.title.as_str(), file.season, file.episode), ("Ao Ashi", Some(2), 5));
```

## Finding the AniList entry

`resolve` takes what `parse_path` read and finds the entry, and the episode's number in it. Episode 28 of a show whose first season has 25 is episode 3 of its second season.

It makes no requests itself. You give it a `Catalogue`, which searches AniList (or your cache of it) and returns an entry with its prequels and sequels.

## Memory

The patterns compile when they are first needed, which takes less than a millisecond in all, and take about 40 KB. They run on a small engine of their own, `src/regex.rs`, because a general one needs 2 MB for them.

## Changing a rule

1. Add the name to `tests/data/names.json` with what it should say. A field you leave out must be empty.
2. Change the rule in `src/release.rs`. Every rule there has an example of the names it is for.
3. Run `cargo test`. The other names must still read the same.

To check the rules on real names, read every title Kisetsu has seen in its feeds, which it keeps for 30 days:

```sh
sqlite3 -readonly ~/.config/kisetsu/kisetsu.db "SELECT DISTINCT title FROM feed_items ORDER BY id" | cargo run -q --example read > before.txt
```

Do it again into another file after changing a rule, and `diff` the two.

| File | What it holds |
|---|---|
| `tests/data/names.json` | Release names, with every field they should give |
| `tests/data/filenames.json`, `hacks.json` | Paths from mpv-anilist-updater, as `[title, episode, season, part, year, format]` |
| `tests/names.rs` | Rules that need more than one name to show |
| `src/resolve/tests.rs` | Finding the entry, with a made-up AniList |

A test compares every pattern's matches with those of [fancy-regex](https://github.com/fancy-regex/fancy-regex), so a new pattern needs a name that it matches, in `names.json` or in the test in `src/pattern.rs`.
