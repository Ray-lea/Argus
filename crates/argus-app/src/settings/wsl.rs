//! WSL integration settings: global defaults and per-distribution overrides.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How processes inside a WSL 2 distribution are shown on the Processes page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum WslProcessDisplay {
    /// Show only the host `vmmemWSL` process without penetrating into the distro.
    #[default]
    VmmemOnly,
    /// Show Linux processes grouped by distribution under `vmmemWSL`.
    UnderVmmem,
    /// Show Linux processes directly alongside Windows processes.
    Standalone,
}

impl WslProcessDisplay {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::VmmemOnly => "vmmemOnly",
            Self::UnderVmmem => "underVmmem",
            Self::Standalone => "standalone",
        }
    }
}

impl From<String> for WslProcessDisplay {
    fn from(value: String) -> Self {
        match value.as_str() {
            "underVmmem" => Self::UnderVmmem,
            "standalone" => Self::Standalone,
            _ => Self::VmmemOnly,
        }
    }
}

impl From<WslProcessDisplay> for String {
    fn from(value: WslProcessDisplay) -> Self {
        value.as_str().into()
    }
}

/// Whether services inside a WSL 2 distribution are included on the Services page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum WslServiceDisplay {
    #[default]
    Hidden,
    Listed,
}

impl WslServiceDisplay {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hidden => "hidden",
            Self::Listed => "listed",
        }
    }
}

impl From<String> for WslServiceDisplay {
    fn from(value: String) -> Self {
        match value.as_str() {
            "listed" => Self::Listed,
            _ => Self::Hidden,
        }
    }
}

impl From<WslServiceDisplay> for String {
    fn from(value: WslServiceDisplay) -> Self {
        value.as_str().into()
    }
}

/// How services inside a WSL 2 distribution are probed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum WslServiceProbe {
    #[default]
    Systemd,
    SysV,
    OpenRc,
    Disabled,
}

impl WslServiceProbe {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Systemd => "systemd",
            Self::SysV => "sysv",
            Self::OpenRc => "openrc",
            Self::Disabled => "disabled",
        }
    }
}

impl From<String> for WslServiceProbe {
    fn from(value: String) -> Self {
        match value.as_str() {
            "sysv" => Self::SysV,
            "openrc" => Self::OpenRc,
            "disabled" => Self::Disabled,
            _ => Self::Systemd,
        }
    }
}

impl From<WslServiceProbe> for String {
    fn from(value: WslServiceProbe) -> Self {
        value.as_str().into()
    }
}

/// Per-distribution overrides; `None` inherits the global default in [`WslSettings`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WslDistroSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process_display: Option<WslProcessDisplay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_display: Option<WslServiceDisplay>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_probe: Option<WslServiceProbe>,
}

impl WslDistroSettings {
    pub fn is_empty(&self) -> bool {
        self.process_display.is_none()
            && self.service_display.is_none()
            && self.service_probe.is_none()
    }
}

/// Settings group for WSL process and service penetration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WslSettings {
    pub process_display: WslProcessDisplay,
    pub service_display: WslServiceDisplay,
    pub service_probe: WslServiceProbe,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub distros: BTreeMap<String, WslDistroSettings>,
}

impl WslSettings {
    /// Drops empty per-distribution overrides so `settings.json` stays compact.
    pub fn prune(&mut self) {
        self.distros
            .retain(|name, cfg| !name.is_empty() && !cfg.is_empty());
    }

    pub fn effective_process_display(&self, distro: &str) -> WslProcessDisplay {
        self.distros
            .get(distro)
            .and_then(|d| d.process_display)
            .unwrap_or(self.process_display)
    }

    pub fn effective_service_display(&self, distro: &str) -> WslServiceDisplay {
        self.distros
            .get(distro)
            .and_then(|d| d.service_display)
            .unwrap_or(self.service_display)
    }

    pub fn effective_service_probe(&self, distro: &str) -> WslServiceProbe {
        self.distros
            .get(distro)
            .and_then(|d| d.service_probe)
            .unwrap_or(self.service_probe)
    }

    /// Builds the core collection policy telling the background WSL collector
    /// which distributions need process penetration.
    pub fn collect_policy(&self) -> argus_core::wsl::WslCollectPolicy {
        argus_core::wsl::WslCollectPolicy {
            default_active: self.process_display != WslProcessDisplay::VmmemOnly,
            overrides: self
                .distros
                .iter()
                .filter_map(|(name, cfg)| {
                    cfg.process_display
                        .map(|mode| (name.clone(), mode != WslProcessDisplay::VmmemOnly))
                })
                .collect(),
        }
    }

    /// Builds the core service probing policy for the Services tab.
    pub fn service_policy(&self) -> argus_core::wsl::WslServicePolicy {
        argus_core::wsl::WslServicePolicy {
            default_listed: self.service_display == WslServiceDisplay::Listed,
            default_probe: self.service_probe.as_str().to_owned(),
            overrides: self
                .distros
                .iter()
                .filter_map(|(name, cfg)| {
                    let listed = cfg
                        .service_display
                        .map(|mode| mode == WslServiceDisplay::Listed);
                    let probe = cfg.service_probe.map(|p| p.as_str().to_owned());
                    if listed.is_some() || probe.is_some() {
                        Some((name.clone(), (listed, probe)))
                    } else {
                        None
                    }
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        WslDistroSettings, WslProcessDisplay, WslServiceDisplay, WslServiceProbe, WslSettings,
    };

    #[test]
    fn defaults_and_overrides_resolve() {
        let mut settings = WslSettings::default();
        assert_eq!(settings.process_display, WslProcessDisplay::VmmemOnly);
        assert_eq!(settings.service_display, WslServiceDisplay::Hidden);
        assert_eq!(settings.service_probe, WslServiceProbe::Systemd);

        settings.distros.insert(
            "Ubuntu".into(),
            WslDistroSettings {
                process_display: Some(WslProcessDisplay::UnderVmmem),
                service_display: Some(WslServiceDisplay::Listed),
                service_probe: None,
            },
        );
        settings
            .distros
            .insert("Empty".into(), WslDistroSettings::default());
        settings.prune();

        assert!(!settings.distros.contains_key("Empty"));
        assert_eq!(
            settings.effective_process_display("Ubuntu"),
            WslProcessDisplay::UnderVmmem
        );
        assert_eq!(
            settings.effective_service_display("Ubuntu"),
            WslServiceDisplay::Listed
        );
        assert_eq!(
            settings.effective_service_probe("Ubuntu"),
            WslServiceProbe::Systemd
        );
        assert_eq!(
            settings.effective_process_display("Debian"),
            WslProcessDisplay::VmmemOnly
        );
    }

    #[test]
    fn unknown_enum_strings_fall_back_to_defaults() {
        let parsed: WslSettings = serde_json::from_str(
            r#"{"processDisplay":"future","serviceDisplay":"future","serviceProbe":"future"}"#,
        )
        .unwrap();
        assert_eq!(parsed, WslSettings::default());
    }
}
