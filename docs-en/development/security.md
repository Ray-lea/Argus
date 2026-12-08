# Dependencies and Security Maintenance

This page describes toolchain and dependency version management and vulnerability checks, outlines the security boundaries for process operations, the privileged service, update signing, and diagnostic logs, and tracks planned migrations off unmaintained dependencies.

## Toolchains and Dependencies

`Cargo.toml`, `.node-version`, and `package.json` declare toolchain versions, while `Cargo.lock` and `pnpm-lock.yaml` pin dependencies. `pnpm check:security` checks for dependency vulnerabilities.

After upgrading dependencies, complete the following steps in order:

1. Run `node scripts/notices.mjs` to update third-party notices.
2. Run `start.bat check`.

## Security Boundaries

The following sections describe the rules for process operations, the privileged service, update signing, diagnostic logs, and verification environments.

### Process Operations

Operations targeting a process verify its identity by PID and creation time.

Termination checks the critical-process flag on the same identity-verified handle using [`IsProcessCritical`](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-isprocesscritical), without requesting full query rights separately. A confirmed negative result, a critical process, and a failed check are handled distinctly; if the check fails, termination is refused even when forced termination was requested.

When running a new task as another user, the password enters `argus_app::tasks` by value as a `SecretString`, `TaskOptions` debug formatting redacts the command and credentials, and both UTF-8 and UTF-16 password buffers are zeroized on drop.

### Privileged Service

The privileged service authorizes requests by calling account and command type, and reads kernel sensors through fixed PawnIO modules. For permission boundaries, see [Privileged Service](../architecture/privileged-service.md).

### Update Signing

> [!IMPORTANT]
> Preserve the public keys trusted by installed clients (including post-quantum public keys in `updater.pqPubkeys`) and signature verification of the version number.

Clients use the public key in `resources/app.json` to verify the signatures and version numbers of update installers and release notes. When post-quantum public keys are listed, clients also verify ML-DSA-65 signatures; see [Post-Quantum Signatures](release.md#post-quantum-signatures). The signing workflow reads private keys from GitHub Secrets; see [Commits and Releases](release.md) for the full process.

### Diagnostic Logs

Diagnostic logs record the failing stage, system error code, and the path directly involved in the failure, rate-limiting repeated errors by category.

### Verification Environments

Installation, uninstallation, and service changes are verified in isolated environments.

## Migrating Unmaintained Dependencies

The following indirect dependencies in Windows builds were reviewed on 2026-11-06. Replacements were deferred for v0.4.0 while keeping maintenance advisories visible in regular audits; future migrations must re-verify component interfaces, text and icon rendering, input interaction, and resource overhead.

| Dependency | Current path | Advisory | Planned direction |
| --- | --- | --- | --- |
| `instant 0.1.13` | `gpui-base`, `gpui-component` | [RUSTSEC-2024-0384](https://rustsec.org/advisories/RUSTSEC-2024-0384.html) | Follow upstream, evaluate `web-time`, verify animation, cursor, and undo timing |
| `paste 1.0.15` | `gpui-component` | [RUSTSEC-2024-0436](https://rustsec.org/advisories/RUSTSEC-2024-0436.html) | Evaluate maintained `pastey` and review macro expansion |
| `chrono 0.4.45` | `gpui-pre`, `gpui-pre-scheduler` | [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543.html) | Follow upstream to `jiff` or `time`; do not add `chrono` usage in local patches |
| `ttf-parser 0.25.1` | `gpui-pre` | [RUSTSEC-2026-0192](https://rustsec.org/advisories/RUSTSEC-2026-0192.html) | Follow upstream direct font lookup migration, evaluate Skrifa / Fontations, keep font coverage checks |

After upgrading to GPUI Kit 0.12.0 on 2026-12-05, GPUI Kit still brings in `instant` and `paste`, and vendored GPUI brings in `chrono` and `ttf-parser`. The SVG dependency `usvg` 0.49 switched to HarfRust, removing `rustybuzz` ([RUSTSEC-2026-0206](https://rustsec.org/advisories/RUSTSEC-2026-0206.html)) from the dependency tree. Migrations must be evaluated alongside existing local GPUI patches.

The lockfile also triggers unmaintained advisories for `rustls-pemfile`, `zbus_names`, `zvariant`, and `zvariant_derive`, none of which are used in the current Windows target dependency tree. Re-check them when adding new platforms.

For each release, verify against the latest advisory database and actual target dependency tree with the following commands, where `<package>` is the dependency to inspect:

```powershell
pnpm check:security
cargo tree --target x86_64-pc-windows-msvc -i <package>
```
