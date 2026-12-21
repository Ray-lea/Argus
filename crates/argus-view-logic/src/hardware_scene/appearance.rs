//! Per-region appearance overrides: any part of the built-in board or any
//! region of an imported 3D model can be given a custom colour and surface
//! style. The overrides are saved as a small JSON document so the chosen look
//! survives restarts.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const APPEARANCE_FORMAT: &str = "argus-board-appearance";
pub const APPEARANCE_VERSION: u32 = 1;
pub const MAX_APPEARANCE_BYTES: usize = 64 * 1024;

/// The colours offered by the appearance palette.
pub const COLOR_PRESETS: [[u8; 3]; 8] = [
    [0x2b, 0x30, 0x37],
    [0xa7, 0xae, 0xb8],
    [0xc7, 0xa2, 0x4a],
    [0x3d, 0x8b, 0xd9],
    [0xd9, 0x53, 0x4f],
    [0x4c, 0xaf, 0x6a],
    [0x8b, 0x6f, 0xd6],
    [0xe8, 0xec, 0xf1],
];

/// How a surface is shaded: the vector equivalent of a material.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SurfaceStyle {
    /// Flat matte shading.
    Matte,
    /// Higher-contrast metal shading with a bright edge.
    Metal,
    /// Translucent glass with a bright rim.
    Glass,
    /// Self-lit surface with a soft halo and pulsing glow.
    Emissive,
    /// Outlined triangles with a faint fill.
    Wireframe,
}

impl SurfaceStyle {
    pub const ALL: [SurfaceStyle; 5] = [
        SurfaceStyle::Matte,
        SurfaceStyle::Metal,
        SurfaceStyle::Glass,
        SurfaceStyle::Emissive,
        SurfaceStyle::Wireframe,
    ];

    pub fn key(self) -> &'static str {
        match self {
            SurfaceStyle::Matte => "matte",
            SurfaceStyle::Metal => "metal",
            SurfaceStyle::Glass => "glass",
            SurfaceStyle::Emissive => "emissive",
            SurfaceStyle::Wireframe => "wireframe",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            SurfaceStyle::Matte => "hardware.appearance.style.matte",
            SurfaceStyle::Metal => "hardware.appearance.style.metal",
            SurfaceStyle::Glass => "hardware.appearance.style.glass",
            SurfaceStyle::Emissive => "hardware.appearance.style.emissive",
            SurfaceStyle::Wireframe => "hardware.appearance.style.wireframe",
        }
    }
}

/// The colour and style chosen for one region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RegionLook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<SurfaceStyle>,
}

impl RegionLook {
    pub fn is_empty(&self) -> bool {
        self.color.is_none() && self.style.is_none()
    }
}

/// Appearance overrides for the built-in board's parts and for the regions
/// of an imported mesh, keyed by part key or region name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Appearance {
    #[serde(default)]
    pub parts: BTreeMap<String, RegionLook>,
    #[serde(default)]
    pub regions: BTreeMap<String, RegionLook>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppearance {
    format: String,
    version: u32,
    #[serde(default)]
    parts: BTreeMap<String, RegionLook>,
    #[serde(default)]
    regions: BTreeMap<String, RegionLook>,
}

impl Appearance {
    /// The override for a built-in part, when one is set.
    pub fn part(&self, key: &str) -> Option<&RegionLook> {
        self.parts.get(key).filter(|look| !look.is_empty())
    }

    /// The override for an imported mesh region, when one is set.
    pub fn region(&self, name: &str) -> Option<&RegionLook> {
        self.regions.get(name).filter(|look| !look.is_empty())
    }

    /// Stores a part override, dropping the entry when it clears both fields.
    pub fn set_part(&mut self, key: &str, look: RegionLook) {
        if look.is_empty() {
            self.parts.remove(key);
        } else {
            self.parts.insert(key.to_string(), look);
        }
    }

    /// Stores a mesh region override, dropping the entry when it clears both
    /// fields.
    pub fn set_region(&mut self, name: &str, look: RegionLook) {
        if look.is_empty() {
            self.regions.remove(name);
        } else {
            self.regions.insert(name.to_string(), look);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.regions.is_empty()
    }

    /// Parses a saved appearance document; `None` when it is malformed or
    /// from an unsupported version.
    pub fn parse(source: &str) -> Option<Appearance> {
        if source.len() > MAX_APPEARANCE_BYTES {
            return None;
        }
        let raw: RawAppearance = serde_json::from_str(source).ok()?;
        if raw.format != APPEARANCE_FORMAT || raw.version != APPEARANCE_VERSION {
            return None;
        }
        Some(Appearance {
            parts: raw.parts,
            regions: raw.regions,
        })
    }

    /// Serialises the overrides for saving.
    pub fn to_json(&self) -> String {
        #[derive(Serialize)]
        struct Saved<'a> {
            format: &'a str,
            version: u32,
            parts: &'a BTreeMap<String, RegionLook>,
            regions: &'a BTreeMap<String, RegionLook>,
        }
        serde_json::to_string_pretty(&Saved {
            format: APPEARANCE_FORMAT,
            version: APPEARANCE_VERSION,
            parts: &self.parts,
            regions: &self.regions,
        })
        .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_round_trip_through_json_and_drop_empty_entries() {
        let mut appearance = Appearance::default();
        appearance.set_part(
            "cpu0",
            RegionLook {
                color: Some(COLOR_PRESETS[2]),
                style: Some(SurfaceStyle::Metal),
            },
        );
        appearance.set_region(
            "heatsink",
            RegionLook {
                color: None,
                style: Some(SurfaceStyle::Emissive),
            },
        );
        appearance.set_region("empty", RegionLook::default());
        assert_eq!(appearance.parts.len(), 1);
        assert_eq!(appearance.regions.len(), 1);
        let json = appearance.to_json();
        let parsed = Appearance::parse(&json).expect("saved appearance parses");
        assert_eq!(parsed, appearance);
        assert_eq!(
            parsed.region("heatsink").and_then(|look| look.style),
            Some(SurfaceStyle::Emissive)
        );
        assert_eq!(
            parsed.part("cpu0").and_then(|look| look.color),
            Some([0xc7, 0xa2, 0x4a])
        );
    }

    #[test]
    fn malformed_and_unknown_appearance_documents_are_rejected() {
        assert!(Appearance::parse("{").is_none());
        assert!(Appearance::parse(r#"{"format":"other","version":1}"#).is_none());
        assert!(Appearance::parse(r#"{"format":"argus-board-appearance","version":2}"#).is_none());
        assert!(
            Appearance::parse(
                r#"{"format":"argus-board-appearance","version":1,"regions":{"x":{"style":"lava"}}}"#
            )
            .is_none()
        );
    }

    #[test]
    fn every_style_has_a_key_and_label() {
        for style in SurfaceStyle::ALL {
            assert!(!style.key().is_empty());
            assert!(style.label_key().starts_with("hardware.appearance.style."));
        }
    }
}
