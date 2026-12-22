use std::cell::RefCell;
use std::convert::Infallible;

use super::*;
use crate::parse_path;

type Found = (Vec<Media>, Vec<Media>);
type Searched = (String, Option<u32>, Vec<Format>);
type Search<'s> = Box<dyn Fn(&str, Option<u32>, &[Format]) -> Found + 's>;

/// AniList as a test imagines it.
struct Fake<'s> {
    /// The entries on the user's list, and all others.
    search: Search<'s>,
    by_id: Vec<Media>,
    searched: RefCell<Vec<Searched>>,
}

impl<'s> Fake<'s> {
    fn new(search: impl Fn(&str, Option<u32>, &[Format]) -> Found + 's) -> Self {
        Self {
            search: Box::new(search),
            by_id: Vec::new(),
            searched: RefCell::default(),
        }
    }

    /// Every search finds these.
    fn all(all: Vec<Media>) -> Self {
        Self::lists(Vec::new(), all)
    }

    fn lists(listed: Vec<Media>, all: Vec<Media>) -> Self {
        Self::new(move |_, _, _| (listed.clone(), all.clone()))
    }

    fn titled(search: impl Fn(&str) -> Vec<Media> + 's) -> Self {
        Self::new(move |title, _, _| (Vec::new(), search(title)))
    }

    /// Finds entries only under the exact texts given, as AniList's search needs every word
    /// spelled its way.
    fn shelf(shelf: Vec<(&'s str, Vec<Media>)>) -> Self {
        Self::new(move |title, _, formats| {
            let found = shelf.iter().filter(|(text, _)| *text == title);
            let all = found.flat_map(|(_, entries)| entries.clone());
            (Vec::new(), all.filter(|entry| entry.is(formats)).collect())
        })
    }

    fn with_related(mut self, by_id: Vec<Media>) -> Self {
        self.by_id = by_id;
        self
    }

    fn titles(&self) -> Vec<String> {
        let searched = self.searched.borrow();
        searched.iter().map(|(title, ..)| title.clone()).collect()
    }
}

impl Catalogue for Fake<'_> {
    type Error = Infallible;

    fn search(
        &self,
        title: &str,
        year: Option<u32>,
        formats: &[Format],
    ) -> Result<SearchResults, Infallible> {
        let query = (title.to_owned(), year, formats.to_vec());
        self.searched.borrow_mut().push(query);
        let (listed, all) = (self.search)(title, year, formats);
        Ok(SearchResults { listed, all })
    }

    fn related(&self, ids: &[u32]) -> Result<Vec<Media>, Infallible> {
        let known = self.by_id.iter().filter(|entry| ids.contains(&entry.id));
        Ok(known.cloned().collect())
    }
}

/// A finished TV series called "Show 1" by its ID.
fn media(id: u32, episodes: u32) -> Media {
    Media {
        id,
        romaji: Some(format!("Show {id}")),
        episodes: Some(episodes),
        duration: Some(24),
        format: Some(Format::Tv),
        ..Media::default()
    }
}

impl Media {
    fn called(mut self, title: &str) -> Self {
        self.romaji = Some(title.to_owned());
        self
    }

    fn english(mut self, title: &str) -> Self {
        self.english = Some(title.to_owned());
        self
    }

    fn also(mut self, synonyms: &[&str]) -> Self {
        self.synonyms = synonyms.iter().map(ToString::to_string).collect();
        self
    }

    fn kind(mut self, format: Format) -> Self {
        self.format = Some(format);
        self
    }

    fn after(mut self, prequel: u32) -> Self {
        self.prequels.push(prequel);
        self
    }

    fn before(mut self, sequel: u32) -> Self {
        self.sequels.push(sequel);
        self
    }

    fn lasting(mut self, minutes: u32) -> Self {
        self.duration = Some(minutes);
        self
    }

    fn began(mut self, year: u32) -> Self {
        self.year = Some(year);
        self
    }

    /// Still airing, so its length is unknown.
    fn airing(mut self) -> Self {
        self.episodes = None;
        self.releasing = true;
        self
    }

    fn watched(mut self) -> Self {
        self.watching = true;
        self
    }
}

/// 12, 24 and an unknown number of episodes.
fn seasons() -> Vec<Media> {
    vec![
        media(1, 12).before(2),
        media(2, 24).after(1).before(3),
        media(3, 0).after(2).airing(),
    ]
}

/// Three seasons of 12 episodes.
fn three() -> [Media; 3] {
    [
        media(1, 12).before(2),
        media(2, 12).after(1).before(3),
        media(3, 12).after(2),
    ]
}

/// As AniList may rank them, with the last season first.
fn last_first([one, two, three]: [Media; 3]) -> Fake<'static> {
    Fake::all(vec![three, one, two])
}

fn show(episode: u32) -> FileInfo {
    FileInfo::new("Show", episode)
}

fn season(season: u32, episode: u32) -> FileInfo {
    FileInfo {
        season: Some(season),
        ..show(episode)
    }
}

/// An episode in a season's folder, whose own name has no season.
fn in_folder(number: u32, episode: u32) -> FileInfo {
    FileInfo {
        folder_season: true,
        ..season(number, episode)
    }
}

fn of_kind(format: Format, episode: u32) -> FileInfo {
    FileInfo {
        format: Some(format),
        ..show(episode)
    }
}

fn dated(year: u32, episode: u32) -> FileInfo {
    FileInfo {
        year: Some(year),
        ..show(episode)
    }
}

fn unnumbered(title: &str) -> FileInfo {
    FileInfo {
        unnumbered: true,
        ..FileInfo::new(title, 1)
    }
}

fn marked(marks: &str) -> FileInfo {
    FileInfo {
        marks: marks.to_owned(),
        ..show(1)
    }
}

/// The ID of the file's entry, and the episode in it.
#[track_caller]
fn find(fake: &Fake<'_>, file: &FileInfo) -> (u32, u32) {
    match resolve(fake, file) {
        Ok(found) => (found.media.id, found.episode),
        Err(error) => panic!("{error}: {file:?}"),
    }
}

#[track_caller]
fn id(fake: &Fake<'_>, file: &FileInfo) -> u32 {
    find(fake, file).0
}

#[track_caller]
fn fail(fake: &Fake<'_>, file: &FileInfo) -> Unresolved<Infallible> {
    match resolve(fake, file) {
        Ok(found) => panic!("found {found:?}"),
        Err(error) => error,
    }
}

fn entries(media: &[Media]) -> Vec<Entry> {
    media.iter().cloned().map(Rc::new).collect()
}

fn chain_of(fake: &Fake<'_>, media: &[Media], start: Start<'_>) -> Vec<u32> {
    let Ok(series) = main_series(&Client::new(fake), &entries(media), start);
    series.iter().map(|entry| entry.id).collect()
}

fn chain(media: &[Media]) -> Vec<u32> {
    chain_of(&Fake::all(Vec::new()), media, Start::Best)
}

fn chain_named(media: &[Media], title: &str) -> Vec<u32> {
    chain_of(&Fake::all(Vec::new()), media, Start::Named(title))
}

mod chains {
    use super::*;

    #[test]
    fn follows_sequels_in_order() {
        let [one, two, three] = <[Media; 3]>::try_from(seasons()).unwrap();
        assert_eq!(chain(&[one, three, two]), [1, 2, 3]);
    }

    #[test]
    fn skips_movies_but_keeps_following() {
        let movie = media(10, 1).kind(Format::Movie).before(2);
        let two = seasons().remove(1);
        assert_eq!(chain(&[media(1, 12).before(10), movie, two]), [1, 2]);
    }

