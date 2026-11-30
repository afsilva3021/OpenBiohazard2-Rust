//! Debug overlay geometry, migrated from Go `geometry/debuggeometry.go`,
//! `geometry/scageometry.go`, `geometry/circle.go`, `geometry/ellipse.go`,
//! `geometry/quad.go` and `render/debugentity.go` (`BuildAllDebugEntities`,
//! `NewCameraSwitchDebugEntity`, `NewEnemyDebugEntity`).
//!
//! Everything is a triangle list in world space, grouped by Go's colours.

use crate::world::CollisionEntity;

/// Go `DEBUG_COLOR_*` (RGBA).
pub const COLOR_COLLISION: [f32; 4] = [1.0, 0.0, 0.0, 0.3];
pub const COLOR_CAMERA_SWITCH: [f32; 4] = [0.0, 1.0, 0.0, 0.3];
pub const COLOR_DOOR: [f32; 4] = [0.0, 0.0, 1.0, 0.3];
pub const COLOR_TRIGGER: [f32; 4] = [0.0, 1.0, 1.0, 0.3];
pub const COLOR_SLOPE: [f32; 4] = [1.0, 0.0, 1.0, 0.3];
pub const COLOR_ENEMY: [f32; 4] = [1.0, 1.0, 0.0, 0.5];

/// Go approximates circles and ellipses with 8 triangles.
const ROUND_SEGMENTS: usize = 8;
/// Go `NewEnemyDebugEntity` half extents.
const ENEMY_HALF: [f32; 3] = [600.0, 1600.0, 600.0];

/// One colour range of the overlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DebugRange {
    pub color: [f32; 4],
    pub first: usize,
    pub count: usize,
}

/// Triangle-list vertices plus the colour of each range.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DebugMesh {
    pub vertices: Vec<[f32; 3]>,
    pub ranges: Vec<DebugRange>,
}

/// What the overlay shows, already resolved by the caller.
pub struct DebugScene<'a> {
    pub collision: &'a [CollisionEntity],
    /// RVD regions checked from the active camera.
    pub camera_switches: &'a [[[f32; 2]; 4]],
    pub doors: &'a [[[f32; 2]; 4]],
    /// Item areas and AOT triggers (both cyan in Go).
    pub triggers: &'a [[[f32; 2]; 4]],
    pub enemies: &'a [[f32; 3]],
}

impl DebugMesh {
    /// Go `RenderFrame` order: camera switches, then `BuildAllDebugEntities`
    /// (doors, collision, slopes, items/triggers), plus the enemy boxes.
    pub fn build(scene: &DebugScene) -> Self {
        let mut mesh = Self::default();
        mesh.group(COLOR_CAMERA_SWITCH, |vertices| {
            for corners in scene.camera_switches {
                flat_quad(vertices, corners);
            }
        });
        mesh.group(COLOR_DOOR, |vertices| {
            for corners in scene.doors {
                flat_quad(vertices, corners);
            }
        });
        mesh.group(COLOR_COLLISION, |vertices| {
            for entity in scene.collision {
                collision_shape(vertices, entity);
            }
        });
        mesh.group(COLOR_SLOPE, |vertices| {
            for entity in scene.collision {
                sloped_surface(vertices, entity);
            }
        });
        mesh.group(COLOR_TRIGGER, |vertices| {
            for corners in scene.triggers {
                flat_quad(vertices, corners);
            }
        });
        mesh.group(COLOR_ENEMY, |vertices| {
            for &position in scene.enemies {
                enemy_box(vertices, position);
            }
        });
        mesh
    }

    fn group(&mut self, color: [f32; 4], fill: impl FnOnce(&mut Vec<[f32; 3]>)) {
        let first = self.vertices.len();
        fill(&mut self.vertices);
        let count = self.vertices.len() - first;
        if count > 0 {
            self.ranges.push(DebugRange {
                color,
                first,
                count,
            });
        }
    }
}

