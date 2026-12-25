//! Helpers for tests of interfaces drawn with this kit (feature `testing`).
//!
//! They run without a window through `egui_kittest`. Like every test helper they stop the
//! test with a message when a check fails.

use crate::{ThemeSettings, apply_theme_settings};
use easylabs_theme::{DesignTokens, Scale, ThemeKind};
use egui::accesskit::Role;
use egui::mutex::RwLock;
use egui::{Rect, TexturesDelta, Ui, Vec2, ViewportId};
use egui_kittest::kittest::Queryable as _;
use egui_kittest::wgpu::{WgpuTestRenderer, create_render_state};
use egui_kittest::{Harness, LazyRenderer, SnapshotOptions, SnapshotResult, TestRenderer};
use egui_wgpu::{RenderState, Renderer, RendererOptions, WgpuSetup, wgpu};
use image::RgbaImage;
use std::fs;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

mod drawn;

pub use drawn::{DrawnRow, drawn_rows, rows_on_each_other};

/// `kind` at `scale` with motion reduced, as tests want it: no animation, no blinking.
pub fn test_settings(kind: ThemeKind, scale: Scale) -> ThemeSettings {
    ThemeSettings {
        reduce_motion: true,
        ..ThemeSettings::new(kind, scale)
    }
}

/// A harness of `size` that draws `app` with `state`, in the built-in design values as
/// `kind` at `scale` (see [`test_settings`]). The theme is in place before the first frame.
#[track_caller]
pub fn harness_with_theme<'a, S>(
    kind: ThemeKind,
    scale: Scale,
    size: impl Into<Vec2>,
    state: S,
    app: impl FnMut(&mut Ui, &mut S) + 'a,
) -> Harness<'a, S> {
    harness_with_settings(test_settings(kind, scale), size, state, app)
}

/// Like [`harness_with_theme`], with every setting given.
#[track_caller]
pub fn harness_with_settings<'a, S>(
    settings: ThemeSettings,
    size: impl Into<Vec2>,
    state: S,
    app: impl FnMut(&mut Ui, &mut S) + 'a,
) -> Harness<'a, S> {
    let tokens = match DesignTokens::builtin() {
        Ok(tokens) => tokens,
        Err(error) => panic!("the built-in design values do not load: {error}"),
    };
    Harness::builder()
        .with_size(size)
        .renderer(renderer())
        .with_context_setup(move |ctx| {
            apply_theme_settings(ctx, &tokens, &settings);
        })
        .build_ui_state(app, state)
}

/// The renderer for every harness of a test program that takes pictures; pass it to
/// [`egui_kittest::HarnessBuilder::renderer`]. The helpers of this module already do.
///
/// It draws with the software renderer of the system (on Windows WARP, the "Microsoft Basic
/// Render Driver"), never with a graphics card: graphics cards and their drivers smooth the
/// edges of letters and round corners each a little differently, and the stored pictures were
/// drawn by the software renderer. The backends and their options are fixed (see
/// [`software_setup`]) and not read from the environment (`WGPU_BACKEND` and the like), so
/// that a variable of one computer cannot pick another way. Its texture format and options are
/// those of the default renderer of `egui_kittest`. It differs from that renderer in two more
/// ways:
///
/// - One harness at a time talks to the graphics driver: to open its device, to upload
///   textures, to draw and to close. The software adapter of Windows and its shader compiler
///   are not safe when several threads do that at once, even each on a device of its own: tests
///   that took pictures in parallel ended with an access violation inside the driver, or with
///   the debug layer of Direct3D finding a broken reference count. Only the driver calls wait
///   for each other; the tests around them still run in parallel.
/// - One instance and adapter for the whole test program, and a small device for each
///   harness. The default opens a whole instance for each harness (every backend, every
///   adapter) and a device sized for a game: room for a million bindings and memory blocks of a
///   hundred megabytes. On a software adapter that is several hundred megabytes of main memory
///   per harness, and short of memory the driver crashes as well. Each harness here gets a
///   device sized for a few small pictures (see [`BINDINGS_PER_DEVICE`]).
///
/// Like the default it opens nothing before the first picture.
pub fn renderer() -> LazyRenderer {
    LazyRenderer::new(|| {
        let _driver = driver();
        OneAtATime {
            renderer: Some(harness_renderer()),
        }
    })
}

/// How many textures and buffers the shaders of one test device can bind at most; the
/// default of a million sets aside about two hundred megabytes on a software adapter. egui
/// binds two per texture it draws, and a test window draws a handful. More than this ends
/// the test with an error of wgpu, never with a wrong picture.
pub const BINDINGS_PER_DEVICE: u32 = 10_000;

/// The instance and adapter all pictures of the test program are drawn with, chosen at the
/// first picture and kept until the program ends.
static SHARED_ADAPTER: OnceLock<SharedAdapter> = OnceLock::new();

/// Held while a harness talks to the graphics driver.
static DRIVER: Mutex<()> = Mutex::new(());