    #[test]
    fn stops_at_cycles_and_missing_sequels() {
        assert_eq!(
            chain(&[media(1, 12).before(2), media(2, 12).before(1)]),
            [1, 2]
        );
        assert_eq!(chain(&[media(1, 12).before(99)]), [1]);
    }

    #[test]
    fn ignores_shorts_next_to_a_full_series() {
        let short = media(1, 12).lasting(3);
        assert_eq!(chain(std::slice::from_ref(&short)), [1]);
        let full = media(7, 12);
        assert_eq!(chain(&[short, full]), [7]);
        let short = media(6, 12).kind(Format::TvShort).after(5);
        assert_eq!(chain(&[short, media(5, 12).before(6)]), [5]);
    }

    #[test]
    fn follows_shorts_across_a_movie() {
        let short = |id, episodes| media(id, episodes).kind(Format::TvShort).lasting(12);
        let movie = media(3, 1).kind(Format::Movie).lasting(112);
        let all = [
            short(4, 11).after(3),
            movie.after(2).before(4),
            short(2, 12).after(1).before(3),
            short(1, 12).before(2),
        ];
        assert_eq!(chain_named(&all, "Show"), [1, 2, 4]);
        assert_eq!(find(&Fake::all(all.to_vec()), &show(25)), (4, 1));
    }

    #[test]
    fn does_not_go_back_to_an_entry_with_another_name() {
        let old = media(1, 12).before(2).called("Bleach");
        let new = media(2, 13)
            .after(1)
            .called("Bleach: Thousand-Year Blood War");
        let all = [new, old];
        assert_eq!(chain_named(&all, "Bleach Thousand Year Blood War"), [2]);
        assert_eq!(chain_named(&all, "Bleach"), [1, 2]);
    }

    #[test]
    fn stops_at_several_prequels() {
        let last = media(3, 12).after(1).after(2);
        let all = [last, media(1, 12).before(3), media(2, 12).before(3)];
        assert_eq!(chain_named(&all, "Show"), [3]);
    }

    #[test]
    fn picks_the_sequel_named_like_the_title() {
        let all = [
            media(1, 12).before(2).before(3).called("Show"),
            media(3, 12).after(1).called("Other"),
            media(2, 12).after(1).called("Show 2"),
        ];
        assert_eq!(chain_named(&all, "Show"), [1, 2]);
        assert_eq!(chain(&all), [1]);
    }

    #[test]
    fn fetches_the_relations_the_results_lack() {
        let fake = Fake::all(Vec::new()).with_related(vec![media(2, 12).after(1)]);
        assert_eq!(
            chain_of(&fake, &[media(1, 12).before(2)], Start::Best),
            [1, 2]
        );
    }

    #[test]
    fn locates_an_episode_numbered_across_seasons() {
        let series = entries(&seasons());
        for (absolute, id, episode) in [
            (1, 1, 1),
            (12, 1, 12),
            (13, 2, 1),
            (36, 2, 24),
            (37, 3, 1),
            (200, 3, 164),
        ] {
            let (entry, found) = locate_episode(&series, absolute).unwrap();
            assert_eq!((entry.id, found), (id, episode), "{absolute}");
        }
        assert!(locate_episode(&series[..2], 37).is_none());
        assert!(locate_episode(&[], 1).is_none());
    }
}

/// Which of the search results is the entry.
mod choice {
    use super::*;

    #[test]
    fn prefers_the_users_list() {
        let fake = Fake::lists(vec![media(1, 12)], vec![media(9, 12)]);
        assert_eq!(find(&fake, &show(4)), (1, 4));
    }

    #[test]
    fn falls_back_to_all_results_when_the_list_lacks_seasons() {
        let fake = Fake::lists(vec![seasons().remove(0)], seasons());
        assert_eq!(id(&fake, &show(15)), 2);
    }

    #[test]
    fn list_that_does_not_name_the_title_loses_to_the_other_results() {
        let listed = vec![media(9, 12).called("Other Show")];
        let fake = Fake::lists(listed, vec![media(1, 13).called("K-ON!")]);
        assert_eq!(id(&fake, &FileInfo::new("K ON", 2)), 1);
    }

    #[test]
    fn list_is_kept_when_both_name_the_title_alike() {
        for (listed, other) in [("Show Two", "Show Three"), ("Show", "Show")] {
            let listed = vec![media(9, 12).called(listed)];
            let fake = Fake::lists(listed, vec![media(1, 12).called(other)]);
            assert_eq!(id(&fake, &show(2)), 9);
        }
    }

    #[test]
    fn exact_title_goes_before_longer_ones() {
        let letter = media(1, 1).kind(Format::Special).called("Show Fan Letter");
        let fake = Fake::all(vec![letter, media(2, 100).called("Show")]);
        assert_eq!(id(&fake, &show(1)), 2);
    }

    #[test]
    fn exact_synonym_goes_before_an_entry_that_only_ranks_higher() {
        let named = media(2, 11)
            .called("Show New World")
            .also(&["Show Season 3"]);
        let fake = Fake::all(vec![media(1, 13).called("Show Future Part 3"), named]);
        assert_eq!(id(&fake, &season(3, 1)), 2);
    }

    #[test]
    fn tv_series_goes_before_a_one_off_with_that_synonym() {
        let crossover = media(1, 1).kind(Format::Ona).called("Show x Town");
        let series = media(2, 13).called("Show Season 1");
        let fake = Fake::all(vec![crossover.also(&["Show"]), series]);
        assert_eq!(id(&fake, &season(1, 1)), 2);
        assert_eq!(id(&fake, &of_kind(Format::Ona, 1)), 1);
    }

    #[test]
    fn entry_titled_exactly_stays_before_a_tv_series() {
        let ova = media(1, 110).kind(Format::Ova).called("Show");
        let fake = Fake::all(vec![ova, media(2, 12).called("Show New Thesis")]);
        assert_eq!(id(&fake, &show(1)), 1);
    }

    #[test]
    fn exclamation_marks_pick_between_entries_that_tie() {
        let fake = Fake::all(vec![
            media(1, 13).called("Show!"),
            media(2, 26).called("Show!!"),
            media(3, 12).called("Show?"),
        ]);
        for (marks, expected) in [("!!", 2), ("!", 1), ("", 1), ("?!", 1)] {
            assert_eq!(id(&fake, &marked(marks)), expected, "{marks:?}");
        }
    }

    #[test]
    fn bracketed_name_picks_the_entry_titled_with_it() {
        let series = media(1, 26).called("Monogatari Second Season");
        let black = media(2, 4)
            .called("Nekomonogatari (Kuro)")
            .english("Nekomonogatari Black");
        let fake = Fake::all(vec![series.also(&["Nekomonogatari White"]), black]);
        let file = FileInfo {
            alt_title: Some("Black".to_owned()),
            ..FileInfo::new("Nekomonogatari", 4)
        };
        assert_eq!(id(&fake, &file), 2);
    }

    #[test]
    fn year_names_the_entry_that_began_then() {
        let series = media(1, 8).called("Show (TV)").english("Show").began(2012);
        let ova = media(2, 1)
            .kind(Format::Ova)
            .called("Show (OVA)")
            .began(2010);
        let fake = Fake::all(vec![series, ova]);
        let old = FileInfo {
            year: Some(2010),
            ..unnumbered("Show")
        };
        assert_eq!(id(&fake, &old), 2);
        assert_eq!(id(&fake, &unnumbered("Show")), 1);
        assert_eq!(id(&fake, &dated(2010, 5)), 1);
    }

    #[test]
    fn episode_past_the_first_hit_is_found_in_a_remake_of_the_same_name() {
        let remake = media(2, 28).called("Show (2009)");
        let fake = Fake::all(vec![media(1, 14).called("Show"), remake]);
        assert_eq!(id(&fake, &show(16)), 2);
        assert_eq!(id(&fake, &show(2)), 1);
    }

