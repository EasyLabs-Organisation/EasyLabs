//! Which input of a frame belongs to the canvas.
//!
//! A press belongs to the canvas when it lands inside the canvas and no window or menu lies
//! above it there; from then on the pointer belongs to the canvas until the button comes
//! up, wherever it moves. The wheel belongs to the canvas while the pointer is over it, and
//! nothing around the canvas scrolls with it. Keys belong to the canvas while it holds the
//! keyboard focus; the keys it takes are consumed, so that nothing else acts on them (egui
//! would zoom the whole window on Ctrl+Plus).

use crate::dispatch::CanvasMemory;
use crate::input_map::{Input, Pointer, key_command, model_button, model_modifiers, wheel_delta};
use easylabs_graph_model::PointerButton;
use egui::{Context, Event, Id, Key, LayerId, Modifiers, Pos2, Rect, Vec2};

/// The input of one frame that belongs to the canvas.
#[derive(Debug, Default)]
pub(crate) struct Gathered {
    /// The inputs, in the order they happened.
    pub(crate) inputs: Vec<Input>,
    /// Where the pointer was last seen this frame.
    pub(crate) pointer: Option<Pos2>,
    /// Whether the pointer is over the canvas and nothing lies above it there.
    pub(crate) hovered: bool,
    /// Whether a button of the pointer is held at the end of the frame.
    pub(crate) any_down: bool,
}

/// What the canvas looks at besides the events.
struct Frame {
    events: Vec<Event>,
    space: bool,
    double_click: bool,
    any_down: bool,
    modifiers: Modifiers,
    hover: Option<Pos2>,
}

/// Collects the input of this frame for the canvas `id` in `rect` on `layer`, moves the
/// keyboard focus to the canvas on a press inside it, and consumes the keys it takes. Of the
/// canvas only `shown` is in sight; where the rest would be, the pointer is over something
/// else. `busy` says whether a gesture of the pointer is going on.
pub(crate) fn gather(
    ctx: &Context,
    id: Id,
    layer: LayerId,
    (rect, shown): (Rect, Rect),
    memory: &mut CanvasMemory,
    busy: bool,
) -> Gathered {
    let frame = ctx.input(|input| Frame {
        events: input.events.clone(),
        space: input.key_down(Key::Space),
        double_click: input
            .pointer
            .button_double_clicked(egui::PointerButton::Primary),
        any_down: input.pointer.any_down(),
        modifiers: input.modifiers,
        hover: input.pointer.hover_pos(),
    });
    let line = ctx.options(|options| options.input_options.line_scroll_speed);
    let on_canvas =
        |at: Pos2| shown.contains(at) && ctx.layer_id_at(at).is_none_or(|found| found == layer);
    let mut focused = ctx.memory(|memory| memory.has_focus(id));
    let mut gathered = Gathered {
        pointer: frame.hover,
        any_down: frame.any_down,
        ..Gathered::default()
    };
    let mut consumed: Vec<(Modifiers, Key)> = Vec::new();
    let mut clipboard = false;
    for event in &frame.events {
        match event {
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => {
                gathered.pointer = Some(*pos);
                let Some(button) = model_button(*button) else {
                    continue;
                };
                let modifiers = model_modifiers(*modifiers, frame.space);
                if *pressed && on_canvas(*pos) {
                    memory.owned = true;
                    if !focused {
                        ctx.memory_mut(|memory| memory.request_focus(id));
                        focused = true;
                    }
                    gathered.inputs.push(Input::Pointer(Pointer::Press {
                        at: *pos,
                        button,
                        modifiers,
                    }));
                } else if !*pressed && (memory.owned || busy) {
                    memory.owned = false;
                    gathered.inputs.push(Input::Pointer(Pointer::Release {
                        at: *pos,
                        button,
                        modifiers,
                    }));
                }
            }
            Event::PointerMoved(at) => {
                gathered.pointer = Some(*at);
                if memory.owned || busy {
                    let modifiers = model_modifiers(frame.modifiers, frame.space);
                    gathered
                        .inputs
                        .push(Input::Pointer(Pointer::Move { at: *at, modifiers }));
                }
            }
            Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } => {
                if let Some(at) = gathered.pointer.filter(|at| on_canvas(*at)) {
                    gathered.inputs.push(Input::Pointer(Pointer::Scroll {
                        at,
                        delta: wheel_delta(*unit, *delta, line, rect),
                        modifiers: model_modifiers(*modifiers, frame.space),
                    }));
                }
            }
            Event::Zoom(factor) => {
                if let Some(at) = gathered.pointer.filter(|at| on_canvas(*at)) {
                    let factor = *factor;
                    gathered
                        .inputs
                        .push(Input::Pointer(Pointer::Zoom { at, factor }));
                }
            }
            other if focused => {
                if let Some(input) = key_command(other) {
                    match other {
                        Event::Key { key, modifiers, .. } => consumed.push((*modifiers, *key)),
                        _ => clipboard = true,
                    }
                    gathered.inputs.push(input);
                }
            }
            _ => {}
        }
    }
    if frame.double_click
        && let Some(at) = gathered.pointer.filter(|at| on_canvas(*at))
    {
        gathered.inputs.push(Input::Pointer(Pointer::DoubleClick {
            at,
            button: PointerButton::Primary,
        }));
    }
    gathered.hovered = gathered.pointer.is_some_and(on_canvas);
    if gathered.hovered {
        // egui spreads one turn of the wheel over several frames.
        ctx.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
    }
    if !consumed.is_empty() || clipboard {
        ctx.input_mut(|input| {
            for (modifiers, key) in consumed {
                input.consume_key(modifiers, key);
            }
            if clipboard {
                input
                    .events
                    .retain(|event| !matches!(event, Event::Copy | Event::Cut | Event::Paste(_)));
            }
        });
    }
    gathered
}
