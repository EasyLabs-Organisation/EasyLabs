//! With nobody at the computer, a window goes the way from the first start to a newer version by
//! itself. `tools/package/try-update.sh` rests on that, and on the names of the buttons.

mod common;
mod library_support;
mod self_update_support;
mod update_support;

/// The part of the program that does it. Only a build that tries out updates has it.
#[path = "../src/clicks.rs"]
mod clicks;

use clicks::{Clicks, FAILED, WAY};
use common::{VERSION, wait_until_idle};
use easylabs_i18n::Language;
use easylabs_update::{InstallError, Note};
use self_update_support::parts::Release;
use self_update_support::{Began, Home, Lab, NEWER};
use std::sync::{Arc, Mutex};

/// Has the window of `lab` go by itself; what it tells.
fn by_itself(lab: &Lab) -> Arc<Mutex<Vec<String>>> {
    let told = Arc::new(Mutex::new(Vec::new()));
    let lines = Arc::clone(&told);
    lab.harness.ctx.add_plugin(Clicks::new(move |line: &str| {
        lines.lock().unwrap().push(line.to_owned());
    }));
    told
}

#[test]
fn a_window_goes_from_its_first_start_to_the_newer_version_by_itself() {
    // Whatever language the computer speaks: the first button is a choice of the language.
    let mut lab = Home::new("clicks").open(|settings| settings.language = None);
    let told = by_itself(&lab);
    lab.wait_for_close();
    let pressed = WAY.map(|name| format!("presses “{name}”"));
    assert_eq!(*told.lock().unwrap(), pressed);
    assert!(lab.lets_close());
    let ended = lab.end();
    assert_eq!(ended.installed(), Release::new(NEWER).folder());
    assert_eq!(ended.opened(), [format!("easylabs-gui {NEWER}")]);
}

#[test]
fn a_window_that_opens_after_an_update_cut_short_says_so_and_presses_nothing() {
    let mut home = Home::new("clicks-note");
    let Began::Alone(_, note) = &mut home.began else {
        unreachable!();
    };
    *note = Some(Note::of(&InstallError::Interrupted));
    let mut lab = home.open(|settings| settings.language = Some(Language::En));
    let told = by_itself(&lab);
    for _ in 0..20 {
        lab.harness.step();
    }
    wait_until_idle(&mut lab.harness);
    let told = told.lock().unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    let says = format!("{FAILED} You still have {VERSION}.");
    assert!(told[0].contains(&says), "{told:?}");
}