    #[test]
    fn episode_beyond_a_one_off_is_of_the_series_named_like_it() {
        let special = media(1, 1).kind(Format::Special).called("Sora-iro Utility");
        let series = media(2, 12).called("Sora-iro Utility (TV)");
        let fake = Fake::all(vec![special.english("Sorairo Utility"), series]);
        assert_eq!(id(&fake, &FileInfo::new("Sorairo Utility", 4)), 2);

        let ona = media(1, 1).kind(Format::Ona).called("School Days");
        let fake = Fake::all(vec![ona, media(2, 12).called("School Days (TV)")]);
        assert_eq!(id(&fake, &FileInfo::new("School Days", 8)), 2);
        assert_eq!(id(&fake, &FileInfo::new("School Days", 1)), 1);
    }

    #[test]
    fn shorts_of_a_show_are_not_the_show() {
        let main = media(1, 12).called("Sample Show of Words");
        let shorts = media(2, 12).kind(Format::TvShort).lasting(2);
        let shorts = shorts.called("Sample Show of Words Omake Shorts Theater");
        let file = FileInfo::new("Sample Show of Words Omake Shorts", 2);
        let finds = |all: Vec<Media>| {
            let listed = vec![main.clone()];
            Fake::new(move |title, _, _| {
                if title.contains("Omake") {
                    Found::default()
                } else {
                    (listed.clone(), all.clone())
                }
            })
        };
        assert_eq!(id(&finds(vec![main.clone(), shorts]), &file), 2);
        fail(&finds(vec![main.clone()]), &file);
    }
}

/// Episodes without a season in the file's name.
mod numbering {
    use super::*;

    #[test]
    fn counts_across_seasons() {
        assert_eq!(find(&Fake::lists(seasons(), Vec::new()), &show(15)), (2, 3));
    }

    #[test]
    fn counts_from_the_first_season_not_from_the_best_result() {
        let fake = last_first(three());
        assert_eq!(find(&fake, &show(5)), (1, 5));
        assert_eq!(find(&fake, &show(15)), (2, 3));
        assert_eq!(find(&fake, &show(30)), (3, 6));
    }

    #[test]
    fn episode_past_the_last_season_is_not_found() {
        let fake = Fake::lists(seasons()[..2].to_vec(), Vec::new());
        assert_eq!(fail(&fake, &show(99)), Unresolved::NoSuchEpisode);
    }

    #[test]
    fn does_not_count_a_movie_between_seasons() {
        let fake = Fake::all(vec![
            media(1, 12).before(10),
            media(10, 1).kind(Format::Movie).after(1).before(2),
            media(2, 12).after(10),
        ]);
        assert_eq!(find(&fake, &show(12)), (1, 12));
        assert_eq!(find(&fake, &show(13)), (2, 1));
        assert_eq!(find(&fake, &show(24)), (2, 12));
        fail(&fake, &show(25));
    }

    #[test]
    fn bare_title_of_shorts_is_the_first_season() {
        let short = |id| media(id, 12).kind(Format::TvShort).lasting(2);
        let fake = Fake::all(vec![short(2).after(1), short(1).before(2)]);
        assert_eq!(id(&fake, &show(5)), 1);
    }

    #[test]
    fn bare_title_stops_at_the_season_being_watched() {
        let [one, two, last] = three();
        let fake = last_first([one.clone(), two.clone(), last.clone().watched()]);
        assert_eq!(id(&fake, &show(5)), 3);
        let fake = last_first([one, two.watched(), last]);
        assert_eq!(id(&fake, &show(5)), 2);
    }

    #[test]
    fn bare_title_goes_back_through_seasons_missing_from_the_list() {
        let [one, two, last] = three();
        let one = one.watched();
        let listed = vec![last.clone(), one.clone()];
        assert_eq!(id(&Fake::lists(listed, vec![last, two, one]), &show(5)), 1);
    }

    #[test]
    fn going_back_keeps_the_exclamation_marks() {
        let sequel = media(2, 26).after(1);
        let first = media(1, 13).before(2).called("Show!");
        let fake = Fake::all(vec![sequel.clone().called("Show!!"), first.clone()]);
        assert_eq!(id(&fake, &marked("!!")), 2);
        assert_eq!(id(&fake, &show(1)), 1);
        let both = Fake::all(vec![sequel.called("Show Two!"), first]);
        assert_eq!(id(&both, &marked("!")), 1);
    }

    #[test]
    fn title_with_its_year_does_not_go_back() {
        let fake = Fake::all(vec![
            media(2, 12).after(1).called("Show (2018)"),
            media(1, 12).before(2).called("Show"),
        ]);
        assert_eq!(id(&fake, &dated(2018, 7)), 2);
        assert_eq!(id(&fake, &show(7)), 1);
    }

    /// The year filter leaves one season of the chain.
    #[test]
    fn year_that_fits_one_season_only_is_dropped_when_the_episode_does_not_fit() {
        let fake = Fake::new(|_, year, _| {
            let found = year.map_or_else(seasons, |_| vec![seasons().remove(1)]);
            (Vec::new(), found)
        });
        assert_eq!(find(&fake, &dated(2023, 40)), (3, 4));
        assert_eq!(id(&fake, &dated(2023, 5)), 2);
    }

    #[test]
    fn year_that_drops_the_first_season_is_searched_without_it() {
        let fake = Fake::new(|_, year, _| {
            let found = seasons().split_off(usize::from(year.is_some()));
            (Vec::new(), found)
        });
        assert_eq!(find(&fake, &dated(2023, 40)), (3, 4));
        let years: Vec<_> = fake.searched.borrow().iter().map(|query| query.1).collect();
        assert_eq!(years, [Some(2023), None]);
    }

