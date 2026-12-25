//! The last word of the window in the status bar: what it said last, for example that a graph is
//! saved or why an action cannot run. It goes once it concerns nobody any more: after the time
//! it takes to notice and to read it, with the next thing the person does, and with another
//! area. What still holds after that does not belong here: a card of the area says it, or a
//! notice, which stays until the person takes it away.

use easylabs_workbench::{ActionId, Area};

/// The seconds it takes to notice a message at the edge of the window and to look there.
const TO_NOTICE: f64 = 6.0;
/// The seconds for each character, enough to read slowly.
const PER_CHARACTER: f64 = 0.08;
/// The seconds a message stays after the pointer rested on it.
const AFTER_POINTER: f64 = 2.0;

/// The time as the window knows it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moment {
    /// The seconds on the clock of the window.
    pub(super) now: f64,
    /// Whether somebody is at the window: it has the focus of the system.
    pub(super) attended: bool,
}

#[derive(Debug)]
struct Said {
    text: String,
    /// When it was said, in seconds on the clock of the window.
    at: f64,
    /// When it goes, in seconds on the clock of the window.
    until: f64,
    seen: Seen,
    /// Whether the last frame showed it to somebody at the window.
    attended: bool,
    /// Whether the pointer rested on it in the last frame.
    under_pointer: bool,
}

/// Where a message was first seen: it goes with that area. That may be another one than it was
/// said in, because the step that says something may also lead somewhere else: "created and
/// opened" is read where the new project is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seen {
    /// Nowhere yet: it was said in this frame.
    NotYet,
    /// In this frame, which may still lead to another area.
    JustNow,
    /// Nowhere yet: it was said when its frame was drawn already. The next one shows it.
    Next,
    /// In this area.
    In(Area),
}

/// What the window said last, as long as it concerns somebody.
#[derive(Debug, Default)]
pub(super) struct LastWord {
    said: Option<Said>,
}

/// The seconds the message `text` stays.
fn time_for(text: &str) -> f64 {
    let characters = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
    TO_NOTICE + PER_CHARACTER * f64::from(characters)
}

/// Whether `action` only shows more of what is there or leads somewhere else, so that a message
/// from before may be what the person looks after. Another area has a rule of its own.
fn only_looks(action: ActionId) -> bool {
    matches!(
        action,
        ActionId::GoTo(_)
            | ActionId::OpenPalette
            | ActionId::OpenSettings
            | ActionId::OpenAbout
            | ActionId::OpenComponents
            | ActionId::OpenInspector
            | ActionId::OpenCanvasMenu
            | ActionId::CopyCommandLine
            | ActionId::FocusMove(_)
            | ActionId::Activate
            | ActionId::Back
            | ActionId::PanView(_)
            | ActionId::ZoomIn
            | ActionId::ZoomOut
            | ActionId::ZoomReset
            | ActionId::FitView
            | ActionId::NextProblem
            | ActionId::PreviousProblem
    )
}

impl LastWord {
    /// Says `text` at the time `now`. What was said before goes.
    pub(super) fn say(&mut self, text: String, now: f64) {
        self.said = Some(Said {
            until: now + time_for(&text),
            at: now,
            text,
            seen: Seen::NotYet,
            attended: false,
            under_pointer: false,
        });
    }

    /// The message that is shown.
    pub(super) fn text(&self) -> Option<&str> {
        self.said.as_ref().map(|said| said.text.as_str())
    }

    /// Whether it was said at the time `moment` or later.
    pub(super) fn said_since(&self, moment: f64) -> bool {
        self.said.as_ref().is_some_and(|said| said.at >= moment)
    }

    /// The pointer rests on the message: whoever reads it that way is not hurried.
    pub(super) fn is_under_pointer(&mut self) {
        if let Some(said) = &mut self.said {
            said.under_pointer = true;
        }
    }

    /// The person does `action`: what was said before concerns nobody any more. A message of
    /// this very step stays.
    pub(super) fn next_action(&mut self, action: ActionId) {
        if !only_looks(action) {
            let of_before = |said: &mut Said| matches!(said.seen, Seen::Next | Seen::In(_));
            self.said.take_if(of_before);
        }
    }

