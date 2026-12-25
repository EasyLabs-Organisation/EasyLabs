//! What a program with a window asks of macOS, and what a program that computes behind other
//! windows does: the languages of the person, a message without a window of its own
//! ([`show_message`]), no slowing down while something computes ([`Awake`]), a question before
//! the program ends ([`quit_through_the_window`]) and a menu in the language of the program.
//!
//! The calls go to CoreFoundation and to the runtime of Objective-C, both part of every macOS.
//! What needs a window asks for the class of the application by its name. A program without a
//! window has not loaded it, and then nothing happens.

use std::{
    ffi::{CStr, c_char, c_void},
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};

/// An object of Objective-C or CoreFoundation; null is none.
type Object = *mut c_void;
/// The name of a message, as the runtime knows it.
type Selector = *const c_void;
/// What answers the question whether the program may end.
type MayEnd = extern "C" fn(Object, Selector, Object) -> usize;

/// `kCFStringEncodingUTF8` of `CFString.h`.
const UTF8: u32 = 0x0800_0100;
/// `NSActivityUserInitiatedAllowingIdleSystemSleep` of `NSProcessInfo.h`: the program is not
/// slowed down and not ended for being out of sight, but the Mac may go to sleep.
const AT_WORK: u64 = 0x00EF_FFFF;
/// `NSTerminateCancel` and `NSTerminateNow` of `NSApplication.h`.
const NOT_NOW: usize = 0;
const AT_ONCE: usize = 1;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: Object);
    fn CFStringCreateWithBytes(
        allocator: Object,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        external: u8,
    ) -> Object;
    fn CFStringGetCString(string: Object, buffer: *mut c_char, bytes: isize, encoding: u32) -> u8;
    fn CFLocaleCopyPreferredLanguages() -> Object;
    fn CFArrayGetCount(array: Object) -> isize;
    fn CFArrayGetValueAtIndex(array: Object, index: isize) -> Object;
    fn CFUserNotificationDisplayAlert(
        timeout: f64,
        flags: usize,
        icon: Object,
        sound: Object,
        localization: Object,
        title: Object,
        text: Object,
        default_button: Object,
        alternate_button: Object,
        other_button: Object,
        answer: *mut usize,
    ) -> i32;
}

// Linked so that its classes are there: `NSProcessInfo`.
#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "objc", kind = "dylib")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Object;
    fn sel_registerName(name: *const c_char) -> Selector;
    /// Every message goes through it, called as a function of the type of that message.
    fn objc_msgSend();
    fn object_getClass(object: Object) -> Object;
    fn class_addMethod(class: Object, name: Selector, body: MayEnd, types: *const c_char) -> i8;
    fn objc_retain(object: Object) -> Object;
    fn objc_release(object: Object);
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
}

/// Sends the message `$name` to `$to`: `send!(to, "name:", (values: types) -> answer)`. Null as
/// `$to` answers null or zero and does nothing.
///
/// # Safety
///
/// The types have to be those of the message, and every object has to be alive.
macro_rules! send {
    ($to:expr, $name:literal $(, $value:expr => $type:ty)* ; $answer:ty) => {{
        let name = concat!($name, "\0");
        let selector = sel_registerName(name.as_ptr().cast::<c_char>());
        let message = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Object, Selector $(, $type)*) -> $answer,
        >(objc_msgSend);
        message($to, selector $(, $value)*)
    }};
}

/// A string of CoreFoundation, which every message takes as one of Foundation, too.
struct Text(Object);

impl Text {
    /// `text`; null if the system cannot make it.
    fn new(text: &str) -> Self {
        let length = isize::try_from(text.len()).unwrap_or(0);
        // SAFETY: the pointer leads to `length` bytes, which the call copies; the null pointer
        // asks for the usual allocator.
        Self(unsafe { CFStringCreateWithBytes(ptr::null_mut(), text.as_ptr(), length, UTF8, 0) })
    }
}