    fn yearly<const N: usize>(starts: [u32; N]) -> Fake<'static> {
        let mut all = Vec::new();
        for (id, year) in (1..).zip(starts) {
            let mut entry = media(id, 12).began(year);
            entry.prequels.extend((id > 1).then(|| id - 1));
            entry.sequels.extend((id as usize != N).then_some(id + 1));
            all.insert(0, entry);
        }
        Fake::all(all)
    }

    /// "One Punch Man (2025) - 05" is season 3, which began in 2025.
    #[test]
    fn year_that_a_later_season_began_in_names_that_season() {
        let fake = yearly([2015, 2019, 2025]);
        assert_eq!(id(&fake, &dated(2025, 5)), 3);
        assert_eq!(id(&fake, &show(5)), 1);
    }

    #[test]
    fn year_does_not_name_what_it_cannot_tell_apart() {
        // Two seasons in one year, the first season's year, and an episode the season can't hold
        assert_eq!(id(&yearly([2025, 2025]), &dated(2025, 5)), 1);
        assert_eq!(id(&yearly([2015, 2019, 2025]), &dated(2015, 5)), 1);
        assert_eq!(id(&yearly([2015, 2019, 2025]), &dated(2025, 30)), 3);
    }

    #[test]
    fn goes_on_from_the_earlier_entries_of_the_title() {
        let fake = Fake::all(vec![
            media(1, 8).before(2).called("Show Prelude"),
            media(2, 8).after(1).called("Show Frost"),
        ]);
        let file = |episode| FileInfo::new("Show Frost", episode);
        assert_eq!(find(&fake, &file(10)), (2, 2));
        assert_eq!(find(&fake, &file(5)), (2, 5));
        fail(&fake, &file(30));
    }

    #[test]
    fn number_past_the_series_is_the_one_episode_ova_named_after_it() {
        let extra = media(2, 1).kind(Format::Ova).called("Show OVA");
        let fake = Fake::all(vec![
            media(1, 12).before(2).called("Show"),
            extra.also(&["Show Episode 13", "Show Episode 13.5"]),
        ]);
        assert_eq!(find(&fake, &show(13)), (2, 1));
        assert_eq!(id(&fake, &show(5)), 1);
        fail(&fake, &show(14));
    }

    fn numbered(answer: Media) -> Fake<'static> {
        Fake::titled(move |title| {
            vec![if title == "Show 100" {
                answer.clone()
            } else {
                media(1, 12)
            }]
        })
    }

    #[test]
    fn title_ending_in_a_number_is_searched_with_it() {
        assert_eq!(find(&numbered(media(100, 12)), &show(100)), (100, 1));
        // A small number too, when it is past the seasons
        let fake = Fake::titled(|title| vec![media(if title == "Show 13" { 13 } else { 1 }, 12)]);
        assert_eq!(find(&fake, &show(13)), (13, 1));
    }

    #[test]
    fn title_with_another_number_is_not_taken_for_the_episode() {
        let fake = numbered(media(7, 12));
        assert_eq!(fail(&fake, &show(100)), Unresolved::NoSuchEpisode);
        assert_eq!(fake.titles(), ["Show", "Show 100"]);
    }

    #[test]
    fn title_not_found_at_all_is_not_searched_with_the_episode() {
        let fake = Fake::all(Vec::new());
        assert_eq!(fail(&fake, &show(2)), Unresolved::NotFound);
        assert_eq!(fake.titles(), ["Show"]);
    }

    #[test]
    fn number_ending_the_title_of_a_file_without_one_is_its_episode() {
        let ova = media(1, 4)
            .kind(Format::Ova)
            .called("King of Fighters: Another Day");
        let fake = Fake::shelf(vec![
            ("The King of Fighters Another Day", vec![ova.clone()]),
            ("King of Fighters: Another Day", vec![ova]),
        ]);
        assert_eq!(
            find(&fake, &unnumbered("The King of Fighters Another Day 3")),
            (1, 3)
        );
    }
}

/// Files that name a season or a part.
mod season_names {
    use super::*;

