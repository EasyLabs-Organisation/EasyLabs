//! Shares and ratios of the layout: how the room of a page is split. They are not lengths;
//! every length still comes from the [`Metrics`](super::Metrics) in force, these only say
//! how to divide it.

/// The largest share of the width the name column of a list of facts may take.
pub const FACT_NAME_SHARE: f32 = 0.4;

/// A list of facts keeps two columns only while the room is at least this many times the
/// width of its name column; below that every value goes under its name.
pub const FACT_TWO_COLUMNS: f32 = 2.5;

/// The share of the smallest gap a chip has above and below its text.
pub const CHIP_PAD_SHARE: f32 = 0.5;

/// The share of the smallest gap a small button has above and below its label.
pub const SMALL_BUTTON_PAD_SHARE: f32 = 0.75;

/// How far the fill of a button in a strong colour goes towards the colour of text under the
/// pointer, and while it is pressed.
pub const POINTED_SHADE: f32 = 0.12;
/// See [`POINTED_SHADE`].
pub const PRESSED_SHADE: f32 = 0.24;

/// The share of the side of a square button that is left for its picture; the rest is for the
/// edge of the button.
pub const SQUARE_BUTTON_ROOM: f32 = 0.9;

/// How much of its own colour the soft ground of a small mark has.
pub const SOFT_GROUND: f32 = 0.12;

/// The narrowest a tile is while several stand beside each other, in lines of body text; in
/// less room there are fewer of them.
pub const TILE_MIN_WIDTH_LINES: f32 = 13.0;

/// The widest a tile gets, in lines of body text; what is left of a wide room stays free.
pub const TILE_MAX_WIDTH_LINES: f32 = 22.0;

/// The widest a card with a choice and its sentence gets, in lines of body text: a longer line
/// is hard to read.
pub const CHOICE_MAX_WIDTH_LINES: f32 = 36.0;

/// The widest a paragraph below the title of a page gets, in lines of body text.
pub const READING_WIDTH_LINES: f32 = 40.0;

/// The width of what an empty place shows, in lines of body text: a sentence in it reads well.
pub const EMPTY_WIDTH_LINES: f32 = 26.0;

/// The side of the picture of an empty place, in lines of body text.
pub const EMPTY_ICON_LINES: f32 = 2.0;

/// The width of the explanation beside a question mark, in lines of body text.
pub const HELP_WIDTH_LINES: f32 = 20.0;

/// The share of a disc that the tick on it takes.
pub const TICK_SHARE: f32 = 0.7;

/// The greatest height of a chart, in lines of body text.
pub const CHART_HEIGHT_LINES: f32 = 16.0;

/// The least height of a chart, in lines of body text; below that its pane scrolls.
pub const CHART_MIN_HEIGHT_LINES: f32 = 9.0;

/// The narrowest a chart is drawn, in lines of body text; below that its pane scrolls.
pub const CHART_MIN_WIDTH_LINES: f32 = 8.0;

/// The least height of a graph, on the canvas and in space, in controls one above the other;
/// below that its pane scrolls. A pane of the lowest window shows it whole.
pub const GRAPH_MIN_HEIGHT_CONTROLS: f32 = 3.0;

/// How many marked values an axis of a chart aims for; it may show one more or fewer.
pub const CHART_TICKS: usize = 5;

/// The least gap between two numbers along the axis across a chart, in their height; closer
/// together they read as one.
pub const CHART_NUMBERS_APART: f32 = 0.5;

/// What stays in view while the rest of a pane scrolls (its header, the strip with its main
/// action) does so only while it leaves the rest room for at least this many controls, one
/// above the other. In a lower pane it scrolls along, so that nothing is left out of reach.
pub const PINNED_LEAVES_CONTROLS: f32 = 3.0;

/// The narrowest a longer status is drawn beside the title of its pane, in lines of body text;
/// with less room it is left out, because the few letters left of it would say nothing.
pub const STATUS_MIN_WIDTH_LINES: f32 = 2.0;
