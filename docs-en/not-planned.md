# Features outside the roadmap

This page summarizes requests already evaluated in issues, pull requests, and discussions. Check it before proposing a change. See the [roadmap](roadmap.md) for planned work.

Requests fall into four groups.

- Outside the scope of a local task manager.
- Deferred because maintenance is too costly or reliable implementation is currently impractical.
- Existing behavior retained by design.
- Decisions reserved for maintainers, such as built-in languages and licensing. Pull requests changing these decisions are declined.

For a new use case, measurement, or implementation opportunity, cite the corresponding number in [Discussions](https://github.com/Ray-lea/Argus/discussions) instead of filing a duplicate request.

## Outside the project scope

Argus manages processes, hardware, and resources on the local Windows computer. The following requests involve other platforms or categories of software.

### Platforms and remote monitoring

Requests for other systems and machines include the following.

| Request | Reason | Alternative | Discussion |
| --- | --- | --- | --- |
| Official Linux desktop version | The official platform plan covers Windows and macOS | Join the [community port discussion](https://github.com/Ray-lea/Argus/discussions/611) | [#608](https://github.com/Ray-lea/Argus/issues/608), [#182](https://github.com/Ray-lea/Argus/issues/182) |
| WSL 2 processes, services, and ports | They run in a separate Linux VM kernel beyond native Windows APIs | Inspect them in the distribution, for example with `ss -tulnp` for ports | [#329](https://github.com/Ray-lea/Argus/issues/329), [#381](https://github.com/Ray-lea/Argus/issues/381), [#342](https://github.com/Ray-lea/Argus/pull/342) |
| Remote monitoring over SSH | Requires maintaining agents, UI, and history across platforms | None | [#615](https://github.com/Ray-lea/Argus/issues/615) |
| Windows before 10 22H2 | Below the [minimum requirements](start/install.md) | Upgrade Windows | [#246](https://github.com/Ray-lea/Argus/issues/246) |

macOS support is on the [roadmap](roadmap.md). The community macOS branch needs to stabilize before merging into `main`. See the [community implementation discussion](https://github.com/Ray-lea/Argus/discussions/610).

### External interfaces and AI actions

Other programs running as the same Windows user have read-only access through a local named pipe or an on-demand instance of `argus.exe --mcp`. See [AI access](guide/settings/ai-access.md).

These requests exceed that scope.

| Request | Reason | Alternative | Discussion |
| --- | --- | --- | --- |
| HTTP, REST, or RPC endpoints | A permanent listener requires long-term authentication, error handling, and security maintenance | Start `argus.exe --mcp` on demand | [#262](https://github.com/Ray-lea/Argus/issues/262), [#630](https://github.com/Ray-lea/Argus/issues/630), [#272](https://github.com/Ray-lea/Argus/pull/272) |
| Headless engine or data and command channel for a third-party UI | Argus maintains one external interface | Use read-only queries and request missing readings individually | [#482](https://github.com/Ray-lea/Argus/issues/482) |
| AI clients ending processes, changing priority, starting or stopping services, or changing startup items | MCP remains read-only. Users perform system actions in the UI | Query first and act in Argus | [#326](https://github.com/Ray-lea/Argus/issues/326), [#482](https://github.com/Ray-lea/Argus/issues/482) |

A separate proposal for AI-suggested actions confirmed in Argus is still under discussion in [#651](https://github.com/Ray-lea/Argus/issues/651).

### System operations and security

These requests require a new driver or belong in security or configuration tools.

| Request | Reason | Alternative | Discussion |
| --- | --- | --- | --- |
| Force-ending protected processes or changing PPL | Requires a new kernel driver. Argus uses its existing privileged service and PawnIO | None | [#376](https://github.com/Ray-lea/Argus/issues/376) |
| Watching and blocking new startup items in real time | Endpoint security function | Review and disable existing entries on **Startup** | [#599](https://github.com/Ray-lea/Argus/issues/599) |
| Network firewall | Outside task management | None | [#585](https://github.com/Ray-lea/Argus/issues/585) |
| Creating startup entries | **Startup** manages existing entries | Use the Startup folder or Task Scheduler | [#579](https://github.com/Ray-lea/Argus/issues/579) |

### Features of other tools

The following functions belong to specialist tools or other applications.

| Request | Reason | Alternative | Discussion |
| --- | --- | --- | --- |
| Separate hardware specifications page | **Performance** already lists specifications per device | See **Performance** or **About → Copy diagnostic information** | [#631](https://github.com/Ray-lea/Argus/issues/631) |
| Continuous pings | Monitoring reads local data and avoids ongoing external probes | None | [#179](https://github.com/Ray-lea/Argus/issues/179) |
| Remaining AI service quota | The provider owns the data. Local sources are unreliable | Check the AI client | [#460](https://github.com/Ray-lea/Argus/issues/460) |
| Local model inference speed | A specialized reading outside core task management | None | [#528](https://github.com/Ray-lea/Argus/pull/528) |
| AI task timeline | Outside task management | Select a range on **History** or use **Observe process** | [#585](https://github.com/Ray-lea/Argus/issues/585) |
| Coordinating with third-party taskbar overlays | Each program controls its own windows, position, and stacking | Leave room using the taskbar monitor [offset](guide/resident-mode.md#offset) | [#565](https://github.com/Ray-lea/Argus/issues/565), [#517](https://github.com/Ray-lea/Argus/issues/517) |
| Custom system backgrounds and modified themes | Outside compatibility targets | None | [#788](https://github.com/Ray-lea/Argus/issues/788) |

## Deferred requests

These features have no near-term implementation plan. Revisit them in Discussions if circumstances change, before starting an implementation.

### Memory cleanup

One-click, scheduled, threshold-triggered, and floating-button cleanup are all variants of the same request. Windows generally handles memory management automatically. For persistent memory pressure, consider adding physical memory. See [#187](https://github.com/Ray-lea/Argus/issues/187).

A backend alone would fail with standard permissions because system memory cleanup requires additional privileges. Any future implementation would address both the privileged service and the interface. See [#236](https://github.com/Ray-lea/Argus/pull/236).

### Hardware readings

These readings lack reliable sources or already have separate tracking.

| Request | Reason | Alternative | Discussion |
| --- | --- | --- | --- |
| Total system power | No generic meter on external power. Adding CPU and GPU power can be mistaken for a direct measurement | On a laptop running on battery, see **Battery power** | [#194](https://github.com/Ray-lea/Argus/issues/194), [#510](https://github.com/Ray-lea/Argus/pull/510) |
| Laptop EC fan speeds and temperatures | Undocumented model-specific registers may conflict with firmware | None | [#384](https://github.com/Ray-lea/Argus/issues/384), [#219](https://github.com/Ray-lea/Argus/issues/219), [#604](https://github.com/Ray-lea/Argus/pull/604) |
| Separate disk guard component | Its features are tracked separately | Follow [#144](https://github.com/Ray-lea/Argus/issues/144), [#458](https://github.com/Ray-lea/Argus/issues/458), and [#222](https://github.com/Ray-lea/Argus/issues/222) | [#531](https://github.com/Ray-lea/Argus/issues/531) |

A reliable source for whole-system power would allow a fresh evaluation.

### Interface and controls

These requests have existing alternatives or would require ongoing GPUI patches.

| Request | Reason | Alternative | Discussion |
| --- | --- | --- | --- |
| Main window frame cap and automatic frame reduction | Long-term GPUI frame clock patch for a narrow use case | Adjust [Chart animations](guide/settings/animation.md#chart-animations) or report specific stutters with measurements | [#515](https://github.com/Ray-lea/Argus/issues/515), [#521](https://github.com/Ray-lea/Argus/pull/521) |
| Middle-button autoscroll | Ongoing GPUI mouse capture and cursor patches | Use the wheel, Shift+wheel, or drag the scrollbar | [#508](https://github.com/Ray-lea/Argus/issues/508) |
| Double-click a performance chart to minimize it to a widget | Desktop monitoring provides persistent readings | Use the [desktop monitor](guide/resident-mode.md#desktop-monitor) | [#492](https://github.com/Ray-lea/Argus/issues/492) |
| Collapse button on the process overview band | A visibility setting exists | Change **Settings → Language and appearance → Process overview band** | [#186](https://github.com/Ray-lea/Argus/issues/186) |
| Press Ctrl+Shift+Esc again in Argus to open Windows Task Manager | Settings already provides an entry point | [Open Task Manager temporarily](guide/settings/task-manager.md#opening-temporarily-and-restoring) | [#310](https://github.com/Ray-lea/Argus/issues/310) |

### Extensions and other features

The following requests are also deferred.

| Request | Reason | Alternative | Discussion |
| --- | --- | --- | --- |
| Custom themes and executable plugins | A long-term project requiring a stable extension API and permission boundaries | Use [language plugins](guide/settings/language-plugins.md) for translations. Request specific readings or components separately | [#493](https://github.com/Ray-lea/Argus/issues/493), [#649](https://github.com/Ray-lea/Argus/issues/649) |
| Sensor-only privileged service | Narrower [service permissions](guide/settings/permissions.md#privileged-service) would require an incompatible protocol upgrade and cannot guard against programs with administrator rights | None | [#198](https://github.com/Ray-lea/Argus/issues/198) |
| App usage duration | No current plans | None | [#265](https://github.com/Ray-lea/Argus/issues/265) |
| List global shortcuts registered by other apps | Windows provides no public user-mode API | None | [#247](https://github.com/Ray-lea/Argus/issues/247) |

## Behavior retained by design

These decisions preserve existing behavior.

| Request | Reason | Alternative | Discussion |
| --- | --- | --- | --- |
| Mirror chart time axes in Arabic and Hebrew | The axis follows the plotted direction. See [Right-to-left](development/i18n.md#right-to-left) | File an issue with examples if confusing | [#520](https://github.com/Ray-lea/Argus/pull/520) |
| Merge page controls into the title bar | Fragments the drag area and forces controls onto multiple rows in narrow windows. See [Title bar and page bar](design/window.md#title-bar-and-page-bar) | None | [#477](https://github.com/Ray-lea/Argus/pull/477) |
| Disable NVML supplementation of GPU usage | Windows can underreport compute workloads such as CUDA | Compare sources in GPU details. See [GPU metrics](guide/metrics.md#gpu-metrics) | [#612](https://github.com/Ray-lea/Argus/issues/612) |
| Show temperature and power while a discrete GPU sleeps | Driver queries wake the GPU and consume power. See [Low-power GPUs](guide/hardware-data.md#low-power-gpus) | None | [#219](https://github.com/Ray-lea/Argus/issues/219) |

## Maintainer decisions

Maintainers have settled the following policy questions.

### Interface languages

The built-in list is capped at 15 languages. Italian was the last addition. See [#519](https://github.com/Ray-lea/Argus/issues/519). Additional language pull requests are declined even with complete translations. Each built-in language requires ongoing translations of the interface, installer, and changelog.

Community authors can maintain other translations through [language plugins](guide/settings/language-plugins.md) outside this repository. See [Writing a language plugin](development/plugins.md).

`README.md` and the translations in `readme/` are limited to built-in interface languages. See [#800](https://github.com/Ray-lea/Argus/pull/800) for an example of an unsupported README translation.

Improvements to existing translations are welcome. Use the translation issue template or edit `locales/` according to [Localization](development/i18n.md).

### License and website crawling

Argus keeps `AGPL-3.0-or-later`. There are no current plans to block named organizations' crawlers in the website's `robots.txt`. See [#779](https://github.com/Ray-lea/Argus/pull/779) and [#778](https://github.com/Ray-lea/Argus/pull/778).

## Propose an unlisted feature

Search existing [issues](https://github.com/Ray-lea/Argus/issues?q=is%3Aissue) first and follow the [contribution guide](../.github/CONTRIBUTING.md). For large changes, open an issue to agree on the direction before writing code. Completed implementations receive the same scope review.

Proposals with the following requirements have rarely been accepted.

- A new kernel driver or external scripts or vendor services bypassing the privileged service and PawnIO.
- A permanent listener or resources consumed while the feature is disabled.
- A long-term GPUI patch for a narrow use case.
