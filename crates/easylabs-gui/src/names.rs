//! How the window names runs and moments: as people say them, in the time of the computer.
//!
//! The core names a run after the second it made it, in world time (`run-20261223-015127`, with
//! `-2`, `-3`, … where that name was taken), and writes moments as `2026-12-19T15:30:12Z`. The
//! window shows both in words and in the time of the computer ([`UiTexts::with_time_zone`]). The
//! technical name stays in the files, in the details and on hover.

use crate::UiTexts;
use crate::areas::visible_line;
use easylabs_i18n::Language;
use easylabs_workbench::RunId;
use std::collections::{HashMap, HashSet};

/// How far the time people read is ahead of world time (UTC), in seconds, at a moment given in
/// seconds after 1970-01-01 00:00:00 UTC, with the rules of daylight saving of that moment. `None`
/// where the computer cannot tell: the window then shows world time and says so.
pub type TimeZone = fn(unix_seconds: i64) -> Option<i64>;

/// World time itself. The window shows it wherever no other zone is set, as in tests, so that
/// texts and pictures are the same on every computer.
pub fn world_time(_unix_seconds: i64) -> Option<i64> {
    Some(0)
}

const SECONDS_OF_A_DAY: i64 = 86_400;

/// A name EasyLabs gave a run.
#[derive(Debug, Clone, Copy)]
struct Given<'a> {
    /// The second the run was made, after 1970-01-01 00:00:00 UTC.
    made: i64,
    /// The number added where the name of that second was taken: the `2` of `-2`.
    number: Option<&'a str>,
}

/// A moment as the window shows it.
#[derive(Debug, Clone, Copy)]
struct Shown {
    year: i64,
    month: i64,
    day: i64,
    /// Seconds since midnight.
    of_day: i64,
    /// The computer could not tell its time: this is world time, which is said.
    world: bool,
    /// Minutes after 1970 on the clock shown, which two moments of one minute have in common.
    minute: i64,
}

impl UiTexts {
    /// The name a run is called by in the window: "Run of 23 Dec, 01:51" for a name EasyLabs gave
    /// (`run-20261223-015127`), with " (2)" where it has `-2`; in the time of the computer. Every
    /// other name is returned unchanged, also one that only looks like such a name or has no date
    /// of the calendar.
    ///
    /// Two runs of the same minute get the same name from this. Where runs stand side by side, use
    /// [`run_names`](Self::run_names).
    pub fn run_name(&self, run: &str) -> String {
        match given(run) {
            Some(given) => self.run_text("name.run", given, false),
            None => run.to_owned(),
        }
    }

    /// [`run_name`](Self::run_name) for a sentence that says "Run" itself before the name, so that
    /// it is not said twice: "of 23 Dec, 01:51" for a name EasyLabs gave, which reads on as
    /// "Run of 23 Dec, 01:51 started."; every other name unchanged.
    pub fn run_in_sentence(&self, run: &str) -> String {
        match given(run) {
            Some(given) => self.run_text("name.run_in_sentence", given, false),
            None => run.to_owned(),
        }
    }

    /// [`run_name`](Self::run_name) for runs that are shown together, one name for each in the
    /// same order. Where different runs would be called by the same minute, each of them gets its
    /// seconds ("Run of 23 Dec, 01:51:27"), so that no two different runs are called alike. In the
    /// hour that the clock repeats when summer time ends, the world time is added where needed.
    pub fn run_names<T: AsRef<str>>(&self, runs: &[T]) -> Vec<String> {
        self.names_apart("name.run", runs)
    }

