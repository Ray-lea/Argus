# Windows Code Signing

Argus signs its own Windows executables with Authenticode on GitHub Actions. This page covers signing configuration, the order of the build, and verification of the installer and runtime copies.

## Configuration

The workflow downloads the Windows `evsign` client from the versioned URL in [the signing library](../../scripts/lib/evsign.mjs). To upgrade the client, verify the new binary and update its URL and SHA-256 together. Downloads and redirects are restricted to HTTPS on `mc.evsign.cn` and `down.evsign.cn`. The build checks the client hash on download and before each invocation. It also verifies the client's Authenticode signature before use. Only the client's own signature may omit a timestamp; every file Argus signs must still carry one.

Configure the following repository secrets and variables.

| Name | Type | Purpose |
| --- | --- | --- |
| `EVSIGN_KEY` | Secret | Required account key for `--key` |
| `EVSIGN_PASSWORD` | Secret | Optional signing password for `-p` |
| `EVSIGN_CERT_ID` | Variable | Certificate ID for `--cert`. The default `0` selects automatically. |
| `EVSIGN_TIMESTAMP` | Variable | Timestamp provider. Choose `auto` (default), `cloud` or `digicert`. |
| `EVSIGN_NETWORK` | Variable | Select `direct` or `cdn`. When unset, transient network failures cause a switch from direct to CDN. |
| `EVSIGN_CLI_URL` | Variable | Optional alternative URL for the same verified client binary |

Only the three signing steps receive the account credentials. The script invokes the client without a shell, registers secret masks with GitHub Actions and redacts its output. Update signing runs on a separate runner. [The workflow tests](../../scripts/tests/release-workflow.test.mjs) check that workflows triggered by external pull requests or comments have no access to repository secrets.

## Verification workflow

[`signing.yml`](../../.github/workflows/signing.yml) handles [releases](release.md#release) and manual verification. After validating the tag, the release workflow builds both architectures in parallel with code checks. If checks fail, the signed executables stay out of update signing and publication. For manual verification, run **Code signing verification** on `main` for `all`, `x64`, or `arm64`. Manual artifacts are retained for 14 days and include a portable executable and installer named with the short commit ID, SHA-256 checksums, and a signature report.

### Signing order

Each native runner builds from source and signs five executables in three batches.

1. Sign and verify `argus-taskmgr-launcher.exe` and `argus-taskmgr-recover.exe`. Embed both signed helpers in `argus.exe`.
2. Capture `uninstall.exe` from the first NSIS pass. Sign and verify it together with `argus.exe`.
3. Run NSIS again, verifying that the regenerated uninstaller matches the original before substituting its signed copy. Sign and verify the final installer. The portable executable is a byte-for-byte copy of the signed `argus.exe`.

The build compares each signed file against its input. Only the PE checksum, security directory, zero padding for alignment and appended certificate table may change. [The verifier](../../scripts/verify-authenticode.ps1) checks Windows trust, a non-self-signed certificate, a timestamp and SHA-2 digests for each file. Certificate fingerprints in the report are informational. Certificates can rotate during a build.

### Installation and runtime copies

After a silent install, the disposable runner installs the privileged service, enables administrator startup for the current account and enables Task Manager replacement. It verifies Authenticode and compares each file's SHA-256 against its signed source.

| Signed source | Installed and runtime files |
| --- | --- |
| `argus.exe` | `argus.exe`, `argus-service.exe`, `argus-admin.exe`, `argus-taskmgr-ui.exe` |
| `uninstall.exe` | `uninstall.exe` |
| `argus-taskmgr-launcher.exe` | `argus-launcher.exe`, `argus-taskmgr-launcher.exe` |
| `argus-taskmgr-recover.exe` | `argus-taskmgr-recover.exe` |

The Task Manager replacement uses the signed helpers from the first batch for the launcher, recovery program and temporary self-test executable `argus-taskmgr-probe.exe`. The UI copy `argus-taskmgr-ui.exe`, the portable executable and the temporary installer files `%TEMP%\argus-version.exe` and `%TEMP%\argus-installer.exe` all come from the same signed `argus.exe`. Keep these copies byte-for-byte identical and do not sign them again.

The runner restores Task Manager, revokes administrator startup, removes the service and verifies silent uninstallation. Third-party components such as PawnIO and NSIS plug-ins retain their original signatures.

## Release and update signing

Windows uses Authenticode to identify the publisher. The updater requires both signatures to pass verification against the public keys in `resources/app.json` and to bind the target version. It does not pin the Authenticode subject or fingerprint, so rotating the cloud signing certificate leaves automatic updates working.

On a fresh runner, the release workflow retrieves the signed installer and portable executable for the current run, architecture, and commit. It verifies both Authenticode signatures again. `argus-update-signer` generates `.sig` and `.pqsig` files for the final installer and release notes. The workflow verifies both update signatures and generates `SHA256SUMS.txt`. Any signing or verification failure stops publication. See [Update Signing Keys](release.md#update-signing-keys).
