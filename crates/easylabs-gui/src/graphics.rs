//! What the window draws with.

use crate::LastMessage;
use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
use eframe::wgpu::{
    Adapter, Backend, Backends, Device, DeviceDescriptor, DeviceLostReason, DeviceType,
    MemoryHints, Surface,
};
use egui::{Context, Ui, ViewportId};
use std::env;
use std::ffi::OsString;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// In the environment of a start that follows one whose window could not be drawn: the ways to
/// draw it that failed, as [`name`] writes them, with commas between them.
const WITHOUT: &str = "EASYLABS_WINDOW_WITHOUT";

/// After so many pictures the window counts as open. A driver that breaks down with the first one
/// says nothing then; the fault comes with the next. An update waits just as long before it counts.
pub(crate) const FIRST_PICTURES: u64 = 2;

/// A way to draw the window: what draws, and the graphics interface it is reached through.
type Way = (DeviceType, Backend);

/// A real chip, of whatever kind, through DirectX 12.
const DIRECTX: Way = (DeviceType::Other, Backend::Dx12);

/// `options` with the graphics interface the window is to use: on Windows DirectX 12, where the
/// computer has it. `window` watches whether it can draw.
///
/// Left alone, Vulkan is taken there first. With the drivers of some graphics chips a window
/// drawn through it flickers while its content moves, for example while a person scrolls.
/// Windows puts its own screen together with DirectX, and windows drawn through DirectX 12 do
/// not flicker there.
///
/// The first start asks for nothing else. Even to look at another interface means to load its
/// driver, with everything other programs hang into it to draw over games or to record them. That
/// takes time, and a fault in there ends EasyLabs without a word. Only where DirectX 12 has no real
/// chip or cannot draw with it does [`WindowGraphics`] have a start follow that asks for every
/// interface.
///
/// Whoever sets `WGPU_BACKEND` chooses the interface themselves. Runs are not concerned: the
/// engine chooses for them.
///
/// On every system the window takes only the memory it needs ([`sparing`]).
pub fn window_graphics(
    mut options: WgpuConfiguration,
    window: &'static WindowGraphics,
) -> WgpuConfiguration {
    if let WgpuSetup::CreateNew(setup) = &mut options.wgpu_setup {
        let described = Arc::clone(&setup.device_descriptor);
        setup.device_descriptor = Arc::new(move |adapter| sparing(described(adapter)));
        if cfg!(windows) {
            window.prepare(setup, Start::after(failed_before(), Backends::from_env()));
        }
    }
    options
}

/// How many textures and buffers the window can have bound at once. It binds two for a texture, and
/// even a page full of pictures has a few hundred.
const BINDINGS: u32 = 50_000;

/// `device` with little memory set aside.
///
/// wgpu is made for games as well. Left alone it takes about two hundred megabytes with the first
/// picture and keeps them for what a game would load next, and it makes room for a million textures.
/// Many computers have a graphics chip without memory of its own: there all of that is missing for
/// the training. The window needs a few megabytes, and gets more as soon as it needs more.
fn sparing(mut device: DeviceDescriptor<'static>) -> DeviceDescriptor<'static> {
    device.memory_hints = MemoryHints::MemoryUsage;
    let bindings = &mut device.required_limits.max_non_sampler_bindings;
    *bindings = (*bindings).min(BINDINGS);
    device
}

/// The ways to draw the window that failed in the starts before this one.
fn failed_before() -> String {
    env::var(WITHOUT).unwrap_or_default()
}

/// What a start looks for to draw the window with.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Start {
    /// A real chip through DirectX 12, and nothing else.
    DirectX,
    /// The best of all that wgpu lists, and what `failed` before only where there is nothing else.
    Best { failed: String },
}

impl Start {
    /// What the start after those that `failed` looks for, where the person `chose` interfaces
    /// with `WGPU_BACKEND` or left that to EasyLabs.
    fn after(failed: String, chosen: Option<Backends>) -> Self {
        if failed.is_empty() && chosen.is_none() {
            Self::DirectX
        } else {
            Self::Best { failed }
        }
    }
}

