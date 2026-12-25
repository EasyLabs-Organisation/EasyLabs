//! The outlines of the icons ([`Icon`](crate::Icon)) on a grid of 24: lines of one width, with
//! round ends and soft corners. Each icon is told by its form alone, and none reaches the edge
//! of its square.

use crate::Icon;
use egui::{Pos2, Rect, Shape, Stroke, pos2};

/// The side of the grid the icons are drawn on.
const GRID: f32 = 24.0;

/// How far before a corner a line begins to bend, on the grid.
const SOFT: f32 = 1.2;

/// In how many steps a corner bends.
const CORNER_STEPS: u8 = 5;

/// How far apart two points of an arc are at most, in degrees.
const ARC_STEP: f32 = 12.0;

/// How many teeth the gear has.
const TEETH: u8 = 8;

/// A place on the grid: right of its left edge, and below its upper edge.
type Place = (f32, f32);

/// The width of the lines of an icon in `rect`: never thinner than `stroke`, and a twelfth of
/// the icon, so that it grows with the text.
pub(crate) fn line_width(rect: Rect, stroke: f32) -> f32 {
    stroke.max(rect.height() / 12.0)
}

/// Draws lines on the grid that lies over `rect`.
struct Pen {
    rect: Rect,
    stroke: Stroke,
    shapes: Vec<Shape>,
}

impl Pen {
    /// `place` in the window.
    fn at(&self, place: Place) -> Pos2 {
        pos2(
            self.rect.min.x + place.0 / GRID * self.rect.width(),
            self.rect.min.y + place.1 / GRID * self.rect.height(),
        )
    }

    /// `length` of the grid in the window.
    fn length(&self, length: f32) -> f32 {
        length / GRID * self.rect.height()
    }

    /// A line through exactly these places, with round ends.
    fn curve(&mut self, way: &[Place]) {
        let points: Vec<Pos2> = way.iter().map(|&place| self.at(place)).collect();
        let ends = [points.first().copied(), points.last().copied()];
        self.shapes.push(Shape::line(points, self.stroke));
        for end in ends.into_iter().flatten() {
            let round = self.stroke.width / 2.0;
            self.shapes
                .push(Shape::circle_filled(end, round, self.stroke.color));
        }
    }

    /// A line through `places` that bends `round` before each corner, with round ends.
    fn bent(&mut self, places: &[Place], round: f32) {
        self.curve(&bend(places, round, false));
    }

    /// A line through `places` with soft corners and round ends.
    fn line(&mut self, places: &[Place]) {
        self.bent(places, SOFT);
    }

    /// The closed line through exactly these places.
    fn closed(&mut self, way: &[Place]) {
        let points = way.iter().map(|&place| self.at(place)).collect();
        self.shapes.push(Shape::closed_line(points, self.stroke));
    }

    /// The closed line around `places` that bends `round` before each corner.
    fn outline(&mut self, places: &[Place], round: f32) {
        self.closed(&bend(places, round, true));
    }

    /// The edge of a box from its corner `min` to its corner `max`.
    fn frame(&mut self, min: Place, max: Place, round: f32) {
        self.outline(&[min, (max.0, min.1), max, (min.0, max.1)], round);
    }

    /// A circle.
    fn ring(&mut self, center: Place, radius: f32) {
        let shape = Shape::circle_stroke(self.at(center), self.length(radius), self.stroke);
        self.shapes.push(shape);
    }

    /// A filled circle.
    fn dot(&mut self, center: Place, radius: f32) {
        let color = self.stroke.color;
        let shape = Shape::circle_filled(self.at(center), self.length(radius), color);
        self.shapes.push(shape);
    }

    /// A filled form without a dent.
    fn filled(&mut self, way: &[Place]) {
        let points = way.iter().map(|&place| self.at(place)).collect();
        let color = self.stroke.color;
        self.shapes
            .push(Shape::convex_polygon(points, color, Stroke::NONE));
    }

