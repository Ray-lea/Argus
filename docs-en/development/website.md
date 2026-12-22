# Website and Release Mirror

This page describes the architecture of `argustask.com` and the release mirror, page content sources, build and deployment, search-engine and language-model outputs, email routing, and package manager manifests.

## Site Architecture

`argustask.com` consists of four Workers Static Assets services running on the Free plan, serving only static files and redirect rules, plus one zone-level rule that rewrites paths based on `Accept` (see [Search Engines and Language Models](#search-engines-and-language-models)).

Service configurations live in [`website/`](../../website/) and build outputs go to `target/official-web/dist/`. Domains and their contents:

| Domain | Contents |
| --- | --- |
| `argustask.com` | Eleven-language homepage, downloads, changelog, policies, Chinese and English stable and dev docs, doc search, `/llms.txt`, and `/.well-known/security.txt` |
| `www.argustask.com` | Permanent redirect to the same path on the apex domain |
| `dl.argustask.com` | Versioned installers, portable executables, `SHA256SUMS.txt`, and each language's release-notes file `release-notes.<locale>.json` |
| `update.argustask.com` | `latest.json` and `beta.json`, plus `latest-v2.json` and `beta-v2.json` since 0.9.0, with a 2-minute cache TTL |

The apex homepage includes the FAQ and interactive demos, and `/llms.txt` serves language models. Legacy `/questions/` URLs permanently redirect to the homepage FAQ.

## Page Content

Sources for each part of the site:

| Content | Source |
| --- | --- |
| `/docs/`, `/en/docs/` | Stable release tag (if the stable tag does not yet contain `docs-en/`, `/en/docs/` falls back to the development commit) |
| `/docs/dev/`, `/en/docs/dev/`, download page system requirements, link preview images | The same `main` commit read at deploy time |
| Homepage data | See [sampling notes](../../website/src/data/README.md) |
| Release notes on homepage, download page, and changelog page | Per-language `changelog/<locale>.md` from the stable tag |
| Commit statistics | Development commit |
| GitHub stars, forks, and download counts | Fetched from the GitHub API at build time; star and fork counts are updated by the browser after the page loads |

The **What's new** link at the top of the homepage leads to the **Changelog** page in the current language, scrolled to the version shown on the homepage. The lower part of the homepage keeps summaries of recent versions.

When a stable tag predates the `changelog/` directory, release notes fall back to the root Chinese and English files. When a stable tag lacks a language, published-version entries for that language are taken from the `main` commit.

Local previews query the GitHub API at most once per hour and reuse the previous result on failure; if no result is available, the homepage omits stars, forks, and download counts.

After the page loads, the browser reads the current star and fork counts directly from the GitHub API (without cookies or the referring page address), updates the numbers in the header and on the homepage, and stores them in local storage; pages within a minute of the last read do not read again. When GitHub is unreachable or the anonymous request limit is exceeded, the page keeps the newer of the build-time numbers and the last numbers read. The page's CSP therefore allows connections to `https://api.github.com`, as described in the [Privacy policy](../../PRIVACY.md).

### Documentation

Documentation uses Fumadocs and is published in both Chinese and English. Search indexes cover docs only and are downloaded and searched inside a Web Worker. Stable and dev versions in Chinese and English export separate compact indexes under `docs-search/`: `stable.json`, `dev.json`, `en-stable.json`, and `en-dev.json`.

After a doc page loads, the browser prefetches the index for the active language and version during idle time so the first search does not wait on download; other pages download the index when the search dialog opens. Index caching uses `stale-while-revalidate` and bypasses cache to redownload if the format does not match.

Search targets the selected version; clearing the version filter searches both versions with half the result slots each and the active version listed first. The top of the docs sidebar switches to the same page in the other version. The website and docs share the System, Light, and Dark theme preference.

Images referenced by docs are copied alongside pages at build time and bundled by Fumadocs with dimensions and content hashes. Theme-aware screenshots (`<picture>`) display the variant matching the active site theme; Markdown copies of pages keep only the light variant and link to the original file on GitHub.

### Multilingual Support

The website supports 11 languages: Simplified Chinese, Traditional Chinese, English, Spanish, German, Japanese, Korean, French, Russian, Turkish, and Ukrainian. Detailed documentation is provided in Simplified Chinese (`/docs/`) and English (`/en/docs/`): documentation links on Simplified and Traditional Chinese pages point to the Chinese docs, while all other languages point to the English docs. Language READMEs cross-link at the top.

Each language has its own URL prefix, with Simplified Chinese unprefixed. The site does not auto-redirect by browser language: the root URL redirects only visitors who previously selected another language, and when a page's language differs from the visitor's preference, a banner below the header offers the matching version.

Changelog bodies use each language's own translation. When a translation is missing, Traditional Chinese falls back to Simplified Chinese and other languages fall back to English, with a notice before the body. Dates and UI controls follow the selected language.

## Build and Deployment

For local development, run `start-website.bat` in the repository root (default URL `http://localhost:4321`). The dev server maps workspace `docs/` and `docs-en/` to `/docs/dev/` and `/en/docs/dev/` respectively for live preview on save, while `/docs/` and `/en/docs/` retain the stable docs.

Run `start-website.bat build` followed by `start-website.bat preview` to preview the full static site. For directory layout, local preview, and browser check commands, see [website/README.md](../../website/README.md).

### Building

In a checkout with complete release tags, run:

```powershell
pnpm install --frozen-lockfile
pnpm site:build
pnpm site:check
```

Next.js statically exports the download page and version metadata from verified release data, and the build script writes a Content Security Policy per page allowing only that page's inline script hashes.

### Release Mirror

The build verifies both executables against the published SHA-256 checksums and validates the installer and signed release notes with the client's public key; if the manifest includes [ML-DSA signatures](release.md#post-quantum-signatures), those are verified as well. Files for current channels are served preferentially from the mirror; individual files over 25 MiB and historical versions redirect to the matching GitHub Release assets. Whenever Free-plan quotas change, check [Cloudflare Limits](https://developers.cloudflare.com/workers/platform/limits/).

The build output `release.json` retains download metadata for both the stable and beta channels. Both local static validation and post-deploy `downloads` public verification check the installers and portable binaries referenced by both channels—size, SHA-256, and upstream redirects for oversized files—checking once when both channels point to the same version.

A missing or corrupted beta file fails the download mirror stage and halts subsequent update-manifest and website deployments.

### Deploying

Production configs live in `website/cloudflare/<service>.jsonc`. Deploy `downloads`, `updates`, `site`, and `www` in order, running `node website/scripts/verify.mjs <service>` against the public endpoint after each step before continuing; website pages must match the current build byte for byte.

Run a dry run before deploying:

```powershell
pnpm dlx wrangler@4.156.2 deploy --dry-run --config website/cloudflare/site.jsonc
```

For production deployment, run the same command without `--dry-run`.

After rolling back a release, rebuild and redeploy from the latest official release, and purge cached files on Cloudflare for the withdrawn release if needed.

### Deployment Workflow

The workflow invokes a pinned version of Wrangler through `website/scripts/deploy.mjs`. For 429 responses, select 5xx gateway errors, and explicit connection timeouts, it retries up to three times with 5-second and 15-second delays. Authentication, permission, and configuration errors fail immediately; after deployment succeeds, public verification still runs stage by stage.

GitHub Actions uses the Secret `CLOUDFLARE_API_TOKEN` and variable `CLOUDFLARE_ACCOUNT_ID`. The deploy token grants `Individual Workers Editor` on the four `argustask-*` Workers and `Workers Routes Write` on `argustask.com`.

When `ARGUS_WEBSITE_DEPLOY=true`, completing a GitHub Release invokes [`website.yml`](../../.github/workflows/website.yml); it can also be triggered manually from Actions on `main`. The workflow deploys only from `main` or version tags and aborts before building if the ref does not match or the token or account ID is missing.

## Search Engines and Language Models

Page titles, descriptions, canonical URLs, language alternates, and structured data are generated at build time. Structured data is declared per page:

- Homepage: WebSite, SoftwareApplication, and FAQPage
- Download page: SoftwareApplication
- Documentation pages: Article and BreadcrumbList

Pages present in both dev and stable use the stable URL as canonical; dev-only pages use their own URL as canonical. The sitemap lists canonical URLs only, with last-modified dates taken from the release date or the doc's last commit date.

Documentation descriptions take the first paragraph of body text up to the last complete sentence within 150 characters.

### Machine-Readable Files

`/llms.txt` follows the [llms.txt](https://llmstxt.org/) format, summarizing the homepage overview, differences from Task Manager, FAQ, and Markdown URLs for English stable documentation, with an entry point to Chinese documentation listed at the end. Its content is drawn from homepage and doc data and updates on every build. `/llms-full.txt` contains the full text of English stable documentation.

Markdown copies of Chinese and English documentation pages (`/llms.mdx/docs/.../content.md` and `/llms.mdx/en/docs/.../content.md`) are provided for tools, with the response header `X-Robots-Tag: noindex` so they do not appear in search results.

`robots.txt` allows crawling all pages, excluding only Next.js navigation data files and `index.md` below. It declares `ai-train=yes, search=yes, ai-input=yes` per [Content Signals](https://contentsignals.org/), matching the intent of serving `/llms.txt`. A separate group refuses Anthropic's crawlers by name (`ClaudeBot`, `Claude-Web`, `Claude-User`, `Claude-SearchBot`, `anthropic-ai`) with `Disallow: /`. It affects only those clients; the content signals for every other user agent are unchanged, so this names one party rather than withdrawing the invitation from everyone.

### Markdown Negotiation

When a request's `Accept` header includes `text/markdown`, a page URL returns that page's Markdown.

Cloudflare's Markdown for Agents requires a Pro plan or higher, and `run_worker_first` on Workers returns 429 once the Free quota is exhausted, taking down the entire site. Instead, `website/scripts/markdown.mjs` writes an `index.md` next to every page at build time:

- Documentation reuses the copies under `/llms.mdx/`.
- Other pages convert `<main>`, skipping controls, hidden elements, and interactive demos marked `data-markdown="skip"`.
- Frontmatter YAML records the title, description, and URL.

`_headers` adds `Vary: Accept` to both pages and Markdown copies. Requests are routed to `index.md` by a zone-level URL Rewrite Rule; see [Creating the URL Rewrite Rule](#creating-the-url-rewrite-rule).

URLs without a trailing slash are redirected by static assets to the trailing-slash URL first, then rewritten by the rule. Post-deploy `site` verification tests negotiation against `/en/download/`; a missing rule emits a warning rather than aborting deployment.

New pages automatically get Markdown copies; mark interactive demo sections with `data-markdown="skip"`.

### Creating the URL Rewrite Rule

> [!IMPORTANT]
> This rule is not managed by deployment and must be created once after the site deploys `index.md`. Creating it before deployment causes Markdown requests to return 404.

In the Cloudflare dashboard under the `argustask.com` zone, create a URL Rewrite Rule:

1. Select **Rules → Overview**, then **Create rule → URL Rewrite Rule**.
2. Choose **Custom filter expression** and enter the following under **Edit expression**. Restricting to the apex host avoids rewriting `dl`, `update`, and `www` requests in the same zone.

   ```text
   http.host eq "argustask.com" and any(http.request.headers["accept"][*] contains "text/markdown") and ends_with(http.request.uri.path, "/")
   ```

3. Under **Path**, select **Rewrite to → Dynamic** and enter the following expression; leave **Query** unchanged.

   ```text
   concat(http.request.uri.path, "index.md")
   ```

## Email and Package Manifests

`contact@argustask.com` receives general inquiries and `security@argustask.com` receives private vulnerability reports. Both forward to verified inboxes via Cloudflare Email Routing, with destination addresses managed in Cloudflare.

`emailRoutingVerified` in `website/public-settings.json` controls whether email links appear in the multilingual footer, security reporting page, and `security.txt`. The `security.txt` expiration date is refreshed on each build.

The build also reuses `scripts/lib/packages.mjs` to generate draft WinGet (1.28.0, default `en-US` plus `zh-CN`) and Scoop manifests in `target/official-web/dist/packages/`, using versioned upstream URLs and matching SHA-256 hashes. Validate WinGet manifests with `node scripts/packages.mjs validate <manifest-dir>`; for automated submission setup, see [Publishing to WinGet](release.md#publishing-to-winget). Publish the corresponding install commands only after the package repository merges the PR and installation is verified.