/// Watches how the window gets its connection to the graphics chip.
///
/// A computer can offer DirectX 12 and still not draw a window through it: some screens of remote
/// and of virtual computers, or a damaged driver. The chip of an older computer may not be reached
/// through it at all, and there Vulkan or OpenGL can fail in the same way. That shows only when the
/// window opens or paints its first pictures, as a fault that ends the program. Then the program
/// starts itself once more and leaves out what failed; the person sees hardly more of it than a
/// window that comes a little later. Every way to draw gets one start, at last a program that acts
/// like a chip. Only when that fails too is there something to tell.
#[derive(Debug, Default)]
pub struct WindowGraphics {
    connecting: AtomicBool,
    /// What the next start leaves out, if a fault now comes from the graphics and something is
    /// left to try.
    next_without: Mutex<Option<String>>,
    /// What the next start is told instead of the arguments of this one, if anything.
    next_arguments: Mutex<Option<Vec<OsString>>>,
    /// What the driver said when it gave up the device that draws the window.
    lost: Mutex<Option<String>>,
}

impl WindowGraphics {
    /// Nothing is connected yet.
    pub const fn new() -> Self {
        Self {
            connecting: AtomicBool::new(false),
            next_without: Mutex::new(None),
            next_arguments: Mutex::new(None),
            lost: Mutex::new(None),
        }
    }

    /// Whether the person made this start. Otherwise it follows one whose window could not be
    /// drawn, and what that one said was read already.
    pub fn first_start() -> bool {
        failed_before().is_empty()
    }

    /// To be called right before the window opens.
    pub fn connecting(&self) {
        self.connecting.store(true, Ordering::SeqCst);
    }

    /// To be called when the window is there, with the `context` it is drawn from.
    ///
    /// A fault still comes from the graphics while the first pictures are painted. A fault while
    /// the window is made or while a picture of it is put together does not: EasyLabs did that.
    pub fn connected(&'static self, context: &Context) {
        self.connecting.store(false, Ordering::SeqCst);
        let without = self.next_without().take();
        context.on_begin_pass(
            "easylabs_window_graphics",
            Arc::new(move |_: &mut Ui| *self.next_without() = None),
        );
        context.on_end_pass(
            "easylabs_window_graphics",
            Arc::new(move |ui: &mut Ui| {
                let painted = ui.ctx().cumulative_frame_nr_for(ViewportId::ROOT);
                if painted < FIRST_PICTURES {
                    *self.next_without() = without.clone();
                }
            }),
        );
    }

    /// To be called with the `device` that draws the window, once that is there.
    ///
    /// Its driver can fail while the window is open, or the system restarts it, for example because
    /// a training kept the card busy for too long. The next picture ends the program then, with a
    /// fault that does not tell why; [`Self::message_of`] does.
    pub fn watch(&'static self, device: &Device) {
        device.set_device_lost_callback(move |reason, said| self.lose(reason, said));
    }

    /// The driver gave up the device that draws the window, and `said` why.
    fn lose(&self, reason: DeviceLostReason, said: String) {
        // The other reason is a device the program gave back itself.
        if reason == DeviceLostReason::Unknown {
            *lock(&self.lost) = Some(said);
        }
    }

    /// What the person reads about `fault`, which ended the program.
    ///
    /// Until the window is there, only the way to it can have failed, and then the person needs what
    /// helps a window that does not open. The message about a fault speaks of changes that are lost
    /// and of a run that stopped; there are none yet. It also says that EasyLabs is to blame, which
    /// is wrong once the driver has failed.
    pub fn message_of(&self, fault: &LastMessage) -> LastMessage {
        if self.connecting.load(Ordering::SeqCst) {
            return fault.as_window_not_opened();
        }
        match lock(&self.lost).as_deref() {
            Some(said) => fault.as_graphics_lost(said),
            None => fault.clone(),
        }
    }

    /// Has a start that follows this one ([`Self::start_again`]) get `arguments` instead of those
    /// of this one: what its window is to say, and only this start knows.
    pub fn tell_next(&self, arguments: Vec<OsString>) {
        *lock(&self.next_arguments) = Some(arguments);
    }

    /// Starts the program once more, if a fault now comes from the graphics and there is another
    /// way to draw the window. Returns that start if it worked; this one should end then.
    pub fn start_again(&self) -> Option<Child> {
        let without = self.next_without().take()?;
        let program = env::current_exe().ok()?;
        self.next_start(&program, &without).spawn().ok()
    }

