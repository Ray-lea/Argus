// Exercise the public pages in a fresh headless browser profile and keep screenshots for review.
// Run it against a built preview (start-website.bat preview).
import assert from "node:assert/strict";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { join, resolve } from "node:path";
import { Browser, sleep } from "./browser.mjs";
import { checkDemoMotion, checkTourHandOver } from "./check-demo-motion.mjs";
import {
  checkPerformanceCompact,
  checkPickerPointerKeyboard,
  checkPickerReflow,
  checkPickerZoom,
  checkProcessOverviewCompact,
  checkWindowCaptionWithExpandedSideNavigation,
} from "./check-performance-compact.mjs";
import { workDir } from "./paths.mjs";

const base = new URL(process.argv[2] ?? "http://127.0.0.1:4321").origin;
const output = resolve(process.argv[3] ?? join(workDir, "review"));
await mkdir(output, { recursive: true });
const builtSite = JSON.parse(await readFile(join(workDir, "dist/input/site.json"), "utf8"));
const browser = await Browser.launch();
const results = [];
const violations =
  "window.argusCsp=[];document.addEventListener('securitypolicyviolation',e=>window.argusCsp.push([e.violatedDirective,e.blockedURI]));";
const state = (page) =>
  page.eval(() => ({
    theme: document.documentElement.dataset.theme,
    selected: document.querySelector("[data-site-theme]")?.dataset.siteTheme,
    stored: localStorage.getItem("argus-theme"),
    overflow: document.documentElement.scrollWidth - innerWidth,
  }));
// The theme menu opens on the next render, then takes the choice.
const choose = (page, value) =>
  page.eval(async (v) => {
    document.querySelector("[data-site-theme]").click();
    await new Promise((resolve) => setTimeout(resolve, 50));
    document.querySelector(`[data-theme-choice="${v}"]`).click();
  }, value);
async function clean(page, where) {
  assert.deepEqual(await page.eval(() => window.argusCsp), [], where + ": CSP violation");
  assert.deepEqual(page.consoleErrors, [], where + ": console errors");
}

// Start the shared profile with no preference. A second external visit must
// stay on its requested page even before the visitor chooses a language.
async function checkLanguageEntry() {
  const page = await browser.newPage({ width: 1280, height: 850, reducedMotion: true });
  try {
    await page.send("Page.addScriptToEvaluateOnNewDocument", {
      source: violations + 'Object.defineProperty(navigator,"languages",{value:["ja-JP","en-US"]});',
    });
    await page.goto(base + "/download/?from=readme#details");
    await page.waitFor(() => location.pathname === "/ja/download/" && document.querySelector(".lang-current")?.lang === "ja-JP");
    assert.equal(await page.eval(() => location.search + location.hash), "?from=readme#details");
    assert.equal(await page.eval(() => localStorage.getItem("argus-language")), null);
    await clean(page, "first language match");
    await page.screenshot(join(output, "language-first.jpg"));
    await page.goto(base + "/");
    await page.waitFor(() => location.pathname === "/" && document.querySelector(".lang-current")?.lang === "zh-CN");
    await page.goto(base + "/ja/?from=readme#faq");
    await page.waitFor(() => Object.keys(document.querySelector(".lang-trigger") ?? {}).some(key => key.startsWith("__reactFiber")));
    await page.eval(() => document.querySelector(".lang-trigger").click());
    await page.waitFor(() => !!document.querySelector('.language-option[data-language="zh"]'));
    await page.eval(() => document.querySelector('.language-option[data-language="zh"]').click());
    await page.waitFor(() => location.pathname === "/" && location.hash === "#faq" && document.querySelector(".lang-current")?.lang === "zh-CN");
    assert.equal(await page.eval(() => location.search), "?from=readme");
    assert.equal(await page.eval(() => localStorage.getItem("argus-language")), "zh");
    await clean(page, "manual switch back to Chinese");
    await page.goto(base + "/");
    await page.waitFor(() => location.pathname === "/" && document.querySelector(".lang-current")?.lang === "zh-CN");
    await page.screenshot(join(output, "language-manual.jpg"));
    await clean(page, "saved Chinese choice");
    await page.eval(() => localStorage.removeItem("argus-language"));
  } finally {
    await page.close();
  }
}

