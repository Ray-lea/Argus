# VM Interaction Comparison

This page explains how to compare Argus against Windows Task Manager in an isolated Windows VM across startup, background wake, restore from minimized, sorting, and page switching. VM results and physical-machine results are stored separately.

## Managing the lab VM

`node scripts/lab-vm.mjs <action> <VM ID>` queries status, addresses, power state, and the guest agent through the PVE API. Both the script and the server-side token are restricted to the assigned VM ID range 120–130.

The connection configuration defaults to `.config/argus-lab/config.json` in the user home directory, alongside `pve-token.json` and the PVE CA certificate `pve-root-ca.pem`. `ARGUS_LAB_CONFIG` can point to an alternate configuration path. Credentials are stored in a private local directory, and HTTPS uses CA verification.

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
3. Run `node scripts/export-vm-bench.mjs <tag>` to export a complete batch to the website data file.

Each round collects three samples each for startup, background wake, and restore, and measures sorting and page switching under baseline load plus 512 and 1,024 added idle processes. During measurement, the status endpoint reuses the controller's samples; SSH file transfers are scheduled between batches to keep the process list stable.

The probe also records GDI and USER object counts. If a reference page is missing curves or has incomplete body content, that item stops and preserves the failed capture.

The exporter checks two-round pairing, sample counts, completion captures, and cleanup results; failed or incomplete batches never overwrite the data file.

`run-vm-bench.mjs <new-tag> --resume <original-tag>` resumes an interrupted batch. The script first verifies app digests, OS, and display conditions, keeps completed startup, restore, and page-switch samples, and re-measures all sorting runs; each group retains its source batch and probe summary, while the original record stays independent.

## Measurement environment and cleanup

VM comparisons use the normal startup path with an isolated profile identifier covering the system tray, per-process network collection, window state, history recording, and priority initialization. Update checks are disabled, the process list is pinned to the same column set, and exact settings are recorded in the environment metadata.

`--control-stdin` accepts only clean exit requests and reclaims the round's network collection session on exit. The probe verifies the QEMU environment before starting interactions, and both apps use an identical 1240×800 physical-pixel client area.

The controller launches only Argus and Windows Task Manager. The process load adds at most 1,536 idle processes while preserving at least 2 GiB of available memory during creation.

Each round records the actual process count, binary digests, and OS environment. At the end of each round, the controller closes its instances, reclaims the load processes, cleans up the isolated profile, and restores Task Manager settings. The desktop agent remains resident, and each new run uses a new tag.

## Timing and readiness checks

Timing uses QPC timestamps from process creation, restore requests, or input events alongside Windows Graphics Capture frame timestamps. Every run records the completion frame and preserves a full capture before continuing.

Readiness checks cover the window body, viewport edges, and bottom region. Startup and restore also verify that the search box displays input feedback and then clear the test input; sorting additionally checks the PID direction and body changes.

Background wake uses Argus hidden to the system tray and Task Manager minimized, launching each app again to bring its window back. Cold-exit startup retains the natural state of the OS file cache. Both applications are sampled alternately once Windows updates have finished and load has stabilized.
