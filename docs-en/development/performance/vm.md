# Interaction Latency Comparison

This page explains how to compare Argus against Windows Task Manager in an isolated Windows VM or on a physical machine across startup, background wake, restore from minimized, sorting, and page switching. Each batch's results are saved separately; the website and [comparison page](../../start/comparison.md) use physical-machine batches.

## Managing the lab VM

`node scripts/lab-vm.mjs <action> <VM ID>` queries status, addresses, power state, and the guest agent through the PVE API. Both the script and the server-side token are restricted to the assigned VM ID range 120–130.

The connection configuration defaults to `.config/argus-lab/config.json` in the user home directory, alongside `pve-token.json` and the PVE CA certificate `pve-root-ca.pem`. `ARGUS_LAB_CONFIG` can point to an alternate configuration path. Credentials are stored in a private local directory, and HTTPS uses CA verification.

`set-display` configures the VM's display adapter (`std`, `qxl`, `virtio`), while `qxl2`–`qxl4` provide 2–4 monitors to the guest for multi-display scenarios such as secondary-display taskbars; changes take effect on the VM's next cold boot.

When host and guest use different time zones, the `utc-clock` action configures both Windows `RealTimeIsUniversal` and PVE's UTC RTC, taking effect after a clean shutdown and boot. Displayed time zone remains controlled by the guest OS settings.

## Preparing benchmark tools and the desktop agent

Follow these steps to prepare the benchmark tools and desktop agent inside the VM:

1. Run `node scripts/build-interaction-bench.mjs` to build the interaction probe and idle process load generator.
2. Run `node scripts/prepare-benchmark-guest.mjs` to package the release build of Argus, Node, and benchmark scripts into a tools ISO.
3. Copy the ISO contents to a writable directory inside the VM, such as `C:\ArgusBench`.
4. Run `scripts/configure-vm-ssh.ps1` to configure Windows OpenSSH public-key login for the test account.
5. In an administrator session inside the VM, register the desktop agent scheduled task to run at logon:

   ```powershell
   powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\ArgusBench\scripts\register-vm-desktop-agent.ps1 -Account <test-account>
   ```

6. Set up SSH local port forwarding from the development machine to access the desktop agent API.

The desktop agent runs `vm-desktop-agent.mjs` under that account's interactive token, listening on `127.0.0.1:18762`. SSH handles file transfers and system commands, while window operations execute inside the desktop agent.

## Desktop agent API

The desktop agent exposes the following HTTP endpoints:

| HTTP endpoint | Purpose |
| --- | --- |
| `GET /status` | Desktop session, OS version, resolution, recent process count, and current measurement stage |
| `POST /display` | Set a driver-supported resolution outside a measurement session (`width`, `height`) |
| `POST /sessions` | Create an isolated measurement session with a new `label` |
| `POST /queue` | Submit `id`, `tool`, and `commands`, or submit `load` and `stop` |
| `GET /report?name=<filename>` | Read a JSON report or controller log from the current session |
| `GET /frame?run=<request-id>&name=<filename>` | Read the target-window PNG saved for that operation |
| `POST /shutdown` | Shut down the desktop agent after measurements finish for updates or maintenance |

## Running interaction comparisons

> [!IMPORTANT]
> The test account must be signed in with the desktop unlocked.

Before starting a formal measurement session, calibrate the display device, resolution, and clock. Then run the benchmark:

1. Run `node scripts/run-vm-bench.mjs <new-tag>` to execute two alternating rounds. Reports and window captures are pulled back locally to `target/interaction-validation/<tag>`.
2. Review the returned captures.
3. Run `node scripts/export-vm-bench.mjs <tag>` to validate a complete batch and write `export.json` in the batch directory.

Each round collects three samples each for startup, background wake, and restore, and measures sorting, row selection, and page switching under baseline load plus 512 and 1,024 added idle processes (`--loads 0,512` specifies custom load combinations). During measurement, the status endpoint reuses the controller's samples; SSH file transfers are scheduled between batches to keep the process list stable.