/// Go `NewQuad`: (v0, v1, v2) and (v0, v3, v2).
fn quad(vertices: &mut Vec<[f32; 3]>, corners: [[f32; 3]; 4]) {
    vertices.extend_from_slice(&[corners[0], corners[1], corners[2]]);
    vertices.extend_from_slice(&[corners[0], corners[3], corners[2]]);
}

fn flat_quad(vertices: &mut Vec<[f32; 3]>, corners: &[[f32; 2]; 4]) {
    quad(vertices, corners.map(|[x, z]| [x, 0.0, z]));
}

/// Go `NewCircle` / `NewEllipse`: a fan of 8 triangles around the centre.
fn ellipse(vertices: &mut Vec<[f32; 3]>, center: [f32; 3], radius_x: f32, radius_z: f32) {
    for segment in 0..ROUND_SEGMENTS {
        let angle = |step: usize| (step as f32 * 360.0 / ROUND_SEGMENTS as f32).to_radians();
        let point = |a: f32| {
            [
                center[0] + radius_x * a.cos(),
                center[1],
                center[2] + radius_z * a.sin(),
            ]
        };
        vertices.push(center);
        vertices.push(point(angle(segment)));
        vertices.push(point(angle(segment + 1)));
    }
}

/// Go `NewCollisionDebugEntity` for one SCA element.
fn collision_shape(vertices: &mut Vec<[f32; 3]>, entity: &CollisionEntity) {
    let (x, z) = (entity.x as f32, entity.z as f32);
    let (w, d) = (entity.width as f32, entity.density as f32);
    let p = |px: f32, pz: f32| [px, 0.0, pz];
    match entity.shape {
        0 => quad(
            vertices,
            [p(x, z), p(x, z + d), p(x + w, z + d), p(x + w, z)],
        ),
        1 => vertices.extend_from_slice(&[p(x, z + d), p(x + w, z + d), p(x + w, z)]),
        2 => vertices.extend_from_slice(&[p(x, z), p(x, z + d), p(x + w, z + d)]),
        3 => vertices.extend_from_slice(&[p(x, z), p(x + w, z + d), p(x + w, z)]),
        6 => {
            let radius = w / 2.0;
            ellipse(vertices, p(x + radius, z + radius), radius, radius);
        }
        // 7: major axis along X; 8: along Z. Both reduce to half extents.
        7 | 8 => ellipse(vertices, p(x + w / 2.0, z + d / 2.0), w / 2.0, d / 2.0),
        _ => {}
    }
}

/// Go `NewSlopedRectangle` for ramps (11) and stairs (12).
fn sloped_surface(vertices: &mut Vec<[f32; 3]>, entity: &CollisionEntity) {
    if entity.shape != 11 && entity.shape != 12 {
        return;
    }
    let (x, z) = (entity.x as f32, entity.z as f32);
    let (w, d) = (entity.width as f32, entity.density as f32);
    let h = entity.slope_height;
    let corners = match entity.slope_type {
        Some(0) => [
            [x, 0.0, z],
            [x, 0.0, z + d],
            [x + w, h, z + d],
            [x + w, h, z],
        ],
        Some(1) => [
            [x, h, z],
            [x, h, z + d],
            [x + w, 0.0, z + d],
            [x + w, 0.0, z],
        ],
        Some(2) => [
            [x, 0.0, z],
            [x, h, z + d],
            [x + w, h, z + d],
            [x + w, 0.0, z],
        ],
        Some(3) => [
            [x, h, z],
            [x, 0.0, z + d],
            [x + w, 0.0, z + d],
            [x + w, h, z],
        ],
        _ => return,
    };
    quad(vertices, corners);
}

