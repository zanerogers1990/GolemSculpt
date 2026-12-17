//! Trace a silhouette on a camera-facing plane and give it depth as an editable Shape Builder piece.

use glam::{Mat3, Quat, Vec2, Vec3};
use sculpt_solid::field::piece_raycast;
use sculpt_solid::model::{MAX_POINTS, MIN_HALF, Outline};
use sculpt_solid::{Kind, Piece};
use sculpt_toolkit::{Ctx, Draw, View};

use crate::panel::ACCENT_SHAPES;
use crate::shapes::Space;
use crate::tool::ShapesTool;

const SAMPLE_SPACING: f32 = 2.0;
const MAX_SAMPLES: usize = 512;

pub(crate) struct Lasso {
    view: View,
    through: Vec3,
    path: Vec<Vec2>,
}

impl Lasso {
    pub fn new(cx: &Ctx, through: Vec3) -> Self {
        Self {
            view: cx.view,
            through,
            path: vec![cx.pointer],
        }
    }

    pub fn sample(&mut self, point: Vec2) {
        let spacing = SAMPLE_SPACING * self.view.pixels_per_point;
        if !point.is_finite()
            || self
                .path
                .last()
                .is_some_and(|last| last.distance_squared(point) < spacing * spacing)
        {
            return;
        }
        if self.path.len() == MAX_SAMPLES {
            let last = self.path[MAX_SAMPLES - 1];
            let mut index = 0;
            self.path.retain(|_| {
                let keep = index % 2 == 0;
                index += 1;
                keep
            });
            self.path.push(last);
        }
        self.path.push(point);
    }

    fn world(&self, point: Vec2) -> Option<Vec3> {
        self.view.on_facing_plane(point, self.through)
    }

    fn fit(&self, space: Space, mut piece: Piece) -> Option<Piece> {
        let points = outline_points(&self.path, self.view.pixels_per_point);
        if points.len() < 3 {
            return None;
        }
        let twice_area: f32 = (1..points.len() - 1)
            .map(|i| (points[i] - points[0]).perp_dot(points[i + 1] - points[0]))
            .sum();
        if twice_area.abs() < (4.0 * self.view.pixels_per_point).powi(2) {
            return None;
        }
        let inverse = space.matrix().inverse();
        // Under uneven object scale, the screen axes can become oblique. Build an
        // orthonormal frame in their plane so the stored outline still fits the trace.
        let right = inverse.transform_vector3(self.view.right).try_normalize()?;
        let normal = right.cross(inverse.transform_vector3(self.view.up)).try_normalize()?;
        let up = normal.cross(right);
        let plane = inverse.transform_point3(self.through);
        let points: Vec<Vec2> = points
            .iter()
            .map(|&point| {
                let local = inverse.transform_vector3(self.world(point)? - self.through);
                Some(Vec2::new(local.dot(right), local.dot(up)))
            })
            .collect::<Option<_>>()?;
        let lo = points.iter().copied().fold(Vec2::splat(f32::INFINITY), Vec2::min);
        let hi = points.iter().copied().fold(Vec2::splat(f32::NEG_INFINITY), Vec2::max);
        let centre = (hi + lo) * 0.5;
        let half = (hi - lo) * 0.5;
        if !half.is_finite() || half.min_element() < MIN_HALF {
            return None;
        }
        let points: Vec<Vec2> = points.iter().map(|p| (*p - centre) / half).collect();
        piece.outline = Outline::new(&points);
        piece.position = plane + centre.x * right + centre.y * up;
        piece.rotation = Quat::from_mat3(&Mat3::from_cols(right, normal, -up));
        piece.half = Vec3::new(half.x, (0.3 * half.max_element()).max(MIN_HALF), half.y);
        Some(piece.sane())
    }
}

/// Keep the corners that deviate most from the straight segments fitted so far.
/// Start with two spans of the loop, so the closing edge is fitted as well.
fn outline_points(mut path: &[Vec2], pixels_per_point: f32) -> Vec<Vec2> {
    let tolerance = 1.5 * pixels_per_point;
    if path.len() >= 3 && path[0].distance(*path.last().unwrap()) < SAMPLE_SPACING * pixels_per_point {
        path = &path[..path.len() - 1];
    }
    let Some((far, _)) = path
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, p)| (i, p.distance_squared(path[0])))
        .max_by(|a, b| a.1.total_cmp(&b.1))
    else {
        return Vec::new();
    };
    let mut corners = vec![0, far, path.len()];
    while corners.len() <= MAX_POINTS {
        let mut best = None;
        let mut error = tolerance * tolerance;
        for (span, pair) in corners.windows(2).enumerate() {
            let (start, end) = (pair[0], pair[1]);
            let a = path[start];
            let edge = path[end % path.len()] - a;
            let len = edge.length_squared().max(f32::EPSILON);
            for (offset, &point) in path[start + 1..end].iter().enumerate() {
                let relative = point - a;
                let along = (relative.dot(edge) / len).clamp(0.0, 1.0);
                let distance = (relative - along * edge).length_squared();
                if distance > error {
                    error = distance;
                    best = Some((span + 1, start + 1 + offset));
                }
            }
        }
        let Some((span, index)) = best else { break };
        corners.insert(span, index);
    }
    corners.pop();
    corners.into_iter().map(|index| path[index]).collect()
}

