//! Trade meeting anchor geometry and compatibility rules.

#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    pub unknown: bool,
    pub town: Option<String>,
    pub loc_x: f64,
    pub loc_y: f64,
    pub loc_z: f64,
}

pub fn same_point(a: &Anchor, b: &Anchor) -> bool {
    if a.unknown || b.unknown {
        return false;
    }
    a.town == b.town
        && a.loc_x == b.loc_x
        && a.loc_y == b.loc_y
        && a.loc_z == b.loc_z
}

pub fn compatible(town: Option<&str>, anchors: &[Option<Anchor>]) -> bool {
    let target_town = match town {
        Some(t) if !t.is_empty() => t,
        _ => {
            // If all anchors are None, compatible returns true (matches JS loop).
            return anchors.iter().all(|a| a.is_none());
        }
    };

    let mut first: Option<&Anchor> = None;
    for anchor_opt in anchors {
        let Some(anchor) = anchor_opt.as_ref() else {
            continue;
        };
        if anchor.unknown || anchor.town.as_deref() != Some(target_town) {
            return false;
        }
        if let Some(prev) = first {
            if !same_point(prev, anchor) {
                return false;
            }
        } else {
            first = Some(anchor);
        }
    }
    true
}

pub fn compatible_two(
    town: Option<&str>,
    a: Option<&Anchor>,
    b: Option<&Anchor>,
) -> bool {
    let target_town = town.filter(|t| !t.is_empty());
    if let Some(anchor_a) = a {
        if anchor_a.unknown || target_town.is_none() || anchor_a.town.as_deref() != target_town {
            return false;
        }
        if let Some(anchor_b) = b {
            if anchor_b.unknown || !same_point(anchor_a, anchor_b) {
                return false;
            }
        }
    } else if let Some(anchor_b) = b {
        if anchor_b.unknown || target_town.is_none() || anchor_b.town.as_deref() != target_town {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchor(town: &str, x: f64, y: f64, z: f64) -> Anchor {
        Anchor {
            unknown: false,
            town: Some(town.to_string()),
            loc_x: x,
            loc_y: y,
            loc_z: z,
        }
    }

    #[test]
    fn anchor_compatibility_checks() {
        let a1 = anchor("Giran", 10.0, 20.0, 30.0);
        let a2 = anchor("Giran", 10.0, 20.0, 30.0);
        let a3 = anchor("Giran", 11.0, 20.0, 30.0);
        let unk = Anchor {
            unknown: true,
            town: None,
            loc_x: 0.0,
            loc_y: 0.0,
            loc_z: 0.0,
        };

        assert!(compatible(Some("Giran"), &[None, None]));
        assert!(compatible(None, &[None, None]));
        assert!(!compatible(None, &[Some(a1.clone())]));
        assert!(compatible(Some("Giran"), &[Some(a1.clone()), Some(a2.clone())]));
        assert!(!compatible(Some("Giran"), &[Some(a1.clone()), Some(a3.clone())]));
        assert!(!compatible(Some("Oren"), &[Some(a1.clone())]));
        assert!(!compatible(Some("Giran"), &[Some(unk.clone())]));

        assert!(compatible_two(Some("Giran"), Some(&a1), Some(&a2)));
        assert!(!compatible_two(Some("Giran"), Some(&a1), Some(&a3)));
        assert!(!compatible_two(Some("Giran"), None, Some(&unk)));
        assert!(compatible_two(None, None, None));
    }
}