    /// The names of [`run_names`](Self::run_names), written with the text `key`.
    fn names_apart<T: AsRef<str>>(&self, key: &str, runs: &[T]) -> Vec<String> {
        let given: Vec<Option<Given<'_>>> = runs.iter().map(|run| given(run.as_ref())).collect();
        let shown: Vec<Option<Shown>> = given
            .iter()
            .map(|given| given.map(|given| self.shown(given.made)))
            .collect();
        // The minutes that more than one of the runs was made in.
        let mut first_of = HashMap::new();
        let mut crowded = HashSet::new();
        for (run, shown) in runs.iter().zip(&shown) {
            if let Some(shown) = shown {
                let key = (shown.minute, shown.world);
                let first = *first_of.entry(key).or_insert_with(|| run.as_ref());
                if first != run.as_ref() {
                    crowded.insert(key);
                }
            }
        }
        let names: Vec<String> = runs
            .iter()
            .zip(given.iter().zip(&shown))
            .map(|(run, (given, shown))| match (given, shown) {
                (Some(given), Some(shown)) => {
                    let seconds = crowded.contains(&(shown.minute, shown.world));
                    self.run_text(key, *given, seconds)
                }
                _ => run.as_ref().to_owned(),
            })
            .collect();
        // Only the repeated hour leaves two runs alike: they differ in world time.
        let mut run_of = HashMap::new();
        let mut alike = HashSet::new();
        for (run, name) in runs.iter().zip(&names) {
            let first = *run_of.entry(name.as_str()).or_insert_with(|| run.as_ref());
            if first != run.as_ref() {
                alike.insert(name.as_str());
            }
        }
        names
            .iter()
            .zip(&given)
            .map(|(name, given)| match given {
                Some(given) if alike.contains(name.as_str()) => {
                    let of_day = given.made.rem_euclid(SECONDS_OF_A_DAY);
                    format!("{name} ({} UTC)", clock(of_day, false))
                }
                _ => name.clone(),
            })
            .collect()
    }

    /// A moment written in world time (`2026-12-19T15:30:12Z`) as people read it, in the time of
    /// the computer: "19 Dec 2026, 15:30". Anything else is returned unchanged.
    pub fn moment(&self, utc: &str) -> String {
        let Some(made) = written(utc) else {
            return utc.to_owned();
        };
        let shown = self.shown(made);
        let date = self.format(
            "name.date",
            &[
                ("day", &self.day_number(shown.day)),
                ("month", &self.month_word(shown.month)),
                ("year", &shown.year.to_string()),
            ],
        );
        let time = time_text(shown, false);
        self.format("name.moment", &[("date", &date), ("time", &time)])
    }

    /// The text `key` of a run EasyLabs named, with its seconds if `seconds` is set.
    fn run_text(&self, key: &str, given: Given<'_>, seconds: bool) -> String {
        let shown = self.shown(given.made);
        let day = self.format(
            "name.day",
            &[
                ("day", &self.day_number(shown.day)),
                ("month", &self.month_word(shown.month)),
            ],
        );
        let time = time_text(shown, seconds);
        let name = self.format(key, &[("date", &day), ("time", &time)]);
        match given.number {
            Some(number) => format!("{name} ({number})"),
            None => name,
        }
    }

    /// The moment `made` in the zone of the window.
    fn shown(&self, made: i64) -> Shown {
        let ahead = (self.zone)(made);
        let local = made.saturating_add(ahead.unwrap_or(0));
        let (year, month, day) = civil_from_days(local.div_euclid(SECONDS_OF_A_DAY));
        Shown {
            year,
            month,
            day,
            of_day: local.rem_euclid(SECONDS_OF_A_DAY),
            world: ahead.is_none(),
            minute: local.div_euclid(60),
        }
    }

    /// The number of a day of a month, as dates of the language write it.
    fn day_number(&self, day: i64) -> String {
        match self.language() {
            Language::De => format!("{day:02}"),
            Language::En => day.to_string(),
        }
    }

    /// The month as dates of the language write it: a short word or a number.
    fn month_word(&self, month: i64) -> String {
        self.text(&format!("name.month_{month}"))
    }
}

/// A run as the list it stands in calls it, for whatever asks about the run beside that list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedRun {
    /// The run.
    pub run: RunId,
    /// What it is called by itself: "Run of 23 Dec, 01:51".
    pub name: String,
    /// The same for a sentence that says "run" before it: "of 23 Dec, 01:51".
    pub in_sentence: String,
}