    /// Only the plain title finds anything.
    fn unnamed(all: Vec<Media>) -> Fake<'static> {
        Fake::titled(move |title| {
            if title.contains("Season") {
                Vec::new()
            } else {
                all.clone()
            }
        })
    }

    #[test]
    fn season_is_counted_when_no_title_names_it() {
        let only_first = |all: Vec<Media>| {
            Fake::titled(move |title| {
                if title.ends_with("Season 2") {
                    Vec::new()
                } else {
                    all.clone()
                }
            })
        };
        assert_eq!(find(&only_first(seasons()), &season(2, 3)), (2, 3));
        let fake = only_first(seasons()[..1].to_vec());
        assert_eq!(fail(&fake, &season(2, 1)), Unresolved::NotFound);
    }

    #[test]
    fn season_is_not_walked_back() {
        assert_eq!(find(&last_first(three()), &season(3, 5)), (3, 5));
    }

    #[test]
    fn season_one_goes_back_to_the_first_season() {
        let fake = Fake::all(vec![
            media(2, 12).after(1).called("Show Two"),
            media(1, 12).before(2).called("Show"),
        ]);
        assert_eq!(id(&fake, &season(1, 3)), 1);
    }

    #[test]
    fn numbering_goes_on_from_the_entry_the_file_names() {
        let fake = Fake::all(three()[1..].to_vec());
        assert_eq!(find(&fake, &season(2, 13)), (3, 1));
    }

    #[test]
    fn numbering_goes_on_into_an_entry_the_search_lacks() {
        let fake = Fake::shelf(vec![(
            "Show Season 2",
            vec![media(2, 12).after(1).before(3)],
        )])
        .with_related(vec![media(3, 12).after(2)]);
        assert_eq!(find(&fake, &season(2, 20)), (3, 8));
        assert_eq!(id(&fake, &season(2, 5)), 2);
    }

    #[test]
    fn numbering_does_not_go_on_into_a_differently_named_entry() {
        let fake = Fake::all(vec![
            media(1, 12).before(2).called("Owari"),
            media(2, 4).after(1).called("Tsuki"),
        ]);
        let file = FileInfo {
            season: Some(1),
            ..FileInfo::new("Owari", 13)
        };
        fail(&fake, &file);
    }

    #[test]
    fn part_numbering_goes_on_from_the_earlier_part() {
        let fake = Fake::titled(|title| {
            if title.contains("Part 2") {
                vec![three()[1].clone()]
            } else {
                Vec::new()
            }
        })
        .with_related(three().to_vec());
        let part = |episode| FileInfo {
            part: Some(2),
            ..season(2, episode)
        };
        assert_eq!(find(&fake, &part(14)), (2, 2));
        assert_eq!(find(&fake, &part(5)), (2, 5));
    }

    fn with_specials() -> Vec<Media> {
        vec![media(5, 3).kind(Format::Special), media(2, 12)]
    }

    #[test]
    fn real_season_goes_before_its_specials() {
        assert_eq!(id(&Fake::all(with_specials()), &season(2, 3)), 2);
    }

    #[test]
    fn first_result_is_kept_when_the_file_names_a_part_or_a_format() {
        let fake = Fake::all(with_specials());
        let part = FileInfo {
            part: Some(1),
            ..season(2, 1)
        };
        assert_eq!(id(&fake, &part), 5);
        let special = FileInfo {
            format: Some(Format::Special),
            ..season(2, 1)
        };
        assert_eq!(id(&fake, &special), 5);
    }

    #[test]
    fn season_whose_title_finds_only_specials_is_counted() {
        let special = || vec![media(5, 3).kind(Format::Special)];
        let fake = Fake::titled(|title| {
            if title == "Show Season 2" {
                special()
            } else {
                seasons()
            }
        });
        assert_eq!(id(&fake, &season(2, 3)), 2);
        // Without sequels to count, the specials it is
        assert_eq!(id(&Fake::all(special()), &season(2, 1)), 5);
    }

    fn bloom() -> Vec<Media> {
        let [one, two, last] = three();
        vec![one, two, last.called("Show Bloom")]
    }

    fn bloom_file(number: u32) -> FileInfo {
        FileInfo {
            season: Some(number),
            ..FileInfo::new("Show Bloom", 1)
        }
    }

    #[test]
    fn season_in_the_title_is_checked_by_counting_the_seasons_before_it() {
        let fake = |found| Fake::shelf(vec![("Show Bloom", vec![found])]).with_related(bloom());
        assert_eq!(id(&fake(bloom().remove(2)), &bloom_file(3)), 3);
        // A title naming the entry exactly wins over the number
        assert_eq!(id(&fake(bloom().remove(2)), &bloom_file(2)), 3);
        // A shortened title is not taken for a season it is not
        fail(&fake(media(1, 12)), &bloom_file(3));
    }

    #[test]
    fn counting_crosses_an_ova_between_seasons() {
        let last = media(3, 12).after(4).called("Show Bloom");
        let all = vec![
            media(1, 12).before(2),
            media(2, 12).after(1).before(4),
            media(4, 1).kind(Format::Ova).after(2).before(3),
            last.clone(),
        ];
        let fake = Fake::shelf(vec![("Show Bloom", vec![last])]).with_related(all);
        assert_eq!(id(&fake, &bloom_file(3)), 3);
    }

    /// Counting would land on the third entry, a different arc.
    #[test]
    fn season_is_the_entry_the_title_names_not_the_one_counted() {
        let all = vec![
            media(1, 12).before(2),
            media(2, 12).after(1).before(3),
            media(3, 12).after(2).called("Show Three"),
            media(4, 12).after(2).called("Show Arc"),
        ];
        let file = FileInfo {
            season: Some(3),
            ..FileInfo::new("Show Arc", 1)
        };
        assert_eq!(id(&Fake::shelf(vec![("Show Arc", all)]), &file), 4);
    }

    #[test]
    fn absolute_number_beside_the_episode_picks_the_season_it_falls_in() {
        let file = FileInfo {
            absolute: Some(15),
            ..season(1, 3)
        };
        assert_eq!(find(&Fake::all(seasons()), &file), (2, 3));
        // One long entry holds it all
        let file = FileInfo {
            absolute: Some(63),
            ..season(2, 12)
        };
        assert_eq!(find(&Fake::all(vec![media(1, 170)]), &file), (1, 63));
    }

    #[test]
    fn season_of_an_entry_with_a_year_is_the_later_one() {
        let fake = Fake::all(vec![
            media(1, 12).before(2).called("Show (2024)"),
            media(2, 12).after(1).called("Show Season 2"),
        ]);
        let file = FileInfo {
            year: Some(2024),
            ..season(2, 6)
        };
        assert_eq!(id(&fake, &file), 2);
    }

    #[test]
    fn season_is_found_by_its_roman_numeral() {
        let fake = Fake::all(vec![media(2, 12).called("Show II")]);
        assert_eq!(id(&fake, &season(2, 3)), 2);
    }

    #[test]
    fn remakes_year_can_be_before_the_seasons_own() {
        let fake = Fake::new(|title, year, _| {
            if year.is_some() || title != "Show Season 3" {
                return Found::default();
            }
            let all = vec![
                media(1, 24).called("Show"),
                media(2, 24).called("Show Season 3").began(1989),
                media(3, 12).called("Show Season 3").began(2026),
            ];
            (Vec::new(), all)
        });
        let file = parse_path("Show (2024) 3rd Season - 11.mkv").unwrap();
        assert_eq!(id(&fake, &file), 3);
    }

    #[test]
    fn synonym_shared_by_two_arcs_is_the_one_with_the_episode() {
        let arc = |id, episodes, title| media(id, episodes).called(title).also(&["Show Season 3"]);
        let fake = Fake::all(vec![arc(1, 6, "Bridge Arc"), arc(2, 12, "Next Arc")]);
        assert_eq!(id(&fake, &season(3, 12)), 2);
        assert_eq!(id(&fake, &season(3, 4)), 1);
    }

    #[test]
    fn synonym_naming_the_season_needs_no_prequels() {
        for (number, alias) in [
            (2, "Show 2nd Season"),
            (3, "Show S3"),
            (4, "Show 4th Season"),
        ] {
            let first = media(1, 12)
                .called("Show")
                .also(&[&format!("Show S{number}")]);
            let later = media(2, 12).called("Other Name").also(&[alias]);
            let fake = Fake::titled(|title| match title {
                "Show" => vec![first.clone()],
                _ if title == alias => vec![later.clone()],
                _ => Vec::new(),
            });
            assert_eq!(id(&fake, &season(number, 3)), 2, "{alias}");
        }
    }

    #[test]
    fn season_named_by_its_ordinal_needs_no_counting() {
        let all = vec![
            media(1, 25).before(2).called("Show"),
            media(2, 13).after(1).before(3).called("Show 2nd Season"),
            media(3, 12)
                .after(2)
                .before(4)
                .called("Show 2nd Season Part 2"),
            media(4, 16).after(3).called("Show 3rd Season"),
        ];
        assert_eq!(id(&Fake::shelf(vec![("Show", all)]), &season(3, 1)), 4);
    }

    #[test]
    fn seasons_are_counted_from_the_first_whichever_ranks_first() {
        let all = vec![
            media(2, 13).after(1).before(3).called("Show SS+ plus"),
            media(1, 25).before(2).called("Show SS"),
            media(3, 12).after(2).called("Other"),
        ];
        let file = FileInfo {
            season: Some(2),
            ..FileInfo::new("Show SS+", 12)
        };
        assert_eq!(id(&Fake::shelf(vec![("Show SS+", all)]), &file), 2);
    }

    /// "The Prince of Tennis II" S05 updated its first season, the second series of the show.
    #[test]
    fn later_series_named_exactly_is_not_every_later_season() {
        let fake = unnamed(vec![
            media(2, 13).called("Tennis II").after(1).before(3),
            media(1, 178).called("Tennis").before(2),
            media(3, 13).called("Tennis World Cup").after(2),
        ]);
        let file = |number| FileInfo {
            season: Some(number),
            ..FileInfo::new("Tennis II", 8)
        };
        assert_eq!(id(&fake, &file(2)), 2);
        fail(&fake, &file(5));
    }

    #[test]
    fn season_of_a_series_that_is_one_entry_is_that_entry() {
        let pilot = media(1, 1)
            .kind(Format::Ona)
            .called("Pirates Pilot")
            .before(2);
        let series = media(2, 0).called("Pirates").after(1).airing();
        let file = FileInfo {
            season: Some(7),
            ..FileInfo::new("Pirates", 226)
        };
        assert_eq!(find(&unnamed(vec![series, pilot]), &file), (2, 226));
    }

    #[test]
    fn second_season_of_an_arc_is_the_next_season() {
        let ace =
            |id, episodes, rest: &str| media(id, episodes).called(&format!("Diamond no Ace{rest}"));
        let fake = unnamed(vec![
            ace(1, 75, "").before(2),
            ace(2, 51, ": Second Season").after(1).before(3),
            ace(3, 52, ": act II").after(2).before(4),
            ace(4, 13, ": act II - Second Season").after(3).before(5),
            ace(5, 13, ": act II - Second Season Part 2").after(4),
        ]);
        for (number, episode, found) in [(3, 5, (3, 5)), (4, 13, (4, 13)), (4, 23, (5, 10))] {
            let file = FileInfo {
                season: Some(number),
                ..FileInfo::new("Diamond no Ace", episode)
            };
            assert_eq!(find(&fake, &file), found);
        }
    }
}

/// What the folders around a file say.
mod folders {
    use super::*;

