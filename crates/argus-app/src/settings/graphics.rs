use serde::{Deserialize, Serialize};

/// Hardware identifiers and display name of a selectable graphics adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedAdapter {
    pub vendor_id: u32,
    pub device_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_sys_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pci: Option<(u32, u32, u32)>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl SelectedAdapter {
    /// Finds the matching adapter among `candidates`: exact PCI address and
    /// device IDs first, then unique device IDs when moved to another slot.
    pub fn select(&self, candidates: &[Self]) -> Option<usize> {
        if let Some(pci) = self.pci {
            if let Some(sub_sys_id) = self.sub_sys_id
                && let Some(index) = candidates.iter().position(|c| {
                    c.vendor_id == self.vendor_id
                        && c.device_id == self.device_id
                        && c.sub_sys_id == Some(sub_sys_id)
                        && c.pci == Some(pci)
                })
            {
                return Some(index);
            }
            if let Some(index) = candidates.iter().position(|c| {
                c.vendor_id == self.vendor_id && c.device_id == self.device_id && c.pci == Some(pci)
            }) {
                return Some(index);
            }
        }
        if let Some(sub_sys_id) = self.sub_sys_id {
            let mut matches = candidates.iter().enumerate().filter(|(_, c)| {
                c.vendor_id == self.vendor_id
                    && c.device_id == self.device_id
                    && c.sub_sys_id == Some(sub_sys_id)
            });
            if let Some((index, _)) = matches.next()
                && matches.next().is_none()
            {
                return Some(index);
            }
        }
        let mut matches = candidates
            .iter()
            .enumerate()
            .filter(|(_, c)| c.vendor_id == self.vendor_id && c.device_id == self.device_id);
        let (index, _) = matches.next()?;
        matches.next().is_none().then_some(index)
    }
}

/// 1-based ordinal for each adapter whose `name` appears more than once among
/// `adapters`, or `None` when its `name` is unique.
pub fn adapter_ordinals(adapters: &[SelectedAdapter]) -> Vec<Option<usize>> {
    let mut totals = std::collections::HashMap::<&str, usize>::new();
    for adapter in adapters {
        *totals.entry(adapter.name.as_str()).or_insert(0) += 1;
    }
    let mut seen = std::collections::HashMap::<&str, usize>::new();
    adapters
        .iter()
        .map(|adapter| {
            if totals.get(adapter.name.as_str()).copied().unwrap_or(0) > 1 {
                let next = seen.entry(adapter.name.as_str()).or_insert(0);
                *next += 1;
                Some(*next)
            } else {
                None
            }
        })
        .collect()
}

/// Which graphics adapter draws the interface while hardware acceleration is on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum GraphicsAdapter {
    /// Follow the system's adapter order (including Windows Graphics Settings).
    #[default]
    Auto,
    /// A specific hardware adapter.
    Adapter(SelectedAdapter),
}

impl Serialize for GraphicsAdapter {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            GraphicsAdapter::Auto => serializer.serialize_str("auto"),
            GraphicsAdapter::Adapter(adapter) => adapter.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for GraphicsAdapter {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match serde_json::Value::deserialize(d)? {
            serde_json::Value::String(text) if text == "auto" => Ok(GraphicsAdapter::Auto),
            value @ serde_json::Value::Object(_) => {
                let adapter: SelectedAdapter =
                    serde_json::from_value(value).map_err(serde::de::Error::custom)?;
                if adapter.vendor_id == 0 && adapter.device_id == 0 {
                    return Err(serde::de::Error::custom("missing adapter device IDs"));
                }
                Ok(GraphicsAdapter::Adapter(adapter))
            }
            _ => Err(serde::de::Error::custom("unknown graphics adapter")),
        }
    }
}
