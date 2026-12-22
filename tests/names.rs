//! What a name says beyond the labelled paths of `fixtures.rs`.

use nafuda::{FileInfo, Format, ParseError, Skip, parse_path, parse_release};

fn read(path: &str) -> FileInfo {
    parse_path(path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn is_extra(path: &str) {
    let expected = Err(ParseError::Skipped(Skip::Extra));
    assert_eq!(parse_path(path), expected, "{path}");
}

#[test]
fn titled_file_name_takes_its_season_from_its_folder() {
    let file = read("Anime/Sample Show Season 3/Sample Show - 38.mkv");
    assert_eq!(file.title, "Sample Show");
    assert_eq!((file.season, file.folder_season), (Some(3), true));
    assert!(read("Anime/Show/Season 3/05.mkv").folder_season);
    assert!(!read("Anime/Sample Show/[Foobar] Sample Show S3 - 05.mkv").folder_season);
}

#[test]
fn file_name_without_a_title_is_untitled() {
    assert!(read("Anime/Sample Show Part 2/E12 - Welcome.mkv").untitled);
    assert!(!read("Anime/Sample Show S2/[Foobar] Sample Show - 13 (1080p).mkv").untitled);
}

#[test]
fn indexed_season_folder_in_a_series_pack() {
    let folder =
        r"Battle.Through.The.Heavens.Complete.Series+Specials.S01E001-S05E126\11.Season.05";
    let file = read(&format!(r"{folder}\S05E012.[FSP][MxT].mkv"));
    assert_eq!(file.query(), "Battle Through The Heavens Season 5");
    assert_eq!((file.episode, file.folder_season), (12, false));
    let inherited = read(&format!(r"{folder}\E12.mkv"));
    assert_eq!(inherited.query(), file.query());
    assert!(inherited.folder_season);
    let other = read(&format!(r"{folder}\Other Show S02E03.mkv"));
    assert_eq!(other.query(), "Other Show Season 2");
}

#[test]
fn titles_and_episode_markers() {
    for (name, query, episode) in [
        (
            "[Group] Ace of Diamond Act II S2 - 19.mkv",
            "Ace of Diamond Act II Season 2",
            19,
        ),
        ("MS ZETA Gundam - Ep. 07.mkv", "Mobile Suit ZETA Gundam", 7),
        ("MS Gundam ZZ - Ep. 11.mkv", "Mobile Suit Gundam ZZ", 11),
        (
            "BanG Dream!梦想妄想世界 BanG Dream!YUME∞MITA - 03.mp4",
            "BanG Dream YUME∞MITA",
            3,
        ),
        ("Afro Samurai 05-END (BDRip).mkv", "Afro Samurai", 5),
        ("Show_Episode-178_FSP.mkv", "Show", 178),
        ("Show/Season 1/2 - Welcome.mkv", "Show", 2),
        (
            "Show 2nd Season: Another Arc - 03.mkv",
            "Show 2nd Season Another Arc",
            3,
        ),
        ("Show Season 2.5 - 03.mkv", "Show Season 2 5", 3),
        ("Show - 01 (OP & ED added).mkv", "Show", 1),
        ("Show - 07 [5.1].mkv", "Show", 7),
    ] {
        let file = read(name);
        assert_eq!(
            (file.query().as_str(), file.episode),
            (query, episode),
            "{name}"
        );
    }
}

#[test]
fn bonus_clips_are_not_episodes() {
    for clip in [
        "[05.5]",
        "Ep 2 PV",
        "CM Collection",
        "126 - Eyecatch",
        "S2 - ED - 1",
        "S3 - OP",
    ] {
        let path = format!("Show/Show - {clip} [1080p].mkv");
        assert!(parse_path(&path).is_err(), "{path}");
    }
}

#[test]
fn file_name_without_an_episode_is_unnumbered() {
    assert!(read("[Foobar] Sample Show the Movie [BD 1080p].mkv").unnumbered);
    assert!(!read("[Foobar] Sample Show - 01 [BD 1080p].mkv").unnumbered);
}

/// "SNAFU S01+OVA …-EMBER/Series/S01E07-…" took "Series" as the show.
#[test]
fn generic_folder_is_not_the_title() {
    let show = "Yahari Ore no Seishun Love Comedy wa Machigatteiru";
    let root = format!("{show} S01+OVA 1080p Dual Audio BDRip x265-EMBER");
    for folder in ["Series", "TV", "Anime", "Episodes", "Video", "Videos"] {
        let nested = read(&format!(
            "{root}/{folder}/S01E07-Anyway, Getting No Rest [0CB50FDA].mkv"
        ));
        assert_eq!(nested.title, show);
        assert_eq!(
            read(&format!("{folder}/Clannad/Clannad - 03.mkv")).title,
            "Clannad"
        );
        let alone = read(&format!("{folder}/S01E13-The Challengers [6DE3F599].mkv"));
        assert_eq!(alone.title, folder);
    }
    let arc = "04. Sample Arc (Filler)/[Foobar] 091. The Reviving Power.mkv";
    assert_eq!(
        read(&format!("Sample Show/Anime/{arc}")).title,
        "Sample Show"
    );
    assert_eq!(read(arc).title, "Sample Arc");
}

/// "01. Angel Beats! (2010) [BD …][kuchikirukia].mkv" took the uploader's name for the show.
#[test]
fn numbered_name_is_not_titled_by_a_trailing_group() {
    let file = read("01. Angel Beats! (2010) [BD 1080p Hi10P AAC dual-audio ][kuchikirukia].mkv");
    assert_eq!(file.title, "Angel Beats");
    assert_eq!((file.episode, file.year), (1, Some(2010)));
    assert_eq!(read("[Group][Naruto][01][1080p].mkv").title, "Naruto");
}

/// "Movie 01 of 03" became the title "MSG 0079 01 of" with episode 3.
#[test]
fn n_of_m_is_the_number_without_the_total() {
    let file = read(
        "Compilation Movies/MSG 0079 - Movie 01 of 03 - The Movie (1981 - 720p TRI Audio).mkv",
    );
    assert_eq!(file.title, "MSG 0079 01");
    assert_eq!((file.episode, file.format), (1, Some(Format::Movie)));
    let file = read("Show/Show - Ep. 03 of 12 [1080p].mkv");
    assert_eq!((file.title.as_str(), file.episode), ("Show", 3));
    assert_eq!(read("Show/Show - Part 2 of 3 [1080p].mkv").title, "Show");
    let file = read("[Group] Fist of the North Star - 05 (BD 1080p).mkv");
    assert_eq!(
        (file.title.as_str(), file.episode),
        ("Fist of the North Star", 5)
    );
}

#[test]
fn bonus_files_are_extras() {
    for path in [
        "Show (Dual Audio)/NC/NCED/01 - Wind.mkv",
        "Clannad Collection/CLANNAD D1/BDMV/STREAM/00000.m2ts",
        "Show [BDRip]/BD Menu/[Beatrice-Raws] Show (BD Menu 01) [BDRip 1920x1080 HEVC TrueHD].mkv",
        "Show/CM&PV/[Beatrice-Raws] Show (Long PV) [BDRip 1920x804 HEVC DTSHD].mkv",
        "Show [BD]/SPs/[VCB-Studio] Show [Insert Song Lyric PV][Ma10p_1080p][x265_flac].mkv",
        "Show (BD)/Extras/Eyecatches/Show - Eyecatches [BD-DVDRip 1440x1080 x265 FLAC].mkv",
        "Show/1a. Show (1979-80)/OP and ED/a. Show - OP (Opening-Intro) Video.mkv",
        "Show/1e. SEED Extras/Show Disc 1 - Episode, Chapter and Subtitle Menu (720p).mp4",
    ] {
        is_extra(path);
    }
}

#[test]
fn files_in_bonus_folders_are_extras() {
    for folder in [
        "Bonus",
        "Featurettes",
        "Trailers",
        "Scans",
        "Soundtracks",
        "CDs",
        "Menus",
        "Creditless",
        "NCOP",
        "Promos",
    ] {
        is_extra(&format!(
            "Show [BD 1080p]/{folder}/Show - 01 [Ma10p_1080p].mkv"
        ));
    }
}

#[test]
fn bonus_words_in_brackets_name_extras() {
    for word in [
        "MV",
        "Trailer",
        "Trailers",
        "Preview",
        "Previews",
        "Announcement",
        "Lyric Video",
        "Animatics",
        "Audio Guide",
    ] {
        is_extra(&format!("[Group] Show [{word}][1080p].mkv"));
        is_extra(&format!("[Group] Show ({word}) [1080p].mkv"));
    }
}

#[test]
fn specials_next_to_extras_are_still_episodes() {
    for folder in ["SP", "SPs"] {
        let path =
            format!("Show [BD]/{folder}/[VCB-Studio] Show [SP01][Ma10p_1080p][x265_flac].mkv");
        let file = read(&path);
        assert_eq!((file.title.as_str(), file.episode), ("Show", 1));
        assert_eq!(file.format, Some(Format::Special));
    }
    let film = read("Show/Specials/Gintama Harumatsuri (2010) [0912D4FC].mkv");
    assert_eq!(film.title, "Gintama Harumatsuri");
}

#[test]
fn season_zero_naming_a_format_is_not_skipped() {
    for path in [
        "Clannad S00E02 - Mei Sunohara Another Story (OVA).mkv",
        "Clannad/Clannad S00E02 OVA.mkv",
        "[Group] Clannad - S00E02 (OVA) [BD 1080p].mkv",
    ] {
        let file = read(path);
        assert_eq!(
            (file.title.as_str(), file.episode),
            ("Clannad", 2),
            "{path}"
        );
        assert_eq!(
            (file.season, file.format),
            (Some(0), Some(Format::Ova)),
            "{path}"
        );
    }
}

/// The S00 number is TVDB's order of all specials, which matched another season's special.
#[test]
fn season_zero_in_a_season_folder_is_skipped() {
    let path = "(S01) Free! Iwatobi Swim Club/Free! S00E01-E02 FrFr! 1 Makoto's Problem!.mkv";
    assert_eq!(parse_path(path), Err(ParseError::Skipped(Skip::SeasonZero)));
}

#[test]
fn special_in_a_pack_folder_is_not_named_by_it() {
    for path in [
        "Naruto Shippuden - Complete/Naruto - S00E01.mkv",
        "Attack on Titan Final Season/Attack on Titan - S00E01.mkv",
        "Bleach Complete [BD]/Bleach - S00E01.mkv",
    ] {
        assert!(parse_path(path).is_err(), "{path}");
    }
}

#[test]
fn episode_zero_is_skipped() {
    let read = parse_path("[Group] Show - 00 [1080p].mkv");
    assert_eq!(read, Err(ParseError::Skipped(Skip::EpisodeZero)));
}

#[test]
fn native_title_gets_the_latin_folder_as_its_other_name() {
    let name = "[Foobar] 样本 - 01 (B-Global 1920x1080 HEVC AAC MKV).mkv";
    let file = read(&format!("Sample Show/{name}"));
    assert_eq!(file.folder_title.as_deref(), Some("Sample Show"));
    assert_eq!(read(name).folder_title, None);
}

#[test]
fn season_folder_a_file_goes_beyond_is_marked_unused() {
    let file = read("Anime/Sample Show Season 4/[Foobar] Sample Show - Finale 1.mkv");
    assert_eq!(file.title, "Sample Show Finale 1");
    assert_eq!((file.season, file.unused_season), (None, true));
    for path in [
        "Anime/Sample Show Season 4/[Foobar] Sample Show - 60.mkv",
        "Anime/Other Show S2/[Foobar] Sample Show - 05.mkv",
        // The first season's entry is a fair answer for a file that names more than the show
        "Anime/Sample Show Season 1/[Foobar] Sample Show - Finale 1.mkv",
    ] {
        assert!(!read(path).unused_season, "{path}");
    }
}

#[test]
fn windows_separators() {
    let file = read(r"D:\Anime\86 Eighty-Six\E12 - Welcome [F1119374].mkv");
    assert_eq!(file.title, "86 Eighty Six");
}

#[test]
fn each_file_of_a_series_gets_its_own_episode() {
    for episode in 1..14 {
        let file = read(&format!(
            "[Foobar] Sample Show S2 - {episode:02}v2 (BD 1080p) [ABCD1234].mkv"
        ));
        assert_eq!(file.title, "Sample Show");
        assert_eq!((file.season, file.episode), (Some(2), episode));
    }
}

#[test]
fn alternative_titles_pick_the_latin_one() {
    let release = parse_release("[Foobar] Sample Show /  样本 - 02 [1080P][CHT][MP4]");
    assert_eq!(release.title.as_deref(), Some("Sample Show"));
    assert_eq!(release.episode, Some(2));
    let release = parse_release("[Foobar] 样本 第二季 / Sample Show (2026) [01][1080P]");
    assert_eq!(release.title.as_deref(), Some("Sample Show"));
    let numbers = (release.season, release.year, release.episode);
    assert_eq!(numbers, (Some(2), Some(2026), Some(1)));
}

#[test]
fn release_parts() {
    let release = parse_release("[Foobar] Sample Show S2 - 02v2 (BD 1080p) [ABCD1234].mkv");
    assert_eq!(release.group.as_deref(), Some("Foobar"));
    assert_eq!(release.crc.as_deref(), Some("ABCD1234"));
    assert_eq!(release.version, Some(2));
    assert_eq!(release.resolution.as_deref(), Some("1080p"));
    assert_eq!(release.source.as_deref(), Some("BD"));
    assert!(release.tags.is_empty());

    let group = |name| parse_release(name).group;
    let scene = "Sample.Show.S01E01.1080p.WEB-DL.H.264-GRP.mkv";
    assert_eq!(group(scene).as_deref(), Some("GRP"));
    assert_eq!(group("Sample Show S01E01 1080p WEB-DL Dual-Audio"), None);

    let release = parse_release("[Foobar] Sample Show (Other Name) [Dual Audio] - 01 [1080p]");
    assert_eq!(release.alt_titles, ["Other Name"]);
    assert_eq!(release.tags, ["Dual Audio"]);
}

#[test]
fn release_notes_and_groups_are_kept_out_of_the_other_names() {
    let none: [&str; 0] = [];
    for (name, others, tags) in [
        (
            "Sample Show S02E04 1080p WEB-DL H.264-GRP (Other Name 2nd Season, Dual-Audio, Multi-Subs)",
            &["Other Name 2nd Season"][..],
            &["Dual-Audio, Multi-Subs"][..],
        ),
        (
            "Sample Show S03E04 1080p WEB-DL H.264-GRP (Other/Name (2024) 3rd Season, Multi-Subs)",
            &["Other/Name (2024) 3rd Season"],
            &["Multi-Subs"],
        ),
        (
            "[Foobar] Sample Show (First, Second) - 05 [1080p]",
            &["First, Second"],
            &none,
        ),
        (
            "[Foobar] Sample Show - 05 (REPACK) [1080p]",
            &none,
            &["REPACK"],
        ),
        ("[Foobar] Sample Show - 05 (JA) [1080p]", &none, &["JA"]),
        (
            "[Foobar] Sample Show - S02 [1080p][ES-EN](HDR)",
            &none,
            &["ES-EN", "HDR"],
        ),
        (
            "[Foobar] Sample Show (1-20) (Taiwanese Mandarin + Cantonese Chinese Dub) (Matching Soft Subs) [国语][中文配音][千年血战篇]",
            &["千年血战篇"],
            &[
                "Taiwanese Mandarin + Cantonese Chinese Dub",
                "Matching Soft Subs",
                "国语",
                "中文配音",
            ],
        ),
        (
            "Sample Show - 12 [WEB-DL 1080P][简繁内封]",
            &none,
            &["简繁内封"],
        ),
        ("Sample Show S02 1080p BDRip [GRP]", &none, &none),
    ] {
        let release = parse_release(name);
        assert_eq!(release.alt_titles, others, "{name}");
        assert_eq!(release.tags, tags, "{name}");
    }
}

#[test]
fn decimal_episode_keeps_the_title_clean() {
    let release = parse_release("Sample Show - 06.5.mkv");
    assert_eq!(release.title.as_deref(), Some("Sample Show"));
    assert_eq!(
        (release.episode, release.skip),
        (None, Some(Skip::BetweenEpisodes))
    );
}

#[test]
fn leading_number_keeps_the_text_after_it_as_a_last_resort() {
    let release = parse_release("03 - Sample Show.mkv");
    assert_eq!((release.title, release.episode), (None, Some(3)));
    assert_eq!(release.episode_title.as_deref(), Some("Sample Show"));
    assert_eq!(parse_release("E12 - Welcome.mkv").episode_title, None);
    for (name, episode) in [
        ("[Group] 179. This vs. Squad 13.mkv", 179),
        ("[Group] 374. The Shooting Star (Zero Mix).mkv", 374),
    ] {
        let release = parse_release(name);
        assert_eq!((release.title, release.episode), (None, Some(episode)));
    }
}

#[test]
fn absolute_number_beside_the_episode() {
    for (path, absolute) in [
        (
            "[Foobar] Sample Show S2 [02(14)][Ma10p_1080p][x265_flac].mkv",
            Some(14),
        ),
        ("[Foobar] Sample Show - S02E12 (063).mkv", Some(63)),
        ("[Foobar] Sample Show - S02E12 (1080p).mkv", None),
        ("[Foobar] Sample Show - S02E12 [1080].mkv", None),
        ("[Foobar] Sample Show - 12 (063).mkv", None),
    ] {
        assert_eq!(read(path).absolute, absolute, "{path}");
    }
}

#[test]
fn other_name_of_the_show() {
    for (path, title, other) in [
        (
            "[Foobar] Sample Show (Other Name) - 03 [1080p].mkv",
            "Sample Show",
            "Other Name",
        ),
        (
            "[Foobar] Sample Show - Fujiko Mine`s Lie (Mine Fujiko) [BD].mkv",
            "Sample Show Fujiko Mine's Lie",
            "Mine Fujiko",
        ),
        (
            "[Foobar] Sample Studio - Movie 00 - Wind Valley [BD 1080p].mkv",
            "Sample Studio 00 Wind Valley",
            "Wind Valley",
        ),
        (
            "[Foobar] Sample Studio - Movie 04 - Kiki's Service [BD 1080p].mkv",
            "Sample Studio 04 Kiki's Service",
            "Kiki's Service",
        ),
        (
            "[Foobar]Sample Show Movie - 01 - Tabidachi no Yoake_-_(BD1080p_x265).mkv",
            "Sample Show",
            "Tabidachi no Yoake",
        ),
        (
            "[Foobar] Sample Show OVA - Brother, Sister, Lover.mkv",
            "Sample Show",
            "Brother Sister Lover",
        ),
        (
            "[Foobar] Sample Show (The Other Name) - OVA (WEB 1080p) [B489060A].mkv",
            "Sample Show",
            "The Other Name",
        ),
        (
            "Sample Collection/3.Sample Show Movies/11 - The Lost Tower.mkv",
            "Sample Show",
            "The Lost Tower",
        ),
    ] {
        let file = read(path);
        assert_eq!(file.title, title, "{path}");
        assert_eq!(file.alt_title.as_deref(), Some(other), "{path}");
    }
    for (path, other) in [
        (
            "[Foobar] Sample Show Movie 01 - First Part - Initiation.mkv",
            "First Part Initiation",
        ),
        (
            "Sample Show - Movie 1-The Legend of Raoh (2006) BD 1080p.mkv",
            "The Legend of Raoh",
        ),
    ] {
        assert_eq!(read(path).alt_title.as_deref(), Some(other), "{path}");
    }
}

#[test]
fn release_notes_are_no_other_name() {
    for (path, title) in [
        ("[Foobar] Sample Show - 03 [1080p].mkv", "Sample Show"),
        (
            "[Erai-raws] Sousou no Frieren - 05 [1080p][Multiple Subtitle][ABCD1234].mkv",
            "Sousou no Frieren",
        ),
        (
            "[Group] Black Clover - 170 (END) [1080p].mkv",
            "Black Clover",
        ),
        ("[Group] Show - 05 [Japanese Audio][1080p].mkv", "Show"),
        ("[Group] Show - 05 [Netflix][1080p].mkv", "Show"),
    ] {
        let file = read(path);
        assert_eq!(
            (file.title.as_str(), file.alt_title),
            (title, None),
            "{path}"
        );
    }
}

#[test]
fn query_adds_season_and_part_to_the_title() {
    let file = read("[Foobar] Sample Show S2 Part 2 - 05 [1080p].mkv");
    assert_eq!(file.title, "Sample Show");
    assert_eq!((file.season, file.part), (Some(2), Some(2)));
    for (season, part, query) in [
        (Some(2), Some(2), "Sample Show Season 2 Part 2"),
        (None, None, "Sample Show"),
        (Some(1), None, "Sample Show"),
        (Some(1), Some(2), "Sample Show Season 1 Part 2"),
        (None, Some(1), "Sample Show Part 1"),
        (Some(2), Some(1), "Sample Show Season 2"),
        (Some(1), Some(1), "Sample Show"),
    ] {
        let file = FileInfo {
            season,
            part,
            ..FileInfo::new("Sample Show", 1)
        };
        assert_eq!(file.query(), query);
    }
}

#[test]
fn arc_named_by_the_season_folder() {
    for (path, arc) in [
        (
            "Show/Season 02 (Part 03) - Stardust Crusaders/Show (2012) S02E37.mkv",
            Some("Stardust Crusaders"),
        ),
        (
            "Show/Season 2 - Soul Society Arc/Show - S02E03.mkv",
            Some("Soul Society Arc"),
        ),
        ("Show/Season 2/Show - S02E03.mkv", None),
        (
            "Show/Season 3 Roberta's Blood Trail/Show - 026.mkv",
            Some("Roberta's Blood Trail"),
        ),
        ("Show/Season 3/Show - 026.mkv", None),
    ] {
        assert_eq!(read(path).arc.as_deref(), arc, "{path}");
    }
}

#[test]
fn marks_the_title_ends_with() {
    for (path, marks) in [
        ("[Foobar] Sample Show!! [01][1080p].mkv", "!!"),
        ("[Foobar] Sample Show! - 03 [1080p].mkv", "!"),
        ("[Foobar] Sample Show - 03 [1080p].mkv", ""),
        ("[Foobar] Sample Show - 03! [1080p].mkv", ""),
    ] {
        assert_eq!(read(path).marks, marks, "{path}");
    }
}

#[test]
fn folder_title_that_goes_on_from_the_file_title() {
    for (path, title) in [
        (
            "[Foobar] 09 - Sample Show Fifth Stage/[Foobar] Sample Show - S05E07.mkv",
            Some("Sample Show Fifth Stage"),
        ),
        (
            "Sample Show Collection/Sample Show - 03.mkv",
            Some("Sample Show Collection"),
        ),
        ("Sample Show/Sample Show - 03.mkv", None),
        ("Sample Showcase/Sample Show - 03.mkv", None),
        ("Other/Sample Show - 03.mkv", None),
    ] {
        assert_eq!(read(path).folder_title.as_deref(), title, "{path}");
    }
}

#[test]
fn number_followed_by_words_stays_in_the_title_when_a_season_episode_follows() {
    let release = parse_release("[Foobar] Sample Show - 100 Years Quest - S01E01v2.mkv");
    assert_eq!(
        release.title.as_deref(),
        Some("Sample Show 100 Years Quest")
    );
    assert_eq!((release.season, release.episode), (Some(1), Some(1)));
    let release = parse_release("[Foobar] Sample Show - 100 Years Quest - 05.mkv");
    assert_eq!(release.episode, Some(5));
}

#[test]
fn roman_numeral_is_the_season() {
    for (path, title, season, episode) in [
        (
            "[Erai-raws] Tensei Shitara Ken Deshita II - 03.mkv",
            "Tensei Shitara Ken Deshita",
            Some(2),
            3,
        ),
        (
            "[HorribleSubs] Sword Art Online II - 01.mkv",
            "Sword Art Online",
            Some(2),
            1,
        ),
        (
            "[Erai-raws] Mushoku Tensei III - 13.mkv",
            "Mushoku Tensei",
            Some(3),
            13,
        ),
        (
            "[Erai-raws] Sample Show IV - 02.mkv",
            "Sample Show",
            Some(4),
            2,
        ),
        ("[SubsPlease] Lupin III - 01.mkv", "Lupin III", None, 1),
    ] {
        let file = read(path);
        assert_eq!(file.title, title);
        assert_eq!((file.season, file.episode), (season, episode), "{path}");
    }
}

#[test]
fn roman_numeral_of_a_part_is_not_a_season() {
    for (name, part) in [
        ("Show Part II - 05.mkv", 2),
        ("Jojo Part IV - 05.mkv", 4),
        ("Show Pt. III - 05.mkv", 3),
    ] {
        let release = parse_release(&format!("[Group] {name}"));
        assert_eq!((release.season, release.part), (None, Some(part)), "{name}");
    }
}

#[test]
fn mistyped_group_bracket() {
    let release = parse_release("[Mites[ Clannad - After Story - 05 [1080p].mp4");
    assert_eq!(release.group.as_deref(), Some("Mites"));
    assert_eq!(release.title.as_deref(), Some("Clannad After Story"));
    assert_eq!(release.episode, Some(5));
    for name in ["[Gr[oup] Show - 05.mkv", "[Group[Other] Show - 05.mkv"] {
        assert_eq!(parse_release(name).title.as_deref(), Some("Show"), "{name}");
    }
}

#[test]
fn bare_episode_number_before_a_quoted_episode_title() {
    let release = parse_release("[FMA1394] Fullmetal Alchemist 18 'Marcoh's Notes' [US BD].mkv");
    assert_eq!(release.title.as_deref(), Some("Fullmetal Alchemist"));
    assert_eq!(release.episode, Some(18));
    assert_eq!(release.episode_title.as_deref(), Some("Marcoh's Notes"));
}

#[test]
fn acute_accent_is_an_apostrophe() {
    let release = parse_release("[Group] Anime\u{b4}s Title - 05.mkv");
    assert_eq!(release.title.as_deref(), Some("Anime's Title"));
}