    /// The season's title finds only that season; the plain title finds the whole series.
    fn two_named(second: Media, all: Vec<Media>) -> Fake<'static> {
        Fake::titled(move |title| {
            if title == "Show Season 2" {
                vec![second.clone()]
            } else {
                all.clone()
            }
        })
    }

    #[test]
    fn season_that_cannot_hold_the_episode_means_it_is_absolute() {
        let fake = two_named(media(2, 12), seasons());
        assert_eq!(find(&fake, &in_folder(2, 15)), (2, 3));
        assert_eq!(find(&fake, &in_folder(2, 5)), (2, 5));
    }

    fn twelve_and_thirteen() -> Fake<'static> {
        let first = media(1, 12).before(2).called("Show");
        let second = media(2, 13).after(1).called("Show 2nd Season");
        two_named(second.clone(), vec![first, second])
    }

    #[test]
    fn number_past_the_first_season_is_absolute() {
        for (episode, relative) in [(5, 5), (13, 1), (25, 13)] {
            let found = find(&twelve_and_thirteen(), &in_folder(2, episode));
            assert_eq!(found, (2, relative));
        }
        assert_eq!(id(&twelve_and_thirteen(), &show(5)), 1);
    }

    #[test]
    fn untitled_file_is_numbered_within_the_season() {
        for (episode, relative) in [(5, 5), (13, 13), (25, 13)] {
            let file = FileInfo {
                untitled: true,
                ..in_folder(2, episode)
            };
            assert_eq!(find(&twelve_and_thirteen(), &file), (2, relative));
        }
    }

    /// "86 Part 2/E12 - Welcome": 11 + 12 episodes, so E12 counted from Part 1 would be Part 2 E1.
    #[test]
    fn untitled_file_in_a_part_is_not_counted_from_the_first_part() {
        let fake = Fake::titled(|title| {
            let first = media(1, 11).before(2).called("86");
            let second = media(2, 12).after(1).called("86 Part 2");
            if title == "86 Part 2" {
                vec![second]
            } else {
                vec![first, second]
            }
        });
        let file = parse_path("Anime/86 Part 2/E12 - Welcome [F1119374].mkv").unwrap();
        assert_eq!(find(&fake, &file), (2, 12));
    }

    #[test]
    fn season_not_on_anilist_counts_from_the_first() {
        let fake = |all: Vec<Media>| {
            Fake::titled(move |title| {
                if title.contains("Season") {
                    Vec::new()
                } else {
                    all.clone()
                }
            })
        };
        assert_eq!(find(&fake(three().to_vec()), &in_folder(3, 30)), (3, 6));
        // An episode the first season holds is no guess for season 5
        let two = vec![media(1, 12).before(2), media(2, 12)];
        assert_eq!(fail(&fake(two), &in_folder(5, 3)), Unresolved::NotFound);
    }

    /// "Rurouni Kenshin (1996) S02/… - 28 - S02E01": AniList has the 94 episodes in one entry.
    #[test]
    fn show_without_such_a_season_is_used_as_a_whole() {
        assert_eq!(
            find(&Fake::all(vec![media(45, 94)]), &in_folder(2, 28)),
            (45, 28)
        );
    }

    /// A low number may be the season's own, which AniList can't place.
    #[test]
    fn long_number_in_a_season_folder_is_the_whole_shows() {
        let fake = Fake::shelf(vec![("Show", vec![media(1, 500)])]);
        assert_eq!(find(&fake, &in_folder(17, 372)), (1, 372));
        fail(&fake, &in_folder(17, 11));
    }

    #[test]
    fn part_that_anilist_calls_a_season() {
        let fake = Fake::all(vec![media(1, 13), media(2, 13).called("Show 2")]);
        let part = FileInfo {
            part: Some(2),
            ..show(13)
        };
        assert_eq!(find(&fake, &part), (2, 13));
        let in_its_folder = FileInfo {
            part: Some(2),
            ..in_folder(2, 13)
        };
        assert_eq!(find(&fake, &in_its_folder), (2, 13));
    }

    #[test]
    fn extra_in_a_season_folder_is_not_counted_from_the_first_season() {
        let ova = media(5, 1).kind(Format::Ova).called("Show");
        let file = FileInfo {
            format: Some(Format::Ova),
            ..in_folder(6, 2)
        };
        fail(&Fake::shelf(vec![("Show", vec![ova])]), &file);
    }

    /// AniList splits the arc into two entries, and the file numbers straight through.
    #[test]
    fn arc_of_the_season_folder_is_searched_and_its_numbering_goes_on() {
        let fake = Fake::shelf(vec![
            (
                "Show Stardust",
                vec![
                    media(1, 24).before(2).called("Show: Stardust"),
                    media(2, 24).after(1).called("Show: Stardust 2"),
                ],
            ),
            ("Show Missing", vec![media(5, 12).called("Show")]),
        ]);
        let file = |arc: &str, episode| FileInfo {
            arc: Some(arc.to_owned()),
            ..season(2, episode)
        };
        assert_eq!(find(&fake, &file("Stardust", 37)), (2, 13));
        assert_eq!(id(&fake, &file("Stardust", 17)), 1);
        fail(&fake, &file("Missing", 3));
    }

    /// AniList calls the season by its stage name, which only the folder gives.
    #[test]
    fn folder_title_that_goes_on_from_the_files_is_searched() {
        let stages = vec![
            media(4, 24).before(5).called("Show Fourth Stage"),
            media(5, 14).after(4).called("Show Fifth Stage"),
        ];
        let fake = Fake::shelf(vec![("Show Fifth Stage", stages)]);
        let file = FileInfo {
            folder_title: Some("Show Fifth Stage".to_owned()),
            ..season(5, 7)
        };
        assert_eq!(find(&fake, &file), (5, 7));
        fail(&fake, &season(5, 7));
    }

    #[test]
    fn file_beyond_its_season_folder_is_not_cut_down_to_the_series() {
        let fake = Fake::shelf(vec![("Big Show", vec![media(1, 25).called("Big Show")])]);
        let file = FileInfo::new("Big Show Finale 1", 1);
        assert_eq!(id(&fake, &file), 1);
        let file = FileInfo {
            unused_season: true,
            ..file
        };
        fail(&fake, &file);
    }
}

/// Films, OVAs and specials.
mod one_offs {
    use super::*;

    fn film(id: u32, title: &str) -> Media {
        media(id, 1).kind(Format::Movie).called(title)
    }

    fn special(id: u32, episodes: u32, title: &str) -> Media {
        media(id, episodes).kind(Format::Special).called(title)
    }

    #[test]
    fn tv_searches_short_series_too() {
        let fake = Fake::all(vec![media(1, 12)]);
        id(&fake, &of_kind(Format::Tv, 1));
        let searched = fake.searched.borrow();
        assert_eq!(searched.last().unwrap().2, [Format::Tv, Format::TvShort]);
    }

    #[test]
    fn special_with_a_tv_slot_number_is_the_only_episode_of_its_entry() {
        let ova = media(5, 1).kind(Format::Ova).called("Show Special");
        let fake = Fake::all(vec![ova]);
        assert_eq!(find(&fake, &of_kind(Format::Special, 14)), (5, 1));
    }

    #[test]
    fn ova_is_searched_as_a_special_only_when_no_ova_is_found() {
        let fake = Fake::all(vec![media(1, 12)]);
        id(&fake, &of_kind(Format::Ova, 1));
        assert_eq!(fake.searched.borrow().last().unwrap().2, [Format::Ova]);

        let ova = media(6, 2).kind(Format::Ova).called("Show");
        let file = of_kind(Format::Ova, 1);
        assert_eq!(
            id(
                &Fake::shelf(vec![("Show", vec![special(5, 1, "Show")])]),
                &file
            ),
            5
        );
        let both = vec![special(5, 2, "Show"), ova];
        assert_eq!(id(&Fake::shelf(vec![("Show", both)]), &file), 6);
    }

    #[test]
    fn films_numbered_like_episodes_are_counted_along_their_series() {
        let (one, two, three) = (
            film(1, "Show I").before(2),
            film(2, "Show II").after(1).before(3),
            film(3, "Show III").after(2),
        );
        for all in [
            vec![three.clone(), two.clone(), one.clone()],
            vec![three, one, two],
        ] {
            let fake = Fake::all(all);
            for number in 1..4 {
                assert_eq!(id(&fake, &show(number)), number);
                // The file can name the film itself
                let title = ["Show I", "Show II", "Show III"][number as usize - 1];
                assert_eq!(id(&fake, &FileInfo::new(title, 1)), number);
            }
            fail(&fake, &show(4));
        }
    }

    fn numbered_films() -> [Media; 3] {
        [
            film(1, "Show the Movie: #1 Spring").before(2),
            film(2, "Show the Movie: #2 Summer").after(1).before(3),
            film(3, "Show the Movie: #3 Fall").after(2),
        ]
    }

    #[test]
    fn film_number_counts_the_films_whichever_ranks_first() {
        let fake = last_first(numbered_films());
        assert_eq!(id(&fake, &of_kind(Format::Movie, 2)), 2);
        let fake = Fake::all(numbered_films().to_vec());
        assert_eq!(id(&fake, &of_kind(Format::Movie, 3)), 3);
    }