/// Waits until no other harness talks to the graphics driver.
fn driver() -> MutexGuard<'static, ()> {
    DRIVER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The renderer of one harness, which talks to the driver only while no other one does.
struct OneAtATime {
    /// Taken out when the harness is dropped, to close the device under the lock.
    renderer: Option<WgpuTestRenderer>,
}

impl TestRenderer for OneAtATime {
    fn handle_delta(&mut self, delta: &mut TexturesDelta) {
        let _driver = driver();
        if let Some(renderer) = &mut self.renderer {
            renderer.handle_delta(delta);
        }
    }

    fn render(
        &mut self,
        ctx: &egui::Context,
        output: &egui::FullOutput,
    ) -> Result<RgbaImage, String> {
        let _driver = driver();
        match &mut self.renderer {
            Some(renderer) => renderer.render(ctx, output),
            None => Err(String::from("the renderer of this harness is closed")),
        }
    }
}

impl Drop for OneAtATime {
    fn drop(&mut self) {
        let _driver = driver();
        drop(self.renderer.take());
    }
}

/// Asks an adapter for a device.
type DeviceDescriptor =
    Arc<dyn Fn(&wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> + Send + Sync>;

/// What the default renderer of `egui_kittest` would choose, without its device.
struct SharedAdapter {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    available_adapters: Vec<wgpu::Adapter>,
    target_format: wgpu::TextureFormat,
    device_descriptor: DeviceDescriptor,
}

/// A device, queue and renderer of its own for one harness, on the shared adapter. Called
/// while the harness holds the driver.
fn harness_renderer() -> WgpuTestRenderer {
    let shared = SHARED_ADAPTER.get_or_init(open_shared_adapter);
    let descriptor = (shared.device_descriptor)(&shared.adapter);
    let (device, queue) = match block_on(shared.adapter.request_device(&descriptor)) {
        Ok(opened) => opened,
        Err(error) => panic!("the graphics device for the pictures does not open: {error}"),
    };
    let renderer = Renderer::new(&device, shared.target_format, RendererOptions::PREDICTABLE);
    WgpuTestRenderer::from_render_state(RenderState {
        adapter: shared.adapter.clone(),
        available_adapters: shared.available_adapters.clone(),
        instance: shared.instance.clone(),
        device,
        queue,
        target_format: shared.target_format,
        renderer: Arc::new(RwLock::new(renderer)),
    })
}

/// The backends that may hold the software renderer: on Windows only Direct3D 12, whose
/// software renderer WARP is part of the system.
fn software_backends() -> wgpu::Backends {
    if cfg!(windows) {
        wgpu::Backends::DX12
    } else {
        wgpu::Backends::all() - wgpu::Backends::BROWSER_WEBGPU
    }
}

/// A setup that takes the software renderer of the system and nothing else; without one,
/// opening it fails and names the adapters there are.
pub fn software_setup() -> WgpuSetup {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = software_backends();
    // Only the debug switches of the environment are heard (`WGPU_VALIDATION` and the like):
    // they change what the driver checks, never a pixel, and the test of drawing from many
    // threads at once turns the debug layer off with them.
    setup.instance_descriptor.flags = wgpu::InstanceFlags::from_build_config().with_env();
    setup.instance_descriptor.backend_options = wgpu::BackendOptions::default();
    setup.power_preference = wgpu::PowerPreference::None;
    setup.native_adapter_selector = Some(Arc::new(|adapters, _| {
        adapters
            .iter()
            .find(|adapter| adapter.get_info().device_type == wgpu::DeviceType::Cpu)
            .cloned()
            .ok_or_else(|| {
                let names: Vec<String> = adapters
                    .iter()
                    .map(|adapter| {
                        let info = adapter.get_info();
                        format!("{} ({:?}, {:?})", info.name, info.backend, info.device_type)
                    })
                    .collect();
                format!("no software renderer among: {}", names.join("; "))
            })
    }));
    WgpuSetup::CreateNew(setup)
}

/// Whether this computer has the software renderer [`renderer`] draws with. Asked once per
/// test program; the shared adapter is opened by the question.
pub fn software_renderer_exists() -> bool {
    static EXISTS: OnceLock<bool> = OnceLock::new();
    *EXISTS.get_or_init(|| {
        let _driver = driver();
        std::panic::catch_unwind(|| SHARED_ADAPTER.get_or_init(open_shared_adapter)).is_ok()
    })
}

/// Opens the software renderer of [`software_setup`] with the options of the default
/// renderer of `egui_kittest`.
fn open_shared_adapter() -> SharedAdapter {
    let WgpuSetup::CreateNew(mut setup) = software_setup() else {
        panic!("the software setup no longer opens a new instance");
    };
    // The default device, sized for a few small pictures rather than for a game. Neither
    // the room for bindings nor where the allocator places a texture changes a pixel.
    let default_descriptor = Arc::clone(&setup.device_descriptor);
    let device_descriptor: DeviceDescriptor = Arc::new(move |adapter| {
        let mut descriptor = default_descriptor(adapter);
        descriptor.memory_hints = wgpu::MemoryHints::MemoryUsage;
        let bindings = &mut descriptor.required_limits.max_non_sampler_bindings;
        *bindings = (*bindings).min(BINDINGS_PER_DEVICE);
        descriptor
    });
    setup.device_descriptor = Arc::clone(&device_descriptor);
    // The default renderer's choice of adapter and format; its device is closed here.
    let RenderState {
        instance,
        adapter,
        available_adapters,
        target_format,
        ..
    } = create_render_state(WgpuSetup::CreateNew(setup), RendererOptions::PREDICTABLE);
    SharedAdapter {
        instance,
        adapter,
        available_adapters,
        target_format,
        device_descriptor,
    }
}

/// Waits for `future`. Requests to wgpu on a native system are ready at once.
fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        std::thread::yield_now();
    }
}

