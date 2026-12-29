import assert from "node:assert/strict";
import { mkdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import { Browser } from "./browser.mjs";
import { repoRoot, workDir } from "./paths.mjs";
import { origin } from "./release.mjs";
import { languageInfo, languages, localized } from "../src/lib/languages.ts";

const base = new URL(process.argv[2] ?? "http://127.0.0.1:4321").origin;
const output = join(workDir, "review/downloads");
await mkdir(output, { recursive: true });
const release = JSON.parse(await readFile(join(workDir, "dist/release.json"), "utf8"));
const sourceNotice = () => {
  const notice = document.querySelector(".source-notice");
  if (!notice?.getClientRects().length || notice.scrollWidth > notice.clientWidth + 1) return null;
  return notice.textContent;
};
const browser = await Browser.launch();
try {
  for (const [id, width, platform] of [
    ...languages.map(({ id }, i) => [id, i % 2 ? 390 : 1440, i % 2 ? "x86" : "arm"]),
    ["zh", 390, "arm"],
    ["en", 1440, "missing"],
  ]) {
    const page = await browser.newPage({
      width,
      height: 1000,
      mobile: width === 390,
      scheme: width === 390 ? "light" : "dark",
      reducedMotion: true,
    });
    await page.send("Page.addScriptToEvaluateOnNewDocument", {
      source:
        "localStorage.removeItem('argus-github');localStorage.setItem('argus-language-dismissed','en');" +
        "Object.defineProperty(navigator,'userAgentData',{value:{platform:'Windows',getHighEntropyValues:async()=>({architecture:'" +
        platform +
        "',bitness:'64'})}});",
    });
    const { tag } = languageInfo(id);
    const catalog = JSON.parse(await readFile(join(repoRoot, "locales", tag, "onboarding.json"), "utf8"));
    const expected = catalog.welcome.only.replace("{site}", new URL(origin).hostname);
    const download = localized(id, "/download/");
    await page.goto(base + download);
    const arm = !!release.files.installerArm64 && platform === "arm";
    await page.waitFor(
      (isArm) =>
        document.querySelector(".package-get")?.href.endsWith(isArm ? "arm64-setup.exe" : "x64-setup.exe"),
      arm,
    );
    const result = await page.eval(() => ({
      overflow: document.documentElement.scrollWidth - innerWidth,
      files: [...document.querySelectorAll(".package-get")].map((a) => [
        a.href,
        a.nextElementSibling.querySelector("a").href,
        a.nextElementSibling.querySelector("code").textContent,
      ]),
      missing: [...(window.__argusMissing ?? [])],
    }));
    assert(result.overflow <= 1, id + " overflow");
    assert.deepEqual(result.missing, []);
    assert.equal(await page.eval(sourceNotice), expected, id + " download notice");
    const kinds = arm
      ? ["installerArm64", "installer", "portableArm64", "portable"]
      : ["installer", "installerArm64", "portable", "portableArm64"];
    assert.deepEqual(
      result.files,
      kinds
        .map((k) => release.files[k])
        .filter(Boolean)
        .map((f) => [f.url, f.upstream, f.sha256]),
    );
    assert.deepEqual(page.consoleErrors, []);
    if (["zh", "en", "de"].includes(id)) {
      await page.eval(() => document.querySelector(".packages").scrollIntoView());
      await page.screenshot(join(output, id + "-" + width + "-" + platform + ".jpg"));
    }
    await page.goto(base + localized(id));
    assert.equal(await page.eval(sourceNotice), expected, id + " home notice");
    assert.deepEqual(await page.eval(() => [...(window.__argusMissing ?? [])]), []);
    // Follow the link to all packages, never the direct installer link.
    await page.eval((path) => document.querySelector(`.hero .button-row a[href="${path}"]:not(.dl-button)`).click(), download);
    await page.waitFor((path) => location.pathname === path && document.querySelector(".packages") !== null, download);
    assert.equal(await page.eval(sourceNotice), expected, id + " notice after navigation");
    assert.deepEqual(page.consoleErrors, []);
    await page.close();
  }
  // Intercept only the project API. Exercise hydration, storage and offline fallback.
  for (const offline of [false, true]) {
    const page = await browser.newPage({ width: 1440, height: 860, reducedMotion: true });
    const calls = [];
    await page.send("Page.addScriptToEvaluateOnNewDocument", {
      source: "localStorage.removeItem('argus-github');",
    });
    const listen = (event) => {
      if (event.sessionId !== page.sessionId || event.method !== "Fetch.requestPaused") return;
      const { requestId, request } = event.params;
      calls.push(request);
      const data = {
        stars: 123456,
        forks: 9812,
        downloads: 12345678,
        mirrorRequests: 765432,
        checked: new Date().toISOString(),
      };
      void page.send("Fetch.fulfillRequest", {
        requestId,
        responseCode: offline ? 503 : 200,
        responseHeaders: [
          { name: "Access-Control-Allow-Origin", value: base },
          { name: "Content-Type", value: "application/json" },
        ],
        body: Buffer.from(JSON.stringify(offline ? {} : data)).toString("base64"),
      });
    };
    browser.listeners.add(listen);
    await page.send("Fetch.enable", {
      patterns: [{ urlPattern: "https://api.argustask.com/*" }, { urlPattern: "https://api.github.com/*" }],
    });
    await page.goto(base + "/en/", 1000);
    if (!offline) {
      await page.waitFor(() => document.querySelector(".stat-band")?.textContent.includes("765,432"));
      await page.eval(() => document.querySelector(".stat-band").scrollIntoView({ block: "center" }));
      await page.screenshot(join(output, "project.jpg"));
    }
    const result = await page.eval(() => ({
      stats: document.querySelector(".stat-band")?.textContent,
      stars: document.querySelector(".gh-stars")?.getAttribute("aria-label"),
    }));
    assert.equal(calls.length, 1);
    assert.equal(calls[0].url, "https://api.argustask.com/v1/project");
    assert(!Object.keys(calls[0].headers).some((k) => /^(cookie|referer)$/i.test(k)));
    assert(result.stars && result.stats);
    assert.equal(result.stats.includes("12,345,678"), !offline);
    assert.equal(result.stars.includes("123456"), !offline);
    browser.listeners.delete(listen);
    await page.close();
  }
  console.log("Verified localized packages, architectures, GitHub fallbacks, live and offline statistics.");
} finally {
  await browser.close();
}