    /// A line between two circles, from edge to edge.
    fn joint(&mut self, (from, from_radius): (Place, f32), (to, to_radius): (Place, f32)) {
        let way = (to.0 - from.0).hypot(to.1 - from.1);
        self.curve(&[
            between(from, to, from_radius / way),
            between(to, from, to_radius / way),
        ]);
    }
}

/// The place at `share` of the way between two places.
fn between(from: Place, to: Place, share: f32) -> Place {
    (
        from.0 + (to.0 - from.0) * share,
        from.1 + (to.1 - from.1) * share,
    )
}

/// `places` with a curve instead of each corner. It begins `round` before the corner, or in the
/// middle of a side that is too short for that. The first and the last place of a line that is
/// not `closed` are its ends and stay.
fn bend(places: &[Place], round: f32, closed: bool) -> Vec<Place> {
    let count = places.len();
    let mut way = Vec::with_capacity(count * (usize::from(CORNER_STEPS) + 1));
    for (index, &corner) in places.iter().enumerate() {
        if !closed && (index == 0 || index + 1 == count) {
            way.push(corner);
            continue;
        }
        let side = |to: Place| {
            let length = (to.0 - corner.0).hypot(to.1 - corner.1);
            between(corner, to, (round / length).min(0.5))
        };
        let from = side(places[(index + count - 1) % count]);
        let to = side(places[(index + 1) % count]);
        for step in 0..=CORNER_STEPS {
            let share = f32::from(step) / f32::from(CORNER_STEPS);
            way.push(between(
                between(from, corner, share),
                between(corner, to, share),
                share,
            ));
        }
    }
    way
}

/// A part of an oval around `center`, as wide and as high as twice `radii`, from the angle
/// `from` to the angle `to` in degrees: 0 is right, 90 is below.
fn oval(center: Place, radii: Place, from: f32, to: f32) -> Vec<Place> {
    let steps = ((to - from).abs() / ARC_STEP).ceil().max(1.0) as u8;
    (0..=steps)
        .map(|step| {
            let share = f32::from(step) / f32::from(steps);
            let angle = (from + (to - from) * share).to_radians();
            (
                center.0 + radii.0 * angle.cos(),
                center.1 + radii.1 * angle.sin(),
            )
        })
        .collect()
}

/// A part of a circle; see [`oval`].
fn arc(center: Place, radius: f32, from: f32, to: f32) -> Vec<Place> {
    oval(center, (radius, radius), from, to)
}

/// The edge of the gear: a tooth, a gap, a tooth, all around.
fn gear() -> Vec<Place> {
    const OUTER: f32 = 9.8;
    const INNER: f32 = 7.2;
    let turn = 360.0 / f32::from(TEETH);
    (0..TEETH)
        .flat_map(|tooth| {
            let middle = turn * f32::from(tooth);
            [
                (INNER, middle - turn * 0.31),
                (OUTER, middle - turn * 0.2),
                (OUTER, middle + turn * 0.2),
                (INNER, middle + turn * 0.31),
            ]
        })
        .map(|(radius, angle)| {
            let angle = angle.to_radians();
            (12.0 + radius * angle.cos(), 12.0 + radius * angle.sin())
        })
        .collect()
}

/// `places` as seen in a mirror.
fn mirrored<const N: usize>(places: [Place; N]) -> [Place; N] {
    places.map(|(x, y)| (GRID - x, y))
}