impl ShapesTool {
    /// New forms share the reference object's centre, even if the first trace is off to one side.
    pub(crate) fn lasso_origin(&self, cx: &Ctx) -> Vec3 {
        let scene = cx.scene();
        let active = scene.active();
        if scene.info(active).is_some_and(|info| info.visible) {
            let bounds = scene.bounds(active);
            if !bounds.is_empty() {
                return bounds.center();
            }
        }
        Vec3::ZERO
    }

    pub(crate) fn lasso_plane(&self, cx: &Ctx) -> Vec3 {
        if self.session.shapes.is_empty() {
            self.lasso_origin(cx)
        } else {
            self.middle(cx)
        }
    }

    pub(crate) fn finish_lasso(&mut self, cx: &mut Ctx, mut trace: Lasso) {
        if self.session.shapes.len() >= crate::shapes::MAX_SHAPES {
            self.say(cx, format!("This object already has {} shapes.", crate::shapes::MAX_SHAPES), false);
            return;
        }
        trace.sample(cx.pointer);
        let piece = self.make_piece(Kind::Lasso, trace.through, self.default_radius(cx));
        let Some(mut piece) = trace.fit(self.space, piece) else {
            self.say(cx, "Draw an outline that encloses an area.", false);
            return;
        };
        let into = self.group_for_new();
        if let Some(warp) = into.and_then(|id| sculpt_solid::Warp::of_group(&self.session.shapes.build, id)) {
            piece = crate::bend::unseen(&piece, &warp, warp.middle());
        }
        self.add_piece(cx, piece, None, into);
        self.say(cx, "Adjust Depth in Shape Builder. Use the gizmo to move or turn the form.", true);
    }

    pub(crate) fn draw_lasso(&self, cx: &Ctx, draw: &mut Draw, trace: &Lasso) {
        let stroke = |draw: &mut Draw, path: &[Vec2], color| {
            draw.overlay.polyline(path, 1.5, color, false);
            if path.len() > 2 {
                draw.overlay.dashed(path[0], path[path.len() - 1], 1.5, color, 5.0, 4.0);
            }
        };
        let mirror = self.session.shapes.build.mirror;
        if mirror.into_iter().any(|on| on) {
            let space = if self.session.shapes.is_empty() && self.session.object().is_none() {
                Space {
                    offset: self.lasso_origin(cx),
                    ..self.space
                }
            } else {
                self.space
            };
            let inverse = space.matrix().inverse();
            let points: Vec<Vec3> = trace
                .path
                .iter()
                .filter_map(|&p| trace.world(p))
                .map(|p| inverse.transform_point3(p))
                .collect();
            for mask in 1..8 {
                let axes = std::array::from_fn(|i| mask & (1 << i) != 0);
                if (0..3).any(|i| axes[i] && !mirror[i]) {
                    continue;
                }
                let side = mirror_signs(axes);
                let path: Vec<Vec2> = points.iter().filter_map(|p| cx.view.project(space.to_world(*p * side))).collect();
                stroke(draw, &path, ACCENT_SHAPES.gamma_multiply(0.65));
            }
        }
        stroke(draw, &trace.path, ACCENT_SHAPES);
    }

    /// Which side of the mirror was grabbed, so a drag from either side follows the pointer.
    pub(crate) fn lasso_drag_side(&self, cx: &Ctx, piece: &Piece) -> Vec3 {
        let build = &self.session.shapes.build;
        if piece.kind != Kind::Lasso || !build.mirror.into_iter().any(|on| on) || build.radial.is_on() {
            return Vec3::ONE;
        }
        let ray = cx.view.ray(cx.pointer).transformed(&self.space.matrix().inverse());
        build
            .instances(piece)
            .iter()
            .filter_map(|copy| Some((piece_raycast(copy, ray.origin, ray.dir)?, mirror_signs(copy.flip))))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(Vec3::ONE, |(_, side)| side)
    }
}

fn mirror_signs(axes: [bool; 3]) -> Vec3 {
    Vec3::from_array(axes.map(|flip| if flip { -1.0 } else { 1.0 }))
}
