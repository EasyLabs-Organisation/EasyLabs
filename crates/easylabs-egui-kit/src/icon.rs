//! Pictures for buttons, tiles and places, drawn as lines on a grid of 24.
//!
//! An [`Icon`] never stands for a text: whoever cannot see it reads the text beside it, or the
//! name of the button it is on. It is drawn, not written, so it looks the same in every font.

use crate::theme::{icon_shapes, theme};
use easylabs_theme::Role;
use egui::emath::GuiRounding as _;
use egui::{
    Atom, AtomExt as _, Color32, Rect, Response, Sense, Shape, Stroke, TextStyle, Ui, Vec2,
};

/// Declares the icons and the list of all of them, so that the two cannot drift apart.
macro_rules! icons {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {
        /// What a picture shows. Each one has a form of its own, also in one colour and as small
        /// as a line of text.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($(#[$doc])* $name,)+
        }

        impl Icon {
            /// Every icon.
            pub const ALL: &'static [Icon] = &[$(Self::$name),+];
        }
    };
}

icons! {
    /// The area to begin in: a house.
    Start,
    /// The area to build a model in: two boxes, joined.
    Design,
    /// The area of the data: a cylinder.
    Data,
    /// The area to train in: a dumbbell.
    Train,
    /// The area to compare runs in: two columns side by side.
    Compare,
    /// The area of the library: books on a shelf.
    Library,
    /// The settings: a gear.
    Settings,
    /// How the window looks: a disc, half dark and half light.
    View,
    /// Search: a magnifying glass.
    Search,
    /// What is rarely needed: three dots.
    More,
    /// Lessons: the cap of a graduate.
    Learn,
    /// Something worth knowing: a ring with an "i".
    Info,
    /// An explanation: a ring with a question mark.
    Question,
    /// A suggestion: a light bulb.
    Idea,

    /// A folder.
    Folder,
    /// A file: a sheet with a folded corner.
    File,
    /// Text: lines of different length.
    Text,
    /// A picture: hills under a sun.
    Picture,
    /// Sound: a loudspeaker.
    Sound,
    /// A table with a header and rows.
    Table,
    /// Pairs, such as questions with their answers: two rows of a ring joined to a dot.
    Pairs,
    /// A model: a small network.
    Model,
    /// A building block: a cube.
    Block,
    /// A chart: a curve between two axes.
    Chart,
    /// Time: a clock.
    Clock,
    /// Safety: a shield with a tick.
    Shield,
    /// A key.
    Key,
    /// A computer: a screen on its foot.
    Computer,
    /// A processor or a graphics card: a chip with its pins.
    Chip,
    /// A machine somewhere else: two units, one above the other.
    Server,
    /// A connection: two links of a chain.
    Link,

    /// Add something: a plus.
    Add,
    /// Close, or take away: a cross.
    Close,
    /// Done, or chosen: a tick.
    Check,
    /// Back: an arrow to the left.
    Back,
    /// On: an arrow to the right.
    Forward,
    /// Down, or open: an angle that points down.
    Down,
    /// Up, or fold away: an angle that points up.
    Up,
    /// Begin: a triangle.
    Play,
    /// Hold: two bars.
    Pause,
    /// End: a square.
    Stop,
    /// The same once more: a loop of two arrows.
    Repeat,
    /// Read again: an arrow around a circle.
    Refresh,
    /// Save: a disk.
    Save,
    /// Out of EasyLabs: an arrow out of a box.
    Export,
    /// Into EasyLabs: an arrow into a box.
    Import,
    /// From the network onto this computer: an arrow down onto a tray.
    Download,
    /// To a newer version: an arrow up inside a ring.
    Update,
    /// Delete: a bin.
    Delete,
    /// Rename or edit: a pencil.
    Rename,
    /// Copy: two sheets, one on the other.
    Copy,
    /// Look at it: an eye.
    Eye,
    /// Talk to a model: a speech bubble.
    Chat,
    /// Send: a paper plane.
    Send,
    /// Take back: an arrow bent to the left.
    Undo,
    /// Do again what was taken back: an arrow bent to the right.
    Redo,
}

impl Icon {
    /// The shapes of the icon in `rect`, a square, drawn with `stroke`.
    pub fn shapes(self, rect: Rect, stroke: Stroke) -> Vec<Shape> {
        icon_shapes::shapes(self, rect, stroke)
    }

    /// The icon for a button of your own: `Button::new((Icon::Play.atom(ui), "Start"))`. It is
    /// as high as the text of a button and takes the colour of the text beside it.
    pub fn atom(self, ui: &Ui) -> Atom<'static> {
        self.tinted_atom(ui, None)
    }

    /// The same in `tint`, for a button that gives its text a colour of its own.
    pub(crate) fn tinted_atom(self, ui: &Ui, tint: Option<Color32>) -> Atom<'static> {
        Atom::paint(Vec2::splat(side_beside_text(ui)), move |ui, args| {
            self.paint(ui, args.rect, tint.unwrap_or(args.fallback_text_color));
        })
    }

    /// The icon in the middle of a square with the side `room`, for a button without a text. It
    /// stays in the middle of a button that is wider than that.
    pub(crate) fn centered_atom(self, ui: &Ui, room: f32) -> Atom<'static> {
        let side = side_beside_text(ui);
        Atom::paint(Vec2::splat(room), move |ui, args| {
            let rect = Rect::from_center_size(args.rect.center(), Vec2::splat(side));
            self.paint(ui, rect, args.fallback_text_color);
        })
        .atom_grow(true)
    }

    /// Paints the icon into the square `rect`, with lines as strong as its size asks for.
    pub(crate) fn paint(self, ui: &Ui, rect: Rect, color: Color32) {
        // Between two pixels the lines would look blurred.
        let corner = rect.min.round_to_pixels(ui.pixels_per_point());
        let rect = Rect::from_min_size(corner, rect.size());
        let width = icon_shapes::line_width(rect, theme(ui).metrics().stroke);
        ui.painter()
            .extend(self.shapes(rect, Stroke::new(width, color)));
    }
}

/// The side of an icon beside the text of a button: whole points, and never more than the height
/// of the text, so that no button grows by its icon.
fn side_beside_text(ui: &Ui) -> f32 {
    ui.text_style_height(&TextStyle::Button).floor()
}

/// `icon` alone, one line of body text high, in the colour of `role`. It is a picture:
/// assistive technology reads the text beside it, which says the same.
pub fn icon(ui: &mut Ui, icon: Icon, role: Role) -> Response {
    let side = ui.text_style_height(&TextStyle::Body);
    let color = theme(ui).color(role);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    if ui.is_rect_visible(rect) {
        icon.paint(ui, rect, color);
    }
    response
}