// A document load reserves room in <head>. Navigation from another route
// must have the correct spacing from its first frame, even before the tray opens.
async function checkOfferReturn(width, from) {
  const mobile = width < 500;
  const page = await browser.newPage({ width, height: mobile ? 844 : 900, mobile });
  try {
    await page.send("Page.addScriptToEvaluateOnNewDocument", {
      source: violations + 'Object.defineProperty(navigator,"languages",{value:["en-US"]});',
    });
    await page.goto(base + from);
    if (from === "/download/") await page.waitFor(() => !!document.querySelector(".language-offer"));
    await page.waitFor(() => Object.keys(document.querySelector('a[href="/"]') ?? {}).some(key => key.startsWith("__reactFiber")));
    await page.eval(() => {
      window.heroPadding = [];
      const sample = () => {
        const hero = document.querySelector(".hero");
        if (hero?.getClientRects().length) window.heroPadding.push(parseFloat(getComputedStyle(hero).paddingTop));
        window.heroSample = requestAnimationFrame(sample);
      };
      sample();
      document.querySelector('.mast .brand, a[href="/"]').click();
    });
    await page.waitFor(() => location.pathname === "/" && window.heroPadding?.length > 0);
    if (from === "/docs/") await page.waitFor(() => !!document.querySelector(".language-offer"));
    await sleep(650);
    const state = await page.eval(() => {
      cancelAnimationFrame(window.heroSample);
      const title = document.querySelector(".hero h1").getBoundingClientRect();
      const offer = document.querySelector(".language-offer")?.getBoundingClientRect();
      return {
        movement: Math.max(...window.heroPadding) - Math.min(...window.heroPadding),
        offered: !!offer,
        covered: !!offer && offer.bottom > title.top,
      };
    });
    assert.equal(state.movement, 0, from + ": home padding changed during navigation");
    assert.equal(state.offered, from === "/docs/", "Show the offer only once per document");
    assert(!state.covered, "The offer must clear the home heading");
    await page.screenshot(join(output, "offer-from-" + from.split("/")[1] + "-" + width + ".jpg"));
    await clean(page, "home from " + from);
  } finally {
    await page.close();
  }
}

