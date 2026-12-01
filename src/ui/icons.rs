use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

use gpui::{
    AnyElement, Bounds, Hsla, Path, PathBuilder, Pixels, Point, canvas, point, prelude::*, px,
};

const VIEWBOX_SIZE: f32 = 16.0;
const CIRCLE_BEZIER_KAPPA: f32 = 0.552_284_8;
const PIN_BODY: &[(f32, f32)] = &[
    (9.2, 2.4),
    (13.6, 6.8),
    (12.4, 7.4),
    (10.2, 9.6),
    (10.6, 11.4),
    (4.6, 5.4),
    (6.4, 5.8),
    (8.6, 3.6),
];

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Pin,
    PinFilled,
    Sun,
    Moon,
    Monitor,
    Close,
    Folder,
    Upload,
    Trash,
    Check,
    Alert,
    Scissors,
    Sliders,
    Volume,
    VolumeMute,
    RotateCw,
    FlipH,
    FlipV,
    Crop,
    Sparkles,
    Refresh,
    Film,
    Image,
    Music,
    ChevronDown,
}

pub fn icon(kind: IconKind, size_px: f32, color: Hsla) -> AnyElement {
    canvas(
        |_bounds, _window, _cx| (),
        move |bounds, _state, window, _cx| {
            for path in build_icon_paths(kind, bounds) {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(size_px))
    .flex_shrink_0()
    .into_any_element()
}

struct ViewBox {
    origin: Point<Pixels>,
    scale: f32,
}

impl ViewBox {
    fn from_bounds(bounds: Bounds<Pixels>) -> Option<Self> {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        let side = width.min(height);
        if side <= 0.0 {
            return None;
        }
        Some(Self {
            origin: point(
                bounds.origin.x + px((width - side) * 0.5),
                bounds.origin.y + px((height - side) * 0.5),
            ),
            scale: side / VIEWBOX_SIZE,
        })
    }

    fn pt(&self, x: f32, y: f32) -> Point<Pixels> {
        point(
            self.origin.x + px(x * self.scale),
            self.origin.y + px(y * self.scale),
        )
    }

    fn stroke_width(&self) -> Pixels {
        px((1.5 * self.scale).max(1.1))
    }
}

fn push_built(paths: &mut Vec<Path<Pixels>>, builder: PathBuilder) {
    if let Ok(path) = builder.build() {
        paths.push(path);
    }
}

fn add_line(builder: &mut PathBuilder, vb: &ViewBox, x1: f32, y1: f32, x2: f32, y2: f32) {
    builder.move_to(vb.pt(x1, y1));
    builder.line_to(vb.pt(x2, y2));
}

fn add_polyline(builder: &mut PathBuilder, vb: &ViewBox, pts: &[(f32, f32)], closed: bool) {
    let Some((&(x0, y0), rest)) = pts.split_first() else {
        return;
    };
    builder.move_to(vb.pt(x0, y0));
    for &(x, y) in rest {
        builder.line_to(vb.pt(x, y));
    }
    if closed {
        builder.close();
    }
}

fn add_circle(builder: &mut PathBuilder, vb: &ViewBox, cx: f32, cy: f32, r: f32) {
    let k = r * CIRCLE_BEZIER_KAPPA;
    builder.move_to(vb.pt(cx + r, cy));
    builder.cubic_bezier_to(
        vb.pt(cx, cy + r),
        vb.pt(cx + r, cy + k),
        vb.pt(cx + k, cy + r),
    );
    builder.cubic_bezier_to(
        vb.pt(cx - r, cy),
        vb.pt(cx - k, cy + r),
        vb.pt(cx - r, cy + k),
    );
    builder.cubic_bezier_to(
        vb.pt(cx, cy - r),
        vb.pt(cx - r, cy - k),
        vb.pt(cx - k, cy - r),
    );
    builder.cubic_bezier_to(
        vb.pt(cx + r, cy),
        vb.pt(cx + k, cy - r),
        vb.pt(cx + r, cy - k),
    );
    builder.close();
}

fn add_rounded_rect(
    builder: &mut PathBuilder,
    vb: &ViewBox,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
) {
    let r = r.min(w * 0.5).min(h * 0.5);
    builder.move_to(vb.pt(x + r, y));
    builder.line_to(vb.pt(x + w - r, y));
    builder.curve_to(vb.pt(x + w, y + r), vb.pt(x + w, y));
    builder.line_to(vb.pt(x + w, y + h - r));
    builder.curve_to(vb.pt(x + w - r, y + h), vb.pt(x + w, y + h));
    builder.line_to(vb.pt(x + r, y + h));
    builder.curve_to(vb.pt(x, y + h - r), vb.pt(x, y + h));
    builder.line_to(vb.pt(x, y + r));
    builder.curve_to(vb.pt(x + r, y), vb.pt(x, y));
    builder.close();
}

/// Adds a circular arc from `start_deg` to `end_deg` (screen coordinates: 0° right, 90° down)
/// using cubic Bezier segments of at most 90° each. Returns the arc endpoint in viewbox space.
fn add_arc(
    builder: &mut PathBuilder,
    vb: &ViewBox,
    cx: f32,
    cy: f32,
    r: f32,
    start_deg: f32,
    end_deg: f32,
) -> (f32, f32) {
    let total_rad = (end_deg - start_deg).to_radians();
    let segments = ((total_rad.abs() / FRAC_PI_2).ceil() as usize).max(1);
    let step = total_rad / segments as f32;
    let start_rad = start_deg.to_radians();

    let mut a0 = start_rad;
    let mut p0x = cx + r * a0.cos();
    let mut p0y = cy + r * a0.sin();
    builder.move_to(vb.pt(p0x, p0y));

    let tangent_factor = (4.0 / 3.0) * (step * 0.25).tan();
    for _ in 0..segments {
        let a1 = a0 + step;
        let p3x = cx + r * a1.cos();
        let p3y = cy + r * a1.sin();
        let c1x = p0x - tangent_factor * r * a0.sin();
        let c1y = p0y + tangent_factor * r * a0.cos();
        let c2x = p3x + tangent_factor * r * a1.sin();
        let c2y = p3y - tangent_factor * r * a1.cos();
        builder.cubic_bezier_to(vb.pt(p3x, p3y), vb.pt(c1x, c1y), vb.pt(c2x, c2y));
        a0 = a1;
        p0x = p3x;
        p0y = p3y;
    }

    (p0x, p0y)
}

fn build_icon_paths(kind: IconKind, bounds: Bounds<Pixels>) -> Vec<Path<Pixels>> {
    let Some(vb) = ViewBox::from_bounds(bounds) else {
        return Vec::new();
    };

    let mut paths = Vec::with_capacity(2);
    let stroke_w = vb.stroke_width();

    match kind {
        IconKind::Pin => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_polyline(&mut stroke, &vb, PIN_BODY, true);
            add_line(&mut stroke, &vb, 7.6, 8.4, 2.5, 13.5);
            push_built(&mut paths, stroke);
        }
        IconKind::PinFilled => {
            let mut fill = PathBuilder::fill();
            add_polyline(&mut fill, &vb, PIN_BODY, true);
            push_built(&mut paths, fill);

            let mut stroke = PathBuilder::stroke(stroke_w);
            add_line(&mut stroke, &vb, 7.6, 8.4, 2.5, 13.5);
            push_built(&mut paths, stroke);
        }
        IconKind::Sun => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_circle(&mut stroke, &vb, 8.0, 8.0, 2.7);
            for idx in 0..8 {
                let angle = idx as f32 * FRAC_PI_4;
                let (sin_a, cos_a) = angle.sin_cos();
                add_line(
                    &mut stroke,
                    &vb,
                    8.0 + 4.9 * cos_a,
                    8.0 + 4.9 * sin_a,
                    8.0 + 6.6 * cos_a,
                    8.0 + 6.6 * sin_a,
                );
            }
            push_built(&mut paths, stroke);
        }
        IconKind::Moon => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            let start_rad = 15.0_f32.to_radians();
            let start_x = 8.0 + 5.4 * start_rad.cos();
            let start_y = 8.0 + 5.4 * start_rad.sin();
            add_arc(&mut stroke, &vb, 8.0, 8.0, 5.4, 15.0, 260.0);
            stroke.cubic_bezier_to(vb.pt(start_x, start_y), vb.pt(6.2, 7.2), vb.pt(8.8, 10.0));
            stroke.close();
            push_built(&mut paths, stroke);
        }
        IconKind::Monitor => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_rounded_rect(&mut stroke, &vb, 2.0, 2.5, 12.0, 8.2, 1.4);
            add_line(&mut stroke, &vb, 8.0, 10.7, 8.0, 13.4);
            add_line(&mut stroke, &vb, 5.0, 13.4, 11.0, 13.4);
            push_built(&mut paths, stroke);
        }
        IconKind::Close => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_line(&mut stroke, &vb, 3.8, 3.8, 12.2, 12.2);
            add_line(&mut stroke, &vb, 12.2, 3.8, 3.8, 12.2);
            push_built(&mut paths, stroke);
        }
        IconKind::Folder => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            stroke.move_to(vb.pt(2.0, 5.0));
            stroke.curve_to(vb.pt(3.0, 4.0), vb.pt(2.0, 4.0));
            stroke.line_to(vb.pt(6.2, 4.0));
            stroke.line_to(vb.pt(7.6, 5.6));
            stroke.line_to(vb.pt(13.0, 5.6));
            stroke.curve_to(vb.pt(14.0, 6.6), vb.pt(14.0, 5.6));
            stroke.line_to(vb.pt(14.0, 12.0));
            stroke.curve_to(vb.pt(13.0, 13.0), vb.pt(14.0, 13.0));
            stroke.line_to(vb.pt(3.0, 13.0));
            stroke.curve_to(vb.pt(2.0, 12.0), vb.pt(2.0, 13.0));
            stroke.close();
            push_built(&mut paths, stroke);
        }
        IconKind::Upload => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_line(&mut stroke, &vb, 8.0, 10.2, 8.0, 2.8);
            add_polyline(
                &mut stroke,
                &vb,
                &[(4.8, 6.0), (8.0, 2.8), (11.2, 6.0)],
                false,
            );
            stroke.move_to(vb.pt(2.4, 10.2));
            stroke.line_to(vb.pt(2.4, 12.0));
            stroke.curve_to(vb.pt(3.4, 13.0), vb.pt(2.4, 13.0));
            stroke.line_to(vb.pt(12.6, 13.0));
            stroke.curve_to(vb.pt(13.6, 12.0), vb.pt(13.6, 13.0));
            stroke.line_to(vb.pt(13.6, 10.2));
            push_built(&mut paths, stroke);
        }
        IconKind::Trash => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_line(&mut stroke, &vb, 2.6, 4.4, 13.4, 4.4);
            add_polyline(
                &mut stroke,
                &vb,
                &[(6.0, 4.4), (6.0, 2.8), (10.0, 2.8), (10.0, 4.4)],
                false,
            );
            stroke.move_to(vb.pt(4.0, 4.4));
            stroke.line_to(vb.pt(4.6, 12.2));
            stroke.curve_to(vb.pt(5.6, 13.2), vb.pt(4.6, 13.2));
            stroke.line_to(vb.pt(10.4, 13.2));
            stroke.curve_to(vb.pt(11.4, 12.2), vb.pt(11.4, 13.2));
            stroke.line_to(vb.pt(12.0, 4.4));
            add_line(&mut stroke, &vb, 6.6, 6.8, 6.8, 10.8);
            add_line(&mut stroke, &vb, 9.4, 6.8, 9.2, 10.8);
            push_built(&mut paths, stroke);
        }
        IconKind::Check => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_polyline(
                &mut stroke,
                &vb,
                &[(2.8, 8.4), (6.4, 11.8), (13.2, 4.4)],
                false,
            );
            push_built(&mut paths, stroke);
        }
        IconKind::Alert => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_circle(&mut stroke, &vb, 8.0, 8.0, 5.8);
            add_line(&mut stroke, &vb, 8.0, 4.6, 8.0, 8.8);
            push_built(&mut paths, stroke);

            let mut fill = PathBuilder::fill();
            add_circle(&mut fill, &vb, 8.0, 11.1, 0.95);
            push_built(&mut paths, fill);
        }
        IconKind::Scissors => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_circle(&mut stroke, &vb, 4.4, 4.4, 2.0);
            add_circle(&mut stroke, &vb, 4.4, 11.6, 2.0);
            add_line(&mut stroke, &vb, 6.1, 5.4, 13.4, 11.8);
            add_line(&mut stroke, &vb, 6.1, 10.6, 13.4, 4.2);
            push_built(&mut paths, stroke);
        }
        IconKind::Sliders => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            for (y, knob_x) in [(4.0, 6.2), (8.0, 10.2), (12.0, 5.8)] {
                add_line(&mut stroke, &vb, 2.2, y, knob_x - 1.4, y);
                add_circle(&mut stroke, &vb, knob_x, y, 1.4);
                add_line(&mut stroke, &vb, knob_x + 1.4, y, 13.8, y);
            }
            push_built(&mut paths, stroke);
        }
        IconKind::Volume => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_polyline(
                &mut stroke,
                &vb,
                &[
                    (2.2, 6.2),
                    (4.8, 6.2),
                    (8.0, 3.4),
                    (8.0, 12.6),
                    (4.8, 9.8),
                    (2.2, 9.8),
                ],
                true,
            );
            add_arc(&mut stroke, &vb, 8.4, 8.0, 2.4, -45.0, 45.0);
            add_arc(&mut stroke, &vb, 8.4, 8.0, 4.6, -48.0, 48.0);
            push_built(&mut paths, stroke);
        }
        IconKind::VolumeMute => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_polyline(
                &mut stroke,
                &vb,
                &[
                    (2.2, 6.2),
                    (4.8, 6.2),
                    (8.0, 3.4),
                    (8.0, 12.6),
                    (4.8, 9.8),
                    (2.2, 9.8),
                ],
                true,
            );
            add_line(&mut stroke, &vb, 10.4, 6.0, 14.0, 9.6);
            add_line(&mut stroke, &vb, 14.0, 6.0, 10.4, 9.6);
            push_built(&mut paths, stroke);
        }
        IconKind::RotateCw => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            let (ex, ey) = add_arc(&mut stroke, &vb, 8.0, 8.0, 5.2, 42.0, 336.0);
            add_polyline(
                &mut stroke,
                &vb,
                &[(ex + 0.1, ey - 2.9), (ex, ey), (ex - 2.9, ey - 0.1)],
                false,
            );
            push_built(&mut paths, stroke);
        }
        IconKind::FlipH => {
            let mut fill = PathBuilder::fill();
            add_polyline(
                &mut fill,
                &vb,
                &[(5.8, 4.0), (2.2, 12.0), (5.8, 12.0)],
                true,
            );
            push_built(&mut paths, fill);

            let mut stroke = PathBuilder::stroke(stroke_w);
            add_line(&mut stroke, &vb, 8.0, 2.2, 8.0, 4.8);
            add_line(&mut stroke, &vb, 8.0, 6.7, 8.0, 9.3);
            add_line(&mut stroke, &vb, 8.0, 11.2, 8.0, 13.8);
            add_polyline(
                &mut stroke,
                &vb,
                &[(10.2, 4.0), (13.8, 12.0), (10.2, 12.0)],
                true,
            );
            push_built(&mut paths, stroke);
        }
        IconKind::FlipV => {
            let mut fill = PathBuilder::fill();
            add_polyline(
                &mut fill,
                &vb,
                &[(4.0, 5.8), (12.0, 2.2), (12.0, 5.8)],
                true,
            );
            push_built(&mut paths, fill);

            let mut stroke = PathBuilder::stroke(stroke_w);
            add_line(&mut stroke, &vb, 2.2, 8.0, 4.8, 8.0);
            add_line(&mut stroke, &vb, 6.7, 8.0, 9.3, 8.0);
            add_line(&mut stroke, &vb, 11.2, 8.0, 13.8, 8.0);
            add_polyline(
                &mut stroke,
                &vb,
                &[(4.0, 10.2), (12.0, 13.8), (12.0, 10.2)],
                true,
            );
            push_built(&mut paths, stroke);
        }
        IconKind::Crop => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_polyline(
                &mut stroke,
                &vb,
                &[(4.6, 2.0), (4.6, 11.4), (14.0, 11.4)],
                false,
            );
            add_polyline(
                &mut stroke,
                &vb,
                &[(2.0, 4.6), (11.4, 4.6), (11.4, 14.0)],
                false,
            );
            push_built(&mut paths, stroke);
        }
        IconKind::Sparkles => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            stroke.move_to(vb.pt(6.8, 3.6));
            stroke.curve_to(vb.pt(11.6, 8.4), vb.pt(6.8, 8.4));
            stroke.curve_to(vb.pt(6.8, 13.2), vb.pt(6.8, 8.4));
            stroke.curve_to(vb.pt(2.0, 8.4), vb.pt(6.8, 8.4));
            stroke.curve_to(vb.pt(6.8, 3.6), vb.pt(6.8, 8.4));
            stroke.close();
            add_line(&mut stroke, &vb, 12.4, 2.0, 12.4, 5.2);
            add_line(&mut stroke, &vb, 10.8, 3.6, 14.0, 3.6);
            push_built(&mut paths, stroke);
        }
        IconKind::Refresh => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            let (ex1, ey1) = add_arc(&mut stroke, &vb, 8.0, 8.0, 5.0, 200.0, 336.0);
            add_polyline(
                &mut stroke,
                &vb,
                &[(ex1 + 0.1, ey1 - 2.6), (ex1, ey1), (ex1 - 2.6, ey1 - 0.1)],
                false,
            );
            let (ex2, ey2) = add_arc(&mut stroke, &vb, 8.0, 8.0, 5.0, 20.0, 156.0);
            add_polyline(
                &mut stroke,
                &vb,
                &[(ex2 - 0.1, ey2 + 2.6), (ex2, ey2), (ex2 + 2.6, ey2 + 0.1)],
                false,
            );
            push_built(&mut paths, stroke);
        }
        IconKind::Film => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_rounded_rect(&mut stroke, &vb, 2.2, 2.8, 11.6, 10.4, 1.4);
            add_line(&mut stroke, &vb, 5.0, 2.8, 5.0, 13.2);
            add_line(&mut stroke, &vb, 11.0, 2.8, 11.0, 13.2);
            add_line(&mut stroke, &vb, 2.2, 8.0, 13.8, 8.0);
            add_line(&mut stroke, &vb, 2.2, 5.4, 5.0, 5.4);
            add_line(&mut stroke, &vb, 2.2, 10.6, 5.0, 10.6);
            add_line(&mut stroke, &vb, 11.0, 5.4, 13.8, 5.4);
            add_line(&mut stroke, &vb, 11.0, 10.6, 13.8, 10.6);
            push_built(&mut paths, stroke);
        }
        IconKind::Image => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_rounded_rect(&mut stroke, &vb, 2.2, 2.6, 11.6, 10.8, 1.4);
            add_polyline(
                &mut stroke,
                &vb,
                &[
                    (3.0, 12.6),
                    (6.4, 9.0),
                    (8.6, 11.2),
                    (10.6, 9.2),
                    (13.4, 12.2),
                ],
                false,
            );
            push_built(&mut paths, stroke);

            let mut fill = PathBuilder::fill();
            add_circle(&mut fill, &vb, 5.6, 5.8, 1.05);
            push_built(&mut paths, fill);
        }
        IconKind::Music => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_polyline(
                &mut stroke,
                &vb,
                &[(6.2, 11.6), (6.2, 4.2), (13.0, 2.8), (13.0, 10.2)],
                false,
            );
            push_built(&mut paths, stroke);

            let mut fill = PathBuilder::fill();
            add_circle(&mut fill, &vb, 4.6, 11.8, 1.7);
            add_circle(&mut fill, &vb, 11.4, 10.4, 1.7);
            push_built(&mut paths, fill);
        }
        IconKind::ChevronDown => {
            let mut stroke = PathBuilder::stroke(stroke_w);
            add_polyline(
                &mut stroke,
                &vb,
                &[(3.8, 6.2), (8.0, 10.4), (12.2, 6.2)],
                false,
            );
            push_built(&mut paths, stroke);
        }
    }

    paths
}

