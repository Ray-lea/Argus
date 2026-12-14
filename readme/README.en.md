<div align="center">

<img src="../resources/logo.svg" width="112" height="112" alt="Argus logo">

# Argus

**A fast, modern, information-rich Windows task manager**

<!-- languages:start · node scripts/lang-bar.mjs -->
<p align="center">
  <a href="../README.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-CN-inactive-dark.svg"><img src="../docs/images/languages/zh-CN-inactive-light.svg" alt="简体中文" height="32"></picture></a>
  <a href="README.zh-TW.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/zh-TW-inactive-dark.svg"><img src="../docs/images/languages/zh-TW-inactive-light.svg" alt="繁體中文" height="32"></picture></a>
  <a href="#argus"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/en-active-dark.svg"><img src="../docs/images/languages/en-active-light.svg" alt="English" height="32"></picture></a>
  <a href="README.es.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/es-inactive-dark.svg"><img src="../docs/images/languages/es-inactive-light.svg" alt="Español" height="32"></picture></a>
  <a href="README.de.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/de-inactive-dark.svg"><img src="../docs/images/languages/de-inactive-light.svg" alt="Deutsch" height="32"></picture></a>
  <a href="README.ja.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ja-inactive-dark.svg"><img src="../docs/images/languages/ja-inactive-light.svg" alt="日本語" height="32"></picture></a>
  <a href="README.ko.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ko-inactive-dark.svg"><img src="../docs/images/languages/ko-inactive-light.svg" alt="한국어" height="32"></picture></a>
  <br>
  <a href="README.fr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/fr-inactive-dark.svg"><img src="../docs/images/languages/fr-inactive-light.svg" alt="Français" height="32"></picture></a>
  <a href="README.ru.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ru-inactive-dark.svg"><img src="../docs/images/languages/ru-inactive-light.svg" alt="Русский" height="32"></picture></a>
  <a href="README.tr.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/tr-inactive-dark.svg"><img src="../docs/images/languages/tr-inactive-light.svg" alt="Türkçe" height="32"></picture></a>
  <a href="README.pt-BR.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/pt-BR-inactive-dark.svg"><img src="../docs/images/languages/pt-BR-inactive-light.svg" alt="Português (Brasil)" height="32"></picture></a>
  <a href="README.uk.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/uk-inactive-dark.svg"><img src="../docs/images/languages/uk-inactive-light.svg" alt="Українська" height="32"></picture></a>
  <a href="README.ar.md"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/languages/ar-inactive-dark.svg"><img src="../docs/images/languages/ar-inactive-light.svg" alt="العربية" height="32"></picture></a>
</p>
<!-- languages:end -->

<a href="https://argustask.com/en/"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/website/en-dark.svg"><img src="../docs/images/website/en-light.svg" alt="Website &amp; Live Demo"></picture></a>