/// The place in the window of the region named `name`, if it is shown.
pub fn region_rect<S>(harness: &Harness<'_, S>, name: &str) -> Option<Rect> {
    harness
        .query_by_role_and_label(Role::Region, name)
        .map(|node| node.rect())
}

/// Fails if a visible control has no accessible name.
#[track_caller]
pub fn assert_named<S>(harness: &Harness<'_, S>) {
    let unnamed = harness.unnamed_widgets();
    assert!(
        unnamed.is_empty(),
        "{} control(s) without an accessible name:\n{}",
        unnamed.len(),
        unnamed.join("\n")
    );
}

/// Runs one frame without input and fails if it asked for another one right away: rest
/// means rest.
#[track_caller]
pub fn assert_idle<S>(harness: &mut Harness<'_, S>) {
    harness.step();
    let delay = harness
        .output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
    assert!(
        delay > Duration::ZERO,
        "a frame without input asked for a new frame (causes: {:?})",
        harness.ctx.repaint_causes()
    );
}

/// The comparison pictures of a test program: the stored ones in a folder of the source
/// tree, compared in folders of their own under a temporary folder of the build.
///
/// A failed comparison leaves the new picture and the difference (`*.new.png`,
/// `*.diff.png`) next to a copy of the stored picture in its comparison folder, never in the
/// source tree, and the error names that folder; a comparison that agrees removes its folder.
/// When `UPDATE_SNAPSHOTS` asks for new pictures, the stored ones are compared and rewritten
/// in place, as `egui_kittest` does it, because rewriting them is what that variable is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pictures {
    stored: PathBuf,
    scratch: PathBuf,
}

impl Pictures {
    /// The pictures stored in `stored`, compared under `scratch` (for an integration test:
    /// `env!("CARGO_TARGET_TMPDIR")`, never a folder of the user).
    pub fn new(stored: impl Into<PathBuf>, scratch: impl Into<PathBuf>) -> Self {
        Self {
            stored: stored.into(),
            scratch: scratch.into(),
        }
    }

    /// Compares what `harness` shows with the stored picture `name` (without `.png`), with
    /// the default options of `egui_kittest`, after the accessibility check a snapshot of
    /// the harness makes. macOS has no software renderer: nothing is compared there,
    /// and the error output says so.
    pub fn compare<S>(&self, harness: &mut Harness<'_, S>, name: &str) -> SnapshotResult {
        harness.check_accessibility();
        if cfg!(target_os = "macos") && !software_renderer_exists() {
            use std::io::Write as _;
            let what = "NOT CHECKED: macOS has no software renderer to draw the picture";
            let _ = writeln!(std::io::stderr(), "{what} {name} with");
            return Ok(());
        }
        let update = std::env::var("UPDATE_SNAPSHOTS")
            .is_ok_and(|value| !matches!(value.as_str(), "false" | "0" | "no" | "off"));
        if update {
            let options = SnapshotOptions::new().output_path(&self.stored);
            return harness.try_snapshot_options(name, &options);
        }
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let folder = self.scratch.join(format!(
            "pictures-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&folder);
        let file = format!("{name}.png");
        if let Err(error) = fs::create_dir_all(&folder) {
            panic!(
                "the comparison folder {} cannot be made: {error}",
                folder.display()
            );
        }
        // A missing stored picture is reported by the comparison itself.
        let _ = fs::copy(self.stored.join(&file), folder.join(&file));
        let options = SnapshotOptions::new().output_path(&folder);
        let result = harness.try_snapshot_options(name, &options);
        if result.is_ok() {
            let _ = fs::remove_dir_all(&folder);
        }
        result
    }

    /// Like [`Pictures::compare`], and stops the test if the pictures differ.
    #[track_caller]
    pub fn assert_same<S>(&self, harness: &mut Harness<'_, S>, name: &str) {
        if let Err(error) = self.compare(harness, name) {
            panic!("{error}");
        }
    }
}