#[cfg(test)]
mod tests {
    use gpui::{Bounds, point, px, size};

    use super::{IconKind, build_icon_paths};

    const ALL_ICONS: &[IconKind] = &[
        IconKind::Pin,
        IconKind::PinFilled,
        IconKind::Sun,
        IconKind::Moon,
        IconKind::Monitor,
        IconKind::Close,
        IconKind::Folder,
        IconKind::Upload,
        IconKind::Trash,
        IconKind::Check,
        IconKind::Alert,
        IconKind::Scissors,
        IconKind::Sliders,
        IconKind::Volume,
        IconKind::VolumeMute,
        IconKind::RotateCw,
        IconKind::FlipH,
        IconKind::FlipV,
        IconKind::Crop,
        IconKind::Sparkles,
        IconKind::Refresh,
        IconKind::Film,
        IconKind::Image,
        IconKind::Music,
        IconKind::ChevronDown,
    ];

    #[test]
    fn every_icon_builds_valid_paths_across_sizes() {
        for side in [12.0, 16.0, 24.0] {
            let bounds = Bounds::new(point(px(4.0), px(6.0)), size(px(side), px(side)));
            for &kind in ALL_ICONS {
                let paths = build_icon_paths(kind, bounds);
                assert!(
                    !paths.is_empty(),
                    "expected {kind:?} at {side}px to produce tessellated paths"
                );
            }
        }
    }

    #[test]
    fn zero_bounds_produce_no_paths_and_do_not_panic() {
        let zero = Bounds::new(point(px(0.0), px(0.0)), size(px(0.0), px(0.0)));
        for &kind in ALL_ICONS {
            assert!(build_icon_paths(kind, zero).is_empty());
        }
    }
}
