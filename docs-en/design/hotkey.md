# Global shortcut

This page describes how the global shortcut is registered and recorded, along with measured behavior of `RegisterHotKey` on Windows 11. For usage instructions, see [Keyboard shortcuts settings](../guide/settings/shortcuts.md).

## Recording and registration

The Windows host registers the show/hide combination on the main window via `RegisterHotKey` and receives `WM_HOTKEY` notifications. The host and settings page share the [table of keys and reserved combinations](../../resources/hotkey-table.json), the parsing and rejection rules in `hotkey.rs` and the [validation cases](../../src-gpui/tests/hotkey-cases.json). Only the settings page prompts for confirmation.

[`hotkey.rs`](../../src-gpui/src/hotkey.rs) checks whether the combination is allowed, converts the table's primary key to a Windows virtual-key code and decides when to register or unregister. [`shell/hotkey.rs`](../../src-gpui/src/shell/hotkey.rs) registers it on the main window with `MOD_NOREPEAT`. Argus registers a new combination before saving the settings. It releases the old registration on success or rolls back the new one on failure. Startup restores the saved combination.

The settings page passes GPUI key names, current-layout characters, and modifiers to [`Recording`](../../src-gpui/src/frontend/recorder.rs), which maps them to primary keys in the shared table. Left and right modifiers share flags. Modifiers are pressed before the primary key, and releasing the primary key commits the combination.

During recording, the existing shortcut is suspended and key auto-repeat is ignored. Holding only modifier keys for 1.5 seconds shows a hint that the primary key may already be claimed by another program. Registration resumes when recording finishes or is canceled; the host also resumes registration if the window hides or suspension reaches 60 seconds.

New combinations generally require Ctrl, Alt, or Win. F13–F24 may be used standalone, and certain Shift plus function-key combinations require confirmation. The settings page blocks system-reserved keys, lock keys, and common editing shortcuts. Because Ctrl+Pause produces the virtual-key code for Break, the recorder rejects that combination.

## RegisterHotKey behavior

The following findings were measured on Windows 11 (build 26300). Tests injected tagged keystrokes via `SendInput` using F20–F23 as primary keys, with a low-level keyboard hook on the same thread logging what the system saw.

| Scenario | Result |
| --- | --- |
| Hold CapsLock first, or have CapsLock toggled on, then press combination | Fires normally |
| Press primary key first, then press modifiers | Does not fire: modifier set is checked at the moment the primary key goes down |
| Use `VK_RCONTROL` as primary key | Never fires; with `VK_CONTROL` as primary key, pressing either Ctrl alone fires it |
| Press Left Ctrl, Right Ctrl, Left Alt in sequence (modifiers only) | Only `Ctrl+Alt+VK_MENU` fires, and it fires the instant Alt goes down, preempting all Ctrl+Alt+letter combinations |
| Register Ctrl+CapsLock | Must press Ctrl first; the intercepted CapsLock still toggles Caps Lock state |
| Register while primary key is already held, followed by an auto-repeat | Fires, even with `MOD_NOREPEAT` (without it, every repeat fires) |
| Low-level keyboard hook swallows the primary key | Registered hotkey does not fire: hooks run before hotkeys |

Shift+A, Ctrl+C, Ctrl+1, Alt+Space, and Alt+PrintScreen all register successfully. Alt+F4, Alt+Tab, Ctrl+Esc, Ctrl+Shift+Esc, unmodified F12, and most Win+letter combinations return `ERROR_HOTKEY_ALREADY_REGISTERED`.