try {
  await checkLanguageEntry();
  for (const width of [1440, 390]) {
    await checkOfferReturn(width, "/download/");
    await checkOfferReturn(width, "/docs/");
  }
  await checkDemoMotion(browser, base);
  await checkTourHandOver(browser, base);
  results.push({ performanceCompact: await checkPerformanceCompact(browser, base, output) });
  results.push({ pickerReflow: await checkPickerReflow(browser, base, output) });
  results.push({ pickerPointerKeyboard: await checkPickerPointerKeyboard(browser, base, output) });
  results.push({ pickerZoom: await checkPickerZoom(browser, base) });
  const processOverviewCompact = await checkProcessOverviewCompact(browser, base, output);
  results.push({ processOverviewCompact });
  assert(processOverviewCompact.passed, "The Processes overview keeps a selectable Apps row in the smallest window zoomed in");
  const windowCaption = await checkWindowCaptionWithExpandedSideNavigation(browser, base, output);
  results.push({ windowCaption });
  assert(windowCaption.passed, "The caption and expanded side navigation keep their layout in the smallest window");
  for (const [width, height] of [
    [1440, 900],
    [768, 1024],
    [390, 844],
  ]) {
    const mobile = width < 500;
    const shot = (name) => join(output, name + "-" + width + ".jpg");

    // Without scripts the title and the window's process list are already there.
    const still = await browser.newPage({ width, height, mobile, reducedMotion: true });
    await still.send("Emulation.setScriptExecutionDisabled", { value: true });
    await still.goto(base + "/");
    const plain = await still.eval(() => ({
      title: document.querySelector("h1")?.textContent.trim(),
      rows: document.querySelectorAll(".a-tbody .a-tr").length,
      overviewHeight: document.querySelector(".a-vitals")?.offsetHeight ?? 0,
      cards: document.querySelector(".feature-cards")?.offsetHeight ?? 0,
    }));
    assert(plain.title && plain.rows > 10, "The first screen renders without scripts");
    // A phone held upright shows the README's feature demos in place of the
    // desktop, which is then left out of the layout.
    if (mobile) assert(plain.cards > 0, "A phone held upright shows the feature demos without scripts");
    else {
      assert(plain.overviewHeight > 0, "The regular window renders its overview band before hydration");
      assert.equal(plain.cards, 0, "Only a phone held upright shows the feature demos");
    }
    await still.close();

    const page = await browser.newPage({ width, height, mobile, reducedMotion: true, scheme: "light" });
    await page.send("Page.addScriptToEvaluateOnNewDocument", { source: violations });

    // The theme follows the system until a choice is made, then keeps it.
    await page.goto(base + "/");
    await choose(page, "auto");
    assert.equal((await state(page)).theme, "light");
    await page.setMedia({ scheme: "dark", reducedMotion: true });
    await page.waitFor(() => document.documentElement.dataset.theme === "dark");
    await choose(page, "light");
    assert.equal((await state(page)).theme, "light");
    await choose(page, "dark");
    const home = await state(page);
    assert(home.theme === "dark" && home.stored === "dark" && home.overflow <= 0, "Home theme and width");
    const preserved = await page.eval(() => {
      const visible = selector => {
        const node = document.querySelector(selector);
        return !!node?.getClientRects().length && getComputedStyle(node).display !== "none";
      };
      return {
        github: visible(".mast .gh-stars"),
        star: visible(".mast .gh-star") && visible(".mast .gh-count"),
        search: visible(".mast-tools > [data-search-open]"),
        download: visible(".mast .mast-get"),
        language: visible(".mast .lang-trigger"),
        theme: visible(".mast .theme-trigger"),
      };
    });
    for (const control of ["github", "search", "download", "language", "theme"])
      assert(preserved[control], `${width}px: missing header ${control}`);
    if (builtSite.repository?.stars !== undefined) assert(preserved.star, `${width}px: missing GitHub star badge`);
    await page.screenshot(shot("home"));

    // The window hydrates, sorts by a column and switches pages.
    await page.waitFor(
      () => {
        const root = document.querySelector(".argus-app");
        return !!root && Object.keys(root).some((key) => key.startsWith("__reactFiber"));
      },
    );
    const app = await page.eval(async () => {
      const root = document.querySelector(".argus-app");
      const wait = (ms) => new Promise((r) => setTimeout(r, ms));
      const button = (selector, text) =>
        [...root.querySelectorAll(selector)].find((b) => b.textContent.trim().startsWith(text));
      root.querySelector(".a-thead .a-col-cpu").click();
      await wait(150);
      const sorted = root.querySelectorAll(".a-group").length === 0;
      button(".a-nav button", "性能").click();
      await wait(250);
      const performance = !!root.querySelector(".a-perf");
      button(".a-nav button", "进程").click();
      await wait(150);
      return { sorted, performance };
    });
    assert(app.sorted && app.performance, "The window sorts and switches pages");
    await clean(page, "/");
    try {
      await page.screenshot(shot("home-full"), true);
    } catch {
      // Very tall captures can time out on slow machines; the first screen is kept.
    }

    // Documentation: the stored theme carries over, the sidebar opens a page, search finds text.
    await page.goto(base + "/docs/");
    assert.equal((await state(page)).theme, "dark");
    await page.screenshot(shot("docs"));
    // On narrow screens the sidebar is a drawer behind the menu button.
    const openSidebar = () =>
      page.eval(() => {
        const menu = [...document.querySelectorAll('button[aria-label="打开侧栏"]')].find((b) => b.getClientRects().length);
        if (menu && !document.querySelector("#nd-sidebar-mobile[data-open], #nd-sidebar-mobile [data-open]")) menu.click();
      });
    const sidebarLink = (match) =>
      `[...document.querySelectorAll("#nd-sidebar a, #nd-sidebar-mobile a")].find((a) => a.getClientRects().length && (${match}))`;
    await openSidebar();
    await page.waitFor(new Function("return !!" + sidebarLink("true")));
    // Pages change in place: the marker below survives only if the document was not reloaded.
    await page.eval(() => (window.argusSamePage = true));
    const target = await page.eval(
      new Function(
        "const link = " +
          sidebarLink('a.pathname.startsWith("/docs/") && a.pathname !== location.pathname') +
          "; link.click(); return link.pathname;",
      ),
    );
    await page.waitFor(
      (path) => location.pathname === path && !!document.querySelector("#nd-page h1") && !document.title.startsWith("Argus 文档"),
      target,
    );
    const current = await page.eval(() => ({
      marked: [...document.querySelectorAll('#nd-sidebar a[data-active="true"], #nd-sidebar-mobile a[data-active="true"]')].find((a) => a.pathname.startsWith("/docs/"))?.pathname,
      inPlace: window.argusSamePage === true,
      title: document.title,
    }));
    assert.equal(current.marked, target, "The sidebar marks the open page");
    assert(current.inPlace, "Documentation pages change without reloading");
    assert(!current.title.startsWith("Argus 文档"), "The title follows the new page");
    assert((await state(page)).overflow <= 0, "Article width");
    await page.screenshot(shot("article"));

    // The edition selector at the top of the sidebar opens the same document in
    // the development edition and back.
    const swap = async (to) => {
      await openSidebar();
      await page.eval(() =>
        [...document.querySelectorAll("#nd-sidebar button, #nd-sidebar-mobile button")]
          .find((b) => b.getClientRects().length && /稳定版|开发版/.test(b.textContent))
          .click(),
      );
      await page.waitFor(
        (id) => [...document.querySelectorAll('[role="menu"] a')].some((a) => (id === "dev") === a.pathname.startsWith("/docs/dev/")),
        to,
      );
      return page.eval((id) => {
        const link = [...document.querySelectorAll('[role="menu"] a')].find(
          (a) => (id === "dev") === a.pathname.startsWith("/docs/dev/"),
        );
        link.click();
        return link.pathname;
      }, to);
    };
    const switched = await swap("dev");
    await page.waitFor((path) => location.pathname === path, switched);
    assert(switched === "/docs/dev/" + target.slice(6), "Edition switch keeps the document");
    await page.waitFor((path) => location.pathname === path, await swap("stable"));
    assert.equal(await page.eval(() => location.pathname), target);
    assert(await page.eval(() => window.argusSamePage === true), "Edition switch without reloading");
    await page.key("k", { code: "KeyK", keyCode: 75, modifiers: 2 });
    await page.waitFor(() => !!document.querySelector('[role="dialog"] input'));
    await page.type("特权服务");
    await page.waitFor(() => document.querySelectorAll('[role="dialog"] [role="option"]').length > 0, undefined, 20000);
    const hits = await page.eval(() => document.querySelectorAll('[role="dialog"] [role="option"]').length);
    await page.screenshot(shot("search"));
    // Enter opens the highlighted result in place once the list has settled.
    await page.waitFor(() => !!document.querySelector('[role="dialog"] [role="option"][aria-selected="true"]'));
    await new Promise((resolve) => setTimeout(resolve, 400));
    // Read before the key: the result can open before a later read, which would then wait for a change already made.
    const before = await page.eval(() => location.href);
    await page.key("Enter", { code: "Enter", keyCode: 13 });
    await page.waitFor((href) => location.href !== href && !document.querySelector('[role="dialog"] input'), before);
    assert(await page.eval(() => window.argusSamePage === true), "Search opens results without reloading");
    await clean(page, target);

    // The English home runs the same window, in English.
    await page.goto(base + "/en/");
    await page.waitFor(() => document.querySelector(".stage .a-nav")?.textContent.includes("Processes"));
    await clean(page, "/en/");

    // A chosen language opens from the root address; a link within the site
    // keeps the page asked for and offers the chosen one instead.
    await page.eval(() => localStorage.setItem("argus-language", "en"));
    await page.goto(base + "/");
    await page.waitFor(() => location.pathname === "/en/");
    await page.eval(() => { location.href = "/"; });
    await page.waitFor(() => location.pathname === "/" && document.querySelector(".language-offer")?.lang === "en-US");
    await clean(page, "language choice");
    await page.eval(() => localStorage.removeItem("argus-language"));
    results.push({ width, theme: home.theme, app, article: target, searchResults: hits });
    await page.close();
  }
} finally {
  await writeFile(join(output, "results.json"), JSON.stringify(results, null, 2));
  await browser.close();
}
console.log(
  "Checked themes, the window, documentation navigation and search at " +
    results.map((r) => r.width).join(", ") +
    " px. Screenshots: " +
    output,
);
