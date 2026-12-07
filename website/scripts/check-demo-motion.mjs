// Checks that depend on real animation frames run outside the reduced-motion navigation suite.
import assert from "node:assert/strict";
import { demoOpen } from "./check-performance-compact.mjs";

const centre = (page, selector) =>
  page.eval((target) => {
    const b = document.querySelector(target).getBoundingClientRect();
    return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
  }, selector);

async function press(page, point) {
  await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...point });
  for (const type of ["mousePressed", "mouseReleased"])
    await page.send("Input.dispatchMouseEvent", { type, ...point, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
}

export async function checkDemoMotion(browser, base) {
  const page = await browser.newPage({ width: 1440, height: 900, reducedMotion: false });
  try {
    await page.goto(base + "/");
    // A click in the open window takes over the tour, which would otherwise start and change pages.
    await page.waitFor(demoOpen);
    await page.eval(() => document.querySelector(".stage").scrollIntoView({ block: "center", behavior: "instant" }));
    await press(page, await centre(page, ".a-brand"));
    await page.waitFor(() => !document.querySelector(".stage").hasAttribute("data-touring"));
    const entry = await page.eval(async () => {
      document.querySelector('[data-tour="nav-performance"]').click();
      const positions = [];
      const start = performance.now();
      while (performance.now() - start < 700) {
        await new Promise(requestAnimationFrame);
        const body = document.querySelector(".a-perf-body");
        if (body) positions.push(body.getBoundingClientRect().top - body.parentElement.getBoundingClientRect().top);
      }
      return positions;
    });
    assert(entry.length && entry.every((y) => Math.abs(y) < 1), "Entering Performance adds no device slide");
    await page.eval(() => document.querySelector('[data-tour="nav-history"]').click());
    await page.waitFor(
      () => !!document.querySelector(".h-mini-nav canvas") && !!document.querySelector(".a-history-plot canvas"),
    );
    const positions = await page.eval(async () => {
      const chart = new Set(),
        navigator = new Set();
      const start = performance.now();
      while (performance.now() - start < 720) {
        await new Promise(requestAnimationFrame);
        for (const [selector, values] of [
          [".a-history-plot", chart],
          [".h-mini-nav", navigator],
        ]) {
          const surface = document.querySelector(selector + " canvas:last-child");
          values.add(getComputedStyle(surface).transform);
        }
      }
      return [chart.size, navigator.size];
    });
    assert(
      positions.every((count) => count > 3),
      "The history plot and navigator move between samples",
    );
    await page.eval(() => {
      const plot = document.querySelector(".a-history-plot");
      const b = plot.getBoundingClientRect();
      plot.dispatchEvent(
        new WheelEvent("wheel", { bubbles: true, cancelable: true, deltaY: -80, clientX: b.x + b.width / 2 }),
      );
    });
    await page.waitFor(() => document.querySelector(".h-follow")?.getAttribute("aria-pressed") === "false");
    await page.eval(() => {
      document.querySelector(".wallpaper").dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    });
    await page.waitFor(() => getComputedStyle(document.querySelector(".a-window"), "::before").opacity === "0");
    await page.eval(() => document.querySelector(".a-brand").click());
    await page.waitFor(() => getComputedStyle(document.querySelector(".a-window"), "::before").opacity === "1");
    assert.deepEqual(page.consoleErrors, [], "Animation checks complete without rendering errors");
  } finally {
    await page.close();
  }
}

// A pointer resting or moving over the playing tour, and the wheel turned
// there, leave the tour playing and scroll the page rather than the process
// list under the pointer. A click takes over and reaches what it was on.
export async function checkTourHandOver(browser, base) {
  const page = await browser.newPage({ width: 1440, height: 900, reducedMotion: false });
  try {
    await page.goto(base + "/");
    await page.waitFor(demoOpen);
    await page.eval(() => document.querySelector(".stage").scrollIntoView({ block: "center", behavior: "instant" }));
    await page.waitFor(() => !!document.querySelector(".tour-chip.is-playing"), undefined, 20000);
    await page.waitFor(() => !!document.querySelector(".stage .a-tbody .a-tr"));
    const list = await page.eval(() => {
      const body = document.querySelector(".stage .a-tbody");
      let scroller = body;
      while (scroller && !(/auto|scroll/.test(getComputedStyle(scroller).overflowY) && scroller.scrollHeight > scroller.clientHeight))
        scroller = scroller.parentElement;
      scroller.dataset.checkScroller = "";
      const b = scroller.getBoundingClientRect();
      return { x: b.x + b.width / 2, y: b.y + b.height / 2, top: scroller.scrollTop, page: scrollY };
    });
    for (const [dx, dy] of [[0, 0], [40, 12], [-60, 30], [8, -20]])
      await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: list.x + dx, y: list.y + dy });
    await page.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: list.x, y: list.y, deltaX: 0, deltaY: 240 });
    await page.waitFor((y) => scrollY >= y + 200, list.page);
    const after = await page.eval(() => ({
      playing: !!document.querySelector(".tour-chip.is-playing"),
      top: document.querySelector("[data-check-scroller]").scrollTop,
    }));
    assert(after.playing, "Hovering and scrolling over the window leave the tour playing");
    assert.equal(after.top, list.top, "The wheel over the playing tour scrolls the page, not the list under it");
    await page.eval(() => document.querySelector(".stage").scrollIntoView({ block: "center", behavior: "instant" }));
    await press(page, await centre(page, '[data-tour="nav-settings"]'));
    await page.waitFor(() => !document.querySelector(".tour-chip.is-playing") && !document.querySelector(".stage").hasAttribute("data-touring"));
    await page.waitFor(() => document.querySelector('[data-tour="nav-settings"]')?.getAttribute("aria-current") === "page");
    assert.deepEqual(page.consoleErrors, [], "Taking over the tour leaves no browser errors");
  } finally {
    await page.close();
  }
}