    #[test]
    fn file_without_a_number_is_not_the_first_film_of_the_series() {
        assert_eq!(
            id(&last_first(numbered_films()), &unnumbered("Show Fall")),
            3
        );
    }

    #[test]
    fn subtitle_of_a_film_names_its_entry() {
        let fake = Fake::all(vec![
            film(1, "Show: Mezameru Shinpi"),
            film(2, "Show: Tabidachi no Yoake"),
        ]);
        let file = FileInfo {
            alt_title: Some("Tabidachi no Yoake".to_owned()),
            ..of_kind(Format::Movie, 1)
        };
        assert_eq!(id(&fake, &file), 2);
    }

    #[test]
    fn subtitle_of_a_film_may_be_spread_over_its_name() {
        let fake = Fake::all(vec![
            film(1, "Show: The Hidden Ruins"),
            film(2, "Show Reboot the Movie: The Lost Tower"),
        ]);
        let file = FileInfo {
            alt_title: Some("Reboot The Lost Tower".to_owned()),
            ..of_kind(Format::Movie, 7)
        };
        assert_eq!(id(&fake, &file), 2);
    }

    #[test]
    fn subtitle_of_a_special_is_searched_when_the_shows_results_lack_it() {
        let fake = Fake::shelf(vec![
            ("Show", vec![special(1, 1, "Show: Episode of Merry")]),
            (
                "Episode of Sabo",
                vec![
                    special(2, 1, "SHOW: Episode of Sabo"),
                    special(3, 1, "Episode of Sabo"),
                ],
            ),
        ]);
        let file = FileInfo {
            format: Some(Format::Special),
            alt_title: Some("Episode of Sabo".to_owned()),
            ..unnumbered("Show")
        };
        assert_eq!(id(&fake, &file), 2);
    }

    #[test]
    fn numbered_special_is_of_the_entry_that_has_that_many() {
        let several = special(2, 5, "Show: Extra Lessons");
        let fake = Fake::all(vec![special(1, 1, "Show: Cold"), several]);
        assert_eq!(find(&fake, &of_kind(Format::Special, 4)), (2, 4));
        assert_eq!(find(&fake, &of_kind(Format::Special, 14)), (1, 1));
    }

    #[test]
    fn film_named_like_the_show_goes_before_one_named_more() {
        let fake = Fake::all(vec![
            film(1, "Kidou Keisatsu Show REBOOT"),
            film(2, "Kidou Keisatsu Show the Movie"),
        ]);
        let file = FileInfo {
            format: Some(Format::Movie),
            ..unnumbered("Kidou Keisatsu Show")
        };
        assert_eq!(id(&fake, &file), 2);
    }

    #[test]
    fn film_with_a_year_is_the_one_released_then() {
        let fake = Fake::all(vec![
            film(1, "SHOW STAMPEDE").began(2019),
            film(2, "SHOW THE MOVIE: Dead End no Bouken").began(2003),
        ]);
        let file = FileInfo {
            format: Some(Format::Movie),
            ..dated(2003, 4)
        };
        assert_eq!(id(&fake, &file), 2);
    }

    #[test]
    fn special_is_searched_without_the_word_for_its_format() {
        let entry = special(1, 8, "Kobato. Special: Hajimete no Kobato.");
        let file = FileInfo {
            format: Some(Format::Special),
            ..FileInfo::new("Kobato Specials", 2)
        };
        assert_eq!(
            find(&Fake::shelf(vec![("Kobato", vec![entry])]), &file),
            (1, 2)
        );
    }

    #[test]
    fn part_of_a_short_ova_is_its_episode() {
        let ova = |title| Fake::all(vec![media(1, 2).kind(Format::Ova).called(title)]);
        let part = |part| FileInfo {
            part: Some(part),
            ..FileInfo::new("Show Side Story", 1)
        };
        assert_eq!(find(&ova("Show Side Story"), &part(1)), (1, 1));
        assert_eq!(find(&ova("Show Side Story"), &part(2)), (1, 2));
        assert_eq!(find(&ova("Show Side Story Part 2"), &part(2)), (1, 1));
    }
}

/// Titles AniList doesn't find as the file writes them.
mod spellings {
    use super::*;

