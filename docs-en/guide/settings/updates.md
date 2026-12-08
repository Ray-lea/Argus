# Updates

This page describes the settings in the **Updates** section on the Settings page, how new versions are announced and installed, post-update release notes, the Star reminder, and how data is handled when upgrading from older versions.

Argus retrieves new versions from GitHub Releases. The Automatic download source also supports the official manifest at `update.argustask.com` and versioned installers at `dl.argustask.com`.

This section contains the following settings:

- **Check for updates automatically**: On by default. Checks once about 1 minute after startup, then once a day; retries after 6 hours if a check fails. When off, checks run only when clicking **Check for updates**.
- **Notify me when an update is available**: On by default. Shows a Windows notification once per version while the window is hidden in the tray or not in front; when off, notices appear only in the bottom-right corner while the window is visible.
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

Argus verifies the installer signature and the version number bound to it, installing only packages that pass verification and are newer than the current version. Release notes must also pass signature and version verification before being displayed.

Starting with 0.8.0, installers and release notes carry an ML-DSA-65 post-quantum signature alongside the Minisign (Ed25519) signature. Version 0.8.0 verifies the post-quantum signature and writes the result to the diagnostic log, while installation eligibility still depends on the Minisign signature and version number.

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

Once a new version is found, the status card in the **Updates** section shows a **See what's new** button. Click that button, the status bar update badge, **Update** in the quick panel, or the tray menu entry to open the update dialog; if the welcome guide is open, the dialog waits until the guide finishes.

The dialog shows what changed between the current and new versions, the installer size, the signature verification result, and the install action. Entries for each version are grouped by category—such as new features, fixes, performance, and upgrade notes—with distinct colors and counts, and new features presented as cards.

When spanning multiple versions, a summary bar above the list totals each category. The latest version starts expanded while skipped versions can be clicked to expand; **Expand all** and **Collapse all** beside the summary expand or collapse every version at once. In the post-update What's new dialog, every version starts expanded and can be collapsed by clicking.

Sections fade in sequentially when the dialog opens, version heights transition smoothly when expanding or collapsing, and feature cards or list items highlight smoothly on hover; turning off **Interface animations** displays everything directly.

The dialog height grows with the window, showing more content in taller windows and scrolling internally when needed; expand state and scroll position are preserved as download progress updates.

Release notes are shown in the active display language. When a translation is unavailable, Traditional Chinese falls back to Simplified Chinese and other languages fall back to English; if English is also unavailable, Chinese is shown.

## Installing updates

Click **Restart and update** to start installation; administrator permission is required. Argus exits during installation while the installer displays only a progress bar, then automatically restarts Argus as a standard user on the same page. Updates started from a tray-hidden state keep Argus in the tray after restarting. Declining the administrator prompt cancels installation, and the update remains available to install later.

When the privileged service is installed, the installer updates the service within the same administrator authorization. When Task Manager replacement is enabled, replacement stays active and its UI and launcher are updated to the new version as well. If the installer cannot update the service, Argus asks whether to update it on the first launch after upgrading; see [Permissions](permissions.md).

Installers are cached in `%LOCALAPPDATA%\dev.argus.taskmanager\updates`. On restart, Argus validates the cache so ready updates can be installed directly. The signature is verified again before installation, redownloading if the file was modified or deleted, and the cache is cleared after installation completes.

The installer file stays open across signature verification and launch. Setup launches from the installer's real path, so caching through a directory junction (such as after relocating AppData) works normally. If the resolved path contains a link, mount point, or other reparse point, Setup refuses to launch and explains why.

If another program holds the Argus executable open, the installer displays the locking process, error code, and diagnostic log path. Close the blocking program and click **Retry** to continue, or click **Cancel** to exit Setup and keep the older version.

If a game or security software keeps the file locked, exit that program normally or save your work and restart the PC before installing.

The installer diagnostic log is written to the installing account's temporary directory at the path shown in the dialog. Even when elevating with a different administrator account, the original desktop account can still read that installation log.

## Post-update release notes

When the window first opens after an update, Argus displays the previous and new version numbers along with all changes in between. Tray launches, the welcome guide, and Task Manager replacement launches defer the dialog until an appropriate moment. When **Show what's new after updating** is off, a brief toast in the bottom-right corner appears instead.

To read the notes again anytime, click **See this version's changes**, **What's new** on the About page, or the version number at the left end of the status bar.

## Star reminder

The **Star reminder** card appears about 5 seconds after the window is shown and auto-dismisses after about 30 seconds, staying open while the pointer rests on it. The date is checked against local time, and showing the card makes no network requests.

If a dialog is open, the card waits until the dialog closes. The card is skipped for the current run in the following situations:

- The welcome guide opened, or the [portable version notice](../README.md#portable-version-notice) was shown.
- Argus was launched via Task Manager replacement, such as pressing Ctrl+Shift+Esc; that day's reminder waits for a later normal launch.

Actions on the card:

- **Star on GitHub** opens the Argus repository in the browser and turns off **Star reminder**.
- **Don't remind me** turns off **Star reminder** and shows a toast in the bottom-right corner noting it can be re-enabled in Settings, with an **Open Settings** button jumping straight to this setting.
- The close button in the top-right corner dismisses the card for the rest of the day only.

## Upgrading from older versions and data

When upgrading from v0.5.0 and later, app settings, interface preferences, and logs are preserved. History files written by v0.6.0 and later remain viewable.

History files written by v0.5.0 cannot be viewed, and continuing to record on the same day after upgrading overwrites that day's older file. To keep those files, exit Argus and back up the history folder before upgrading.

When upgrading from v0.5.0 or earlier, the History page starts with the default last 5 minutes instead of keeping the previously saved time range. For implementation details, see [Native host](../../architecture/host.md).