/// What the runs of a list are called beside each other ([`UiTexts::run_names`]), safe to show in
/// a line. The names are made once for a list and a language, not in every frame: a project can
/// have thousands of runs. Whatever names one of the runs beside the list takes the name from here,
/// so that it is called the same in both places.
#[derive(Debug, Default)]
pub(crate) struct ListedRuns {
    language: Option<Language>,
    /// The runs by their names in the files, in the order of the list.
    runs: Vec<String>,
    /// Where each of them stands in it: every row in view asks for its name in each frame.
    places: HashMap<String, usize>,
    names: Vec<String>,
    /// The names for a sentence that says "run" before them.
    in_sentences: Vec<String>,
}

impl ListedRuns {
    /// Follows the list `runs`, which come by their names in the files, and the language of
    /// `texts`.
    pub fn follow<'a>(&mut self, runs: impl Iterator<Item = &'a str> + Clone, texts: &UiTexts) {
        let language = Some(texts.language());
        let known = self.runs.iter().map(String::as_str);
        if self.language == language && runs.clone().eq(known) {
            return;
        }
        let named = |key: &str, runs: &[String]| -> Vec<String> {
            let names = texts.names_apart(key, runs);
            names.iter().map(|name| visible_line(name)).collect()
        };
        self.runs = runs.map(str::to_owned).collect();
        self.places = self.runs.iter().cloned().zip(0..).collect();
        self.names = named("name.run", &self.runs);
        self.in_sentences = named("name.run_in_sentence", &self.runs);
        self.language = language;
    }

    /// The names in the order of the list.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// What the list calls `run`; nothing if it is not in it.
    pub fn listed(&self, run: &str) -> Option<&str> {
        let at = *self.places.get(run)?;
        self.names.get(at).map(String::as_str)
    }

    /// What `run` is called: as in the list, or by itself if it is not in it.
    pub fn name(&self, run: &str, texts: &UiTexts) -> String {
        match self.listed(run) {
            Some(name) => name.to_owned(),
            None => visible_line(&texts.run_name(run)),
        }
    }

    /// [`name`](Self::name) for a sentence that says "run" itself before it
    /// ([`UiTexts::run_in_sentence`]).
    pub fn name_in_sentence(&self, run: &str, texts: &UiTexts) -> String {
        let at = self.places.get(run);
        match at.and_then(|at| self.in_sentences.get(*at)) {
            Some(name) => name.clone(),
            None => visible_line(&texts.run_in_sentence(run)),
        }
    }

    /// `run` with what the list calls it.
    pub fn named(&self, run: &RunId, texts: &UiTexts) -> NamedRun {
        NamedRun {
            run: run.clone(),
            name: self.name(run.as_str(), texts),
            in_sentence: self.name_in_sentence(run.as_str(), texts),
        }
    }
}

/// The time of `shown`, with "UTC" if it is world time.
fn time_text(shown: Shown, seconds: bool) -> String {
    let time = clock(shown.of_day, seconds);
    if shown.world {
        format!("{time} UTC")
    } else {
        time
    }
}