    /// The start of `program` that follows this one and leaves out the ways `without`.
    fn next_start(&self, program: &Path, without: &str) -> Command {
        let told = lock(&self.next_arguments).clone();
        let mut next = Command::new(program);
        next.args(told.unwrap_or_else(|| env::args_os().skip(1).collect()))
            .env(WITHOUT, without);
        next
    }

    /// Has `setup` ask for what `start` looks for, and draw with what [`Self::take`] finds.
    fn prepare(&'static self, setup: &mut WgpuSetupCreateNew, start: Start) {
        if start == Start::DirectX {
            // wgpu loads the driver of an interface only if it is asked for.
            setup.instance_descriptor.backends = Backends::DX12;
            // Noted before anything is loaded: on a computer without DirectX 12 wgpu gives up
            // before there is anything to take.
            *self.next_without() = Some(name(DIRECTX));
        }
        setup.native_adapter_selector = Some(Arc::new(
            move |adapters: &[Adapter], surface: Option<&Surface<'_>>| {
                self.adapter(adapters, surface, &start)
            },
        ));
    }

    /// The adapter of `adapters` that `start` draws the window with, if one of them is what it
    /// looks for and can draw on `surface`.
    fn adapter(
        &self,
        adapters: &[Adapter],
        surface: Option<&Surface<'_>>,
        start: &Start,
    ) -> Result<Adapter, String> {
        let able: Vec<&Adapter> = adapters
            .iter()
            .filter(|adapter| surface.is_none_or(|surface| adapter.is_surface_supported(surface)))
            .collect();
        let ways: Vec<Way> = able
            .iter()
            .map(|adapter| adapter.get_info())
            .map(|about| (about.device_type, about.backend))
            .collect();
        self.take(&ways, start)
            .map(|place| able[place].clone())
            .ok_or_else(|| "no graphics interface of this computer can draw the window".to_owned())
    }

    /// The place in `ways` of the one that `start` draws the window with. Whether it can shows only
    /// later, so this notes what the next start would leave out.
    fn take(&self, ways: &[Way], start: &Start) -> Option<usize> {
        let failed = match start {
            // `prepare` noted that already. A program that only acts like a chip is not taken: the
            // next start may find a real one through another interface.
            Start::DirectX => {
                return ways
                    .iter()
                    .position(|(device, _)| *device != DeviceType::Cpu);
            }
            Start::Best { failed } => failed,
        };
        let (place, without) = choose(ways, failed)?;
        *self.next_without() = without;
        Some(place)
    }

    fn next_without(&self) -> MutexGuard<'_, Option<String>> {
        lock(&self.next_without)
    }
}

/// Locks `note`, also after a fault on another thread: each change is a single step.
fn lock<T>(note: &Mutex<T>) -> MutexGuard<'_, T> {
    note.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The place in `ways` of the one the window is drawn with, and what the next start leaves out if
/// this one fails as well: one more than `failed`, or nothing if every way was tried then. That
/// is why the starts come to an end.
fn choose(ways: &[Way], failed: &str) -> Option<(usize, Option<String>)> {
    let (place, taken) = ways
        .iter()
        .enumerate()
        .min_by_key(|(_, way)| rank(**way, failed))?;
    let without = match failed {
        "" => name(*taken),
        failed => format!("{failed},{}", name(*taken)),
    };
    let another = ways.iter().any(|way| !left_out(*way, &without));
    Some((place, another.then_some(without)))
}

/// The place of a way in the order of choice; the smallest is taken, and the first of equal ones.
/// Windows lists the chip that drives the main screen first, so a computer with two of them draws
/// its window there and leaves the other one to the runs.
fn rank(way: Way, failed: &str) -> (bool, bool, u8) {
    let (device, interface) = way;
    let interface = match interface {
        Backend::Dx12 => 0,
        Backend::Vulkan => 1,
        Backend::Gl => 2,
        _ => 3,
    };
    // A program that only acts like a graphics chip draws slowly: any real one goes first.
    (left_out(way, failed), device == DeviceType::Cpu, interface)
}

/// Whether `way` is one of those that `failed`.
fn left_out(way: Way, failed: &str) -> bool {
    let name = name(way);
    failed.split(',').any(|one| one == name)
}

