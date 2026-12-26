# Contributing

[简体中文](../CONTRIBUTING.md) · [繁體中文](CONTRIBUTING.zh-TW.md) · **English** · [Español](CONTRIBUTING.es.md) · [Deutsch](CONTRIBUTING.de.md) · [日本語](CONTRIBUTING.ja.md) · [한국어](CONTRIBUTING.ko.md) · [Français](CONTRIBUTING.fr.md) · [Русский](CONTRIBUTING.ru.md) · [Türkçe](CONTRIBUTING.tr.md) · [Português (Brasil)](CONTRIBUTING.pt-BR.md)

Thank you for your interest in Argus. Please read this guide before opening an issue or pull request.

## Reporting Issues

- Issue templates cover bug reports, inaccurate readings, hardware support, feature requests, and translation issues; for usage questions, use [Discussions](https://github.com/Ray-lea/Argus/discussions/categories/q-a). Limit each issue to a single problem or request.
- Before submitting a feature request, check the [requests that are not planned](../../docs/not-planned.md) (in Chinese).
- Bug reports and reading anomalies require diagnostic information. Open **About**, click **Copy diagnostic information**, and paste the result (version, runtime status, hardware, and display settings). If Argus fails to start, provide the full Argus version, Windows version, and installation method.
- Bug reports and reading anomalies must include diagnostic logs; issues without logs will be closed directly. Logs are located under **About → Open log folder**. If Argus cannot start, enter `%LOCALAPPDATA%\dev.argus.taskmanager\logs\diagnostics` in the File Explorer address bar. Attach logs covering the incident and note the timestamp and time zone. For system freezes or BSODs, attach existing logs instead of reproducing the crash just to fill out the form.
- When Argus says that hardware is not supported yet, use the hardware support template: open **About → Hardware support**, click **View**, then click **Copy report** and paste the result. Logs are not required. See [hardware support](../../docs/guide/hardware-support.md) (in Chinese) for what the report contains and what happens next. Before writing support code yourself, read [supporting new hardware](../../docs/development/hardware-support.md) (in Chinese).
- Do not disclose security vulnerabilities publicly; report them privately according to the [security policy](../SECURITY.md) (in Chinese).

## Contributing translations

Argus has reached its limit of 15 built-in interface languages. To contribute another language, create an `.argusplugin` file and share it in [Language Plugins](https://github.com/Ray-lea/Argus/discussions/categories/language-plugins). The [pinned guide in English and Chinese](https://github.com/Ray-lea/Argus/discussions/913) explains how to publish and update a plugin.

To improve an existing translation, use the **Translation issue** template or submit a pull request with changes to `locales/`.

## Pull Requests

- For larger changes (new features, architectural changes, new dependencies), check the [requests that are not planned](../../docs/not-planned.md) (in Chinese) first, then open an issue to discuss the direction.
- Keep each pull request focused on a single topic.
- For features requiring administrator privileges or a kernel driver, open an issue first explaining the necessity and security boundary.

> [!IMPORTANT]
> Pull requests affecting the frontend UI must be thoroughly verified and include screenshots and screen recordings, especially for larger redesigns. All UI work must meet modern UI standards and remain consistent with the existing in-app design; see the [design principles](../../docs/design/README.md) (in Chinese). Low-quality frontend design contributions are not accepted, and pull requests that do not meet these requirements will be closed directly.

### PR Description

- Fill out the [PR template](../pull_request_template.md) with a summary, motivation, approach, details, impact, and verification; fill in references, new features, and optimization summaries as needed. Descriptions may be written in Chinese or English; keep simple changes concise.
- For new features, describe the entry point, usage steps, default state, scope, and outcomes, including empty-data, unavailable-action, or already-in-target-state cases. Note compatibility and upgrade impact when changing settings, history formats, IPC, or permissions. If a PR depends on others, list the merge order and include a comparison link for the standalone diff.
- UI changes must include screenshots of the running app after the change, covering layout, styling, copy, interaction, and display fixes. Before-and-after comparisons are recommended for adjustments to existing UI; changes to interaction, animation, scrolling, or larger redesigns must also include a screen recording or frame sequence. Upload or embed images in the PR body and note the page state, language, theme, window size, and scale; note if mock data is used. Capture only the relevant window or region; see [screenshots and recording](../../docs/development/gpui/verification.md#截图与录制) (in Chinese).
- Verification records should include the commit or build version, environment, data source, steps or commands, expected and actual results, and any uncovered scenarios with reasons. For pre-existing failures on `main`, include the baseline commit and comparison results under the same environment and command. Update the description, screenshots, and verification results when follow-up commits change behavior.

### Development Environment

See the [development guide](../../docs/development/README.md) (in Chinese) for prerequisites, common commands, and verification methods, and [architecture](../../docs/architecture/README.md) (in Chinese) for code layout.

### Pre-Submission Checks

- Run local verification matching the scope of your changes: write documentation according to the [documentation style guide](../../docs/development/docs-style.md) (in Chinese), run `pnpm docs:lint`, and check diffs and facts; review comments for accuracy; validate locale formatting and run `pnpm i18n`; run relevant tests and compilation checks for Rust and script changes; verify actual rendering and interaction for UI changes.
- Before a formal release, or for broad changes (public interfaces, data formats, dependencies, build chain) that local checks cannot cover, run the full `start.bat check`: Biome, documentation lint, locale checks, codegen checks, script tests, rustfmt, Clippy (`-D warnings`), and Rust tests. GitHub Actions on PRs still runs the full suite along with commitlint, dependency vulnerability audits, and third-party license notices.
- For changes affecting ongoing overhead (sampling, rendering, animation, caching, scheduling), provide before/after measurements and conditions per the [performance baseline and measurement guide](../../docs/development/performance.md) (in Chinese). For static layout and copy changes, verify the affected screens. Stutter and performance regressions are treated as bugs.
- When behavior changes (shortcuts, settings, defaults, module responsibilities), update the relevant documentation and affected website demos. After dependency changes, run `node scripts/notices.mjs` and commit the updated `THIRD-PARTY-NOTICES.txt`.

### Commit Messages

Both commit messages and pull request titles must follow [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/) in the format `<type>(<scope>): <description>`. Pull requests are checked automatically; locally, run:

```bash
pnpm commitlint origin/main..HEAD
```

See [commits and releases](../../docs/development/release.md#提交信息) (in Chinese) for valid types, scopes, and examples.

### Code Conventions

- UI copy uses formal written Chinese; synchronize new or updated strings across all supported languages and follow the [i18n guide and glossary](../../docs/development/i18n.md) (in Chinese). Code comments must be in English.
- The collection layer uses only NT native APIs and Win32 APIs, without WMI, and must work under standard user privileges.
- Text files use LF line endings; `.bat` files use CRLF.

## AI-Assisted Contributions

Issues and pull requests prepared with AI assistance must disclose this in the body and specify the exact model name and version used. Whether for drafting text or writing code and documentation, state the concrete model name and version rather than writing only "AI" or a tool name.

Issues that are purely AI-generated without context, human review, or a clear description of the specific situation will be closed directly.

## License

Contributions submitted to this repository are licensed under the same [GNU Affero General Public License v3.0 or later](../../LICENSE) (`AGPL-3.0-or-later`) as the project.