The probe also records GDI and USER object counts. If a reference page is missing curves or has incomplete body content, that item stops and preserves the failed capture.

The exporter checks two-round pairing, sample counts, completion captures, and cleanup results; failed or incomplete batches never overwrite the data file.

`run-vm-bench.mjs <new-tag> --resume <original-tag>` resumes an interrupted batch. The script first verifies app digests, OS, and display conditions, keeps completed startup, restore, and page-switch samples, and re-measures all sorting runs; each group retains its source batch and probe summary, while the original record stays independent.

## Measuring on a Physical Machine

`node scripts/run-vm-bench.mjs <new-tag> --this-machine` runs the same comparison directly on the current machine's desktop without the desktop agent. Keep the following points in mind:

- Run in an administrator terminal; the script does not self-elevate. Because the probe drives windows with real pointer and keyboard input, leave the machine untouched throughout the run (about 12 minutes for two rounds) and enable Do Not Disturb so notifications do not steal focus; pressing Ctrl+C still performs full cleanup.
- Before the countdown, system-wide CPU usage is sampled for 5 seconds and the run refuses to start if it exceeds 15%; pass `--allow-busy` when measuring intentionally under higher load. System-wide CPU usage before startup and during each trial group is recorded in environment metadata and per-group reports.
- If a trial group fails (for example, another window steals focus), the entire group is retried once, or up to twice with `--allow-busy`; failed reports are saved as `<group>-failed-<n>.json` and excluded from results.
- `--rounds 1` runs a single round to test a new machine and inspect readiness frames (`sample-*.png` in each group directory).
- Physical-machine runs test baseline load only without spawning extra idle processes.

Windows Task Manager's settings file is backed up beforehand, replaced during measurement with `tools/window-probe/fixtures/taskmgr-settings.json` (which sets the CPU Performance page to overall utilization, matching Argus's default view), and restored afterward. If a Task Manager replacement is registered on the machine (an IFEO `Debugger` value), the probe creates the Task Manager process in debug mode and detaches before its first instruction executes, measuring Windows Task Manager itself.

After exporting batches from both machines, run the following command to generate `website/src/data/windows-interaction.json`, then update the comparison page and all language READMEs with the printed medians:

```powershell
node scripts/site-interaction-data.mjs idle=<idle-pc-tag> busy=<busy-pc-tag>
```

## Measurement environment and cleanup

VM comparisons use the normal startup path with an isolated profile identifier covering the system tray, per-process network collection, window state, history recording, and priority initialization. Update checks are disabled, the process list is pinned to the same column set, and exact settings are recorded in the environment metadata.

`--control-stdin` accepts only clean exit requests and reclaims the round's network collection session on exit. The probe operates per-monitor DPI-aware, using a 1240×800 DIP client area for both applications with sample regions scaled to physical pixels; VM batches additionally verify the QEMU environment before starting interactions.

The controller launches only Argus and Windows Task Manager. The process load adds at most 1,536 idle processes while preserving at least 2 GiB of available memory during creation.

Each round records the actual process count, binary digests, and OS environment. At the end of each round, the controller closes its instances, reclaims the load processes, cleans up the isolated profile, and restores Task Manager settings. The desktop agent remains resident, and each new run uses a new tag.

## Timing and readiness checks

Timing uses QPC timestamps from process creation, restore requests, or input events alongside Windows Graphics Capture frame timestamps. Every run records the completion frame and preserves a full capture before continuing. Page switching records both the first frame where target content appears in full (visible) and the frame where content settles (ready): because Argus slides new pages in over 250 ms, ready time includes that animation, so the website and comparison page report visible time.

Readiness checks cover the window body, viewport edges, and bottom region. Startup and restore also verify that the search box displays input feedback and then clear the test input; sorting additionally checks the PID direction and body changes.

Background wake uses Argus hidden to the system tray and Task Manager minimized, launching each app again to bring its window back. Cold-exit startup retains the natural state of the OS file cache. Both applications are sampled alternately once Windows updates have finished and load has stabilized.