/// Go `NewEnemyDebugEntity`: a 1200×3200×1200 box whose centre is moved
/// down (towards +Y, the floor) by its half height.
fn enemy_box(vertices: &mut Vec<[f32; 3]>, position: [f32; 3]) {
    let [hx, hy, hz] = ENEMY_HALF;
    let c = [position[0], position[1] - hy, position[2]];
    let v = |sx: f32, sy: f32, sz: f32| [c[0] + sx * hx, c[1] + sy * hy, c[2] + sz * hz];
    let faces = [
        [
            v(-1., -1., 1.),
            v(1., -1., 1.),
            v(1., 1., 1.),
            v(-1., 1., 1.),
        ],
        [
            v(1., -1., -1.),
            v(-1., -1., -1.),
            v(-1., 1., -1.),
            v(1., 1., -1.),
        ],
        [
            v(-1., -1., -1.),
            v(-1., -1., 1.),
            v(-1., 1., 1.),
            v(-1., 1., -1.),
        ],
        [
            v(1., -1., 1.),
            v(1., -1., -1.),
            v(1., 1., -1.),
            v(1., 1., 1.),
        ],
        [
            v(-1., 1., 1.),
            v(1., 1., 1.),
            v(1., 1., -1.),
            v(-1., 1., -1.),
        ],
        [
            v(-1., -1., -1.),
            v(1., -1., -1.),
            v(1., -1., 1.),
            v(-1., -1., 1.),
        ],
    ];
    for face in faces {
        quad(vertices, face);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity(shape: u16, slope_type: Option<u8>) -> CollisionEntity {
        CollisionEntity {
            index: 0,
            x: 100,
            z: 200,
            width: 40,
            density: 60,
            shape,
            slope_height: -1800.0,
            slope_type,
            ramp_bottom: 0.0,
            floor_mask: 1,
        }
    }

    fn build(collision: &[CollisionEntity]) -> DebugMesh {
        DebugMesh::build(&DebugScene {
            collision,
            camera_switches: &[],
            doors: &[],
            triggers: &[],
            enemies: &[],
        })
    }

    #[test]
    fn collision_shapes_use_go_vertex_counts() {
        for (shape, count) in [
            (0, 6),
            (1, 3),
            (2, 3),
            (3, 3),
            (6, 24),
            (7, 24),
            (8, 24),
            (9, 0),
        ] {
            let mesh = build(&[entity(shape, None)]);
            assert_eq!(mesh.vertices.len(), count, "shape {shape}");
        }
        let rectangle = build(&[entity(0, None)]);
        assert_eq!(
            rectangle.vertices,
            vec![
                [100.0, 0.0, 200.0],
                [100.0, 0.0, 260.0],
                [140.0, 0.0, 260.0],
                [100.0, 0.0, 200.0],
                [140.0, 0.0, 200.0],
                [140.0, 0.0, 260.0],
            ]
        );
    }

    #[test]
    fn slopes_rise_on_the_side_of_their_type() {
        let mesh = build(&[entity(11, Some(0))]);
        // Shape 11 is drawn twice: not as a flat collision shape, as a slope.
        assert_eq!(mesh.ranges.len(), 1);
        assert_eq!(mesh.ranges[0].color, COLOR_SLOPE);
        assert_eq!(mesh.vertices[0], [100.0, 0.0, 200.0]);
        assert_eq!(mesh.vertices[2], [140.0, -1800.0, 260.0]);
        let flipped = build(&[entity(12, Some(1))]);
        assert_eq!(flipped.vertices[0], [100.0, -1800.0, 200.0]);
    }

    #[test]
    fn groups_follow_go_order_and_skip_empty_ranges() {
        let quad = [[0.0, 0.0], [0.0, 10.0], [10.0, 10.0], [10.0, 0.0]];
        let mesh = DebugMesh::build(&DebugScene {
            collision: &[entity(0, None)],
            camera_switches: &[quad],
            doors: &[quad],
            triggers: &[],
            enemies: &[[0.0, 0.0, 0.0]],
        });
        let colors: Vec<_> = mesh.ranges.iter().map(|range| range.color).collect();
        assert_eq!(
            colors,
            vec![
                COLOR_CAMERA_SWITCH,
                COLOR_DOOR,
                COLOR_COLLISION,
                COLOR_ENEMY
            ]
        );
        let enemy = mesh.ranges[3];
        assert_eq!(enemy.count, 36);
        let ys: Vec<f32> = mesh.vertices[enemy.first..].iter().map(|v| v[1]).collect();
        assert!(ys.iter().all(|&y| y == 0.0 || y == -3200.0));
        assert_eq!(mesh.vertices.len(), enemy.first + enemy.count);
    }
}
