# Language and appearance

This page describes the **Language and appearance** section on the Settings page: display language and regional formats, theme and window background, navigation position, interface scale and font size, interface font and monospaced font, and Processes page display options.

This section contains the following settings:

| Setting | Values | Effect |
| --- | --- | --- |
| Display language | Same as Windows (default), one of 15 built-in languages, or a language plugin | Language used for the interface |
| Language plugins | Third-party translations added to Argus | Add a language or replace a built-in translation with [language plugins](language-plugins.md) |
| Theme | Same as Windows (default), Light, Dark | Light or dark appearance for the window, tray hover card, and quick panel |
| Navigation position | Top (default), Side | Placement of the page navigation bar |
| Interface scale | 80%–150%, default 100% | Overall size of text, icons, and controls |
| Font size | 11–20 px, default 13 px | Base font size; headings and secondary text scale proportionally |
| Interface font | Default (Segoe UI Variable) or an installed font | Font used for all interface text |
| Monospaced font | Default (Cascadia Mono) or an installed monospaced font | Font used for paths, command lines, network addresses, and ports |
| Process overview band | Automatic (default), Always show, Hidden | Drag the lower edge of the [overview band](../README.md#overview-band) to resize or hide it. Hiding it updates this setting |
| System process hiding rules | Always-show and also-hide lists | Hiding rules shared by the Processes and Connections pages; see [Hiding system processes](../processes.md#hiding-system-processes) |
| Group processes by user | Automatic (default), Always group, Never group | Whether the process list is grouped by user; see [Grouping by user](../processes.md#grouping-by-user) |
| Group processes by type | Automatic (default), Always group, Never group | Controls when the list separates [apps, background processes, and Windows processes](../processes.md#apps-background-processes-and-windows-processes) |
| Pause sorting while hovering | On (default), Off | Keeps [process rows](../processes.md#sorting-paused) and the live list on History in place under the pointer. Also holds [Startup](../services.md#startup-page) rows after toggling an item when sorted by status |
| Confirm before ending a task | On (default), Off | Whether to ask before ending a process or process tree (Shift+Delete skips confirmation once while on) |
| Resource leak alerts | On (default), Off | Marks programs that appear to leak handles or processes and restores ignored items; see [Resource leak alerts](../processes.md#resource-leak-alerts) |
| Marks beside names | Programs not responding, digital signature (unsigned or invalid signature), running as administrator, and 32-bit programs, all on by default | Marks after names on the Processes and History pages; click **Expand** to toggle each one, see [Marks beside names](../processes.md#marks-beside-names) |

## Display language

The interface supports Simplified Chinese, Traditional Chinese, English, Spanish, German, Japanese, Korean, French, Russian, Turkish, Brazilian Portuguese, Italian, Ukrainian, Arabic, and Hebrew. Each option is always shown in its native name. Switching takes effect immediately, updating the tray hover card, quick panel, tray menu, window title, and error notices as well. More translations are available through [language plugins](language-plugins.md).

When **Same as Windows** is selected, Argus chooses the interface language in the following order:

1. Windows display language
2. Supported languages in the user's preferred language list
3. English

Regional variants of the same language share translations, such as Mexican Spanish and Canadian French. Chinese display languages are selected by script and region, with explicit script taking precedence over region:

- Traditional script, or Taiwan, Hong Kong, or Macao regions, use Traditional Chinese.
- Simplified script, or other Chinese regions, use Simplified Chinese.

The privileged service and elevated maintenance helper use the Windows display language. The installer and uninstaller also support all 15 languages. Windows file dialogs, administrator elevation prompts, and process names or service descriptions supplied by other apps keep their own source language.

## Regional formats

Numbers and full dates follow the Windows regional format, and the time zone follows the system setting. Both are independent of the display language. After changing the Windows numeric regional format while Argus is running, restart Argus for it to take effect.

Compact date labels on the history chart follow the display language, and the time axis uses the 24-hour clock. Across daylight saving time transitions, axis ticks follow each moment's local time; hovering or selecting a point displays the UTC offset to distinguish repeated local times during a fall-back transition.

## Theme and window background

**Theme** defaults to following the app mode under Windows **Personalization → Colors**, and can also be chosen in the first step of the welcome guide. Selecting **Light** or **Dark** manually fixes the theme for the window content, title bar, and background, and updates the tray hover card and quick panel as well. The tray menu, system dialogs, and installer follow the Windows theme.

Windows 11 22H2 and later keep the Mica background by default; Windows 11 21H2 and Windows 10 automatically use a solid background.

If chart curve brightness on a physical display differs from screenshots, exit Argus from the tray and launch it with `argus.exe --opaque-window`. This mode uses a solid window background while preserving curve colors and animation settings.

## Navigation position

**Navigation position** can be set to **Top** or **Side**, and can also be chosen in the welcome guide. The choice is saved locally and kept across restarts.

- **Top**: The navigation bar sits as tabs below the title bar. When switching pages, the new page slides in from the right or left according to tab order.
- **Side** places the bar on the left, with pages sliding in from above or below. The bar shows icons only by default. Drag the right edge to expand, resize, or collapse it. Double-click the edge to restore the default width. Click ☰ at the top left to expand or collapse it.

## Interface scale and font size

**Interface scale** and **Font size** are configured independently and can be combined; type a value and press Enter, or use ↑/↓ and the step arrows to adjust and save immediately, or reset each to its default.

## Interface font and monospaced font

**Interface font** applies to all interface text, including large figures and tooltips on the overview band and Performance page. **Monospaced font** applies to paths, command lines, network addresses, and ports. Click the font name on either card to open the font picker dialog:

- The card and list show each font's name in the display language when available, falling back to English or the font's own name. Search matches both English and localized names. The first entry, **Default**, restores the theme font.
- The monospaced font list contains only monospaced fonts. Symbol fonts and fonts without Latin letters are excluded.
- The right side previews sample text in the selected font and notes potential issues: missing characters for the interface language, proportional digits (which cause changing readings to shift sideways), or non-monospaced metrics. In narrow windows, the preview moves below the list.
- In the search box, press ↑, ↓, Page Up, or Page Down to move the selection, and press Enter or click **Apply** to confirm; double-clicking a list item applies it directly. If search results do not include the current selection, the first match is selected automatically.
- Installed fonts are re-read every time the dialog opens, so fonts installed while Argus is running can be selected without restarting.

Characters missing from the chosen font fall back first to the theme's other interface fonts, then to Japanese, Korean, Traditional Chinese, or Simplified Chinese fonts according to the interface language. Column widths and toolbar layouts are re-measured for the new font. Click **Reset** on the card to restore the theme font.

If a saved font is not installed on this computer (uninstalled or copied from another PC), is a symbol font, or lacks Latin letters, Argus falls back to the theme font and explains why in red text on the card. The saved setting is preserved and takes effect again after installing the font and restarting Argus. Fonts are stored by English name, so switching the display language does not affect saved font choices.

The taskbar monitor draws directly on the taskbar and uses its own font. Choose it in the editor under [Taskbar monitor font](../resident-mode.md#taskbar-monitor-font).