    /// Lets the message go before a frame of the area `area` is drawn, if it was first seen in
    /// another area or its time is over. Time counts from the first frame that shows the message to
    /// somebody at the window, and anew when they come back to it: a window that nobody is at, or
    /// that is minimized, may draw its next frame hours later. Without a `moment` it does not count
    /// at all.
    pub(super) fn let_go(&mut self, area: Area, moment: Option<Moment>) {
        self.said.take_if(|said| {
            match said.seen {
                Seen::NotYet => said.seen = Seen::JustNow,
                Seen::Next => said.seen = Seen::In(area),
                Seen::In(first) if first != area => return true,
                Seen::JustNow | Seen::In(_) => {}
            }
            let Some(Moment { now, attended }) = moment else {
                return false;
            };
            let under_pointer = std::mem::take(&mut said.under_pointer);
            let was_attended = std::mem::replace(&mut said.attended, attended);
            if !(was_attended && attended) {
                said.until = now + time_for(&said.text);
            } else if under_pointer {
                said.until = said.until.max(now + AFTER_POINTER);
            }
            now >= said.until
        });
    }

    /// The frame is over, and the window shows the area `area`.
    pub(super) fn frame_over(&mut self, area: Area) {
        if let Some(said) = &mut self.said {
            said.seen = match said.seen {
                Seen::NotYet => Seen::Next,
                Seen::JustNow => Seen::In(area),
                seen => seen,
            };
        }
    }

