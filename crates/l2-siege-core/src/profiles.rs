//! Pure castle siege profile lookup and standard layout coordinate transforms.

use crate::profiles_data::{
    CastleProfileDef, Point3, StandardLayoutDef, STANDARD_LAYOUTS, STATIC_PROFILES,
};

pub fn static_profile(id: i32) -> Option<&'static CastleProfileDef> {
    STATIC_PROFILES.iter().find(|p| p.id == id)
}

pub fn standard_layout(id: i32) -> Option<&'static StandardLayoutDef> {
    STANDARD_LAYOUTS.iter().find(|l| l.castle_id == id)
}

pub fn transform_point(pt: Point3, origin: Point3, target: Point3, rotation: i32) -> Point3 {
    let dx = pt.loc_x - origin.loc_x;
    let dy = pt.loc_y - origin.loc_y;
    let (rx, ry) = if rotation == 32_768 {
        (-dx, -dy)
    } else {
        (-dy, dx)
    };
    Point3 {
        loc_x: target.loc_x + rx,
        loc_y: target.loc_y + ry,
        loc_z: target.loc_z + pt.loc_z - origin.loc_z,
    }
}

pub fn transform_bounds(
    bounds: [f64; 6],
    origin: Point3,
    target: Point3,
    rotation: i32,
) -> [f64; 6] {
    let a = transform_point(
        Point3 {
            loc_x: bounds[0],
            loc_y: bounds[1],
            loc_z: bounds[2],
        },
        origin,
        target,
        rotation,
    );
    let b = transform_point(
        Point3 {
            loc_x: bounds[3],
            loc_y: bounds[4],
            loc_z: bounds[5],
        },
        origin,
        target,
        rotation,
    );
    [
        a.loc_x.min(b.loc_x),
        a.loc_y.min(b.loc_y),
        a.loc_z,
        a.loc_x.max(b.loc_x),
        a.loc_y.max(b.loc_y),
        b.loc_z,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_profiles_and_standard_layouts_are_present() {
        assert!(static_profile(1).is_some());
        assert!(static_profile(5).is_some());
        assert!(static_profile(7).is_some());
        assert!(standard_layout(3).is_some());
        assert_eq!(standard_layout(3).map(|l| l.bridge_bypass.len()), Some(2));
    }
}