    fn only(text: &'static str, found: Media) -> Fake<'static> {
        Fake::shelf(vec![(text, vec![found])])
    }

    #[test]
    fn nothing_found() {
        let fake = Fake::all(Vec::new());
        assert_eq!(fail(&fake, &FileInfo::new("Nope", 1)), Unresolved::NotFound);
        // "Magical Taruruuto-kun Movie 3 Sukisuki Takoyaki!" indexed the empty results
        assert_eq!(fail(&fake, &marked("!")), Unresolved::NotFound);
    }

    #[test]
    fn extra_subtitle_is_dropped() {
        let fake = only(
            "Hai to Gensou",
            media(1, 12).called("Hai to Gensou no Grimgar"),
        );
        let file = FileInfo::new("Hai to Gensou Ashes and Illusions", 1);
        assert_eq!(id(&fake, &file), 1);
        // At least two words stay
        let short = FileInfo::new("Hai Ashes and Illusions", 1);
        assert_eq!(fail(&fake, &short), Unresolved::NotFound);
        // It is no guess for a file that names a format
        let ova = FileInfo {
            format: Some(Format::Ova),
            ..file
        };
        fail(&fake, &ova);
    }

    #[test]
    fn numbered_film_is_not_cut_down_to_the_series() {
        let fake = only("Big Show", media(1, 25).called("Big Show"));
        assert_eq!(
            id(&fake, &FileInfo::new("Big Show Extra Story Chronicle", 1)),
            1
        );
        fail(&fake, &FileInfo::new("Big Show Movie 04 Chronicle", 1));
    }

    #[test]
    fn file_without_a_number_is_not_searched_by_its_first_words() {
        let entry = media(1, 12).called("Lupin the Third Part 5");
        let fake = only("Lupin the Third", entry);
        let title = "Lupin the Third The Blood Spray";
        assert_eq!(id(&fake, &FileInfo::new(title, 5)), 1);
        fail(&fake, &unnumbered(title));
    }

    #[test]
    fn episode_beyond_a_one_off_that_only_resembles_the_title_is_of_the_shorter_title() {
        let special = media(1, 1).kind(Format::Special).called("AIR GEAR Special");
        let fake = Fake::shelf(vec![
            ("Air Gear Trick", vec![special]),
            ("Air Gear", vec![media(2, 25).called("Air Gear")]),
        ]);
        assert_eq!(find(&fake, &FileInfo::new("Air Gear Trick", 12)), (2, 12));
    }

    /// AniList names the show only by its subtitle: the release's franchise word is no part of it.
    #[test]
    fn first_words_are_dropped() {
        let fake = Fake::titled(|title| {
            if title != "3 nen Z gumi Ginpachi sensei" {
                return Vec::new();
            }
            let named = media(5, 12).called("3-nen Z-gumi Ginpachi-sensei");
            let unrelated = media(6, 12).called("3-nen Z-gumi Ginpachi-sensei Plus");
            vec![unrelated, named.also(&["Show: Zany Class"])]
        });
        let file = FileInfo::new("Show 3 nen Z gumi Ginpachi sensei", 2);
        assert_eq!(id(&fake, &file), 5);
        let ova = FileInfo {
            format: Some(Format::Ova),
            ..file
        };
        assert_eq!(id(&fake, &ova), 5);
        fail(
            &fake,
            &FileInfo::new("Other 3 nen Z gumi Ginpachi sensei", 2),
        );
        // Too short to be more than a coincidence
        fail(&fake, &FileInfo::new("Show of the Ring", 2));
    }

    #[test]
    fn honorific_glued_to_its_name_is_searched_apart() {
        let fake = only("Show Oji san", media(7, 13).called("Show Oji-san"));
        assert_eq!(id(&fake, &FileInfo::new("Show Ojisan", 3)), 7);
    }

    /// A search for "X2" finds only a one-off.
    #[test]
    fn x2_is_searched_as_the_times_sign() {
        let extra = media(9, 1).kind(Format::Ova).called("Show Ketsu: Extra");
        let fake = Fake::shelf(vec![
            ("Show X2 Ketsu", vec![extra]),
            ("Show ×2 Ketsu", vec![media(8, 12).called("Show×2 Ketsu")]),
        ]);
        let file = FileInfo::new("Show X2 Ketsu", 3);
        assert_eq!(id(&fake, &file), 8);
        let ova = FileInfo {
            format: Some(Format::Ova),
            episode: 1,
            ..file
        };
        assert_eq!(id(&fake, &ova), 9);
        fail(&fake, &FileInfo::new("Show Max Ketsu", 3));
    }

    const JOJO: &str = "JoJo's Bizarre Adventure";

    #[test]
    fn apostrophe_of_a_name_is_restored() {
        let fake = only(JOJO, media(4, 12).called(JOJO));
        assert_eq!(id(&fake, &FileInfo::new("JoJos Bizarre Adventure", 1)), 4);
        for title in ["MS Gundam Wing", "Nothing Like It"] {
            let file = FileInfo::new(title, 1);
            assert_eq!(fail(&fake, &file), Unresolved::NotFound);
        }
    }

    #[test]
    fn respelled_title_keeps_its_season() {
        let fake = Fake::titled(|title| {
            let first = media(1, 12).before(2).called(JOJO);
            let second = media(2, 12).after(1).called(&format!("{JOJO} 2nd Season"));
            match title {
                _ if !title.starts_with(JOJO) => Vec::new(),
                _ if title.contains("Season 2") => vec![second, first],
                _ => vec![first, second],
            }
        });
        let file = FileInfo {
            season: Some(2),
            ..FileInfo::new("JoJos Bizarre Adventure", 3)
        };
        assert_eq!(find(&fake, &file), (2, 3));
    }

    /// "The Apothecary Diaries" must never be searched as "The Apothecary Diarie's".
    #[test]
    fn apostrophe_is_put_only_in_the_first_word_of_a_title_without_one() {
        let fake = Fake::all(Vec::new());
        let file = FileInfo {
            season: Some(2),
            ..FileInfo::new("The Apothecary Diaries", 1)
        };
        fail(&fake, &file);
        assert!(!fake.titles().iter().any(|title| title.contains('\'')));
        fail(&fake, &FileInfo::new("Dogs of Cat's Eye", 1));
        assert!(!fake.titles().contains(&"Dog's of Cat's Eye".to_owned()));
    }

    #[test]
    fn title_that_is_found_is_not_respelled() {
        let fake = Fake::all(vec![media(9, 12).called("JoJos Bizarre Adventure")]);
        assert_eq!(id(&fake, &FileInfo::new("JoJos Bizarre Adventure", 1)), 9);
        assert!(!fake.titles().iter().any(|title| title.contains('\'')));
    }

    fn with_other(other: &str) -> FileInfo {
        FileInfo {
            alt_title: Some(other.to_owned()),
            ..FileInfo::new("Primary Name", 1)
        }
    }

    #[test]
    fn other_name_in_the_file_is_searched() {
        let fake = only("Other Name", media(1, 12).called("Other Name"));
        assert_eq!(id(&fake, &with_other("Other Name")), 1);
        fail(&fake, &FileInfo::new("Primary Name", 1));
        // One word is too vague
        fail(&fake, &with_other("Other"));
    }

    #[test]
    fn other_name_is_found_by_its_words_but_not_a_shorter_one() {
        let film = media(9, 1).kind(Format::Movie).called("Show Gaiden");
        let film = film.english("Show: Legend of Raoh: Chapter of Death in Love");
        let fake = only("Legend of Raoh Death in Love", film);
        let file = |other: &str| FileInfo {
            title: "Show 1".to_owned(),
            format: Some(Format::Movie),
            ..with_other(other)
        };
        assert_eq!(id(&fake, &file("Legend of Raoh Death in Love")), 9);
        fail(&fake, &file("Legend of Raoh"));
    }

    #[test]
    fn bracketed_word_the_entry_lacks_is_dropped() {
        let fake = only("Nekomonogatari", media(1, 26).called("Nekomonogatari"));
        let file = FileInfo {
            alt_title: Some("Shiro".to_owned()),
            ..FileInfo::new("Nekomonogatari Shiro", 5)
        };
        assert_eq!(id(&fake, &file), 1);
    }

    #[test]
    fn title_spelled_almost_alike_goes_before_one_sharing_its_first_words() {
        let island = "HUNTER×HUNTER: Greed Island Final";
        let ova = media(2, 14).kind(Format::Ova).called(island);
        let fake = Fake::shelf(vec![
            (
                "Hunter x Hunter",
                vec![media(1, 62).called("HUNTER×HUNTER")],
            ),
            ("Greed Island Final", vec![ova.clone()]),
            (island, vec![ova]),
        ]);
        let file = FileInfo::new("Hunter x Hunter Greed Island Final", 11);
        assert_eq!(find(&fake, &file), (2, 11));
    }

    #[test]
    fn title_spelled_almost_alike_keeps_its_season() {
        let title = "Hell Mode: Yarikomi-zuki no Gamer";
        let both = vec![
            media(1, 12).before(2).called(title),
            media(2, 13).after(1).called(&format!("{title} 2nd Season")),
        ];
        let fake = Fake::shelf(vec![("Hell Mode", both.clone()), (title, both)]);
        let file = FileInfo {
            season: Some(2),
            ..FileInfo::new("Hell Mode Yarikomizuki no Gamer", 10)
        };
        assert_eq!(find(&fake, &file), (2, 10));
    }

    #[test]
    fn title_spelled_almost_alike_must_have_the_same_numbers() {
        let film = media(1, 1)
            .kind(Format::Movie)
            .called("Sample Show Movie 3");
        let fake = only("Sample Show Movie", film);
        fail(&fake, &unnumbered("Sample Show Movie 2"));
    }

    /// "Sasaki to P-chan Season 2" is "Sasaki to Pii-chan Season 2" on AniList.
    #[test]
    fn season_of_a_title_spelled_a_little_less_alike() {
        let finds = |all: &[Media]| {
            let all = all.to_vec();
            Fake::titled(move |title| {
                let unknown = title.contains("P chan") || title.contains("Pxx chan");
                if unknown { Vec::new() } else { all.clone() }
            })
        };
        let file = |title, number, episode| FileInfo {
            season: Some(number),
            ..FileInfo::new(title, episode)
        };
        let first = media(1, 12).called("Sasaki to Pii-chan").before(2);
        let second = media(2, 12).called("Sasaki to Pii-chan Season 2").after(1);
        let both = [first, second.clone()];
        assert_eq!(find(&finds(&both), &file("Sasaki to P chan", 2, 3)), (2, 3));

        fail(&finds(&both), &file("Sasaki to P chan", 3, 3));
        fail(&finds(&both), &file("Sasaki to P chan", 2, 13));
        let other = media(3, 12).called("Sasaki to Miyano Season 2");
        fail(&finds(&[other]), &file("Sasaki to P chan", 2, 3));
        let tied = media(4, 12).called("Sasaki to Pi-chan Season 2");
        fail(&finds(&[second, tied]), &file("Sasaki to Pxx chan", 2, 3));
    }
}