    /// The seconds after `moment` at which the message goes by itself. None without a message,
    /// and while nobody is at the window: whoever comes back wakes it.
    pub(super) fn goes_in(&self, moment: Moment) -> Option<f64> {
        let said = self.said.as_ref().filter(|_| moment.attended)?;
        Some((said.until - moment.now).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED: &str = "Graph saved.";

    fn at(now: f64) -> Option<Moment> {
        Some(Moment {
            now,
            attended: true,
        })
    }

    /// A message said and seen in the area Design at the time 100.
    fn said() -> LastWord {
        let mut last = LastWord::default();
        last.say(SAVED.to_owned(), 100.0);
        last.let_go(Area::Design, at(100.0));
        last.frame_over(Area::Design);
        last
    }

    #[test]
    fn a_message_goes_when_its_time_is_over_and_not_before() {
        let mut last = said();
        let time = time_for(SAVED);
        assert!(time > TO_NOTICE && time < time_for(&SAVED.repeat(9)));
        let begin = Moment {
            now: 100.0,
            attended: true,
        };
        let wait = last.goes_in(begin).unwrap();
        assert!((wait - time).abs() < 1e-6, "{wait} instead of {time}");
        last.let_go(Area::Design, at(100.0 + time - 0.1));
        assert_eq!(last.text(), Some(SAVED));
        last.let_go(Area::Design, at(100.0 + time));
        assert_eq!(last.text(), None);
        assert_eq!(last.goes_in(begin), None);
    }

    /// The time it was said stays, however much longer the message does.
    #[test]
    fn a_message_knows_whether_it_is_older_than_a_task() {
        let mut last = said();
        last.is_under_pointer();
        last.let_go(Area::Design, at(150.0));
        assert!(last.said_since(99.0));
        assert!(last.said_since(100.0));
        assert!(!last.said_since(100.1));
        assert!(!LastWord::default().said_since(0.0), "nothing was said");
    }

    #[test]
    fn without_a_clock_a_message_stays() {
        let mut last = said();
        last.let_go(Area::Design, None);
        assert_eq!(last.text(), Some(SAVED));
    }

    #[test]
    fn time_counts_only_while_somebody_is_at_the_window() {
        let mut last = said();
        let away = Moment {
            now: 5_000.0,
            attended: false,
        };
        last.let_go(Area::Design, Some(away));
        assert_eq!(
            last.goes_in(away),
            None,
            "nothing wakes the window meanwhile"
        );
        last.let_go(Area::Design, at(5_001.0));
        assert_eq!(last.text(), Some(SAVED));
        last.let_go(Area::Design, at(5_000.0 + time_for(SAVED)));
        assert_eq!(last.text(), Some(SAVED), "nobody was there at 5000");
        last.let_go(Area::Design, at(5_001.0 + time_for(SAVED)));
        assert_eq!(last.text(), None);
    }

    /// At rest a window that nobody is at draws no frame, and a minimized one draws none at all:
    /// the frame somebody comes back to may be hours after the message.
    #[test]
    fn the_first_frame_after_a_long_absence_still_shows_the_message() {
        let elsewhere = Moment {
            now: 100.0,
            attended: false,
        };
        let mut unattended = LastWord::default();
        unattended.say(SAVED.to_owned(), 100.0);
        unattended.let_go(Area::Design, Some(elsewhere));
        unattended.frame_over(Area::Design);

        let mut minimized = LastWord::default();
        minimized.say(SAVED.to_owned(), 100.0);

        let mut said_after_drawing = LastWord::default();
        said_after_drawing.say(SAVED.to_owned(), 100.0);
        said_after_drawing.frame_over(Area::Design);

        for mut last in [unattended, minimized, said_after_drawing] {
            last.let_go(Area::Design, at(5_000.0));
            assert_eq!(last.text(), Some(SAVED));
            last.frame_over(Area::Design);
            last.let_go(Area::Design, at(5_000.0 + time_for(SAVED) - 0.1));
            assert_eq!(last.text(), Some(SAVED), "time to read it begins now");
            last.let_go(Area::Design, at(5_000.0 + time_for(SAVED)));
            assert_eq!(last.text(), None);
        }
    }

    #[test]
    fn under_the_pointer_a_message_stays() {
        let mut last = said();
        for now in [200.0, 201.0, 300.0] {
            last.is_under_pointer();
            last.let_go(Area::Design, at(now));
            assert_eq!(last.text(), Some(SAVED), "{now}");
        }
        last.let_go(Area::Design, at(300.0 + AFTER_POINTER));
        assert_eq!(last.text(), None);
    }

    #[test]
    fn another_area_and_another_deed_end_a_message() {
        let mut last = said();
        last.let_go(Area::Train, at(100.5));
        assert_eq!(last.text(), None);

        let mut last = said();
        last.next_action(ActionId::ZoomIn);
        last.next_action(ActionId::GoTo(Area::Design));
        assert_eq!(last.text(), Some(SAVED));
        last.next_action(ActionId::Undo);
        assert_eq!(last.text(), None);
    }

    /// A frame that was drawn already says something, and before the next one is drawn the window
    /// is elsewhere: nobody could read it in the area that is left.
    #[test]
    fn a_message_goes_with_the_area_it_was_first_seen_in() {
        let mut last = LastWord::default();
        last.let_go(Area::Start, at(100.0));
        last.say(SAVED.to_owned(), 100.0);
        last.frame_over(Area::Start);
        last.let_go(Area::Design, at(100.1));
        assert_eq!(last.text(), Some(SAVED));
        last.frame_over(Area::Design);
        last.let_go(Area::Design, at(100.2));
        assert_eq!(last.text(), Some(SAVED));
        last.let_go(Area::Start, at(100.3));
        assert_eq!(last.text(), None);
    }

    /// The frame that shows a message may still lead to another area.
    #[test]
    fn a_message_goes_along_with_the_step_it_was_said_in() {
        let mut last = LastWord::default();
        last.say(SAVED.to_owned(), 100.0);
        last.let_go(Area::Start, at(100.0));
        last.frame_over(Area::Design);
        last.let_go(Area::Design, at(100.1));
        assert_eq!(last.text(), Some(SAVED));
        last.let_go(Area::Start, at(100.2));
        assert_eq!(last.text(), None);
    }

    /// What was said a moment ago is about the deed before, also if no frame showed it yet.
    #[test]
    fn another_deed_ends_a_message_nobody_saw_yet() {
        let mut last = LastWord::default();
        last.say(SAVED.to_owned(), 100.0);
        last.frame_over(Area::Design);
        last.next_action(ActionId::ZoomIn);
        assert_eq!(last.text(), Some(SAVED));
        last.next_action(ActionId::Undo);
        assert_eq!(last.text(), None);
    }

    /// The step that says something may run an action and lead to another area.
    #[test]
    fn a_message_of_the_same_step_stays() {
        let mut last = LastWord::default();
        last.say(SAVED.to_owned(), 100.0);
        last.next_action(ActionId::StartRun);
        last.let_go(Area::Train, at(100.0));
        last.frame_over(Area::Train);
        last.let_go(Area::Train, at(100.1));
        assert_eq!(last.text(), Some(SAVED));
    }
}
