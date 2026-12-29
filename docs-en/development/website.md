# Website and Release Mirror

This page describes the architecture of `argustask.com` and the release mirror, page content sources, build and deployment, search-engine and language-model outputs, email routing, and package manager manifests.

## Site Architecture

Workers Static Assets hosts the website, documentation, and update manifests for `argustask.com`. With `ARGUS_EDGE_ENABLED` on, a download Worker reads current channel binaries from R2, and another Worker provides statistics and scheduled health checks. A zone rule rewrites paths based on `Accept`. See [Search Engines and Language Models](#search-engines-and-language-models).

Service configurations live in [`website/`](../../website/) and build outputs go to `target/official-web/dist/`. Domains and their contents:

| Domain | Contents |
| --- | --- |
| `argustask.com` | Eleven-language homepage, downloads, changelog, policies, Chinese and English stable and dev docs, doc search, `/llms.txt`, and `/.well-known/security.txt` |
| `www.argustask.com` | Permanent redirect to the same path on the apex domain |
| `dl.argustask.com` | Versioned installers, portable executables, `SHA256SUMS.txt`, and each language's release-notes file `release-notes.<locale>.json` |
| `update.argustask.com` | `latest.json` and `beta.json`, plus `latest-v2.json` and `beta-v2.json` since 0.9.0, with a 2-minute cache TTL |
| `api.argustask.com` | When enabled, `/v1/project` returns project statistics, current stable and beta versions, and the latest health check status |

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
| GitHub stars, forks, and download counts | GitHub API at build time, then the latest project snapshot when the statistics API is enabled |

The **What's new** link at the top of the homepage leads to the **Changelog** page in the current language, scrolled to the version shown on the homepage. The lower part of the homepage keeps summaries of recent versions.

If a stable tag lacks a language, the website takes that language's entries for published versions from the `main` commit.

Local previews query the GitHub API at most once per hour and reuse the previous result on failure; if no result is available, the homepage omits stars, forks, and download counts.

With the statistics API enabled, the browser fetches a project snapshot from `api.argustask.com`, updates the header and homepage, and saves the result in local storage. Requests omit cookies and the referring URL. The browser reuses the snapshot for five minutes. If the API is offline, the site uses the newer of the build and local snapshots. See the [privacy policy](../../PRIVACY.md).

The download page and header use the same architecture detection. A browser reporting Windows ARM64 gets ARM64 installers and portable executables first. Other browsers get x64 first. Each file retains its official URL, a GitHub link to the same file, and its SHA-256 checksum.

### Documentation

Documentation uses Fumadocs and is published in both Chinese and English. Search indexes cover docs only and are downloaded and searched inside a Web Worker. Stable and dev versions in Chinese and English export separate compact indexes under `docs-search/`: `stable.json`, `dev.json`, `en-stable.json`, and `en-dev.json`.

After a doc page loads, the browser prefetches the index for the active language and version during idle time so the first search does not wait on download; other pages download the index when the search dialog opens. Index caching uses `stale-while-revalidate` and bypasses cache to redownload if the format does not match.

Search targets the selected version; clearing the version filter searches both versions with half the result slots each and the active version listed first. The top of the docs sidebar switches to the same page in the other version. The website and docs share the System, Light, and Dark theme preference.

Images referenced by docs are copied alongside pages at build time and bundled by Fumadocs with dimensions and content hashes. Theme-aware screenshots (`<picture>`) display the variant matching the active site theme; Markdown copies of pages keep only the light variant and link to the original file on GitHub.

### Correct published documentation

Stable documentation normally comes from its version tag. If published instructions could damage a system or cause other losses and a correction cannot wait for the next release, list the affected pages by tag in `website/docs-corrections.json`. The build substitutes those pages from the development commit.

```json
{
  "v0.9.2": ["docs/guide/troubleshooting.md", "docs-en/guide/troubleshooting.md"]
}
```

Include only pages that still match the release and contain no unreleased features. After merging the correction into `main`, run the [deployment workflow](#deployment-workflow) manually. The entries apply only to the listed tag. Remove them after the next release.

### Multilingual Support

The website supports 11 languages: Simplified Chinese, Traditional Chinese, English, Spanish, German, Japanese, Korean, French, Russian, Turkish, and Ukrainian. Detailed documentation is provided in Simplified Chinese (`/docs/`) and English (`/en/docs/`): documentation links on Simplified and Traditional Chinese pages point to the Chinese docs, while all other languages point to the English docs. Language READMEs cross-link at the top.

Each language has its own URL. Simplified Chinese has no prefix. On the first external visit to an unprefixed homepage, downloads, changelog, privacy policy, or security policy page, the website picks the first supported language in browser preference order, falling back to English. Automatic selection runs once and preserves query parameters and fragments. If the browser cannot save the selection record, the current page stays open.

A manual choice takes priority on later visits, including external visits to the root URL. Prefixed links, documentation, internal navigation, reloads, and back navigation preserve the requested page. When the page language differs from the preference, the header offers the matching version. Dismissing that prompt prevents automatic switching.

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

The mirror build checks installer and portable executable SHA-256 digests against published checksums. Installers and release notes for both stable and beta must pass Minisign and [ML-DSA-65 verification](release.md#post-quantum-signatures). The build reads the client's `updater.pqRequired` setting and stops if either signature is missing.

The default static deployment follows [Cloudflare's file size limit](https://developers.cloudflare.com/workers/platform/limits/). Files over 25 MiB redirect to the corresponding GitHub release asset. With R2 enabled, the download Worker serves executables for both channels. Release notes and checksums remain static. GitHub retains historical release assets.

The build output `release.json` holds download metadata for both channels. A shared version uploads once. Before deployment, the build rechecks cached executable sizes and SHA-256 digests. Object keys include the hash, version, and file name. The download Worker looks up objects through the release manifest and supports HEAD, ETag, If-Range, and single-range requests. Public verification checks file sizes, SHA-256 digests, and range responses for both channels.

A missing or corrupted beta file fails the download mirror stage and halts subsequent update-manifest and website deployments.

Stable aliases such as `dl.argustask.com/latest/Argus_x64-setup.exe` temporarily redirect to versioned stable URLs. Substitute `arm64` for the other architecture and remove `-setup` for portable builds. Redirects and errors disable caching. The edge caches installers by hash. Browsers must revalidate before reusing them.

After a file leaves both channels, it stays available for 24 hours to support resumed downloads. Redeployments preserve the original deadline. After expiry the old URL redirects to GitHub. Once health checks pass, expired binaries are removed from the dedicated bucket. Withdrawn versions immediately return HTTP 410 without a grace period.

### Deploying

Static service configurations live in `website/cloudflare/<service>.jsonc`. Deploy `downloads`, `updates`, optional `api`, `site`, and `www` in that order. After each stage, run `node website/scripts/verify.mjs <service>` against the public endpoint before continuing. Website pages must match this build byte for byte.

Run a dry run before deploying:

```powershell
pnpm dlx wrangler@4.156.2 deploy --dry-run --config website/cloudflare/site.jsonc
```

For production deployment, run the same command without `--dry-run`.

After withdrawing a release, add its version number to `ARGUS_WITHDRAWN_VERSIONS`. Separate multiple versions with commas and omit the `v` prefix. Rebuild and redeploy from the latest official release and purge the withdrawn files from cache.

### Enable the mirror and statistics service

Create a private R2 Standard bucket named `argustask-releases`, a D1 database named `argustask-counts`, a KV namespace, and the `argustask-api` Worker. Save the database ID in the repository variable `ARGUS_COUNTS_ID` and the namespace ID in `ARGUS_STATS_ID`. Keep public bucket access disabled.

Set the `ALERT_TO` secret on `argustask-api` to a verified recipient address. Allow sending from `monitor@argustask.com`. The optional Worker secret `GITHUB_READ_TOKEN` provides read access to the public repository when anonymous API quotas are tight.

Give the deployment token permission to edit the new Worker, write to the dedicated bucket, create D1 tables, and configure bindings. Then set the repository variable `ARGUS_EDGE_ENABLED` to `true`. Turning it off and redeploying restores static downloads and build-time statistics. Disable the separate API Worker's scheduled trigger independently.

Before enabling edge services, set `ARGUS_EDGE_POLICY` in the repository under **Settings → Secrets and variables → Actions → Secrets**. See [Access limits and R2 budgets](#access-limits-and-r2-budgets). Dry runs use local placeholder IDs and test settings, storing configuration in `target/official-web/edge/`. After building the website, run these commands at the repository root.

```powershell
$env:WRANGLER = 'wrangler@4.156.2'
$env:ARGUS_EDGE_ENABLED = 'true'
node website/scripts/deploy.mjs downloads --dry-run
node website/scripts/deploy.mjs api --dry-run
```

After the dry run, run `node website/scripts/check-edge.mjs --seed` to copy verified assets into local R2 and initialize local D1. Run the following two commands in separate terminals.

```powershell
pnpm dlx wrangler@4.156.2 dev --local --config target/official-web/edge/downloads.json --persist-to target/official-web/edge/test-state --port 18787 --inspector-port 19218
pnpm dlx wrangler@4.156.2 dev --local --config target/official-web/edge/api.json --persist-to target/official-web/edge/test-state --port 18788 --inspector-port 19219
```

Run `node website/scripts/check-edge.mjs` to verify full and partial downloads. To check the site, set `ARGUS_EDGE_ENABLED=true` before building, start the preview, and run `node website/scripts/check-downloads.mjs <preview-url>`. It checks the official source notices on each localized homepage and download page, navigation between them, installer selection, and fallback when the statistics API is offline.

### Health checks and counters

Every five minutes the statistics Worker checks the site, docs, four update manifests, GitHub channels, localized notes, current binaries, and cache policies. It sends one email when consecutive failures reach the configured threshold and another on recovery. The nightly workflow runs `node website/scripts/monitor.mjs --nightly` from GitHub to check production externally and fails if the health data is stale.

Star and fork counts refresh every five minutes. GitHub release download counts refresh every 15 minutes. D1 counts GET requests per file when the mirror starts serving a full file and aggregates them hourly. This excludes HEAD, range requests, and deployment verification. A canceled full download still counts once. The website displays this separately from GitHub downloads. The statistics API reads KV snapshots and retains the latest successful counts during upstream failures.

In Cloudflare, open **Workers & Pages → argustask-api → Settings → Variables and Secrets** and add `GITHUB_READ_TOKEN` as a **Secret**. Use a fine-grained token scoped to this repository with read-only Contents and Metadata access. Only the two GitHub statistics endpoints receive the token. The workflow's temporary deployment token stays in GitHub Actions.

Without a token, GitHub applies the anonymous quota by outbound IP. The Worker's `github-refresh` logs show the request type, authentication status, HTTP status, remaining quota, and reset time. A 403 with `remaining` at zero pauses both statistics requests until reset. Download checks and mirror counts continue. GitHub counts and their last successful timestamps stay unchanged. Switching to authenticated access makes its quota available on the next check.

The private bucket's `monitor/state.json` stores the next request time and repository ETag. A GitHub 304 keeps star and fork counts and updates their check time. The public fields `checked`, `downloadsChecked`, and `health.checked` give the times of the repository, release download, and health checks respectively.

GitHub Actions takes a statistics snapshot at deployment. For repository data and download counts separately, the API and monitor compare snapshot and cache timestamps and use the newer result. Deployment snapshots leave monitor health unchanged.

### Access limits and R2 budgets

Store production settings as a JSON object in the GitHub Actions repository secret `ARGUS_EDGE_POLICY`. All fields are positive integers. [policy.mjs](../../website/workers/policy.mjs) validates names and ranges. Missing, unknown, or out-of-range fields stop deployment, as does a large-file rate limit higher than the total download rate limit.

| Fields | Purpose |
| --- | --- |
| `downloadPerMinute`, `largePerMinute`, `apiPerMinute` | Limits for total downloads, full files and large ranges, and statistics API requests |
| `largeBytes` | A single range exceeding this byte count uses the large-file limit |
| `dailyReads`, `storageBytes` | Daily origin read reservations and the pre-upload bucket size limit in bytes |
| `warningPercent`, `alertFailures`, `staleMinutes` | Origin read warning percentage, consecutive failures before email, and maximum health check age in minutes for nightly checks |

After changing the secret, rerun website deployment from `main`. Deployment creates rate-limit bindings and checks the storage cap before upload. Each Worker receives its own fields in the encrypted secret `EDGE_LIMITS`. Temporary deployment files are cleaned up afterward. Nightly checks read the repository secret directly. Local runs without the secret use test values. Keep production values out of public files and logs.

The download service and statistics API enforce limits per source IP at each Cloudflare location, grouping IPv6 addresses by /64. A 429 response asks the client to retry in 60 seconds. IP addresses are used only for rate limiting and stay out of the download counts table.

The download service checks the edge cache first. Before accessing R2, D1 atomically reserves reads by UTC date. HEAD and single-range requests reserve one read each. A full origin fetch and cache fill reserve two combined. The monitor raises an alert at the warning threshold. If the budget runs out, the configuration is invalid, or the budget query fails, cache misses temporarily redirect to the same GitHub release asset.

Use Standard storage for the dedicated bucket and disable its public domain. Before upload, add existing object sizes to the planned uploads. An incomplete inventory or a sum over budget stops the upload. The budget covers origin reads and release storage for this project. Check other account resources and maintenance operations separately.

### Deployment Workflow

The workflow invokes a pinned version of Wrangler through `website/scripts/deploy.mjs`. For 429 responses, select 5xx gateway errors, and explicit connection timeouts, it retries up to three times with 5-second and 15-second delays. Authentication, permission, and configuration errors fail immediately; after deployment succeeds, public verification still runs stage by stage.

GitHub Actions uses the secret `CLOUDFLARE_API_TOKEN` and variable `CLOUDFLARE_ACCOUNT_ID`. The deployment token needs `Individual Workers Editor` for the four static services and `argustask-api` when enabled, plus `Workers Routes Write` for `argustask.com`.

Mirror deployment needs object read and write permissions on `argustask-releases`. If the REST listing returns 403, the script derives S3 credentials for the same token in memory under [R2's token rules](https://developers.cloudflare.com/r2/api/tokens/#get-s3-api-credentials-from-an-api-token) and uses the runner's AWS CLI to list and upload objects. Deployment stops if either API reports an incomplete inventory or estimated usage exceeds the budget.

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

`robots.txt` allows crawling all pages, excluding only Next.js navigation data files and `index.md` below. It declares `ai-train=yes, search=yes, ai-input=yes` per [Content Signals](https://contentsignals.org/), matching the intent of serving `/llms.txt`.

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