impl Drop for Text {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this value owns the string and is the last to use it.
            unsafe { CFRelease(self.0) };
        }
    }
}

/// Runs `body` with a place for the objects the system hands out only for the moment.
fn with_pool<T>(body: impl FnOnce() -> T) -> T {
    // SAFETY: the pool is closed on the thread that opened it, after everything `body` did. If
    // `body` panics, it stays open until the thread ends, which only keeps memory.
    let pool = unsafe { objc_autoreleasePoolPush() };
    let answer = body();
    // SAFETY: as above.
    unsafe { objc_autoreleasePoolPop(pool) };
    answer
}

/// The languages the person prefers, the one macOS speaks to them first, as tags like `de-DE`.
/// A program that was started from the Finder finds them nowhere else.
pub fn preferred_languages() -> Vec<String> {
    // SAFETY: the call takes nothing and hands over a list this function has to release.
    let list = unsafe { CFLocaleCopyPreferredLanguages() };
    if list.is_null() {
        return Vec::new();
    }
    // SAFETY: `list` is a list and alive until it is released below.
    let count = unsafe { CFArrayGetCount(list) };
    let languages = (0..count)
        .filter_map(|index| {
            let mut buffer = [0_u8; 128];
            // SAFETY: `index` lies in the list, whose entries are strings that live as long as
            // it does. The buffer has room for the bytes the call is told, and it ends what it
            // writes there with a zero.
            let written = unsafe {
                let entry = CFArrayGetValueAtIndex(list, index);
                CFStringGetCString(entry, buffer.as_mut_ptr().cast::<c_char>(), 128, UTF8)
            };
            if written == 0 {
                return None;
            }
            let text = CStr::from_bytes_until_nul(&buffer).ok()?;
            Some(text.to_str().ok()?.to_owned())
        })
        .collect();
    // SAFETY: the list was handed over above, and nothing of it is used any more.
    unsafe { CFRelease(list) };
    languages
}

/// Shows `text` under `title` in a message window of the system and returns once the person
/// closed it; `false` if none could be shown. Works from every thread, and in a program that has
/// no window of its own.
pub fn show_message(title: &str, text: &str) -> bool {
    let (title, text) = (Text::new(title), Text::new(text));
    let none = ptr::null_mut();
    let mut answer = 0_usize;
    // SAFETY: the two strings are alive, `answer` is a value of the type the call writes, and
    // every null pointer stands for something the message does not have. The time of zero means
    // that it stays, the flags of zero that it tells of a failure.
    let failed = unsafe {
        CFUserNotificationDisplayAlert(
            0.0,
            0,
            none,
            none,
            none,
            title.0,
            text.0,
            none,
            none,
            none,
            &raw mut answer,
        )
    };
    failed == 0
}

/// While it lives, macOS neither slows this program down because its window is out of sight
/// ("App Nap") nor ends it. The Mac may still go to sleep.
#[derive(Debug)]
pub struct Awake {
    /// What the system gave for it; null if it gave nothing.
    activity: Object,
}

// SAFETY: the object only stands for the wish and is handed back once. The system takes the wish
// and its end from every thread.
unsafe impl Send for Awake {}
// SAFETY: as above; nothing can be done with a shared one.
unsafe impl Sync for Awake {}

impl Awake {
    /// From now on, for the reason `why`, which the system shows to whoever looks into it.
    pub fn begin(why: &str) -> Self {
        let why = Text::new(why);
        // SAFETY: both messages exist since macOS 10.9 with these types, and the string is
        // alive. What comes back is kept beyond the pool by retaining it; null stays null.
        let activity = with_pool(|| unsafe {
            let class = objc_getClass(c"NSProcessInfo".as_ptr());
            let process = send!(class, "processInfo"; Object);
            objc_retain(send!(
                process,
                "beginActivityWithOptions:reason:",
                AT_WORK => u64,
                why.0 => Object;
                Object
            ))
        });
        Self { activity }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        if self.activity.is_null() {
            return;
        }
        // SAFETY: the object is the one the system gave for this wish, kept alive until here.
        with_pool(|| unsafe {
            let class = objc_getClass(c"NSProcessInfo".as_ptr());
            let process = send!(class, "processInfo"; Object);
            send!(process, "endActivity:", self.activity => Object; ());
            objc_release(self.activity);
        });
    }
}