/// The shapes of `icon` in `rect`, drawn with `stroke`.
pub(crate) fn shapes(icon: Icon, rect: Rect, stroke: Stroke) -> Vec<Shape> {
    let mut pen = Pen {
        rect,
        stroke,
        shapes: Vec::new(),
    };
    match icon {
        Icon::Start => {
            pen.outline(
                &[
                    (4.5, 10.3),
                    (12.0, 3.3),
                    (19.5, 10.3),
                    (19.5, 21.0),
                    (4.5, 21.0),
                ],
                1.6,
            );
            pen.line(&[(9.0, 21.0), (9.0, 14.3), (15.0, 14.3), (15.0, 21.0)]);
        }
        Icon::Design => {
            pen.frame((3.0, 3.0), (10.5, 10.5), 1.6);
            pen.frame((13.5, 13.5), (21.0, 21.0), 1.6);
            pen.bent(&[(6.75, 10.5), (6.75, 17.25), (13.5, 17.25)], 3.0);
        }
        Icon::Data => {
            let (left, right) = (4.0, 20.0);
            let radii = (8.0, 2.7);
            pen.closed(&oval((12.0, 5.7), radii, 0.0, 348.0));
            pen.curve(&oval((12.0, 12.0), radii, 180.0, 0.0));
            let mut side = vec![(left, 5.7)];
            side.extend(oval((12.0, 18.3), radii, 180.0, 0.0));
            side.push((right, 5.7));
            pen.curve(&side);
        }
        Icon::Train => {
            pen.line(&[(9.2, 12.0), (14.8, 12.0)]);
            for left in [5.0, 14.8] {
                pen.frame((left, 5.0), (left + 4.2, 19.0), 1.4);
            }
            for across in [2.0, 22.0] {
                pen.line(&[(across, 9.5), (across, 14.5)]);
            }
        }
        Icon::Compare => {
            pen.frame((3.5, 11.0), (10.0, 21.0), 1.4);
            pen.frame((14.0, 3.0), (20.5, 21.0), 1.4);
        }
        Icon::Library => {
            pen.frame((2.7, 3.0), (7.9, 21.0), 1.1);
            pen.frame((7.9, 7.0), (13.1, 21.0), 1.1);
            pen.outline(&[(14.4, 8.3), (18.3, 7.3), (21.6, 20.0), (17.7, 21.0)], 1.1);
        }
        Icon::Settings => {
            pen.outline(&gear(), 1.0);
            pen.ring((12.0, 12.0), 3.0);
        }
        Icon::View => {
            pen.ring((12.0, 12.0), 9.3);
            pen.filled(&arc((12.0, 12.0), 9.3, -90.0, 90.0));
        }
        Icon::Search => {
            pen.ring((10.5, 10.5), 7.0);
            pen.line(&[(15.6, 15.6), (21.0, 21.0)]);
        }
        Icon::More => {
            for across in [4.8, 12.0, 19.2] {
                pen.dot((across, 12.0), 1.8);
            }
        }
        Icon::Learn => {
            pen.outline(&[(12.0, 4.3), (22.0, 9.3), (12.0, 14.3), (2.0, 9.3)], 0.9);
            pen.bent(
                &[
                    (6.0, 11.8),
                    (6.0, 17.0),
                    (12.0, 20.0),
                    (18.0, 17.0),
                    (18.0, 11.8),
                ],
                3.0,
            );
            pen.line(&[(21.8, 9.6), (21.8, 15.6)]);
        }
        Icon::Info => {
            pen.ring((12.0, 12.0), 9.5);
            pen.dot((12.0, 7.7), 1.35);
            pen.line(&[(12.0, 11.7), (12.0, 16.6)]);
        }
        Icon::Question => {
            pen.ring((12.0, 12.0), 9.5);
            let mut hook = arc((12.0, 9.7), 2.9, 188.0, 405.0);
            hook.push((12.0, 13.7));
            pen.curve(&hook);
            pen.dot((12.0, 17.0), 1.35);
        }
        Icon::Idea => {
            let mut bulb = arc((12.0, 9.3), 6.6, 130.0, 410.0);
            bulb.extend([(15.0, 17.6), (9.0, 17.6)]);
            pen.closed(&bulb);
            pen.line(&[(9.8, 21.2), (14.2, 21.2)]);
        }
        Icon::Folder => pen.outline(
            &[
                (3.0, 5.0),
                (9.4, 5.0),
                (11.8, 8.0),
                (21.0, 8.0),
                (21.0, 19.5),
                (3.0, 19.5),
            ],
            1.7,
        ),
        Icon::File => {
            pen.outline(
                &[
                    (5.0, 2.8),
                    (13.5, 2.8),
                    (19.0, 8.3),
                    (19.0, 21.2),
                    (5.0, 21.2),
                ],
                1.6,
            );
            pen.line(&[(13.5, 3.2), (13.5, 8.3), (18.6, 8.3)]);
        }
        Icon::Text => {
            for (down, end) in [(4.5, 20.5), (9.5, 15.5), (14.5, 20.5), (19.5, 11.5)] {
                pen.line(&[(3.5, down), (end, down)]);
            }
        }
        Icon::Picture => {
            pen.frame((3.0, 4.5), (21.0, 19.5), 2.0);
            pen.dot((8.3, 9.5), 1.9);
            pen.line(&[
                (3.8, 17.6),
                (8.7, 13.4),
                (12.0, 16.2),
                (16.0, 11.6),
                (20.4, 16.4),
            ]);
        }
        Icon::Sound => {
            pen.outline(
                &[
                    (2.7, 9.2),
                    (6.6, 9.2),
                    (11.8, 4.8),
                    (11.8, 19.2),
                    (6.6, 14.8),
                    (2.7, 14.8),
                ],
                1.2,
            );
            pen.curve(&arc((11.8, 12.0), 4.4, -42.0, 42.0));
            pen.curve(&arc((11.8, 12.0), 8.9, -42.0, 42.0));
        }
        Icon::Table => {
            pen.frame((3.0, 4.5), (21.0, 19.5), 1.8);
            pen.line(&[(3.0, 9.5), (21.0, 9.5)]);
            pen.line(&[(3.0, 14.5), (21.0, 14.5)]);
            pen.line(&[(10.0, 9.5), (10.0, 19.5)]);
        }
        Icon::Pairs => {
            for down in [6.7, 17.3] {
                pen.ring((5.6, down), 2.7);
                pen.line(&[(8.3, down), (16.0, down)]);
                pen.dot((18.4, down), 3.4);
            }
        }
        Icon::Model => {
            let middle = ((12.0, 12.0), 2.8);
            for corner in [(5.0, 5.0), (19.0, 5.0), (5.0, 19.0), (19.0, 19.0)] {
                pen.ring(corner, 2.3);
                pen.joint((corner, 2.3), middle);
            }
            pen.ring(middle.0, middle.1);
        }
        Icon::Block => {
            pen.outline(
                &[
                    (12.0, 2.4),
                    (20.4, 7.1),
                    (20.4, 16.9),
                    (12.0, 21.6),
                    (3.6, 16.9),
                    (3.6, 7.1),
                ],
                1.4,
            );
            pen.line(&[(4.0, 7.4), (12.0, 12.0), (20.0, 7.4)]);
            pen.line(&[(12.0, 12.0), (12.0, 21.2)]);
        }
        Icon::Chart => {
            pen.bent(&[(3.0, 3.0), (3.0, 21.0), (21.0, 21.0)], 2.0);
            pen.line(&[(7.2, 15.6), (11.2, 10.6), (14.8, 13.4), (20.6, 6.0)]);
        }
        Icon::Clock => {
            pen.ring((12.0, 12.0), 9.5);
            pen.line(&[(12.0, 6.5), (12.0, 12.0), (16.0, 14.2)]);
        }
        Icon::Shield => {
            pen.outline(
                &[
                    (12.0, 2.4),
                    (19.8, 5.3),
                    (19.8, 12.0),
                    (17.2, 17.8),
                    (12.0, 21.7),
                    (6.8, 17.8),
                    (4.2, 12.0),
                    (4.2, 5.3),
                ],
                2.0,
            );
            pen.line(&[(8.5, 11.8), (11.1, 14.4), (15.6, 9.4)]);
        }
        Icon::Key => {
            pen.ring((7.6, 16.4), 4.8);
            pen.line(&[(11.0, 13.0), (20.8, 3.2)]);
            pen.line(&[(15.4, 8.6), (18.6, 11.8)]);
            pen.line(&[(19.2, 4.8), (21.6, 7.2)]);
        }
        Icon::Computer => {
            pen.frame((2.5, 4.0), (21.5, 16.5), 1.9);
            pen.line(&[(12.0, 16.5), (12.0, 20.5)]);
            pen.line(&[(7.5, 20.5), (16.5, 20.5)]);
        }
        Icon::Chip => {
            pen.frame((6.2, 6.2), (17.8, 17.8), 1.6);
            for along in [9.5, 14.5] {
                pen.line(&[(along, 2.4), (along, 6.2)]);
                pen.line(&[(along, 17.8), (along, 21.6)]);
                pen.line(&[(2.4, along), (6.2, along)]);
                pen.line(&[(17.8, along), (21.6, along)]);
            }
        }
        Icon::Server => {
            for top in [3.7, 13.3] {
                pen.frame((3.0, top), (21.0, top + 7.0), 1.8);
                pen.dot((7.0, top + 3.5), 1.3);
            }
        }
        Icon::Link => {
            let mut left = vec![(9.6, 17.0)];
            left.extend(arc((7.3, 12.0), 5.0, 90.0, 270.0));
            left.push((9.6, 7.0));
            pen.curve(&left);
            let mut right = vec![(14.4, 7.0)];
            right.extend(arc((16.7, 12.0), 5.0, -90.0, 90.0));
            right.push((14.4, 17.0));
            pen.curve(&right);
            pen.line(&[(8.2, 12.0), (15.8, 12.0)]);
        }
        Icon::Add => {
            pen.line(&[(12.0, 4.5), (12.0, 19.5)]);
            pen.line(&[(4.5, 12.0), (19.5, 12.0)]);
        }
        Icon::Close => {
            pen.line(&[(5.5, 5.5), (18.5, 18.5)]);
            pen.line(&[(18.5, 5.5), (5.5, 18.5)]);
        }
        Icon::Check => pen.line(&[(4.0, 12.7), (9.6, 18.3), (20.2, 6.5)]),
        Icon::Back => {
            pen.line(&[(20.0, 12.0), (5.4, 12.0)]);
            pen.line(&[(11.0, 5.3), (4.3, 12.0), (11.0, 18.7)]);
        }
        Icon::Forward => {
            pen.line(&mirrored([(20.0, 12.0), (5.4, 12.0)]));
            pen.line(&mirrored([(11.0, 5.3), (4.3, 12.0), (11.0, 18.7)]));
        }
        Icon::Down => pen.line(&[(5.0, 8.5), (12.0, 15.5), (19.0, 8.5)]),
        Icon::Up => pen.line(&[(5.0, 15.5), (12.0, 8.5), (19.0, 15.5)]),
        Icon::Play => pen.outline(&[(6.5, 3.5), (20.5, 12.0), (6.5, 20.5)], 2.4),
        Icon::Pause => {
            pen.frame((5.2, 4.5), (9.6, 19.5), 1.2);
            pen.frame((14.4, 4.5), (18.8, 19.5), 1.2);
        }
        Icon::Stop => pen.frame((5.0, 5.0), (19.0, 19.0), 2.4),
        Icon::Repeat => {
            pen.bent(&[(3.5, 11.5), (3.5, 6.5), (19.4, 6.5)], 3.5);
            pen.line(&[(17.0, 3.0), (20.5, 6.5), (17.0, 10.0)]);
            pen.bent(&[(20.5, 12.5), (20.5, 17.5), (4.6, 17.5)], 3.5);
            pen.line(&[(7.0, 14.0), (3.5, 17.5), (7.0, 21.0)]);
        }
        Icon::Refresh => {
            pen.curve(&arc((12.0, 12.0), 8.6, 25.0, 326.0));
            pen.line(&[(19.6, 2.9), (19.6, 7.7), (14.8, 7.7)]);
        }
        Icon::Save => {
            pen.outline(
                &[
                    (3.5, 3.5),
                    (16.0, 3.5),
                    (20.5, 8.0),
                    (20.5, 20.5),
                    (3.5, 20.5),
                ],
                1.6,
            );
            pen.line(&[(7.5, 20.5), (7.5, 13.5), (16.5, 13.5), (16.5, 20.5)]);
            pen.line(&[(7.5, 3.5), (7.5, 8.2), (13.8, 8.2)]);
        }
        Icon::Export => {
            pen.bent(&[(10.5, 4.0), (3.5, 4.0), (3.5, 20.0), (10.5, 20.0)], 2.0);
            pen.line(&[(9.5, 12.0), (19.6, 12.0)]);
            pen.line(&[(15.4, 6.7), (20.7, 12.0), (15.4, 17.3)]);
        }
        Icon::Import => {
            pen.bent(&[(13.5, 4.0), (20.5, 4.0), (20.5, 20.0), (13.5, 20.0)], 2.0);
            pen.line(&[(3.3, 12.0), (13.4, 12.0)]);
            pen.line(&[(9.2, 6.7), (14.5, 12.0), (9.2, 17.3)]);
        }
        Icon::Download => {
            pen.bent(&[(3.5, 15.5), (3.5, 20.7), (20.5, 20.7), (20.5, 15.5)], 2.0);
            pen.line(&[(12.0, 3.3), (12.0, 14.2)]);
            pen.line(&[(7.0, 10.3), (12.0, 15.3), (17.0, 10.3)]);
        }
        Icon::Update => {
            pen.ring((12.0, 12.0), 9.5);
            pen.line(&[(12.0, 16.8), (12.0, 8.5)]);
            pen.line(&[(8.1, 11.3), (12.0, 7.4), (15.9, 11.3)]);
        }
        Icon::Delete => {
            pen.line(&[(3.5, 6.0), (20.5, 6.0)]);
            pen.line(&[(8.7, 6.0), (8.7, 2.8), (15.3, 2.8), (15.3, 6.0)]);
            pen.bent(&[(5.5, 6.0), (6.5, 21.0), (17.5, 21.0), (18.5, 6.0)], 1.8);
            pen.line(&[(10.0, 10.5), (10.0, 16.5)]);
            pen.line(&[(14.0, 10.5), (14.0, 16.5)]);
        }
        Icon::Rename => {
            pen.outline(
                &[
                    (3.3, 20.7),
                    (4.7, 15.1),
                    (16.2, 3.6),
                    (20.4, 7.8),
                    (8.9, 19.3),
                ],
                1.0,
            );
            pen.line(&[(13.3, 6.5), (17.5, 10.7)]);
        }
        Icon::Copy => {
            pen.frame((8.5, 8.5), (21.0, 21.0), 1.9);
            pen.bent(
                &[
                    (5.3, 15.5),
                    (3.0, 15.5),
                    (3.0, 3.0),
                    (15.5, 3.0),
                    (15.5, 5.3),
                ],
                1.9,
            );
        }
        Icon::Eye => {
            // Two bows that meet in the corners of the eye. Each ends one step before the corner,
            // where the other one begins.
            let mut lids = arc((12.0, 15.8), 10.6, 201.0, 328.0);
            lids.extend(arc((12.0, 8.2), 10.6, 21.0, 148.0));
            pen.closed(&lids);
            pen.ring((12.0, 12.0), 3.2);
        }
        Icon::Chat => {
            pen.outline(
                &[
                    (3.0, 3.5),
                    (21.0, 3.5),
                    (21.0, 16.5),
                    (12.0, 16.5),
                    (7.0, 21.0),
                    (7.0, 16.5),
                    (3.0, 16.5),
                ],
                1.9,
            );
            for across in [8.0, 12.0, 16.0] {
                pen.dot((across, 10.0), 1.2);
            }
        }
        Icon::Send => {
            pen.outline(&[(21.0, 3.0), (14.2, 21.0), (10.5, 13.5), (3.0, 9.8)], 1.0);
            pen.line(&[(10.5, 13.5), (20.2, 3.8)]);
        }
        Icon::Undo | Icon::Redo => {
            let head = [(9.2, 3.8), (4.0, 9.0), (9.2, 14.2)];
            let mut way = vec![(5.1, 9.0)];
            way.extend(arc((14.5, 14.5), 5.5, -90.0, 90.0));
            way.push((11.0, 20.0));
            if icon == Icon::Undo {
                pen.line(&head);
                pen.curve(&way);
            } else {
                pen.line(&mirrored(head));
                let way: Vec<Place> = way.iter().map(|&(x, y)| (GRID - x, y)).collect();
                pen.curve(&way);
            }
        }
    }
    pen.shapes
}
