//! Simple volumes seated on a plane, with +Z pointing out from the head.

use glam::{Mat4, Vec3};
use sculpt_geom::{Aabb, TriMesh};
use sculpt_hands::body::{Body, Group};
use sculpt_hands::shapes::Shape;

use crate::figure::Figure;
use crate::settings::{Part, Settings};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ear {
    pub height: f32,
    pub width: f32,
    pub thickness: f32,
    pub point: f32,
    pub tilt: f32,
}

impl Default for Ear {
    fn default() -> Self {
        Self { height: 1.0, width: 1.0, thickness: 1.0, point: 0.0, tilt: 8.0 }
    }
}

impl Ear {
    fn body(self) -> Body {
        let size = Vec3::new(self.width, self.height, self.thickness);
        let p = self.point;
        let mut core = Group::new(0.005);
        core.push(Shape::ellipsoid(Vec3::new(-0.002, 0.001, -0.002) * size, Vec3::new(0.017, 0.030, 0.013) * size));
        core.push(Shape::ellipsoid(Vec3::new(-0.005, -0.021, -0.002) * size, Vec3::new(0.011, 0.013, 0.010) * size));
        core.push(Shape::ellipsoid(
            Vec3::new(0.003 + 0.010 * p, 0.016 + 0.023 * p, 0.001) * size,
            Vec3::new(0.014 - 0.009 * p, 0.017 + 0.010 * p, 0.010 - 0.003 * p) * size,
        ));
        Body { core, ..Body::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nose {
    pub length: f32,
    pub width: f32,
    pub projection: f32,
    pub bridge: f32,
}

impl Default for Nose {
    fn default() -> Self {
        Self { length: 1.0, width: 1.0, projection: 1.0, bridge: 1.0 }
    }
}

impl Nose {
    fn body(self) -> Body {
        let size = Vec3::new(self.width, self.length, self.projection);
        let mut core = Group::new(0.006);
        core.push(Shape::ellipsoid(Vec3::new(0.0, 0.011, -0.002) * size, Vec3::new(0.011 * self.bridge, 0.033, 0.017) * size));
        core.push(Shape::ellipsoid(Vec3::new(0.0, -0.015, 0.009) * size, Vec3::new(0.014, 0.014, 0.020) * size));
        core.push(Shape::ellipsoid(Vec3::new(0.0, -0.021, -0.002) * size, Vec3::new(0.020, 0.011, 0.016) * size));
        Body { core, ..Body::default() }
    }
}

pub struct Feature {
    name: &'static str,
    body: Body,
    transform: Mat4,
}

impl Feature {
    pub fn bounds(&self) -> Aabb {
        transformed_bounds(self.body.field().bounds(), self.transform)
    }

    pub fn mesh(self, detail: f32) -> Result<(&'static str, TriMesh), String> {
        // Sample each small feature in its own units, independently of the body's grid.
        let cell = self.body.field().bounds().size().max_element() / (detail * 0.35);
        let mut mesh = self.body.mesh(cell)?;
        mesh.transform(&self.transform);
        Ok((self.name, mesh))
    }
}

pub fn transformed_bounds(bounds: Aabb, transform: Mat4) -> Aabb {
    let mut out = Aabb::EMPTY;
    for x in [bounds.min.x, bounds.max.x] {
        for y in [bounds.min.y, bounds.max.y] {
            for z in [bounds.min.z, bounds.max.z] {
                out.grow(transform.transform_point3(Vec3::new(x, y, z)));
            }
        }
    }
    out
}

pub fn standalone(s: Settings) -> Feature {
    let scale = Mat4::from_scale(Vec3::splat(s.face_scale));
    if s.part == Part::Ear {
        let tilt = Mat4::from_rotation_z(-s.ear.tilt.to_radians());
        let side = Mat4::from_scale(Vec3::new(s.ear_side.sign(), 1.0, 1.0));
        Feature { name: "Ear", body: s.ear.body(), transform: scale * side * tilt }
    } else {
        Feature { name: "Nose", body: s.nose.body(), transform: scale }
    }
}

pub fn attached(s: Settings, figure: &Figure) -> Vec<Feature> {
    let mut parts = Vec::new();
    if !s.part.has_head() {
        return parts;
    }
    let size = Mat4::from_scale(Vec3::splat(s.head_size));
    if s.head_ears {
        let turn = Mat4::from_rotation_y(58.0_f32.to_radians());
        let tilt = Mat4::from_rotation_z(-s.ear.tilt.to_radians());
        let right = Mat4::from_translation(figure.ear_seat) * turn * tilt * size;
        let left = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0)) * right;
        let ear = s.ear.body();
        parts.push(Feature { name: "Left Ear", body: ear.clone(), transform: left });
        parts.push(Feature { name: "Right Ear", body: ear, transform: right });
    }
    if s.head_nose {
        parts.push(Feature { name: "Nose", body: s.nose.body(), transform: Mat4::from_translation(figure.nose_seat) * size });
    }
    parts
}