/// The time of the day `of_day` seconds after midnight, `01:51` or with seconds `01:51:27`.
fn clock(of_day: i64, seconds: bool) -> String {
    let (hour, minute) = (of_day / 3_600, of_day % 3_600 / 60);
    if seconds {
        format!("{hour:02}:{minute:02}:{:02}", of_day % 60)
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

/// The run name `run` if EasyLabs gave it: `run-YYYYMMDD-HHMMSS`, then nothing or `-N` with N
/// from 2 on.
fn given(run: &str) -> Option<Given<'_>> {
    let mut parts = run.strip_prefix("run-")?.splitn(3, '-');
    let date = parts.next()?;
    let time = parts.next()?;
    let added = parts.next();
    // Digits only, so that the slices below end at characters.
    if date.len() != 8 || time.len() != 6 || digits(date).is_none() || digits(time).is_none() {
        return None;
    }
    let added_number = |text: &str| !text.starts_with('0') && digits(text).is_some_and(|n| n >= 2);
    if added.is_some_and(|added| !added_number(added)) {
        return None;
    }
    let made = seconds_since_1970(
        digits(&date[..4])?,
        digits(&date[4..6])?,
        digits(&date[6..])?,
        digits(&time[..2])?,
        digits(&time[2..4])?,
        digits(&time[4..])?,
    )?;
    Some(Given {
        made,
        number: added,
    })
}

/// The second since 1970 of a moment written as the core writes it: `2026-12-19T15:30:12Z`.
fn written(utc: &str) -> Option<i64> {
    let (date, time) = utc.strip_suffix('Z')?.split_once('T')?;
    let mut date = date.split('-');
    let mut time = time.split(':');
    let fields = [
        (date.next()?, 4),
        (date.next()?, 2),
        (date.next()?, 2),
        (time.next()?, 2),
        (time.next()?, 2),
        (time.next()?, 2),
    ];
    if date.next().is_some() || time.next().is_some() {
        return None;
    }
    let mut numbers = [0; 6];
    for (number, (text, length)) in numbers.iter_mut().zip(fields) {
        if text.len() != length {
            return None;
        }
        *number = digits(text)?;
    }
    let [year, month, day, hour, minute, second] = numbers;
    seconds_since_1970(year, month, day, hour, minute, second)
}

/// The number `text` writes, if it is digits only.
fn digits(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The second since 1970-01-01 00:00:00 of a moment of the calendar from 1970 on. None of the
/// numbers may be negative.
fn seconds_since_1970(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
) -> Option<i64> {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_of_the_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    let real = year >= 1970
        && (1..=days_of_the_month).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60;
    real.then(|| {
        days_from_civil(year, month, day) * SECONDS_OF_A_DAY + hour * 3_600 + minute * 60 + second
    })
}

/// The days from 1970-01-01 to a date of the proleptic Gregorian calendar.
///
/// The arithmetic of "chrono-Compatible Low-Level Date Algorithms" by Howard Hinnant: days are
/// counted from 0000-03-01 in eras of 400 years, so that the leap day is the last day of a year.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The date `days` days after 1970-01-01, the other way round of [`days_from_civil`].
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days.saturating_add(719_468);
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// India, five and a half hours ahead all year.
    fn india(_: i64) -> Option<i64> {
        Some(5 * 3_600 + 1_800)
    }

    /// Newfoundland in winter, three and a half hours behind.
    fn newfoundland(_: i64) -> Option<i64> {
        Some(-(3 * 3_600 + 1_800))
    }

    /// Central Europe in 2026, with summer time from 29 March to 25 October, both at 01:00 UTC.
    fn central_europe(moment: i64) -> Option<i64> {
        let summer = seconds_since_1970(2026, 3, 29, 1, 0, 0).unwrap()
            ..seconds_since_1970(2026, 10, 25, 1, 0, 0).unwrap();
        Some(if summer.contains(&moment) {
            7_200
        } else {
            3_600
        })
    }

    /// A computer that cannot tell its time.
    fn unknown(_: i64) -> Option<i64> {
        None
    }

    fn english(zone: TimeZone) -> UiTexts {
        UiTexts::new(Language::En).unwrap().with_time_zone(zone)
    }

    fn german(zone: TimeZone) -> UiTexts {
        UiTexts::new(Language::De).unwrap().with_time_zone(zone)
    }

    #[test]
    fn a_run_easylabs_named_is_called_by_its_day_and_time() {
        let (en, de) = (english(world_time), german(world_time));
        for (run, in_english, in_german) in [
            (
                "run-20261223-015127",
                "Run of 23 Dec, 01:51",
                "Lauf vom 23.12., 01:51",
            ),
            (
                "run-20261223-015127-2",
                "Run of 23 Dec, 01:51 (2)",
                "Lauf vom 23.12., 01:51 (2)",
            ),
            (
                "run-20261223-015127-13",
                "Run of 23 Dec, 01:51 (13)",
                "Lauf vom 23.12., 01:51 (13)",
            ),
            (
                "run-20260103-000000",
                "Run of 3 Jan, 00:00",
                "Lauf vom 03.01., 00:00",
            ),
            (
                "run-20280229-235959",
                "Run of 29 Feb, 23:59",
                "Lauf vom 29.02., 23:59",
            ),
            (
                "run-20000229-120000",
                "Run of 29 Feb, 12:00",
                "Lauf vom 29.02., 12:00",
            ),
        ] {
            assert_eq!(en.run_name(run), in_english, "{run}");
            assert_eq!(de.run_name(run), in_german, "{run}");
        }
    }

    #[test]
    fn a_sentence_that_says_run_before_the_name_does_not_say_it_twice() {
        let (en, de) = (english(world_time), german(world_time));
        let run = "run-20261223-015127";
        for key in [
            "train.announce.started",
            "train.announce.resumed",
            "train.announce.finished",
            "train.announce.failed",
            "train.announce.paused",
            "train.announce.lost",
            "train_place.said.goes_on",
            "train_place.said.not_begun",
            "train_place.said.cleared",
            "train_place.said.not_connected",
            "train_place.said.connecting",
            "train_place.said.given_up",
            "train.confirm_free.scope_resume",
            "train.close.body_checkpoint",
            "train.close.body_no_checkpoint",
            "export.window.choose_folder",
            "free_profile.about_resume",
        ] {
            let said = |texts: &UiTexts| {
                let name = texts.run_in_sentence(run);
                texts.format(
                    key,
                    &[
                        ("run", &name),
                        ("step", "1"),
                        ("code", "X"),
                        ("project", "p"),
                        ("recipe", "r"),
                    ],
                )
            };
            let english = said(&en);
            assert!(
                english.contains("Run of 23 Dec, 01:51")
                    || english.contains("run of 23 Dec, 01:51"),
                "{key}: {english}"
            );
            let german = said(&de);
            assert!(
                german.contains("Lauf vom 23.12., 01:51")
                    || german.contains("Laufs vom 23.12., 01:51"),
                "{key}: {german}"
            );
        }
        let finished = |texts: &UiTexts| {
            let name = texts.run_in_sentence(run);
            texts.format("train.announce.finished", &[("run", &name), ("step", "3")])
        };
        assert_eq!(
            finished(&en),
            "Run of 23 Dec, 01:51 finished after 3 steps."
        );
        assert_eq!(
            finished(&de),
            "Lauf vom 23.12., 01:51 fertig nach 3 Schritten."
        );
        // Another name stays, so the sentence reads as before: "Run run-1".
        assert_eq!(en.run_in_sentence("run-1"), "run-1");
        assert_eq!(
            de.run_in_sentence("run-20261223-015127-2"),
            "vom 23.12., 01:51 (2)"
        );
    }

    #[test]
    fn every_other_name_stays_as_it_is() {
        let en = english(world_time);
        for run in [
            "",
            "run",
            "run-1",
            "my-run",
            "run-",
            "run-20261223",
            "run-20261223-",
            "run-20261223-0151",
            "run-2026122-015127",
            "run-202612233-015127",
            "run-20261223-015127a",
            "run-20261223-015127 ",
            "Run-20261223-015127",
            "run-20261223_015127",
            "group-20261223-015127",
            // Added numbers EasyLabs never writes.
            "run-20261223-015127-",
            "run-20261223-015127-0",
            "run-20261223-015127-1",
            "run-20261223-015127-02",
            "run-20261223-015127-2-3",
            "run-20261223-015127-two",
            // No moment of the calendar.
            "run-20261323-015127",
            "run-20260023-015127",
            "run-20261200-015127",
            "run-20260431-015127",
            "run-20260229-015127",
            "run-21000229-015127",
            "run-20261223-245127",
            "run-20261223-016027",
            "run-20261223-015160",
            "run-19691231-235959",
            // Only the digits of ASCII count: a letter where a date has its eight bytes, and
            // digits of another script.
            "run-202é223-015127",
            "run-２０261223-015127",
        ] {
            assert_eq!(en.run_name(run), run, "{run:?}");
        }
    }

    #[test]
    fn a_moment_is_written_as_people_write_a_date_and_a_time() {
        let (en, de) = (english(world_time), german(world_time));
        let moment = "2026-12-19T15:30:12Z";
        assert_eq!(en.moment(moment), "19 Dec 2026, 15:30");
        assert_eq!(de.moment(moment), "19.12.2026, 15:30");
        assert_eq!(de.moment("2027-03-05T07:08:00Z"), "05.03.2027, 07:08");
        for other in [
            "",
            "yesterday",
            "2026-12-19",
            "2026-12-19T15:30:12",
            "2026-12-19T15:30:12+01:00",
            "2026-12-19T15:30:12.5Z",
            "2026-12-19 15:30:12Z",
            "2026-12-19T15:30Z",
            "2026-13-19T15:30:12Z",
            "2026-02-29T00:00:00Z",
            "2026-12-19T24:00:00Z",
            "202é-12-19T15:30:12Z",
        ] {
            assert_eq!(en.moment(other), other, "{other:?}");
        }
    }

    #[test]
    fn the_time_of_the_computer_moves_over_the_end_of_a_day_a_month_and_a_year() {
        let new_year = "run-20261231-203000";
        assert_eq!(english(india).run_name(new_year), "Run of 1 Jan, 02:00");
        assert_eq!(german(india).run_name(new_year), "Lauf vom 01.01., 02:00");
        assert_eq!(
            english(india).moment("2026-12-31T20:30:00Z"),
            "1 Jan 2027, 02:00"
        );
        assert_eq!(
            english(newfoundland).moment("2027-01-01T01:00:00Z"),
            "31 Dec 2026, 21:30"
        );
        assert_eq!(
            german(india).moment("2028-02-28T23:00:00Z"),
            "29.02.2028, 04:30"
        );
        assert_eq!(
            german(newfoundland).moment("2028-03-01T00:00:00Z"),
            "29.02.2028, 20:30"
        );
    }

    #[test]
    fn each_moment_has_the_time_of_its_own_day_summer_or_winter() {
        let de = german(central_europe);
        for (utc, shown) in [
            ("2026-01-15T12:00:00Z", "15.01.2026, 13:00"),
            ("2026-07-15T12:00:00Z", "15.07.2026, 14:00"),
            ("2026-03-29T00:59:59Z", "29.03.2026, 01:59"),
            ("2026-03-29T01:00:00Z", "29.03.2026, 03:00"),
            ("2026-10-25T00:59:59Z", "25.10.2026, 02:59"),
            ("2026-10-25T01:00:00Z", "25.10.2026, 02:00"),
        ] {
            assert_eq!(de.moment(utc), shown, "{utc}");
        }
        assert_eq!(de.run_name("run-20260715-120000"), "Lauf vom 15.07., 14:00");
    }

    #[test]
    fn a_computer_that_cannot_tell_its_time_shows_world_time_and_says_so() {
        assert_eq!(
            english(unknown).run_name("run-20261223-015127-2"),
            "Run of 23 Dec, 01:51 UTC (2)"
        );
        assert_eq!(
            german(unknown).moment("2026-12-19T15:30:12Z"),
            "19.12.2026, 15:30 UTC"
        );
    }

    #[test]
    fn runs_of_one_minute_that_stand_together_get_their_seconds() {
        let runs = [
            "run-20261223-015127",
            "run-20261223-015143",
            "run-20261223-020000",
            "run-20261223-015127-2",
            "mine",
        ];
        assert_eq!(
            english(world_time).run_names(&runs),
            [
                "Run of 23 Dec, 01:51:27",
                "Run of 23 Dec, 01:51:43",
                "Run of 23 Dec, 02:00",
                "Run of 23 Dec, 01:51:27 (2)",
                "mine",
            ]
        );
        // The same run twice is one run, and runs of different minutes need no seconds.
        let apart = ["run-20261223-015127", "run-20261223-015127"];
        assert_eq!(
            german(world_time).run_names(&apart),
            ["Lauf vom 23.12., 01:51", "Lauf vom 23.12., 01:51"]
        );
        assert_eq!(
            german(world_time).run_names(&["run-20261223-015127", "run-20261223-015227"]),
            ["Lauf vom 23.12., 01:51", "Lauf vom 23.12., 01:52"]
        );
        assert!(english(world_time).run_names::<&str>(&[]).is_empty());
    }

    #[test]
    fn a_run_is_called_the_same_beside_its_list_as_in_it() {
        let en = english(world_time);
        let runs = [
            "run-20261223-015127",
            "run-20261223-015143",
            "run-20261223-020000",
            "mi\u{202e}ne",
        ];
        let mut list = ListedRuns::default();
        list.follow(runs.into_iter(), &en);
        assert_eq!(
            list.names(),
            [
                "Run of 23 Dec, 01:51:27",
                "Run of 23 Dec, 01:51:43",
                "Run of 23 Dec, 02:00",
                "mi[U+202E]ne",
            ]
        );
        for (run, name) in runs.iter().zip(list.names()) {
            assert_eq!(list.listed(run), Some(name.as_str()));
            assert_eq!(list.name(run, &en), *name);
        }
        let in_sentences = runs.map(|run| list.name_in_sentence(run, &en));
        assert_eq!(
            in_sentences,
            [
                "of 23 Dec, 01:51:27",
                "of 23 Dec, 01:51:43",
                "of 23 Dec, 02:00",
                "mi[U+202E]ne",
            ]
        );
        // One that is not in the list has only itself to be told apart from.
        let other = "run-20261223-015200";
        assert_eq!(list.listed(other), None);
        assert_eq!(list.name(other, &en), "Run of 23 Dec, 01:52");
        assert_eq!(list.name_in_sentence(other, &en), "of 23 Dec, 01:52");
        // Whatever asks about a run beside the list gets both names with it.
        let first = list.named(&RunId::new(runs[0]), &en);
        assert_eq!(first.name, "Run of 23 Dec, 01:51:27");
        assert_eq!(first.in_sentence, "of 23 Dec, 01:51:27");
        assert_eq!(first.run.as_str(), runs[0]);
    }

    #[test]
    fn a_run_that_stands_in_the_list_twice_is_still_one_run() {
        let en = english(world_time);
        let (run, other) = ("run-20261223-015127", "run-20261223-020000");
        let mut list = ListedRuns::default();
        // As the run that is computed, which the list may have already.
        list.follow([run, other, run].into_iter(), &en);
        assert_eq!(list.names().len(), 3);
        assert_eq!(list.name(run, &en), "Run of 23 Dec, 01:51");
        assert_eq!(list.name_in_sentence(run, &en), "of 23 Dec, 01:51");
        assert_eq!(list.name(other, &en), "Run of 23 Dec, 02:00");
    }

    #[test]
    fn the_names_of_a_list_are_made_again_only_for_another_list_or_language() {
        let (en, de) = (english(world_time), german(world_time));
        let runs = ["run-20261223-015127", "run-20261223-015143"];
        let mut list = ListedRuns::default();
        list.follow(runs.into_iter(), &en);
        let made = list.names().as_ptr();
        list.follow(runs.into_iter(), &en);
        assert_eq!(list.names().as_ptr(), made, "nothing changed");
        list.follow(runs.into_iter(), &de);
        assert_eq!(list.name(runs[0], &de), "Lauf vom 23.12., 01:51:27");
        // The other run of that minute is gone.
        list.follow(runs.into_iter().take(1), &de);
        assert_eq!(list.names(), ["Lauf vom 23.12., 01:51"]);
    }

    #[test]
    fn the_hour_the_clock_shows_twice_still_names_two_runs_apart() {
        // 00:30:12 and 01:30:12 UTC are both 02:30:12 in Central Europe on that day.
        let runs = ["run-20261025-003012", "run-20261025-013012"];
        assert_eq!(
            english(central_europe).run_names(&runs),
            [
                "Run of 25 Oct, 02:30:12 (00:30 UTC)",
                "Run of 25 Oct, 02:30:12 (01:30 UTC)",
            ]
        );
    }
}
