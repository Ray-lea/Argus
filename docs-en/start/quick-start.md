# Quick start

This guide walks through downloading, installing, and launching Argus for the first time, followed by basic tasks on the Processes, Performance, and History pages and keeping Argus running in the background.

## 1. Download and install

The installed version supports in-app updates and is recommended for most users. Follow these steps to install:

1. Open the [official download page](https://argustask.com/download/) and download the installer matching your PC's architecture: `Argus_<version>_x64-setup.exe` for x64 PCs or `Argus_<version>_arm64-setup.exe` for ARM64 PCs.
2. Run the installer and approve the Windows administrator prompt.
3. Click **Install** on the setup page.
4. Once installation completes, click **Launch Argus**.

Argus can also be used without installing: the portable version is a single executable. See [Choosing a version](install.md#choosing-a-version) for differences between the two editions.

## 2. Complete the welcome guide

On first launch, the welcome guide lists the official website and GitHub repository as download sources, then walks through these settings.

1. Display language and theme. Click **Browse community plugins** to find more languages on GitHub. See [Community language plugins](../guide/community-language-plugins.md) for installation steps.
2. Navigation position, interface animations, chart animations, and refresh rate.
3. Starting when signing in to Windows, keeping Argus running in the background when closed, and the shortcut to show or hide the window.
4. Tray icon style and metric, and whether to turn on the taskbar and desktop monitors.
5. Automatic update checks, release notifications, update channel, and download source.
6. Optional running as administrator, privileged service, and kernel sensors.
7. Whether to replace Windows Task Manager with Argus.
8. Tips for common actions.

Changes on each step are saved immediately. Click **Skip** or press Esc on any step to finish the guide; it can be reopened anytime from the **About** page.

> [!TIP]
> If you are not sure whether you need the privileged service, kernel sensors, or Task Manager replacement, skip those steps for now and turn them on later in **Settings**.

## 3. Get to know the window

The window is divided into four areas from top to bottom:

| Area | Contents |
| --- | --- |
| Title bar | Search box for the current page, plus always-on-top, minimize, maximize, and close buttons |
| Navigation bar | Tabs for each page; can also be moved to the left side of the window in Settings |
| Page area | Content of the active page; the page bar holds page-specific controls and the **More actions** menu |
| Status bar | Version number, system counters, refresh controls, and permission indicator |

Press Ctrl+1 through Ctrl+9 to jump directly to a page, or press Ctrl+Tab and Ctrl+Shift+Tab to cycle forward and backward. See [Window layout](../guide/README.md#window-layout) for details on each area.

## 4. Inspect and end processes

The Processes page lists running programs and their resource usage.

> [!CAUTION]
> Ending a process causes any unsaved data in that program to be lost. Pressing Shift+Delete ends the process without asking for confirmation.

Follow these steps to find and end a process:

1. Press Ctrl+1 to open the **Processes** page.
2. Press Ctrl+F and type the program's name to search.
3. Select the target process and press Enter to view its details.
4. Press Delete or Alt+E to end the process, then confirm in the dialog.

Right-clicking a process also lets you change its priority, enable efficiency mode, or add a rule that applies automatically every time the program starts.

## 5. Check performance

Press Ctrl+2 to open the **Performance** page, then select CPU, Memory, Disk, Network, or GPU from the device list on the left. Right-click the CPU chart to switch between **Overall utilization** and **Logical processors**.

Holding Ctrl pauses updates on the Processes and Performance pages, freezing the charts at that moment until you release the key.

## 6. Review history

While running, Argus records a frame of readings every 5 seconds and keeps 30 days by default. Follow these steps to inspect a past moment:

1. Press Ctrl+6 to open the **History** page.
2. Click the time range button on the left side of the navigation bar to choose 5 minutes, 3 hours, 1 day, 3 days, or a custom range.
3. Click any point on a chart to view the busiest processes at that moment.

## 7. Keep running in the background

By default, closing the window keeps Argus in the system tray. Sampling, history, and rules continue to run. The tray uses the app icon by default. In the welcome guide or on the **Components** page, select **Trend**, **Share**, **Number**, or **Runner**. Under **Metric to show**, choose CPU, memory, GPU, GPU memory, or disk active time. NPU is also available when detected. Press Ctrl+Alt+Esc to show or hide the window.

## Frequently asked questions

Here are common questions when getting started with Argus.

<details>
<summary>Why is CPU temperature not shown?</summary>

CPU temperature is read from the processor's internal sensors and requires enabling **Settings → Permissions → Kernel sensors**, which relies on the privileged service and the PawnIO driver.

</details>

<details>
<summary>Is Argus still running after closing the window?</summary>

Yes, by default the window hides to the system tray. To exit completely, right-click the tray icon to open the quick panel and click **Exit Argus**. After turning off **Keep running in the background when closed** on the **Components** page, closing the window exits Argus, and the Taskbar monitor, Desktop monitor, history recording, and rules stop with it.

</details>

<details>
<summary>How do I restore Windows Task Manager?</summary>

In the **Replace Task Manager** card under **Settings → Permissions**, click **Restore Windows Task Manager**. To open it once without changing the replacement setting, click **Open Windows Task Manager once**.

</details>

<details>
<summary>Where are settings and history stored?</summary>

Settings are stored in `%APPDATA%\dev.argus.taskmanager`, and history records and diagnostic logs are stored in `%LOCALAPPDATA%\dev.argus.taskmanager`. Both the installed and portable versions share this data, so switching between them requires no reconfiguration.

</details>

For other questions, ask in [GitHub Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a) or follow the [Contributing guide](../../.github/CONTRIBUTING.md) to report a bug.