/// Gives this program the name `name` in its menu ("Quit `name`"), where the name of its file
/// would stand otherwise. To be called at the start, before there is a window or a second thread.
pub fn name_program(name: &str) {
    let name = Text::new(name);
    // SAFETY: the message exists on every macOS with this type, and the string is alive; the
    // process copies it.
    with_pool(|| unsafe {
        let class = objc_getClass(c"NSProcessInfo".as_ptr());
        let process = send!(class, "processInfo"; Object);
        send!(process, "setProcessName:", name.0 => Object; ());
    });
}

/// Whether the program may end without a word when the person quits it.
static MAY_END: AtomicBool = AtomicBool::new(false);

/// Says whether the window would close now without a question. Until it is said, it would not.
pub fn may_end_at_once(may: bool) {
    MAY_END.store(may, Ordering::SeqCst);
}

/// Sends every way to quit the program through its window: Cmd+Q, "Quit" in the menu and in the
/// Dock, and the end of the session. The system would end the program on the spot; from now on it
/// does so only if [`may_end_at_once`] said that nothing would be asked, and otherwise the window
/// gets the wish to close, as from its red button.
///
/// To be called on the first thread once the window is open. `false` if there is no window
/// program, or if it answers that question already.
pub fn quit_through_the_window() -> bool {
    // SAFETY: the messages have these types on every macOS. The class gets a method it does not
    // have, with the type the system calls it by: an answer of the size of a pointer to one
    // object ("Q@:@"). The application gets its own delegate back at once, on the one thread that
    // hands out events, so that it looks again which questions the delegate answers.
    with_pool(|| unsafe {
        let application = application();
        let delegate = send!(application, "delegate"; Object);
        if delegate.is_null() {
            return false;
        }
        let question = sel_registerName(c"applicationShouldTerminate:".as_ptr());
        let class = object_getClass(delegate);
        if class_addMethod(class, question, may_end, c"Q@:@".as_ptr()) == 0 {
            return false;
        }
        send!(application, "setDelegate:", ptr::null_mut() => Object; ());
        send!(application, "setDelegate:", delegate => Object; ());
        true
    })
}

/// The application of this program; null for one without a window.
///
/// # Safety
///
/// Only on the first thread of the program.
unsafe fn application() -> Object {
    // SAFETY: the message exists on every macOS with this type; to a class that is not loaded,
    // which is null, it answers null.
    unsafe {
        let class = objc_getClass(c"NSApplication".as_ptr());
        send!(class, "sharedApplication"; Object)
    }
}

/// What the system asks before it ends the program, see [`quit_through_the_window`].
extern "C" fn may_end(_delegate: Object, _question: Selector, application: Object) -> usize {
    if MAY_END.load(Ordering::SeqCst) {
        return AT_ONCE;
    }
    // SAFETY: the system calls this on the first thread with the application, whose windows live
    // as long as the pool. Every message has this type on every macOS; the last one goes only to
    // a delegate that says it takes it.
    let asked = with_pool(|| unsafe {
        let takes_wishes = sel_registerName(c"windowShouldClose:".as_ptr());
        let windows = send!(application, "windows"; Object);
        let count = send!(windows, "count"; usize);
        let mut asked = false;
        for index in 0..count {
            let window = send!(windows, "objectAtIndex:", index => usize; Object);
            let delegate = send!(window, "delegate"; Object);
            if send!(delegate, "respondsToSelector:", takes_wishes => Selector; i8) == 0 {
                continue;
            }
            // A question in a window that is hidden or in the Dock would be seen by nobody.
            send!(application, "unhide:", ptr::null_mut() => Object; ());
            send!(application, "activateIgnoringOtherApps:", 1 => i8; ());
            if send!(window, "isMiniaturized"; i8) != 0 {
                send!(window, "deminiaturize:", ptr::null_mut() => Object; ());
            }
            send!(window, "makeKeyAndOrderFront:", ptr::null_mut() => Object; ());
            send!(delegate, "windowShouldClose:", window => Object; i8);
            asked = true;
        }
        asked
    });
    // Without a window there is nobody to ask.
    if asked { NOT_NOW } else { AT_ONCE }
}

