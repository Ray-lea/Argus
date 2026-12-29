//! The icon of a process, independent of the page, theme and pixel density.
//! A group can keep the representative's sources without cloning its row.
use argus_core::{ProcessRow, artwork::Family};
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Source {
    family: Option<Arc<Family>>,
    fallback: Option<u32>,
    pub service_pid: Option<u32>,
    pub kernel: bool,
}

impl Source {
    /// A recorded name or several hosts sharing a runtime must not take
    /// window or package artwork from an arbitrary live instance.
    pub fn file(p: &ProcessRow) -> Self {
        Self {
            fallback: p.icon,
            kernel: !p.counters_pending && p.path.is_none(),
            ..Default::default()
        }
    }

    pub fn shared<'a>(mut rows: impl Iterator<Item = &'a ProcessRow>) -> Self {
        let Some(first) = rows.next() else {
            return Self::default();
        };
        let source = Self::of(first);
        for next in rows {
            if !source.matches(&Self::of(next)) {
                return Self::file(first);
            }
        }
        source
    }

    pub fn matches(&self, other: &Self) -> bool {
        (self.service_pid.is_some() && other.service_pid.is_some()) || self == other
    }

    pub fn of(p: &ProcessRow) -> Self {
        let art = p.artwork.as_deref();
        Self {
            family: art.and_then(|a| a.app.clone()),
            fallback: p.web_view.as_ref().and_then(|w| w.host_icon).or(p.icon),
            service_pid: art.filter(|a| a.service_host).map(|_| p.pid),
            kernel: !p.counters_pending && p.path.is_none(),
        }
    }

    pub fn select(&self, dark: bool, pixels: f32) -> Option<u32> {
        self.family
            .as_ref()
            .map(|f| f.select(dark, pixels))
            .or(self.fallback.filter(|_| self.service_pid.is_none()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argus_core::artwork::Artwork;

    #[test]
    fn shared_runtime_only_inherits_a_common_host() {
        let row = |host| ProcessRow {
            icon: Some(3),
            web_view: Some(Arc::new(argus_core::WebViewInfo {
                host_icon: Some(host),
                ..Default::default()
            })),
            ..Default::default()
        };
        assert_eq!(
            Source::shared([row(4), row(4)].iter()).select(true, 20.),
            Some(4)
        );
        assert_eq!(
            Source::shared([row(4), row(5)].iter()).select(true, 20.),
            Some(3)
        );
    }

    #[test]
    fn service_groups_require_all_members_to_be_system_hosts() {
        let host = |pid| ProcessRow {
            pid,
            artwork: Some(Arc::new(Artwork {
                service_host: true,
                ..Default::default()
            })),
            ..Default::default()
        };
        let group = Source::shared([host(1), host(2)].iter());
        assert!(group.service_pid.is_some());
        let mixed = Source::shared([host(1), ProcessRow::default()].iter());
        assert!(mixed.service_pid.is_none());
    }

    #[test]
    fn host_file_precedes_runtime_and_a_service_never_uses_the_generic_exe() {
        let mut row = ProcessRow {
            pid: 12,
            icon: Some(1),
            ..Default::default()
        };
        assert_eq!(Source::of(&row).select(false, 20.), Some(1));
        row.web_view = Some(Arc::new(argus_core::WebViewInfo {
            host_icon: Some(2),
            ..Default::default()
        }));
        assert_eq!(Source::of(&row).select(true, 32.), Some(2));
        row.web_view = None;
        row.artwork = Some(Arc::new(Artwork {
            service_host: true,
            ..Default::default()
        }));
        let service = Source::of(&row);
        assert_eq!(service.service_pid, Some(12));
        assert_eq!(service.select(false, 20.), None);
    }
}
