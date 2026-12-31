# Startup and tray

This page describes the **Startup and tray** section on the Settings page: starting when signing in to Windows, the default page, the shortcut to tray and components settings, and the window state remembered by the main window.

This section contains the following settings:

- **Start when signing in to Windows**: Off by default. When enabled, Argus launches with `--hidden` at sign-in and runs in the system tray; click the tray icon or press the global shortcut to open the window. When enabled from an instance opened via Task Manager replacement, Argus locates the installed executable; if it reports that none was found, launch Argus from its install location and enable the setting there.
- **Default page**: The page shown when the window first opens after Argus starts: Processes (default), Performance, Services, Startup, Connections, or History, regardless of which page was open before exiting. When Argus starts silently in the tray or is opened via Task Manager replacement, the chosen page is shown when the window first opens; when Argus restarts automatically after an in-app update, it still returns to the page that was open before the update.
- Under **Tray and components**, click **Open Components** to visit the [Components page](../resident-mode.md#components-page). Choose whether to show the tray icon, its style and metric, the hover card and its hints, and right-click behavior. Also configure background operation after closing and the background refresh interval. To return to the default page when a click on the taskbar monitor or the tray icon reopens a hidden window, choose **Open default page** under [Reopen from tray](../resident-mode.md#reopen-from-tray). The current page stays open while a dialog is still open.

The main window remembers its previous state:

- Exiting or closing to the tray while maximized reopens the window maximized.
- Restoring to a normal window preserves its last position and size on the next open. Even when a secondary display uses a different scaling factor from the primary display, reopening on that same secondary display preserves the window's pixel dimensions.
- Exiting while minimized restores the pre-minimized state on the next launch.
- Launching in tray mode keeps the window hidden and restores its state when first opened.
- If the previous monitor is disconnected, Windows moves the window onto an available screen.
