# Rules

Process rules automatically apply CPU priority, Efficiency mode, CPU cores, I/O priority, and memory priority when a program starts. Manage them in the separate **Process rules** window.

## Open the rules window

Use any of these entry points to open the window or bring an existing window to the front.

- Click **Manage rules** under **Settings → Rules**.
- Choose **Process rules** from **More actions** at the right end of the page bar.
- Right-click a process and choose **Advanced → Add rule**.

The left side lists rules and summaries. The right side edits the selected rule. With the list focused, press ↑ or ↓ to move and Delete to remove a rule. A filter appears above the list when there are more than eight rules. Changes save immediately without confirmation.

Hiding the main window in the tray closes the rules window.

## Create a rule

Click **Add rule** or press Ctrl+N. Running programs appear on the right, with programs that have windows first. Click a program to create its rule. Type to filter. For a program that is not running, enter its name (for example, `chrome.exe`) or paste its path and press Enter. Press Esc to return to the list.

A new rule starts empty and has no effect until an action is chosen. Each program has one rule. Selecting a program with an existing rule opens that rule.

When adding a rule from the process context menu, Argus copies nondefault CPU priority, Efficiency mode, CPU cores, I/O priority, and memory priority from the current process.

## Rule settings

Every setting defaults to **No change**, preserving the program's own value.

- **CPU priority** offers Low, Below normal, Normal, Above normal, High, and Realtime. Realtime can make the system unresponsive. Windows reduces it to High under standard permissions.
- **Efficiency mode** can be on or off. Turning it on lowers CPU priority unless the rule specifies a priority.
- **CPU cores** accepts all cores, a group such as performance cores, efficiency cores, or a CCD, or individual choices on the **Custom** core map. For a subset, choose **CPU Sets** or **CPU affinity**. See [Choosing CPU cores](../processes.md#choosing-cpu-cores).
- **I/O priority** offers Very low, Low, and Normal.
- **Memory priority** offers Very low, Low, Medium, Below normal, and Normal.

A group selection stores the type of group so it maps to the corresponding cores after a processor change. If the group is missing or individual cores were chosen on another processor, the window explains why the core setting was skipped. Other settings still apply.

The switch beside the rule name controls whether it runs. Turning it off preserves its settings.

## Matching and application

Rules match the executable filename regardless of case and apply to all processes sharing that name. For shared hosts such as `node.exe` or `msedgewebview2.exe`, the window highlights the scope.

Saving a rule immediately applies it to matching running processes. Argus applies it again whenever the program starts, including when Argus runs in the tray. A background thread handles the work and keeps the latest process list during slow requests.

Turning off or deleting a rule or selecting **No change** leaves applied settings in place until the program restarts. To restore all cores for a running program, set **CPU cores** to **All**.

After deletion, click **Undo** below the list within eight seconds to restore the rule.

## Results

Counts below the program name show successful applications, other restrictions, access denials, and failures. They reset on saving or changing permission source. A warning mark appears for access denials or failures.

- A job object or another restriction may keep a process from using only the selected cores.
- Access denials can occur for processes belonging to other users or the system. Enable the [privileged service](permissions.md) to apply the rule. Installing, stopping, or restarting the service triggers a recheck of existing processes.
- A lost response counts as a failure. Argus does not repeat the operation automatically. Check service status and save the rule again to retry.