/// The titles of the menu of the program, in the language it speaks.
#[derive(Debug, Clone, Copy)]
pub struct MenuTitles<'a> {
    /// Opens the window that says name and version.
    pub about: &'a str,
    /// Holds what other programs offer.
    pub services: &'a str,
    /// Hides the windows of the program.
    pub hide: &'a str,
    /// Hides those of all others.
    pub hide_others: &'a str,
    /// Shows all of them again.
    pub show_all: &'a str,
    /// Ends the program.
    pub quit: &'a str,
}

/// Writes `titles` into the menu of the program, which the system fills in English. To be called
/// on the first thread; nothing happens without such a menu.
pub fn name_menu(titles: &MenuTitles<'_>) {
    let by_action = [
        (c"orderFrontStandardAboutPanel:", titles.about),
        (c"hide:", titles.hide),
        (c"hideOtherApplications:", titles.hide_others),
        (c"unhideAllApplications:", titles.show_all),
        (c"terminate:", titles.quit),
    ];
    // SAFETY: the messages have these types on every macOS, and to null they answer null or
    // zero. The strings are alive, and the entries copy them.
    with_pool(|| unsafe {
        let bar = send!(application(), "mainMenu"; Object);
        if send!(bar, "numberOfItems"; isize) < 1 {
            return;
        }
        let first = send!(bar, "itemAtIndex:", 0 => isize; Object);
        let menu = send!(first, "submenu"; Object);
        for index in 0..send!(menu, "numberOfItems"; isize) {
            let entry = send!(menu, "itemAtIndex:", index => isize; Object);
            let action = send!(entry, "action"; Selector);
            let named = by_action
                .iter()
                .find(|(name, _)| sel_registerName(name.as_ptr()) == action);
            let title = match named {
                Some((_, title)) => *title,
                None if !send!(entry, "submenu"; Object).is_null() => titles.services,
                None => continue,
            };
            let title = Text::new(title);
            send!(entry, "setTitle:", title.0 => Object; ());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{Awake, MenuTitles, name_menu, preferred_languages, quit_through_the_window};

    #[test]
    fn the_languages_of_the_person_are_tags() {
        let languages = preferred_languages();
        let first = languages.first().expect("macOS always has a language");
        let main = first.split('-').next().unwrap();
        assert!(
            (2..=3).contains(&main.len()) && main.bytes().all(|byte| byte.is_ascii_lowercase()),
            "{languages:?}"
        );
    }

    #[test]
    fn staying_awake_begins_and_ends_on_any_thread() {
        let first = Awake::begin("a test");
        assert!(!first.activity.is_null());
        let second = std::thread::spawn(|| Awake::begin("a test"))
            .join()
            .unwrap();
        drop(first);
        std::thread::spawn(move || drop(second)).join().unwrap();
    }

    /// This test program has no window: it has not loaded the application at all.
    #[test]
    fn without_a_window_nothing_is_asked_and_nothing_named() {
        assert!(!quit_through_the_window());
        name_menu(&MenuTitles {
            about: "About",
            services: "Services",
            hide: "Hide",
            hide_others: "Hide Others",
            show_all: "Show All",
            quit: "Quit",
        });
    }
}
