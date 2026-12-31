# Settings

This page covers the layout and general behavior of the Settings page. Settings, options, defaults, and effects for each section are documented on their respective subpages, and Kernel sensors and Replace Task Manager under **Permissions** each have dedicated pages as well.

The left sidebar lists the full name of each section, sizing its width to the display language and font size. A search box at the top of the list filters settings on the page in real time (press Ctrl+F to focus it and Esc to clear). The sidebar highlights the current section as you scroll, and clicking a section jumps directly to it. In wide windows, settings content expands up to 960 px with remaining space centered on the sides; in narrow windows, it fills the available width.

<picture>
<source media="(prefers-color-scheme: dark)" srcset="../../docs/images/guide/settings-en-dark.png">
<img src="../../docs/images/guide/settings-en-light.png" alt="Settings page: the left sidebar lists Language and appearance, Startup and tray, Keyboard shortcuts, Permissions, Animations, Data and history, AI access, Rules, and Updates, while the right pane displays Language and appearance options including Display language, Theme, and Navigation position">
</picture>

When opening a specific setting from another page, Argus clears the Settings search, scrolls to the target card, and briefly highlights it. If status text above it expands during the highlight, the page scrolls as needed to keep the card visible. Scrolling manually or choosing a different section stops this behavior.

**Leak alert settings** on Processes opens **Resource leak alerts**. On History, **History settings** and **Open Settings** open **Record history**. **Install the privileged service** opens the **Privileged service** card under **Permissions**. Click **Install and enable** there to start installation.

When a feature is off, settings that apply only while it is on collapse so the section shows just the toggle, and expand once it is turned on. Searching still lists collapsed settings. Search on the Settings and Components pages treats the Russian letters е and ё as the same. For example, typing “темная” also finds “Тёмная”.

The Processes, Services, Startup, and Connections lists each remember their sort column and direction; views, common filters, navigation layout, refresh intervals, and other preferences are also saved automatically.

If the settings file remains locked at startup, Argus leaves the existing file untouched and runs with default settings; once the lock is released, restart Argus to restore your settings. For paused features and wait times, see [Known issues](../known-issues.md).

## Kernel Sensors

The **Kernel sensors** toggle under **Permissions** is off by default and available on x64 systems only. For enabling, driver preparation, and troubleshooting, see [Kernel sensors](settings/kernel-sensors.md).

## AI Access

The **AI access** section is off by default. For client setup and what data is exposed or excluded, see [AI access](settings/ai-access.md).

## Updates

For automatic checks, update channels, download sources, and signature verification, see [Updates](settings/updates.md).

## Import and Export

When running as administrator, the main window remains interactive while choosing a configuration file or save location. Only one file picker opens at a time across configuration import, export, and CSV export.

The **Configuration file** card under **Settings → Import and export** saves settings and interface preferences to a `.json` file for importing on another computer or after reinstalling. Click **Export…** and choose a save location; the file includes modified settings, monitor and tray options, process rules, and interface preferences such as column widths, sort orders, filters, navigation layout, scale, and fonts.

The following machine-, installation-, or privacy-specific items are excluded from export and keep their existing local values on import:

- Recorded history data and the history folder, plus the categories and name marks the History page remembers for programs it saw running
- **Start when signing in to Windows**, **Run as administrator**, and **Kernel sensors**
- **Allow AI clients**
- **Hardware acceleration** and **Rendering GPU**
- Installed language plugins and the active language plugin
- Screen positions of the main window and desktop monitor

Click **Import…** and select a configuration file; Argus validates it and shows the version and time it was exported from. Click **Import and restart** to replace current settings and interface preferences with the file's configuration (resetting unlisted settings to defaults) and restart Argus to apply them. Files over 4 MiB, files from other programs, and files exported by a newer version of Argus cannot be imported.
