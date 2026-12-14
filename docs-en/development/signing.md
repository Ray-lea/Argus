# Windows Code Signing

This page describes Windows code signing for Argus: SignPath project configuration, the test signing workflow's signing order and artifact verification, and requirements for adopting production signing.

## Code Signing Policy

The public [Code signing policy](../../README.md#code-signing-policy) and its [English version](../../readme/README.en.md#code-signing-policy) document signing status, responsible members, and the [Privacy Policy](../../PRIVACY.md). The homepage, download section, and GitHub Release body must all link to this policy; whenever signing status changes, update both Chinese and English notices together.

## SignPath Configuration

The organization ID is `82b3b085-ac3e-4e09-a287-9d29857fb8a6`, the project slug is `Argus`, and the test policy is `test-signing`. Use a CI user with submitter permissions for this policy and store its token in the GitHub repository's Actions Secret `SIGNPATH_API_TOKEN`.

Add the following artifact configurations to the project using the corresponding XML files:

| Artifact configuration slug | File | Contents |
| --- | --- | --- |
| `windows-helpers` | [helpers.xml](../../signpath/helpers.xml) | Task Manager launcher and recovery helper |
| `windows-application` | [application.xml](../../signpath/application.xml) | Main executable and uninstaller |
| `windows-installer` | [installer.xml](../../signpath/installer.xml) | NSIS installer |

Artifact configuration requirements:

- All three configurations use `zip-file` as the root element, matching the ZIP archives produced by `actions/upload-artifact`.
- Foundation subscriptions auto-generate signing descriptions, so `authenticode-sign` does not set `description` or `description-url`.
- Only the specified Argus binaries are signed; third-party PawnIO or NSIS components are not re-signed.

When enabling trusted build verification, bind GitHub.com to the project and set the repository URL to `https://github.com/Ray-lea/Argus`. Existing organization origin restrictions and approval rules continue to apply.

## Test Workflow

The SignPath test workflow uses the organization's self-signed test certificate to verify signing, packaging, and installation on an isolated Windows runner. Every signing stage uses the same test certificate, which is trusted only in the machine trust store of the ephemeral GitHub runner.

Trigger **SignPath test signing** manually in GitHub Actions and choose a branch. The hosted Windows runner builds from source and submits artifacts for signing.

Test results are published as a GitHub Actions artifact whose name includes `signpath-test` and the commit SHA, containing the portable binary, installer, SHA-256 checksums, public test certificate, and verification results.

### Signing Order

The workflow signs binaries in this order:

1. Build and sign the two Task Manager helper executables.
2. Embed the signed helpers into the main executable, build the main executable, and generate NSIS metadata via the native packaging script.
3. Compile the uninstaller and sign it together with the main executable.
4. Package the signed main executable and uninstaller into the final installer using the same NSIS script, then sign the installer.

Final packaging reuses the already-generated NSIS script directly rather than re-running the bundler, which would rewrite the main executable's package-type marker and invalidate its signature.

Before reinserting the uninstaller, it must match the stage-1 original byte for byte. After every signing round-trip, PE contents are verified so that only the signature area, checksum, and alignment padding may change.

### Install and Uninstall Checks

The workflow runs a silent install, verifies that the installed main executable and uninstaller match the signed inputs, and then uninstalls.

Test signing and official releases share the [uninstall smoke script](../../scripts/uninstall-smoke.mjs). The script copies the uninstaller to a temporary directory outside the installation folder, invokes it with `_?=` pointing to the installation folder, and waits for the actual uninstaller process to exit while preserving full uninstall hooks. It checks the real exit code, uninstall registry entries, and removal of the installed main executable and uninstaller, reporting the exit code or leftover paths on failure.

## Production Signing and Update Signing

The production certificate is issued to SignPath Foundation and made available to the project after Foundation review.

> [!IMPORTANT]
> Never use the test policy as a fallback when production signing fails.

Only integrate the verified pipeline into the release workflow with the `release-signing` policy after approval to use the production certificate.

Windows Authenticode identifies the executable's publisher, while Minisign lets the Argus client verify update installers and release notes. The production pipeline completes Authenticode signing first, then generates Minisign signatures and download hashes for the final installer. Keep the client-trusted update public key intact. `verify_signed` in `src-gpui/src/update_signature.rs` must verify the signature-protected version number; for the rollout phases of post-quantum signatures, see [Post-Quantum Signatures](release.md#post-quantum-signatures).

### Foundation Requirements

Under the Foundation terms:

- Code commits, reviews, and signing approvals are handled by members listed in the public policy.
- External contributions require review, and every production signing request requires manual approval.
- Responsible members must enable multi-factor authentication on both GitHub and SignPath.

All signing targets must set and constrain Product Name and Product Version consistently within each build; exact constraints are maintained in the SignPath artifact configurations.

### Privacy Policy Disclosure

The privacy policy describes actual behavior, including update checks enabled by default, automatic proxy fallback, and manual PawnIO downloads.

For features that collect user data and transmit it to systems not specified by the user, the Foundation also requires displaying the privacy policy during installation and offering an opt-out. When adopting production signing, address the installer disclosure and toggle at the same time.

## Official Resources

Documentation from SignPath Foundation and SignPath:

- [SignPath Foundation Terms](https://signpath.org/terms)
- [GitHub Actions Integration](https://docs.signpath.io/trusted-build-systems/github)
- [Artifact Configuration](https://docs.signpath.io/artifact-configuration/)
- [Projects and Signing Policies](https://docs.signpath.io/projects)
- [CI Users and Tokens](https://docs.signpath.io/users/#ci-users)