/// The name of a way: that of the interface, as `WGPU_BACKEND` writes it, and a mark for a program
/// that only acts like a graphics chip. DirectX 12 has both, and one can draw where the other fails.
fn name((device, interface): Way) -> String {
    let mark = if device == DeviceType::Cpu {
        "-software"
    } else {
        ""
    };
    format!("{interface}{mark}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GuiError;
    use easylabs_i18n::Language;
    use std::ffi::OsStr;

    /// The message about a fault in a window that was open speaks of lost changes and of a run that
    /// stopped. Before there is a window, what helps is another driver.
    #[test]
    fn a_fault_before_the_window_is_there_says_what_helps_a_window_that_does_not_open() {
        static WINDOW: WindowGraphics = WindowGraphics::new();
        let fault = LastMessage::from(&GuiError::Fault {
            detail: "wgpu error: Invalid surface".to_owned(),
        });
        assert_eq!(WINDOW.message_of(&fault), fault, "no window was opened yet");

        WINDOW.connecting();
        let told = WINDOW.message_of(&fault);
        assert_eq!(told.code(), "EL-GUI-015");
        for (language, help) in [(Language::En, "driver"), (Language::De, "Treiber")] {
            let text = told.text(language);
            assert!(text.contains(help), "{text}");
            assert!(text.contains("wgpu error: Invalid surface"), "{text}");
        }

        WINDOW.connected(&Context::default());
        assert_eq!(WINDOW.message_of(&fault), fault, "the window was there");
    }

    /// A training can keep the graphics card busy for so long that the system restarts its driver.
    /// The next picture then ends the program, but not through a fault in EasyLabs.
    #[test]
    fn a_driver_that_fails_while_the_window_is_open_is_named() {
        static WINDOW: WindowGraphics = WindowGraphics::new();
        let fault = LastMessage::from(&GuiError::Fault {
            detail: "Failed to create staging buffer".to_owned(),
        });
        WINDOW.connecting();
        WINDOW.connected(&Context::default());
        WINDOW.lose(DeviceLostReason::Destroyed, String::new());
        assert_eq!(WINDOW.message_of(&fault), fault, "EasyLabs gave it back");

        WINDOW.lose(DeviceLostReason::Unknown, "Device is lost".to_owned());
        let told = WINDOW.message_of(&fault);
        assert_eq!(told.code(), "EL-GUI-018");
        let text = told.text(Language::En);
        for detail in ["Device is lost", "Failed to create staging buffer"] {
            assert!(text.contains(detail), "{text}");
        }
    }

    /// What the window sets aside is missing for the training where the graphics chip has no memory
    /// of its own.
    #[test]
    fn the_window_sets_little_memory_aside() {
        let device = sparing(DeviceDescriptor::default());
        assert!(matches!(device.memory_hints, MemoryHints::MemoryUsage));
        assert_eq!(device.required_limits.max_non_sampler_bindings, BINDINGS);

        // A chip that has room for less keeps its own limit.
        let mut little = DeviceDescriptor::default();
        little.required_limits.max_non_sampler_bindings = 8;
        let limits = sparing(little).required_limits;
        assert_eq!(limits.max_non_sampler_bindings, 8);
    }

    #[test]
    fn directx_goes_first_and_a_real_chip_before_a_program_that_acts_like_one() {
        let order = [
            (DeviceType::IntegratedGpu, Backend::Dx12),
            (DeviceType::DiscreteGpu, Backend::Vulkan),
            (DeviceType::Other, Backend::Gl),
            (DeviceType::Cpu, Backend::Dx12),
            (DeviceType::Cpu, Backend::Vulkan),
        ];
        let ranks = order.map(|way| rank(way, ""));
        assert!(ranks.is_sorted(), "{ranks:?}");
        assert_eq!(
            rank((DeviceType::IntegratedGpu, Backend::Dx12), ""),
            rank((DeviceType::DiscreteGpu, Backend::Dx12), ""),
            "of two chips the one Windows lists first is taken"
        );
    }

    /// The chip that failed comes last, also after the program that draws through DirectX 12
    /// without a chip.
    #[test]
    fn where_directx_could_not_draw_the_window_anything_else_goes_first() {
        let order = [
            (DeviceType::DiscreteGpu, Backend::Vulkan),
            (DeviceType::IntegratedGpu, Backend::Gl),
            (DeviceType::Cpu, Backend::Dx12),
            (DeviceType::Cpu, Backend::Vulkan),
            (DeviceType::DiscreteGpu, Backend::Dx12),
        ];
        let ranks = order.map(|way| rank(way, "dx12"));
        assert!(ranks.is_sorted(), "{ranks:?}");
    }

    /// What the start after those that `failed` looks for, and the interfaces wgpu is asked for:
    /// it loads the drivers of no others. `window` is made ready for it, as [`window_graphics`] does
    /// on Windows. `chosen` is what the person names in `WGPU_BACKEND`.
    fn ready(
        window: &'static WindowGraphics,
        failed: &str,
        chosen: Option<Backends>,
    ) -> (Start, Backends) {
        let mut setup = WgpuSetupCreateNew::without_display_handle();
        setup.instance_descriptor.backends = chosen.unwrap_or(Backends::all());
        let start = Start::after(failed.to_owned(), chosen);
        window.prepare(&mut setup, start.clone());
        (start, setup.instance_descriptor.backends)
    }

    #[test]
    fn the_first_start_loads_no_driver_but_that_of_directx() {
        let asked = |failed: &str, chosen: Option<Backends>| {
            let window: &'static WindowGraphics = Box::leak(Box::new(WindowGraphics::new()));
            ready(window, failed, chosen).1
        };
        assert_eq!(asked("", None), Backends::DX12);
        assert_eq!(asked("dx12", None), Backends::all());
        // `WGPU_BACKEND` names what the person wants, and all of it.
        for chosen in [Backends::VULKAN, Backends::DX12 | Backends::GL] {
            assert_eq!(asked("", Some(chosen)), chosen);
            assert_eq!(asked("dx12", Some(chosen)), chosen);
        }
    }

    /// What the starts of the program draw with, one after the other, on a computer that has `ways`
    /// to draw a window and fails with every one of them; `None` for a start that finds nothing it
    /// looks for. `chosen` is what the person names in `WGPU_BACKEND`.
    fn starts(ways: &[Way], chosen: Option<Backends>) -> Vec<Option<Way>> {
        let mut taken = Vec::new();
        let mut failed = String::new();
        // So many starts are enough to see that they do not end.
        while taken.len() < ways.len() + 3 {
            let window: &'static WindowGraphics = Box::leak(Box::new(WindowGraphics::new()));
            let (start, asked) = ready(window, &failed, chosen);
            // wgpu lists only what it is asked for.
            let listed: Vec<Way> = ways
                .iter()
                .copied()
                .filter(|(_, interface)| asked.contains(Backends::from(*interface)))
                .collect();
            taken.push(window.take(&listed, &start).map(|place| listed[place]));
            let Some(without) = window.next_without().take() else {
                break;
            };
            failed = without;
        }
        taken
    }

    #[test]
    fn every_way_to_draw_the_window_gets_one_start_and_then_the_starts_end() {
        let directx = (DeviceType::IntegratedGpu, Backend::Dx12);
        let vulkan = (DeviceType::IntegratedGpu, Backend::Vulkan);
        let opengl = (DeviceType::IntegratedGpu, Backend::Gl);
        let software = (DeviceType::Cpu, Backend::Dx12);
        let every_way = [vulkan, directx, software, opengl];
        let in_order = [directx, vulkan, opengl, software].map(Some);
        assert_eq!(starts(&every_way, None), in_order);
        // The chip of an older computer is not reached through DirectX 12. The first start finds
        // only the slow program that acts like one and leaves it alone: the next finds the chip.
        assert_eq!(
            starts(&[software, opengl, vulkan], None),
            [None, Some(vulkan), Some(opengl), Some(software)]
        );
        assert_eq!(
            starts(&[software], None),
            [None, Some(software)],
            "no chip at all"
        );
        assert_eq!(starts(&[], None), [None::<Way>; 2], "nothing at all");
    }

    /// Whoever names the interfaces with `WGPU_BACKEND` gets them from the first start on.
    #[test]
    fn an_interface_the_person_chose_is_taken_at_once() {
        let directx = (DeviceType::IntegratedGpu, Backend::Dx12);
        let opengl = (DeviceType::IntegratedGpu, Backend::Gl);
        let software = (DeviceType::Cpu, Backend::Dx12);
        let ways = [software, opengl, directx];
        let named = |chosen: Backends| starts(&ways, Some(chosen));
        assert_eq!(named(Backends::GL), [Some(opengl)]);
        assert_eq!(named(Backends::DX12), [Some(directx), Some(software)]);
        assert_eq!(
            named(Backends::DX12 | Backends::GL),
            [directx, opengl, software].map(Some)
        );
        assert_eq!(named(Backends::VULKAN), [None::<Way>]);
        assert_eq!(
            starts(&[software], Some(Backends::DX12)),
            [Some(software)],
            "nothing else is there"
        );
    }

    #[test]
    fn the_program_starts_once_more_only_while_its_window_opens() {
        static WINDOW: WindowGraphics = WindowGraphics::new();
        let ways = [
            (DeviceType::IntegratedGpu, Backend::Dx12),
            (DeviceType::Cpu, Backend::Dx12),
        ];
        // Where DirectX 12 is missing, wgpu gives up before there is anything to choose from.
        let (first, _) = ready(&WINDOW, "", None);
        WINDOW.connecting();
        assert_eq!(WINDOW.next_without().as_deref(), Some("dx12"));
        assert_eq!(WINDOW.take(&ways, &first), Some(0));
        assert_eq!(WINDOW.next_without().as_deref(), Some("dx12"));
        WINDOW.connected(&Context::default());
        assert_eq!(*WINDOW.next_without(), None, "what follows is EasyLabs");

        let (next, _) = ready(&WINDOW, "dx12", None);
        WINDOW.connecting();
        assert_eq!(*WINDOW.next_without(), None, "nothing was tried");
        assert_eq!(WINDOW.take(&ways, &next), Some(1));
        assert_eq!(*WINDOW.next_without(), None, "that was the last way");
    }

    /// What the window of a start is to say, the next one says in its place. Nobody else knows any
    /// more that an update was cut short, once this start has put its files back.
    #[test]
    fn the_next_start_is_told_what_this_one_knows() {
        let window = WindowGraphics::new();
        let told = || -> Vec<OsString> {
            let next = window.next_start(Path::new("easylabs-gui"), "dx12");
            let left_out = next
                .get_envs()
                .find(|(name, _)| *name == OsStr::new(WITHOUT));
            assert_eq!(
                left_out.and_then(|(_, ways)| ways),
                Some(OsStr::new("dx12"))
            );
            next.get_args().map(OsStr::to_owned).collect()
        };
        let of_this_one: Vec<OsString> = env::args_os().skip(1).collect();
        assert_eq!(told(), of_this_one);
        let note = ["--update-note", "EL-UPDATE-080"].map(OsString::from);
        window.tell_next(note.to_vec());
        assert_eq!(told(), note);
    }

    /// A damaged driver can take the window and break down with the first picture. That shows only
    /// when the second one is painted. What fails while a picture is made is EasyLabs itself.
    #[test]
    fn the_window_is_open_only_once_its_first_pictures_were_painted() {
        static WINDOW: WindowGraphics = WindowGraphics::new();
        let ways = [
            (DeviceType::IntegratedGpu, Backend::Dx12),
            (DeviceType::IntegratedGpu, Backend::Vulkan),
        ];
        let context = Context::default();
        let (start, _) = ready(&WINDOW, "", None);
        WINDOW.connecting();
        assert_eq!(WINDOW.take(&ways, &start), Some(0));
        WINDOW.connected(&context);
        for (picture, while_painted) in [(1, Some("dx12")), (2, Some("dx12")), (3, None)] {
            let output = context.run_ui(egui::RawInput::default(), |_| {
                assert_eq!(*WINDOW.next_without(), None, "picture {picture} is made");
            });
            output.drop_without_applying_deltas();
            let without = WINDOW.next_without().clone();
            assert_eq!(without.as_deref(), while_painted, "picture {picture}");
        }
    }

    #[test]
    fn only_on_windows_does_easylabs_choose() {
        static WINDOW: WindowGraphics = WindowGraphics::new();
        let setup = |options: WgpuConfiguration| match options.wgpu_setup {
            WgpuSetup::CreateNew(setup) => setup,
            WgpuSetup::Existing(_) => {
                panic!("the window makes its own connection to the graphics chip")
            }
        };
        let before = setup(WgpuConfiguration::default());
        let after = setup(window_graphics(WgpuConfiguration::default(), &WINDOW));
        assert_eq!(after.native_adapter_selector.is_some(), cfg!(windows));
        if !cfg!(windows) {
            let asked = after.instance_descriptor.backends;
            assert_eq!(asked, before.instance_descriptor.backends);
            assert_eq!(*WINDOW.next_without(), None);
        }
    }
}
