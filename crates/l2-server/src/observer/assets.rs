//! Static world metadata shared by bootstrap and snapshot responses.

use std::sync::OnceLock;

use serde_json::{json, Value};

pub struct Assets {
    bounds: Value,
    map_tiles: Value,
    labels: Value,
    areas: Value,
}

static ASSETS: OnceLock<Assets> = OnceLock::new();

pub fn assets() -> &'static Assets {
    ASSETS.get_or_init(load)
}

fn load() -> Assets {
    let parsed = serde_json::from_str::<Value>(include_str!("static-data.json")).ok();
    let get = |key: &str| -> Option<Value> {
        parsed
            .as_ref()
            .and_then(|v| v.get(key))
            .filter(|v| !v.is_null())
            .cloned()
    };
    let bounds = get("bounds").unwrap_or_else(|| {
        json!({"minX": -131072, "maxX": 229376, "minY": -262144, "maxY": 262144})
    });
    let map_tiles = get("mapTiles").unwrap_or_else(|| {
        json!({
            "source": "https://github.com/npetrovski/l2-world-map",
            "rawBaseUrl": "/observer/map-tiles",
            "extension": "webp",
            "blockSize": 32768,
            "blockPx": 900,
            "x": {"min": 16, "max": 26, "mid": 20},
            "y": {"min": 11, "max": 25, "mid": 18},
            "missingTiles": [],
            "hiddenRanges": []
        })
    });
    let labels = get("labels").unwrap_or_else(|| {
        json!([
            {"name": "Talking Island", "locX": -84318, "locY": 244579, "kind": "town"},
            {"name": "Gludin", "locX": -80826, "locY": 149775, "kind": "town"},
            {"name": "Gludio", "locX": -12672, "locY": 122776, "kind": "town"},
            {"name": "Dion", "locX": 15664, "locY": 142979, "kind": "town"},
            {"name": "Giran", "locX": 83400, "locY": 147943, "kind": "town"},
            {"name": "Oren", "locX": 82960, "locY": 53177, "kind": "town"},
            {"name": "Aden", "locX": 146785, "locY": 25813, "kind": "town"},
            {"name": "Hunter's Village", "locX": 117110, "locY": 76883, "kind": "town"},
            {"name": "Heine", "locX": 111395, "locY": 219000, "kind": "town"},
            {"name": "Goddard", "locX": 147725, "locY": -56517, "kind": "town"},
            {"name": "Rune", "locX": 43835, "locY": -47749, "kind": "town"},
            {"name": "Elven Village", "locX": 46934, "locY": 51467, "kind": "starter"},
            {"name": "Dark Elven Village", "locX": 9745, "locY": 15606, "kind": "starter"},
            {"name": "Orc Village", "locX": -44133, "locY": -113911, "kind": "starter"},
            {"name": "Dwarven Village", "locX": 115120, "locY": -178212, "kind": "starter"}
        ])
    });
    let areas = get("areas").unwrap_or_else(|| {
        json!([
            {
                "id": "cruma_tower",
                "name": "Cruma Tower",
                "kind": "dungeon",
                "parentRegion": "Dion",
                "mapLayer": "dungeon",
                "mapAnchor": {"locX": 17192, "locY": 114178, "locZ": -3441}
            }
        ])
    });
    Assets {
        bounds,
        map_tiles,
        labels,
        areas,
    }
}

impl Assets {
    pub fn bounds(&self) -> Value {
        self.bounds.clone()
    }

    pub fn map_tiles(&self) -> Value {
        self.map_tiles.clone()
    }

    pub fn labels(&self) -> Value {
        self.labels.clone()
    }

    pub fn areas(&self) -> Value {
        self.areas.clone()
    }
}

/// Keep map anchors in the same static catalog advertised at bootstrap.
pub(crate) fn area(id: Option<&str>) -> Option<&'static Value> {
    let id = id?;
    assets().areas.as_array()?.iter().find(|entry| entry["id"] == id)
}

#[cfg(test)]
#[test]
fn public_entrances_match_the_js_catalog() {
    let expected: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/bot-grounds.json")).unwrap();
    assert_eq!(assets().areas, expected["map"]);
    for row in expected["map"].as_array().unwrap() {
        assert_eq!(area(row["id"].as_str()), Some(row));
    }
}
