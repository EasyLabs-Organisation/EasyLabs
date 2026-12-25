//! Points, vectors and rectangles in the two coordinate spaces of the editor.
//!
//! The canvas space is where nodes live; it is stored in the layout file. The screen space
//! is the window in logical pixels; everything that leaves the editor for the window, for
//! example the bounds of a node in the accessibility tree, is in screen space. The two have
//! their own types so that they cannot be mixed up: only
//! [`ViewTransform`](crate::ViewTransform) turns one into the other.

use std::ops::{Add, AddAssign, Mul, Neg, Sub};

macro_rules! space {
    (
        $(#[$point_doc:meta])* $point:ident,
        $(#[$vec_doc:meta])* $vec:ident,
        $(#[$rect_doc:meta])* $rect:ident
    ) => {
        $(#[$point_doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Default)]
        pub struct $point {
            /// Distance to the right.
            pub x: f32,
            /// Distance downwards.
            pub y: f32,
        }

        impl $point {
            /// The point at `x`, `y`.
            pub const fn new(x: f32, y: f32) -> Self {
                Self { x, y }
            }

            /// The point as `[x, y]`.
            pub const fn to_array(self) -> [f32; 2] {
                [self.x, self.y]
            }

            /// The point at `[x, y]`.
            pub const fn from_array(value: [f32; 2]) -> Self {
                Self::new(value[0], value[1])
            }

            /// Whether both coordinates are finite.
            pub fn is_finite(self) -> bool {
                self.x.is_finite() && self.y.is_finite()
            }

            /// The straight distance to `other`.
            pub fn distance(self, other: Self) -> f32 {
                (self - other).length()
            }
        }

        $(#[$vec_doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Default)]
        pub struct $vec {
            /// Change to the right.
            pub x: f32,
            /// Change downwards.
            pub y: f32,
        }

        impl $vec {
            /// The vector `x`, `y`.
            pub const fn new(x: f32, y: f32) -> Self {
                Self { x, y }
            }

            /// The length of the vector.
            pub fn length(self) -> f32 {
                self.x.hypot(self.y)
            }
        }

        impl Add<$vec> for $point {
            type Output = $point;
            fn add(self, other: $vec) -> $point {
                $point::new(self.x + other.x, self.y + other.y)
            }
        }

        impl AddAssign<$vec> for $point {
            fn add_assign(&mut self, other: $vec) {
                *self = *self + other;
            }
        }

        impl Sub<$vec> for $point {
            type Output = $point;
            fn sub(self, other: $vec) -> $point {
                $point::new(self.x - other.x, self.y - other.y)
            }
        }

        impl Sub for $point {
            type Output = $vec;
            fn sub(self, other: $point) -> $vec {
                $vec::new(self.x - other.x, self.y - other.y)
            }
        }

        impl Add for $vec {
            type Output = $vec;
            fn add(self, other: $vec) -> $vec {
                $vec::new(self.x + other.x, self.y + other.y)
            }
        }

        impl AddAssign for $vec {
            fn add_assign(&mut self, other: $vec) {
                *self = *self + other;
            }
        }

        impl Neg for $vec {
            type Output = $vec;
            fn neg(self) -> $vec {
                $vec::new(-self.x, -self.y)
            }
        }

        impl Mul<f32> for $vec {
            type Output = $vec;
            fn mul(self, factor: f32) -> $vec {
                $vec::new(self.x * factor, self.y * factor)
            }
        }

        $(#[$rect_doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Default)]
        pub struct $rect {
            /// The corner with the smallest coordinates (top left).
            pub min: $point,
            /// The corner with the largest coordinates (bottom right).
            pub max: $point,
        }

        impl $rect {
            /// The rectangle between two corners, in any order.
            pub fn from_corners(a: $point, b: $point) -> Self {
                Self {
                    min: $point::new(a.x.min(b.x), a.y.min(b.y)),
                    max: $point::new(a.x.max(b.x), a.y.max(b.y)),
                }
            }

            /// The rectangle with its top left corner at `min` and the given size.
            pub fn from_min_size(min: $point, size: $vec) -> Self {
                Self::from_corners(min, min + size)
            }

            /// The smallest rectangle around all `points`, or `None` for no points.
            pub fn around(points: impl IntoIterator<Item = $point>) -> Option<Self> {
                let mut points = points.into_iter();
                let first = points.next()?;
                Some(points.fold(Self::from_corners(first, first), |rect, point| {
                    rect.union(Self::from_corners(point, point))
                }))
            }

            /// The width.
            pub fn width(&self) -> f32 {
                self.max.x - self.min.x
            }

            /// The height.
            pub fn height(&self) -> f32 {
                self.max.y - self.min.y
            }

            /// The width and height as a vector.
            pub fn size(&self) -> $vec {
                self.max - self.min
            }

            /// The middle.
            pub fn center(&self) -> $point {
                $point::new(
                    (self.min.x + self.max.x) / 2.0,
                    (self.min.y + self.max.y) / 2.0,
                )
            }

            /// Whether `point` lies inside or on the border.
            pub fn contains(&self, point: $point) -> bool {
                point.x >= self.min.x
                    && point.x <= self.max.x
                    && point.y >= self.min.y
                    && point.y <= self.max.y
            }

            /// Whether the two rectangles share at least one point.
            pub fn intersects(&self, other: &$rect) -> bool {
                self.min.x <= other.max.x
                    && other.min.x <= self.max.x
                    && self.min.y <= other.max.y
                    && other.min.y <= self.max.y
            }

            /// The smallest rectangle around both.
            pub fn union(&self, other: $rect) -> $rect {
                $rect {
                    min: $point::new(self.min.x.min(other.min.x), self.min.y.min(other.min.y)),
                    max: $point::new(self.max.x.max(other.max.x), self.max.y.max(other.max.y)),
                }
            }

            /// The rectangle grown by `margin` on every side.
            pub fn expand(&self, margin: f32) -> $rect {
                $rect {
                    min: $point::new(self.min.x - margin, self.min.y - margin),
                    max: $point::new(self.max.x + margin, self.max.y + margin),
                }
            }

            /// The rectangle moved by `offset`.
            pub fn translate(&self, offset: $vec) -> $rect {
                $rect {
                    min: self.min + offset,
                    max: self.max + offset,
                }
            }

            /// Whether all four coordinates are finite.
            pub fn is_finite(&self) -> bool {
                self.min.is_finite() && self.max.is_finite()
            }
        }
    };
}

space! {
    /// A point on the canvas, in canvas units (logical pixels at zoom 1).
    CanvasPoint,
    /// A difference between two points on the canvas.
    CanvasVec,
    /// A rectangle on the canvas, with its sides parallel to the axes.
    CanvasRect
}

space! {
    /// A point in the window, in logical pixels.
    ScreenPoint,
    /// A difference between two points in the window.
    ScreenVec,
    /// A rectangle in the window, with its sides parallel to the axes.
    ScreenRect
}
