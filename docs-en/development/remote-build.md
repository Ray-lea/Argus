# Building and testing on a remote machine

Contributors and maintainers can run Clippy, Rust tests, and builds on another Windows machine on the LAN. This guide covers setup, synchronization, and checks that still run locally.

Without a configured build machine, all commands run locally.

## Configure the build machine

The build machine needs the following.

- Windows 10, Windows 11, or Windows Server 2025 on x64 with at least 60 GiB of free disk space.
- Windows OpenSSH Server enabled, with key-based access to an administrator account through an SSH alias on the local machine. For a VM, use `scripts/configure-vm-ssh.ps1`.
- The same account signed in at the VM console or over Remote Desktop. Rust tests create windows and use the GPU, and SSH sessions lack a desktop.

The local machine supplies the development tools.

1. Add a `builder` object to `.config/argus-lab/config.json` in the local user profile. Set `host` to the SSH alias and `root` to a directory on the build machine. Use a path without spaces.

   ```json
   {
     "builder": { "host": "argus-builder", "root": "C:/argus-build" }
   }
   ```

2. Copy Rust, MSVC, the Windows SDK, Git, Node.js, and dependencies from the local machine.

   ```powershell
   node scripts/remote.mjs setup
   ```

3. Check the toolchain versions, free space, and sign-in status on the build machine.

   ```powershell
   node scripts/remote.mjs status
   ```

Outside `root`, `setup` writes only to `C:\Program Files (x86)\Windows Kits\10` and the `KitsRoot10` registry value pointing to that directory.

After upgrading Rust locally, run `node scripts/remote.mjs setup rust` to update the remote toolchain. Each run reports a version mismatch. The other setup components are `node`, `git`, `msvc`, `sdk`, and `cargo`.

## Run commands

With a build machine configured, `pnpm verify` and `pnpm check` automatically run Clippy and Rust tests there. If the connection fails, they report the problem and run locally. Use `pnpm verify --local` to run everything locally.

Run other commands through `scripts/remote.mjs`.

| Command | Purpose |
| --- | --- |
| `node scripts/remote.mjs run <command>` | Run remotely and return the output and exit code to the local machine |
| `node scripts/remote.mjs run --or-here <command>` | Run remotely if configured and reachable, otherwise run locally |
| `node scripts/remote.mjs run --desktop <command>` | Run in the signed-in desktop session on the build machine |
| `node scripts/remote.mjs fetch <file> [destination]` | Copy a file from the remote checkout to the local machine |

By default, `cargo test` runs in the desktop session. Use `--no-desktop` to run it in the SSH session. Ctrl+C also stops the remote command.

These commands build a release on the remote machine and retrieve the executable.

```powershell
node scripts/remote.mjs run node scripts/build.mjs
node scripts/remote.mjs fetch target/release/argus.exe target/remote/argus.exe
```

The script forwards local `ARGUS_*` and `RUST_*` environment variables with the command. It excludes signing keys (`ARGUS_SIGNING_*` and `ARGUS_PQ_SIGNING_*`), lab settings (`ARGUS_LAB_*`) and the private website policy (`ARGUS_EDGE_POLICY`).

## Where to run each task

Choose the machine based on the task and the device access it needs.

| Task | Machine | Reason |
| --- | --- | --- |
| Clippy and Rust tests | Remote | Compilation takes time and the results are machine-independent |
| Release and quick builds | Remote or local | The executable can be copied back and run locally |
| Development builds | Local | They read shaders from the source tree at runtime and run only on the machine that built them |
| UI steps, captures, and comparisons | Local | They need the actual monitor, graphics card, and system UI |
| Performance measurements | Local | VM scheduling and software rendering affect the results |
| Physical sensors and drivers | Local | The VM lacks the corresponding hardware |

Remote tests run as an administrator, as in CI. To check behavior with standard permissions, run the relevant tests locally.

## Synchronization

Before each run, the script packages the working tree as a Git commit and pushes it to the build machine. It includes uncommitted and untracked files and excludes ignored files. Local branches, the index, and the working tree stay unchanged. The first push transfers the full commit history. Later pushes transfer only changes.

The build machine rewrites only files whose contents changed, so Cargo recompiles the affected code. The remote `HEAD` points to the current local commit to keep version numbers consistent.

The build machine runs one command at a time. Later commands wait their turn. All worktrees share one remote checkout and `target/` directory. Switching worktrees recompiles the parts that differ.

The script copies new dependencies listed in `Cargo.lock` from the local machine. The build machine downloads anything missing locally.

## Reclaim disk space

Commands warn when less than 15 GiB remains free. Preview reclaimable files using the [build cache rules](build.md#reclaiming-stale-cache).

```powershell
node scripts/remote.mjs run node scripts/build-cache.mjs --profile check
```

> [!CAUTION]
> Add `--apply` to delete the listed files. To retire the build machine, remove the `builder` configuration and delete the remote `root` directory.
