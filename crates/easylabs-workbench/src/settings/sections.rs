//! The sections a project can override: appearance, graph canvas, way of working.
//!
//! Each section comes with a patch type of the same fields, each optional: the override
//! of a project. A field the patch leaves empty follows the general setting.

use super::fault::Faults;
use super::values::{
    Accent, Animation, Corners, Density, FlowDirection, FontChoice, GridStyle, Navigation,
    ShapeLabels, ThemeChoice, WireStyle,
};
use crate::Arrangement;
use easylabs_theme::{MAX_TEXT_SIZE_PERCENT, MIN_TEXT_SIZE_PERCENT, Scale};
use serde::{Deserialize, Serialize};

/// Declares a section, its default and its patch from one list of fields, so that the
/// three cannot drift apart.
macro_rules! section {
    (
        $(#[$meta:meta])*
        $name:ident / $patch:ident {
            $( $(#[$field_meta:meta])* $field:ident : $type:ty = $default:expr ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        ///
        /// A field the file leaves out takes its default; a field the file has but this
        /// version does not know refuses the file.
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name {
            $( $(#[$field_meta])* pub $field: $type, )+
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $( $field: $default, )+ }
            }
        }

        #[doc = concat!("The override of [`", stringify!($name), "`] for one project: every field that is set replaces the general one.")]
        #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $patch {
            $(
                $(#[$field_meta])*
                #[serde(skip_serializing_if = "Option::is_none")]
                pub $field: Option<$type>,
            )+
        }

        impl $patch {
            /// Puts every field that is set into `base`.
            pub fn apply_to(&self, base: &mut $name) {
                $( if let Some(value) = &self.$field { base.$field = value.clone(); } )+
            }

            /// Whether no field is set.
            pub fn is_empty(&self) -> bool {
                true $( && self.$field.is_none() )+
            }
        }
    };
}

section! {
    /// How the interface looks.
    Appearance / AppearancePatch {
        /// Dark, light or high contrast.
        theme: ThemeChoice = ThemeChoice::Dark,
        /// The accent colour.
        accent: Accent = Accent::Theme,
        /// How much room there is between things.
        density: Density = Density::Comfortable,
        /// The size of everything, in percent ([`Scale::MIN`] to [`Scale::MAX`]).
        scale_percent: u16 = 100,
        /// The size of text on top of `scale_percent`, in percent, from
        /// [`MIN_TEXT_SIZE_PERCENT`] to [`MAX_TEXT_SIZE_PERCENT`].
        text_size_percent: u16 = 100,
        /// The family of ordinary text.
        font: FontChoice = FontChoice::Default,
        /// The family of code, numbers in tables and shapes.
        mono_font: FontChoice = FontChoice::Default,
        /// How round corners are.
        corners: Corners = Corners::Medium,
        /// How much moves on its own.
        animation: Animation = Animation::Full,
    }
}

section! {
    /// How the graph editor shows a graph and how far it can zoom.
    CanvasSettings / CanvasPatch {
        /// The direction data flows.
        flow: FlowDirection = FlowDirection::LeftToRight,
        /// How connections are drawn.
        wires: WireStyle = WireStyle::Curved,
        /// The grid behind the graph.
        grid: GridStyle = GridStyle::Dots,
        /// Whether moved nodes snap to the grid.
        snap_to_grid: bool = true,
        /// When tensor shapes stand at connections.
        shapes_on_wires: ShapeLabels = ShapeLabels::WhenZoomedIn,
        /// Whether a small map of the whole graph is shown.
        minimap: bool = true,
        /// The smallest zoom, in percent; at least 1.
        zoom_min_percent: u32 = 25,
        /// The largest zoom, in percent; above `zoom_min_percent`.
        zoom_max_percent: u32 = 200,
        /// Below this zoom, in percent, ports show no names.
        port_labels_from_percent: u32 = 60,
        /// Below this zoom, in percent, nodes show only their title. Not above
        /// `port_labels_from_percent`.
        blocks_only_below_percent: u32 = 35,
        /// From this zoom on, in percent, shapes stand at every connection when
        /// `shapes_on_wires` says so.
        shape_labels_from_percent: u32 = 75,
        /// How many steps "Undo" can take back; at least 1.
        history_limit: u32 = 1_000,
    }
}

section! {
    /// How the user works: arrangement, navigation, help.
    WorkspaceSettings / WorkspacePatch {
        /// Simple or expert arrangement of the panes.
        arrangement: Arrangement = Arrangement::Simple,
        /// Where the areas are chosen.
        navigation: Navigation = Navigation::Rail,
        /// Whether explanations in plain words are shown beside the controls.
        explanations: bool = true,
        /// How many recent projects the start area lists; at least 1.
        recent_limit: u32 = 10,
    }
}

impl Appearance {
    /// The scale of the interface. Out of bounds (never after a check) it is 100 %.
    pub fn scale(&self) -> Scale {
        Scale::new(self.scale_percent).unwrap_or_default()
    }

    pub(crate) fn faults(&self, faults: &mut Faults<'_>) {
        faults.range("scale_percent", self.scale_percent, Scale::MIN, Scale::MAX);
        faults.range(
            "text_size_percent",
            self.text_size_percent,
            MIN_TEXT_SIZE_PERCENT,
            MAX_TEXT_SIZE_PERCENT,
        );
        if let Accent::Custom(colour) = self.accent
            && !colour.is_opaque()
        {
            faults.add(
                "accent",
                format!("is {colour}; an accent colour must be opaque"),
            );
        }
        for (field, font) in [("font", &self.font), ("mono_font", &self.mono_font)] {
            if let FontChoice::Named(name) = font {
                faults.name(field, name);
            }
        }
    }
}

impl CanvasSettings {
    pub(crate) fn faults(&self, faults: &mut Faults<'_>) {
        faults.at_least("zoom_min_percent", self.zoom_min_percent, 1);
        if self.zoom_min_percent >= self.zoom_max_percent {
            faults.add(
                "zoom_min_percent",
                format!(
                    "is {}; it must be below zoom_max_percent ({})",
                    self.zoom_min_percent, self.zoom_max_percent
                ),
            );
        }
        if self.blocks_only_below_percent > self.port_labels_from_percent {
            faults.add(
                "blocks_only_below_percent",
                format!(
                    "is {}; it must not be above port_labels_from_percent ({})",
                    self.blocks_only_below_percent, self.port_labels_from_percent
                ),
            );
        }
        faults.at_least("history_limit", self.history_limit, 1);
    }
}

impl WorkspaceSettings {
    pub(crate) fn faults(&self, faults: &mut Faults<'_>) {
        faults.at_least("recent_limit", self.recent_limit, 1);
    }
}
