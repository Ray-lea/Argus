# Updates

This page describes the settings in the **Updates** section on the Settings page, how new versions are announced and installed, post-update release notes, the Star reminder, and how data is handled when upgrading from older versions.

Argus retrieves new versions from GitHub Releases. The Automatic download source also supports the official manifest at `update.argustask.com` and versioned installers at `dl.argustask.com`.

This section contains the following settings:

- **Check for updates automatically**: On by default. Checks once about 1 minute after startup, then once a day; retries after 6 hours if a check fails. On first use, no automatic check runs until onboarding is completed or skipped, and switching the update channel during onboarding does not check either. When off, checks run only when clicking **Check for updates**, and switching the update channel no longer checks immediately.
- **Notify me when an update is available**: On by default. Shows a Windows notification once per version while the window is hidden in the tray or not in front; when off, notices appear only in the bottom-right corner while the window is visible. Notifications are sent through the tray icon, so while [Hiding the tray icon](../resident-mode.md#hiding-the-tray-icon) is active, this toggle dims and new versions are announced inside the window once opened. When **Check for updates automatically** is off, this toggle also dims and notes that new versions are announced only after clicking **Check for updates**. In both cases the toggle keeps its value.
- **Show what's new after updating**: On by default. Displays the new version's release notes once when the window first opens after an update; when off, shows only a notice in the bottom-right corner. **See this version's changes** on the same row reopens the current version's release notes anytime.
- **Update channel**: **Stable** (default) receives stable releases only. **Beta** also receives pre-releases such as `1.2.0-beta.1`. After switching back from Beta to Stable, the next update occurs only once a stable release is newer than the installed version.
- **Download source**: **Automatic** (default, trying GitHub, the official Argus mirror, and GitHub proxies in order), **GitHub only**, or **GitHub proxy only**.
- **GitHub proxy**: Defaults to `gh-proxy.com`, with `gh-proxy.org` and `ghfast.top` also built in, or a custom proxy prefix placed before GitHub URLs (must use `https`).
- **Star reminder**: On by default. Shows a card in the bottom-right corner of the window at most once a day inviting you to star Argus on GitHub.

## Build types

In the **Updates** section, the build type beside the current version reflects the running binary: development builds are labeled separately, local test builds and pre-releases show as Beta, and official releases show as Stable. **Update channel** controls which channel future checks query without changing the current build's label.

The installed version supports in-app updates, including instances opened via administrator startup or Task Manager replacement. When the portable version detects a new release, it shows the release notes and provides **Download** to replace the files manually. Development builds skip update checks.

## Proxies and signature verification

> [!NOTE]
> Third-party GitHub proxies can see this PC's IP address and the files it requests.

Argus verifies the installer signature and the version number bound to it, installing only packages that pass verification and are newer than the current version; release notes must also pass verification before being displayed. For signature mechanics and post-quantum signing rollout stages, see [Commits and releases](../../development/release.md).

## Update notifications

When a new version is found, Argus downloads it in the background; once downloaded and signature-verified, it announces the update in the status bar, in the bottom-right corner or via a Windows notification, and in the system tray.

On a subsequent check, if a previously downloaded version has been withdrawn, Argus removes its install entry. If a replacement version is published, Argus downloads it; if downloading fails, you can retry later.

### Status bar version number

The version number on the left end of the status bar changes to an accent-colored "Install x.y.z", visible on every page with a tooltip on hover. During downloads, this area shows download progress. The portable version does not download automatically and instead shows "New version x.y.z".

Right-click the badge and choose **Don't remind me about this version** to dismiss it; afterward, only a dot indicator remains on **Settings** in the navigation bar and on the **Updates** section.

### Bottom-right toast and Windows notifications

While the window is in front, a one-time notice in the bottom-right corner reads "Argus x.y.z is ready to install". While the window is hidden in the tray or not in front, Argus sends a Windows notification instead; clicking it shows the window and opens the update dialog.

**Notify me when an update is available** can be toggled both here and in the **Stay up to date** step of the welcome guide. When off, notices appear in the bottom-right corner while the window is shown, or wait until the next time the window opens if Argus is in the tray. While the welcome guide is open, the notice waits until the guide closes.

Each version triggers a notice once, and choosing **Don't remind me about this version** suppresses it; the update dialog never pops up automatically at startup.

Notifications are sent through Argus's tray icon with the Argus name and icon, and can be turned off individually under Windows **Settings → System → Notifications**; during Do not disturb, they go straight to the notification center. Once Argus exits, clicking an older notification left in the notification center does not reopen Argus.

### System tray indicators

The tray icon displays an accent dot, the hover card highlights the new version number, the quick panel displays an **Update** entry at the top, and the tray menu adds **Update to x.y.z…**. When the hover card is turned off, the system tooltip adds a note that the new version is ready.

## Update dialog

Once a new version is found, the status card in the **Updates** section shows a **See what's new** button. Click that button, the status bar update badge, **Update** in the quick panel, the tray menu entry, or **Check for updates** on the About page to open the update dialog; if the welcome guide is open, the dialog waits until the guide finishes.

The dialog shows what changed between the current and new versions, the installer size, the signature verification result, and the install action. Entries for each version are grouped by category—such as new features, fixes, performance, and upgrade notes—with distinct colors and counts, and new features presented as cards.

When spanning multiple versions, a summary bar above the list totals each category; the latest version starts expanded while others can be toggled individually or with **Expand all** and **Collapse all**. In the post-update What's new dialog, every version starts expanded. Release notes appear in the active display language, falling back from Traditional Chinese to Simplified Chinese and from other languages to English when a translation is missing.

The release notes end with **View the full changelog on the website**, which opens the website's changelog page in the UI language, listing the changes in every version.

## Checking for updates from the About page

**Check for updates** on the About page sits below **What's new** and, like the button of the same name in the **Updates** section, checks once immediately; while checking, its icon becomes a spinner. When the check finishes:

- If Argus is up to date, a notice appears in the bottom-right corner of the window.
- If the check fails, a notice in the bottom-right corner gives the reason.
- If a new version is found, the update dialog opens directly; when the window is hidden or another dialog is already open, Argus uses the [update notifications](#update-notifications) instead.

When a new version is already known, clicking the button opens the update dialog directly without checking again. Development builds skip update checks and do not show this button.

## Installing updates

Click **Restart and update** to start installation; administrator permission is required. Argus exits during installation while the installer displays only a progress bar, then automatically restarts Argus as a standard user on the same page. Updates started from a tray-hidden state keep Argus in the tray after restarting. Declining the administrator prompt cancels installation, and the update remains available to install later.

When the privileged service is installed, the installer updates the service within the same administrator authorization. When Task Manager replacement is enabled, replacement stays active and its UI and launcher are updated to the new version as well. If the installer cannot update the service, Argus asks whether to update it on the first launch after upgrading; see [Permissions](permissions.md).

Installers are cached in `%LOCALAPPDATA%\dev.argus.taskmanager\updates`, validated on restart, re-verified before installation, and cleaned up once installation completes.

If another program holds the Argus executable open, the installer displays the locking process, error code, and diagnostic log path; close the blocking program and click **Retry** to continue, or click **Cancel** to keep the older version.

## Post-update release notes

When the window first opens after an update, Argus displays the previous and new version numbers along with all changes in between. Tray launches, the welcome guide, and Task Manager replacement launches defer the dialog until an appropriate moment. When **Show what's new after updating** is off, a brief toast in the bottom-right corner appears instead.

To read the notes again anytime, click **See this version's changes**, **What's new** on the About page, or the version number at the left end of the status bar.

## Star reminder

**Star reminder** is on by default and shows a card in the bottom-right corner of the window at most once a day inviting you to star Argus on GitHub (making no network requests). Click **Star on GitHub** or **Don't remind me** to turn it off; you can re-enable it anytime from the toggle in this section.

## Upgrading from older versions and data

When upgrading from v0.5.0 and later, app settings, interface preferences, and logs are preserved, and history files written by v0.6.0 and later remain viewable. History files written by v0.5.0 cannot be viewed; to keep them, exit Argus and back up the history folder before upgrading.

> [!WARNING]
> Before downgrading to an older version of Argus, back up `%APPDATA%\dev.argus.taskmanager\settings.json` and the history folder: older versions cannot read newer history and process observation files, and saving settings in an older version drops configuration keys added in newer releases (such as newly added monitor thresholds).

For implementation details, see [Native host](../../architecture/host.md).