[![Latest release](https://img.shields.io/github/v/release/Ray-lea/Argus?include_prereleases&sort=semver&label=release&color=2f80ed)](https://github.com/Ray-lea/Argus/releases)
[![Downloads](https://img.shields.io/github/downloads/Ray-lea/Argus/total?label=downloads&color=2ea44f)](https://github.com/Ray-lea/Argus/releases)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#-system-requirements)
[![License](https://img.shields.io/badge/license-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](../LICENSE)

<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily" alt="Ray-lea/Argus | Trendshift" width="250" height="55"/></a>
<a href="https://trendshift.io/repositories/310031?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-310031" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/310031/daily?language=Rust" alt="Ray-lea/Argus | Trendshift Rust" width="250" height="55"/></a>
<a href="https://upstar.dev/r/Ray-lea/Argus"><picture><source media="(prefers-color-scheme: dark)" srcset="https://upstar.dev/badge/Ray-lea/Argus/day/windows-dark.svg"><img alt="Upstar: #1 Riser Of The Day in Windows, December 6, 2026" src="https://upstar.dev/badge/Ray-lea/Argus/day/windows.svg" width="250" height="55"></picture></a>

[Features](#-features) · [Comparison](#-comparison-with-windows-task-manager) · [Download](#-download) · [Documentation](#-documentation) · [Community](#-community)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../docs/images/screenshot-en-dark.png">
  <img src="../docs/images/screenshot-en-light.png" alt="The Argus Processes page with apps sorted by name. Charts above the list show the last minute of CPU, memory, disk, network and GPU activity.">
</picture>

<br>

Argus queries Windows native APIs directly in Rust, with an interface built on GPUI Kit native components and charts that flow smoothly at the display's refresh rate. The project is named after Argus Panoptes, the hundred-eyed giant of Greek mythology.

## ⚡ Comparison with Windows Task Manager

| | Argus | Windows Task Manager |
| --- | --- | --- |
| Switching pages and sorting | 28–52 ms | 127–871 ms |
| Cold start | 739 ms | 2970 ms |
| Resource usage history | 30 days by default; shows the busiest processes at any past moment | Performance charts show the last 60 seconds |
| Hardware readings | CPU temperature (requires kernel sensors) and power, disk health and SMART attributes | No CPU temperature or disk health |
| Troubleshooting | File locks, connections and ports, resource leak alerts | None; connections and file handles need Resource Monitor |

Times are medians on an idle PC, from the mouse click (for a cold start, from launching the program) until the window shows the complete target view. On a busy PC the gap widens: sorting in Windows Task Manager takes 2.5 seconds while Argus stays under 100 ms. For the full comparison and test conditions, see [Comparison with Windows Task Manager](../docs-en/start/comparison.md).

## ✨ Features

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/processes-en-dark.svg"><img src="../docs/images/features/processes-en-light.svg" width="390" alt="The Processes page switches from the apps view to the process tree; a search for code then leaves Visual Studio Code and its child processes"></picture><br><b>Processes</b>: browse by app, process tree, or list; search, sort, and end a whole tree. Select multiple processes to end them or change their priority together. Programs that appear to leak handles or processes are marked.</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/performance-en-dark.svg"><img src="../docs/images/features/performance-en-light.svg" width="390" alt="The Performance page shows CPU utilization, speed, temperature, and power, with a chart for each P-core and E-core"></picture><br><b>Performance</b>: per-core CPU load, speed, temperature, and power, plus memory, disks (including health and SMART attributes), network, and GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/history-en-dark.svg"><img src="../docs/images/features/history-en-light.svg" width="390" alt="On the History page, 3 days is chosen from the time range list, then two periods on the chart are clicked in turn, and the busiest processes in each are listed below"></picture><br><b>History</b>: choose a time range and click any moment on the chart to see the busiest processes at that time</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/files-en-dark.svg"><img src="../docs/images/features/files-en-light.svg" width="390" alt="A spreadsheet is dropped onto the window; a dialog lists Excel and Windows Explorer as using it, and one of them is ended"></picture><br><b>File locks</b>: drop a file or folder onto the window to list the processes using it</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/rules-en-dark.svg"><img src="../docs/images/features/rules-en-light.svg" width="390" alt="HandBrake is right-clicked, its priority is set to Low, and then Efficiency mode is turned on"></picture><br><b>Context menu</b>: set priority, turn on Efficiency mode, or add a rule that applies at every start</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ports-en-dark.svg"><img src="../docs/images/features/ports-en-light.svg" width="390" alt="A search for 8080 on the Connections page finds the process listening on the port and the one connected to it, and the connection is closed"></picture><br><b>Connections and ports</b>: find connections and their processes by port, and close them</td>
</tr>
<tr>
<td colspan="2" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/features/ai-en-dark.svg"><img src="../docs/images/features/ai-en-light.svg" width="806" alt="An AI client asks why the PC slowed down yesterday afternoon and answers after calling two Argus tools over MCP; beside it, the Argus History page marks 15:05–15:20 and lists the busiest processes in that span"></picture><br><b>AI access</b>: AI clients on this computer can read processes, performance, history, services and startup items through MCP, read-only and off by default (<a href="../docs-en/guide/settings/ai-access.md">guide</a>)</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>Services and startup apps</b><br>Start, stop and delete services, change their startup type, and enable, disable or delete startup apps. Startup includes non-system scheduled tasks and supports filtering by the “Location” column.</td>
<td width="50%" valign="top"><b>Tray and monitors</b><br>The tray icon shows live CPU usage, and the desktop and taskbar monitors keep readings on screen; <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> shows or hides the window at any time</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Task Manager replacement</b><br>Can <a href="../docs-en/architecture/task-manager.md">replace Windows Task Manager</a> and open on <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>; runs new tasks and restarts Windows Explorer. Run new task offers five choices under Run as.</td>
<td width="50%" valign="top"><b>Look and languages</b><br>Mica backdrop, following the system accent color and light or dark theme; 11 interface languages</td>
</tr>
<tr>
<td width="50%" valign="top"><b>In-app updates</b><br>Stable and Beta channels, background downloads, and release notes in the app</td>
<td width="50%" valign="top"><b>Permissions and privacy</b><br>Every process is visible to a standard user; the privileged service and administrator startup are optional. No usage telemetry or automatic crash reporting (<a href="../PRIVACY.md#english">privacy policy</a>)</td>
</tr>
</table>

<details>
<summary><b>Adding Argus to an AI client</b></summary>

Turn on **Allow AI clients** in the **AI access** group of Settings, then add Argus in either of these ways:

- **Let the AI client do it**: click **Copy instruction** on the **Let the AI client set it up** card and send the instruction to an AI client that can run commands or edit files, such as a coding assistant; the client adds Argus to its own MCP configuration.
- **Add it by hand**: click **Copy configuration** on the **Client setup** card and merge it into the AI client's MCP configuration file. It looks like the example below; the program path is the one shown on the card.

```json
{
  "mcpServers": {
    "argus": {
      "command": "C:\\Program Files\\Argus\\argus.exe",
      "args": ["--mcp"]
    }
  }
}
```

AI clients can only read data: they cannot end processes or change settings, and they are not given command lines, window titles, account names, network connections or addresses. An AI client may send query results to the model service it uses, so check its privacy terms before turning this on. See [AI access](../docs-en/guide/settings/ai-access.md) for details.

</details>

<sub>Owing to the space and image formats a README allows, the demos above are simplified redrawings of the Argus interface with sample processes and data. They are for reference only; the application itself is authoritative. Try the full interactive interface and guided tour right in your browser on the [official website](https://argustask.com/en/) — no installation required.</sub>

## 📦 Download

Get the latest release from [GitHub Releases](https://github.com/Ray-lea/Argus/releases/latest) or the [official download page](https://argustask.com/en/download/).

See [Installation and updates](../docs-en/start/install.md) for the differences between the installed and portable versions, verifying downloads, and updating.

## 💻 System requirements

- **Operating system**: Windows 10 version 22H2 (build 19045) or later, including Windows 11 (x64 and ARM64)
- **Graphics**: a graphics device and driver supporting DirectX 11

See [compatibility](../docs-en/guide/hardware-data.md#system-compatibility) for tested Windows versions, feature differences, and permission requirements.

## 🔑 Keyboard shortcuts

| Action | Keys |
| --- | --- |
| Switch pages | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> |
| Next / previous page | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Search processes | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Temporarily pause updates | Hold <kbd>Ctrl</kbd>; release to resume (Processes and Performance) |
| Open details | <kbd>Enter</kbd> |
| End task | <kbd>Alt</kbd>+<kbd>E</kbd> or <kbd>Delete</kbd> (<kbd>Shift</kbd>+<kbd>Delete</kbd> skips the confirmation) |
| Show or hide the window (global) | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

The full shortcut list is available in Settings → Keyboard shortcuts → View shortcuts, and further usage details are covered in the [user guide](../docs-en/guide/README.md).

## 📚 Documentation

Official documentation is available in English (`docs-en/`) and Chinese (`docs/`); [online documentation](https://argustask.com/en/docs/) (both stable and development editions) is also available.

| Document | Overview |
| --- | --- |
| [Getting started](../docs-en/start/quick-start.md) | Quick start, an introduction to Argus, installation and updates, comparison with Windows Task Manager |
| [User guide](../docs-en/guide/README.md) | Interface and operations, background tray and shortcuts, settings, hardware data sources and limitations |
| [Development guide](../docs-en/development/README.md) | Environment and commands, builds and caches, performance baselines and measurement |
| [Architecture](../docs-en/architecture/README.md) | System layers and data flow, tech stack, module responsibilities |
| [Design](../docs-en/design/README.md) | Design principles, chart animation, window appearance and materials |
| [Known issues](../docs-en/known-issues.md) | Known limitations of the current version |
| [Changelog](../changelog/en-US.md) | Detailed changes in each release |

## 💬 Community

[![GitHub Discussions](https://img.shields.io/badge/GitHub-Discussions-181717?logo=github&logoColor=white)](https://github.com/Ray-lea/Argus/discussions) [![QQ group 453803497](https://img.shields.io/badge/QQ%20group-453803497-12B7F5?logo=qq&logoColor=white)](https://qm.qq.com/q/97YqJAQRNK) [![Telegram channel @argustask](https://img.shields.io/badge/Telegram-%40argustask-26A5E4?logo=telegram&logoColor=white)](https://t.me/argustask)

Ask usage questions in [GitHub Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a). Join the Chinese-speaking QQ group to report problems, suggest features, or share experiences with other users. The Telegram channel posts release updates and project news. Both are also accessible from Argus via About → Join QQ group and About → Join channel.

## 🔧 Build from source

Prerequisites:

- Rust `stable-x86_64-pc-windows-msvc` or `stable-aarch64-pc-windows-msvc` toolchain (1.100.0 or later)
- Node.js 26.x from 26.13.1 (24.x LTS from 24.22.3 is also supported) and pnpm 12.26.0
- Visual Studio Build Tools ("Desktop development with C++" workload)

Run the following commands in PowerShell from the repository root:

```powershell
.\start.bat           # development mode: Rust and resource changes rebuild and restart automatically; a failed build keeps the running instance
.\start.bat build     # release build: outputs target\release\argus.exe
```

For code checks, packaging the installer, and cleaning caches, see the [development guide](../docs-en/development/README.md).

## 🤝 Contributing

Issues and pull requests are welcome; please read the [contributing guide](../.github/contributing/CONTRIBUTING.en.md) first. Report security vulnerabilities privately as described in the [security policy](../.github/SECURITY.md) (in Chinese).

## 🧭 Roadmap

See the [changelog](../changelog/en-US.md) for released changes and the [roadmap](../docs-en/roadmap.md) for planned work. Current priorities include the following.

- [ ] **Expanded hardware sensors**: continuing to broaden consumer hardware sensor coverage through the official PawnIO driver (see [hardware coverage](../docs-en/guide/hardware-data.md))
- [ ] **Extended keyboard shortcuts**: distinguishing left and right modifiers, and supporting combinations of only modifier keys or of two non-modifier keys

<a id="code-signing-policy"></a>

## 🔐 Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

Test signing is integrated; official releases currently ship without Windows Authenticode signatures. Once production signing is enabled, it will cover the Argus application, Task Manager helpers, uninstaller, and installer built from this repository's source by GitHub Actions. Bundled third-party programs retain their original signatures.

- **Committers and reviewers**: [@Ray-lea](https://github.com/Ray-lea), responsible for maintaining the code and reviewing external contributions.
- **Approvers**: [@Ray-lea](https://github.com/Ray-lea), responsible for manually approving each production signing request.
- **Privacy policy**: [English](../PRIVACY.md#english) · [简体中文](../PRIVACY.md#简体中文). Covers update checks enabled by default, proxy fallback, on-demand PawnIO downloads, voluntary feedback, and third-party data handling.

In-app updates use a separate Minisign release key to verify installers and version numbers; Windows Authenticode identifies the signer of an executable.

## 🙏 Acknowledgements

Argus is built upon the following open-source projects, with sincere thanks:

| Project | Used for |
| --- | --- |
| [GPUI Kit](https://gpui-kit.com/) | Native desktop components, windows, tables, and charts |
| [windows-rs](https://github.com/microsoft/windows-rs) | Rust bindings for Windows native APIs |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Development checks and Windows packaging |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) and other Rust crates | Serialization, networking, and other foundational functionality |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | Signed driver and collection modules behind the optional kernel sensors |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | CPU register layout references such as AMD SMU tables |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | GPU telemetry interfaces |

All third-party components and their license notices are listed in [THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt).

Thanks to the [LINUX DO](https://linux.do/) community for its support.

<!-- supporters:start · node scripts/supporters.mjs -->
<p align="center">
  <a href="https://github.com/bronyaicu" target="_blank" rel="noopener"><picture><source media="(prefers-color-scheme: dark)" srcset="../docs/images/supporters/bronyaicu-en-dark.svg"><img src="../docs/images/supporters/bronyaicu-en-light.svg" width="720" alt="Project support &amp; special thanks: bronyaicu"></picture></a>
</p>
<!-- supporters:end -->

## ⭐ Star history and recognition

If Argus is useful in your daily workflow, please consider giving it a star on GitHub. It is the most direct way to support the project and helps more people discover it.

<a href="https://www.star-history.com/#Ray-lea/Argus&Date">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date&theme=dark">
    <img src="https://api.star-history.com/svg?repos=Ray-lea/Argus&type=Date" alt="Number of stars on Argus over time">
  </picture>
</a>

Featured in the [official GPUI Kit app showcase](https://gpui-kit.com/apps/) and in [issue 422 of Ruan Yifeng's Tech Enthusiast Weekly](https://www.ruanyifeng.com/blog/2026/12/weekly-issue-422.html) (in Chinese).

<a href="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors?repo_id=1415551131&limit=30" target="_blank" style="display: block" align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=dark" width="655" height="auto">
    <img alt="Active Contributors of Ray-lea/Argus - Last 28 days" src="https://next.ossinsight.io/widgets/official/compose-recent-active-contributors/thumbnail.png?repo_id=1415551131&limit=30&image_size=auto&color_scheme=light" width="655" height="auto">
  </picture>
</a>

<!-- Made with [OSS Insight](https://ossinsight.io/) -->

## 📄 License

Argus is free software, released under the [GNU Affero General Public License](../LICENSE), version 3 or (at your option) any later version (`AGPL-3.0-or-later`).

<div align="center">
<br>
<sub>Argus · Task manager for Windows · © 2026 Argus contributors</sub>
</div>
