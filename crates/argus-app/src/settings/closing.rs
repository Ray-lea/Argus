//! What closing the main window takes away with Argus when it exits: the
//! interface asks first while that is a monitor on screen.
use super::Settings;

/// The monitors the settings have on screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShownMonitors {
    /// The taskbar monitor, while it is on.
    pub taskbar: bool,
    /// The desktop monitor, while it is on with something to show
    /// (`DesktopMonitor::shown`).
    pub desktop: bool,
}

impl ShownMonitors {
    pub fn any(self) -> bool {
        self.taskbar || self.desktop
    }
}

impl Settings {
    pub fn shown_monitors(&self) -> ShownMonitors {
        ShownMonitors {
            taskbar: self.taskbar_monitor.enabled,
            desktop: self.desktop_monitor.shown(),
        }
    }

    /// The monitors that closing the main window takes away: those on
    /// screen, unless closing it keeps Argus running in the background.
    pub fn closing_takes(&self) -> ShownMonitors {
        if self.close_to_tray {
            ShownMonitors::default()
        } else {
            self.shown_monitors()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ShownMonitors;
    use crate::settings::Settings;

    fn settings(close_to_tray: bool, taskbar: bool, desktop: bool) -> Settings {
        let mut settings = Settings {
            close_to_tray,
            ..Settings::default()
        };
        settings.taskbar_monitor.enabled = taskbar;
        settings.desktop_monitor.enabled = desktop;
        settings
    }

    #[test]
    fn closing_takes_the_monitors_on_screen_only_when_it_exits() {
        for (taskbar, desktop) in [(true, false), (false, true), (true, true)] {
            let takes = settings(false, taskbar, desktop).closing_takes();
            assert_eq!(takes, ShownMonitors { taskbar, desktop });
            assert!(takes.any());
            // Kept running in the background, the monitors stay.
            assert!(!settings(true, taskbar, desktop).closing_takes().any());
        }
        assert!(!settings(false, false, false).closing_takes().any());
    }

    #[test]
    fn a_desktop_monitor_with_nothing_to_show_is_not_on_screen() {
        let mut settings = settings(false, false, true);
        assert!(settings.closing_takes().desktop);
        settings.desktop_monitor.metrics.clear();
        assert!(!settings.closing_takes().any());
    }

    #[test]
    fn by_default_closing_keeps_argus_running() {
        assert!(Settings::default().close_to_tray);
        assert!(!Settings::default().closing_takes().any());
    }
}
