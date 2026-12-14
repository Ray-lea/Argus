import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";

/** In the page: the demo has hydrated and its window has opened, which it does only then (windowWait.ts). */
export const demoOpen = () => {
  const app = document.querySelector(".argus-app");
  return (
    !!app &&
    Object.keys(app).some((key) => key.startsWith("__reactFiber")) &&
    getComputedStyle(app).visibility === "visible"
  );
};

async function clickAt(page, point, clickCount = 1) {
  await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: point.x, y: point.y });
  await page.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: point.x,
    y: point.y,
    button: "left",
    buttons: 1,
    clickCount,
  });
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: point.x,
    y: point.y,
    button: "left",
    buttons: 0,
    clickCount,
  });
}

async function waitForPointerTarget(page, selector) {
  await page.waitFor((targetSelector) => {
    const target = document.querySelector(targetSelector);
    if (!target || !target.getClientRects().length) return false;
    const bounds = target.getBoundingClientRect();
    const hit = document.elementFromPoint(bounds.left + bounds.width / 2, bounds.top + bounds.height / 2);
    return hit === target || target.contains(hit);
  }, selector);
}

async function clickSelector(page, selector, clickCount = 1) {
  await waitForPointerTarget(page, selector);
  const point = await page.eval((targetSelector) => {
    const target = document.querySelector(targetSelector);
    if (!target) return null;
    const bounds = target.getBoundingClientRect();
    return { x: bounds.left + bounds.width / 2, y: bounds.top + bounds.height / 2 };
  }, selector);
  assert(point, `Missing visible control: ${selector}`);
  await clickAt(page, point, clickCount);
}

// The bar under the stage wraps where its chapters run long (Russian at
// 1920 px), and the button then sits below a stage centred on the screen:
// it is brought into view before the click.
async function clickFullScreen(page) {
  await page.eval(() => document.querySelector(".tour-full")?.scrollIntoView({ block: "nearest", behavior: "instant" }));
  await clickSelector(page, ".tour-full");
}

async function activateFocusedButtonWithEnter(page) {
  await page.send("Input.dispatchKeyEvent", {
    type: "keyDown",
    key: "Enter",
    code: "Enter",
    windowsVirtualKeyCode: 13,
    text: "\r",
    unmodifiedText: "\r",
  });
  await page.send("Input.dispatchKeyEvent", {
    type: "keyUp",
    key: "Enter",
    code: "Enter",
    windowsVirtualKeyCode: 13,
  });
}

async function rightClickSelector(page, selector) {
  const point = await page.eval((targetSelector) => {
    const target = document.querySelector(targetSelector);
    if (!target) return null;
    const bounds = target.getBoundingClientRect();
    return { x: bounds.left + bounds.width / 2, y: bounds.top + bounds.height / 2 };
  }, selector);
  assert(point, `Missing visible control: ${selector}`);
  await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: point.x, y: point.y });
  await page.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: point.x,
    y: point.y,
    button: "right",
    buttons: 2,
    clickCount: 1,
  });
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: point.x,
    y: point.y,
    button: "right",
    buttons: 0,
    clickCount: 1,
  });
}

async function menuEntryChecked(page, label) {
  return page.eval((entryLabel) => {
    const entry = [...document.querySelectorAll(".a-menu[role='menu'] [role='menuitemcheckbox']")].find(
      (candidate) => candidate.getClientRects().length && candidate.textContent.trim().startsWith(entryLabel),
    );
    return entry?.getAttribute("aria-checked") ?? null;
  }, label);
}

async function dismissDeviceMenu(page) {
  const point = await page.eval(() => {
    const frame = document.querySelector(".stage .window").getBoundingClientRect();
    const x = frame.right + 12, y = frame.top + 16;
    const hit = document.elementFromPoint(x, y);
    return hit?.closest(".stage") && !hit.closest(".window, button, a") ? { x, y } : null;
  });
  assert(point, "The compact window has desktop space beside it");
  await clickAt(page, point);
  await page.waitFor(() => !document.querySelector(".a-menu[role='menu']"));
}

async function dragPointer(page, start, end) {
  await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: start.x, y: start.y });
  await page.send("Input.dispatchMouseEvent", {
    type: "mousePressed",
    x: start.x,
    y: start.y,
    button: "left",
    buttons: 1,
    clickCount: 1,
  });
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseMoved",
    x: end.x,
    y: end.y,
    button: "left",
    buttons: 1,
  });
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseReleased",
    x: end.x,
    y: end.y,
    button: "left",
    buttons: 0,
    clickCount: 1,
  });
}

async function resizeWindow(page, targetWidth, targetHeight) {
  const start = await page.eval(() => {
    const frame = document.querySelector(".stage .window");
    const desk = frame.parentElement;
    const handle = frame.querySelector(".win-edge.is-se");
    const bounds = handle.getBoundingClientRect();
    return {
      width: frame.offsetWidth,
      height: frame.offsetHeight,
      scale: desk.getBoundingClientRect().width / desk.offsetWidth,
      x: bounds.left + bounds.width / 2,
      y: bounds.top + bounds.height / 2,
    };
  });
  await dragPointer(page, { x: start.x, y: start.y }, {
    x: start.x + (targetWidth - start.width) * start.scale,
    y: start.y + (targetHeight - start.height) * start.scale,
  });
  await page.waitFor(({ width, height }) => {
    const frame = document.querySelector(".stage .window");
    return frame.offsetWidth === width && frame.offsetHeight === height;
  }, { width: targetWidth, height: targetHeight });
}

async function captureWindow(page, output, filename) {
  const clip = await page.eval(() => {
    const bounds = document.querySelector(".stage .window").getBoundingClientRect();
    return { x: bounds.left + window.scrollX, y: bounds.top + window.scrollY, width: bounds.width, height: bounds.height, scale: 1 };
  });
  const { data } = await page.send("Page.captureScreenshot", {
    format: "png",
    captureBeyondViewport: false,
    clip,
  });
  const painted = await page.eval(async (encoded) => {
    const bytes = Uint8Array.from(atob(encoded), (byte) => byte.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const canvas = new OffscreenCanvas(24, 24);
    const context = canvas.getContext("2d");
    context.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    bitmap.close();
    const { data: pixels } = context.getImageData(0, 0, canvas.width, canvas.height);
    return pixels.some((channel, index) => index % 4 !== 3 && Math.abs(channel - pixels[index % 4]) > 24);
  }, data);
  assert(painted, `The window capture contains visible content: ${filename}`);
  const path = join(output, filename);
  await writeFile(path, Buffer.from(data, "base64"));
  const image = await readFile(path);
  return { path, width: image.readUInt32BE(16), height: image.readUInt32BE(20) };
}

const picker = '[data-tour="performance-device-picker"]';
const cpuButton = '[data-tour="compact-device-cpu"]';
const memoryButton = '[data-tour="compact-device-memory"]';
const rootMenu = '.a-menu[role="menu"]';
const visibilityOwner = rootMenu + ' button:enabled[aria-haspopup="menu"]';
const deviceSubmenu = rootMenu + " + .a-menu";

async function openPreview(page, url) {
  await page.goto(url);
  await page.waitFor(demoOpen);
  await page.eval(() => document.querySelector(".stage").scrollIntoView({ block: "center", behavior: "instant" }));
  await clickFullScreen(page);
  await page.waitFor(() => document.querySelector(".stage").classList.contains("is-full"));
}

async function revealAndClick(page, selector) {
  await page.eval((target) => document.querySelector(target).scrollIntoView({ block: "nearest", inline: "nearest" }), selector);
  await clickSelector(page, selector);
}

async function heading(page, label) {
  await page.waitFor((expected) => document.querySelector(".a-perf-body h2")?.textContent.trim() === expected, label);
}

// The smallest window (resources/app.json, 640×480) folds the device list
// only with the interface zoomed in: at 150 % its layout is 427×320.
async function zoomFromSettings(page, scalePercent) {
  await clickSelector(page, '[data-tour="nav-settings"]');
  await page.waitFor(() => [...document.querySelectorAll(".a-setting")].some((candidate) =>
    /interface scale|界面缩放/i.test(candidate.innerText ?? candidate.textContent ?? "")));
  await setInterfaceScaleFromSettings(page, scalePercent);
}

async function openCompactPerformance(page) {
  await zoomFromSettings(page, 150);
  await clickSelector(page, '[data-tour="nav-performance"]');
  await resizeWindow(page, 640, 480);
}

async function openCompactDeviceMenu(page, base) {
  await openPreview(page, base + "/en/");
  await openCompactPerformance(page);
  await clickSelector(page, picker);
  await revealAndClick(page, visibilityOwner);
}

export async function checkPickerReflow(browser, base, output) {
  const page = await browser.newPage({ width: 1920, height: 1080, reducedMotion: true });
  try {
    await openCompactDeviceMenu(page, base);
    const checkbox = deviceSubmenu + ' [role="menuitemcheckbox"]';
    const count = await page.eval((selector) => document.querySelectorAll(selector).length, checkbox);
    assert(count > 2);
    for (let index = 2; index < count; index++) await revealAndClick(page, checkbox + `[data-entry="${index}"]`);
    await dismissDeviceMenu(page);
    await clickSelector(page, picker);
    const bounds = () => page.eval(() => {
      const root = document.querySelector(".a-menu");
      const frame = root.closest(".a-window");
      const rect = root.getBoundingClientRect();
      const client = frame.getBoundingClientRect();
      return { top: rect.top - client.top, bottom: client.bottom - rect.bottom, height: rect.height, choices: root.querySelectorAll('[role="menuitemcheckbox"]').length };
    });
    const small = await bounds();
    assert.equal(small.choices, 2);
    await captureWindow(page, output, "picker-before-growth.png");
    await revealAndClick(page, visibilityOwner);
    const submenuOrigin = () => page.eval((selector) => {
      const { x, y } = document.querySelector(selector).getBoundingClientRect();
      return [x, y];
    }, deviceSubmenu);
    const origin = await submenuOrigin();
    for (let index = 2; index < count; index++) {
      await revealAndClick(page, checkbox + `[data-entry="${index}"]`);
      assert.deepEqual(await submenuOrigin(), origin, "Restoring a device keeps the open submenu under the pointer");
    }
    await page.key("ArrowLeft", { code: "ArrowLeft", keyCode: 37 });
    await page.waitFor(() => !document.querySelector(".a-menu + .a-menu"));
    const expanded = await bounds();
    await captureWindow(page, output, "picker-after-growth.png");
    assert.equal(expanded.choices, count);
    assert(expanded.height > small.height, "Restoring devices grows the open root menu");
    assert(expanded.top >= -1 && expanded.bottom >= -1, `The expanded picker fits the frame: ${JSON.stringify(expanded)}`);
    return { small, expanded };
  } finally {
    await page.close();
  }
}

export async function checkPickerPointerKeyboard(browser, base, output) {
  const page = await browser.newPage({ width: 1920, height: 1080, reducedMotion: true });
  try {
    await openCompactDeviceMenu(page, base);
    const battery = deviceSubmenu + ' [role="menuitemcheckbox"]:last-child';
    await revealAndClick(page, battery);
    const outside = await page.eval(() => {
      const frame = document.querySelector(".stage .window").getBoundingClientRect();
      return { x: frame.right + 12, y: frame.top + 16 };
    });
    await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...outside });
    await page.waitFor((selector) => document.activeElement?.matches(selector + ":not(:hover)"), battery);
    const checked = () => page.eval((selector) => document.querySelector(selector)?.getAttribute("aria-checked"), battery);
    const states = [await checked()];
    await page.key("Enter", { code: "Enter", keyCode: 13 });
    states.push(await checked());
    await captureWindow(page, output, "picker-after-pointer-leave-enter.png");
    await page.key(" ", { code: "Space", keyCode: 32 });
    states.push(await checked());
    assert.deepEqual(states, ["false", "true", "false"], "Enter and Space toggle the focused Battery checkbox after the pointer leaves");
    return states;
  } finally {
    await page.close();
  }
}

export async function checkPerformanceCompact(browser, base, output) {
  const page = await browser.newPage({ width: 1920, height: 1080, reducedMotion: true });
  try {
    await openPreview(page, base + "/en/");
    await clickSelector(page, '[data-tour="nav-performance"]');
    await waitForPointerTarget(page, '[data-tour="device-battery"]');
    await rightClickSelector(page, '[data-tour="device-battery"]');
    await clickSelector(page, rootMenu + ' [data-entry="0"]');
    await page.waitFor(() => !document.querySelector('[data-tour="device-battery"]'));

    await openCompactPerformance(page);
    await waitForPointerTarget(page, picker);
    const quickControls = await page.eval(() => [...document.querySelectorAll('[data-tour^="compact-device-"], [data-tour="performance-device-picker"]')]
      .map((button) => [button.title, button.getAttribute("aria-label"), button.getAttribute("aria-pressed")]));
    assert.deepEqual(quickControls, [["CPU", "CPU", "true"], ["Memory", "Memory", "false"], ["Switch device", "Switch device", null]]);
    assert.equal(await page.eval(() => getComputedStyle(document.querySelector(".a-rail")).display), "none");
    assert.equal(await page.eval(() => getComputedStyle(document.querySelector(".a-perf-gap")).display), "none");
    await captureWindow(page, output, "performance-cpu-640x480-150.png");
    await clickSelector(page, memoryButton);
    await heading(page, "Memory");
    await captureWindow(page, output, "performance-memory-640x480-150.png");
    await clickSelector(page, cpuButton);
    await heading(page, "CPU");

    await clickSelector(page, picker);
    await page.waitFor(() => document.querySelector('[data-tour="performance-device-picker"]')?.getAttribute("aria-expanded") === "true");
    const devices = await page.eval(() => [...document.querySelectorAll(".a-menu [role='menuitemcheckbox']")].map((row) => row.textContent.trim()));
    assert(devices.includes("CPU") && devices.includes("Memory") && !devices.includes("Battery"));
    await revealAndClick(page, visibilityOwner);
    const battery = deviceSubmenu + ' [role="menuitemcheckbox"]:last-child';
    await page.waitFor((selector) => document.querySelector(selector)?.getAttribute("aria-checked") === "false", battery);
    await revealAndClick(page, battery);
    await page.waitFor((selector) => document.querySelector(selector)?.getAttribute("aria-checked") === "true", battery);
    await page.key("Home", { code: "Home", keyCode: 36 });
    await page.waitFor(() => document.querySelector(".a-menu + .a-menu .is-lit")?.textContent.trim() === "CPU");
    await page.key("ArrowLeft", { code: "ArrowLeft", keyCode: 37 });
    await page.waitFor(() => !document.querySelector(".a-menu + .a-menu") && document.activeElement?.matches(".a-menu"));
    await dismissDeviceMenu(page);
    await clickSelector(page, picker);
    const batteryOption = rootMenu + ' button[data-entry="' + devices.length + '"]';
    await page.waitFor((selector) => document.querySelector(selector)?.textContent.trim() === "Battery", batteryOption);
    await revealAndClick(page, batteryOption);
    await heading(page, "Battery");
    await clickSelector(page, picker);
    await revealAndClick(page, visibilityOwner);
    await revealAndClick(page, battery);
    await page.waitFor((selector) => document.querySelector(selector)?.getAttribute("aria-checked") === "false", battery);
    assert.notEqual(await page.eval(() => document.querySelector(".a-perf-body h2").textContent.trim()), "Battery");
    await revealAndClick(page, battery);
    await dismissDeviceMenu(page);

    await page.eval((selector) => document.querySelector(selector).focus({ preventScroll: true }), picker);
    await activateFocusedButtonWithEnter(page);
    await page.waitFor(() => document.activeElement?.matches(".a-menu[role='menu']"));
    await page.key("Home", { code: "Home", keyCode: 36 });
    await page.key("ArrowDown", { code: "ArrowDown", keyCode: 40 });
    await page.key("Enter", { code: "Enter", keyCode: 13 });
    await heading(page, "Memory");

    await resizeWindow(page, 1600, 900);
    await page.waitFor(() => !document.querySelector('[data-tour="performance-device-picker"]'));
    assert.equal(await page.eval(() => document.querySelector(".a-rail-item[aria-current='true']").dataset.tour), "device-memory");
    // Still zoomed to 150 %, the restored list scrolls to its last device.
    await page.eval(() => document.querySelector('[data-tour="device-battery"]')?.scrollIntoView({ block: "nearest" }));
    await waitForPointerTarget(page, '[data-tour="device-battery"]');
    const chart = await page.eval(() => document.querySelector(".a-chart-frame").getBoundingClientRect().width);
    assert(chart > 100);
    const expanded = await captureWindow(page, output, "performance-expanded-1600x900.png");
    const missing = await page.eval(() => [...(globalThis.__argusMissing ?? [])]);
    assert.deepEqual(missing, [], "The English device controls and menu translate in full");
    assert.deepEqual(page.consoleErrors, []);
    return { quickControls, devices, expanded };
  } finally {
    await page.close();
  }
}

async function visibilityMenuLayout(page) {
  return page.eval(() => {
    const menu = [...document.querySelectorAll(".a-menu[role='menu']")].at(-1);
    const frame = menu.closest(".a-window");
    const windowBounds = frame.getBoundingClientRect();
    const menuBounds = menu.getBoundingClientRect();
    const zoom = windowBounds.width / frame.offsetWidth;
    const inset = 8 * zoom;
    const arrow = menu.querySelector("button:enabled .a-menu-more");
    const arrowBounds = arrow?.getBoundingClientRect();
    const ellipsized = [...menu.querySelectorAll(".a-menu-label")].some((label) =>
      label.scrollWidth > label.clientWidth && getComputedStyle(label).textOverflow === "ellipsis");
    return {
      width: menu.offsetWidth,
      insideWindow: menuBounds.left >= windowBounds.left + inset - 1 && menuBounds.right <= windowBounds.right - inset + 1,
      horizontalOverflow: menu.scrollWidth - menu.clientWidth,
      arrowWidth: arrowBounds && arrowBounds.width / zoom,
      ellipsized,
    };
  });
}

async function checkVisibilityMenuScroll(page) {
  await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
  await page.eval(() => document.querySelector('[data-tour="performance-device-picker"]').focus({ preventScroll: true }));
  await activateFocusedButtonWithEnter(page);
  await page.waitFor(() => document.activeElement?.matches(".a-menu[role='menu']"));
  const rootLayout = await visibilityMenuLayout(page);
  assert(rootLayout.insideWindow, `The visibility menu fits the scaled window: ${JSON.stringify(rootLayout)}`);
  assert(rootLayout.arrowWidth >= 11.5, "The submenu chevron retains its 12px width");
  assert(!rootLayout.ellipsized, "The smallest window fits the complete localized labels in the compact menu");
  const choices = await page.eval(() => document.querySelectorAll(".a-menu [role='menuitemcheckbox']").length);
  for (let index = 0; index < choices; index++) await page.key("ArrowDown", { code: "ArrowDown", keyCode: 40 });
  await page.key("ArrowRight", { code: "ArrowRight", keyCode: 39 });
  await page.waitFor(() => !!document.querySelector(".a-menu + .a-menu [role='menuitemcheckbox'].is-lit"));
  const submenuLayout = await visibilityMenuLayout(page);
  assert(submenuLayout.insideWindow, `The device submenu fits the scaled window: ${JSON.stringify(submenuLayout)}`);
  assert([rootLayout, submenuLayout].every((menu) => menu.horizontalOverflow <= 1), "Both menus fit their contents without horizontal scrolling");
  const measure = () => page.eval(() => {
    const root = document.querySelector(".a-menu[role='menu']");
    const submenu = root.nextElementSibling;
    const entries = [...submenu.querySelectorAll("button:enabled")];
    const index = entries.findIndex((entry) => entry.classList.contains("is-lit"));
    const bounds = entries[index].getBoundingClientRect();
    const menuBounds = submenu.getBoundingClientRect();
    const zoom = menuBounds.height / submenu.offsetHeight;
    const top = menuBounds.top + submenu.clientTop * zoom;
    const bottom = top + submenu.clientHeight * zoom;
    return {
      label: entries[index].textContent.trim(), index, count: entries.length,
      visible: bounds.top >= top - 1 && bounds.bottom <= bottom + 1,
      submenuScroll: submenu.scrollTop, rootScroll: root.scrollTop, pageScroll: window.scrollY,
    };
  });
  const initial = await measure();
  await page.key("End", { code: "End", keyCode: 35 });
  await page.waitFor(() => !!document.querySelector(".a-menu + .a-menu button:last-child.is-lit"));
  const end = await measure();
  assert.equal(end.index, end.count - 1);
  assert(end.visible && end.submenuScroll > initial.submenuScroll, `End should reveal the last device: ${JSON.stringify(end)}`);
  await page.key("Home", { code: "Home", keyCode: 36 });
  await page.waitFor(() => !!document.querySelector(".a-menu + .a-menu button:first-child.is-lit"));
  const home = await measure();
  assert.equal(home.index, 0);
  // In the smallest window the list scrolls only a few pixels, and the
  // first device may still be in view at the end.
  assert(home.visible && home.submenuScroll <= end.submenuScroll, "Home should reveal the first device");
  for (const position of [end, home]) {
    assert.equal(position.rootScroll, initial.rootScroll);
    assert.equal(position.pageScroll, initial.pageScroll);
  }
  const firstDevice = ".a-menu + .a-menu [role='menuitemcheckbox']:first-child";
  await clickSelector(page, firstDevice + "[aria-checked='true']");
  await page.waitFor((selector) => document.querySelector(selector)?.getAttribute("aria-checked") === "false", firstDevice);
  return { initial, end, home, rootLayout, submenuLayout };
}

export async function checkPickerZoom(browser, base) {
  const page = await browser.newPage({ width: 1920, height: 1080, reducedMotion: true });
  try {
    await page.goto(base + "/ru/");
    await page.waitFor(demoOpen);
    await page.eval(() => document.querySelector(".stage").scrollIntoView({ block: "center", behavior: "instant" }));
    await clickFullScreen(page);
    await page.waitFor(() => document.querySelector(".stage").classList.contains("is-full"));
    // A menu row and its label as drawn; the device list's own menu at 100 %
    // and the compact picker at 150 % share the rows' style.
    const menuRow = () => page.eval(() => {
      const row = [...document.querySelectorAll(".a-menu[role='menu'] [role^='menuitem']")].find((entry) => entry.querySelector(".a-menu-label"));
      const text = document.createRange();
      text.selectNodeContents(row.querySelector(".a-menu-label"));
      return { rowHeight: row.getBoundingClientRect().height, textHeight: text.getBoundingClientRect().height };
    });
    await clickSelector(page, '[data-tour="nav-performance"]');
    await waitForPointerTarget(page, '[data-tour="device-cpu"]');
    await rightClickSelector(page, '[data-tour="device-cpu"]');
    await page.waitFor(() => !!document.querySelector(".a-menu[role='menu']"));
    const normal = await menuRow();
    await dismissDeviceMenu(page);
    await clickSelector(page, '[data-tour="nav-settings"]');
    await page.waitFor(() => !!document.querySelector('input[aria-label="Масштаб интерфейса"]'));
    await page.eval(() => {
      const input = document.querySelector('input[aria-label="Масштаб интерфейса"]');
      input.scrollIntoView({ block: "center" });
      input.focus();
      input.select();
    });
    await page.type("150");
    await page.key("Enter", { code: "Enter", keyCode: 13 });
    await page.waitFor(() => Number(getComputedStyle(document.querySelector(".a-window")).zoom) === 1.5);
    await clickSelector(page, '[data-tour="nav-performance"]');
    await rightClickSelector(page, '[data-tour="device-cpu"]');
    await page.waitFor(() => !!document.querySelector(".a-menu[role='menu']"));
    const wideMenu = await visibilityMenuLayout(page);
    assert(wideMenu.width >= 220 && !wideMenu.ellipsized, "The wide menu fits the complete localized labels");
    await dismissDeviceMenu(page);
    await resizeWindow(page, 640, 480);
    await clickSelector(page, picker);
    await page.waitFor(() => !!document.querySelector(".a-menu [role='menuitemcheckbox']"));
    const layout = await visibilityMenuLayout(page);
    assert(layout.insideWindow);
    const enlarged = await menuRow();
    await clickSelector(page, rootMenu + ' [data-entry="1"]');
    await heading(page, "Память");
    assert(Math.abs(enlarged.rowHeight - normal.rowHeight * 1.5) <= 1, "Device rows follow interface zoom");
    assert(Math.abs(enlarged.textHeight - normal.textHeight * 1.5) <= 2, "Device labels follow interface zoom");
    const visibilityMenuScroll = await checkVisibilityMenuScroll(page);
    assert.deepEqual(page.consoleErrors, []);
    return { normal, enlarged, visibilityMenuScroll };
  } finally {
    await page.close();
  }
}

async function setVitalsModeToShow(page) {
  await clickSelector(page, '[data-tour="nav-settings"]');
  await page.waitFor(() => [...document.querySelectorAll(".a-setting")].some((candidate) => {
    const combo = candidate.querySelector('button[role="combobox"]');
    const label = combo?.getAttribute("aria-label") ?? "";
    const text = candidate.innerText ?? candidate.textContent ?? "";
    return !!combo && /process overview|overview band|vitals|\u8fdb\u7a0b\u6982\u51b5\u5e26/i.test(label + " " + text);
  }));
  const control = await page.eval(() => {
    const setting = [...document.querySelectorAll(".a-setting")].find((candidate) => {
      const combo = candidate.querySelector('button[role="combobox"]');
      const label = combo?.getAttribute("aria-label") ?? "";
      const text = candidate.innerText ?? candidate.textContent ?? "";
      return !!combo && /process overview|overview band|vitals|\u8fdb\u7a0b\u6982\u51b5\u5e26/i.test(label + " " + text);
    });
    const combo = setting?.querySelector('button[role="combobox"]');
    if (!combo) return null;
    const bounds = combo.getBoundingClientRect();
    return { label: combo.getAttribute("aria-label"), point: { x: bounds.left + bounds.width / 2, y: bounds.top + bounds.height / 2 } };
  });
  assert(control, "The Processes overview setting is visible");
  await clickAt(page, control.point);
  await page.waitFor((label) => [...document.querySelectorAll('.a-listbox[role="listbox"]')].some((listbox) => listbox.getAttribute("aria-label") === label), control.label);
  const menu = await page.eval((label) => {
    const listbox = [...document.querySelectorAll('.a-listbox[role="listbox"]')].find((candidate) => candidate.getAttribute("aria-label") === label);
    const options = [...listbox.querySelectorAll('[role="option"]')];
    return {
      selectedIndex: options.findIndex((option) => option.getAttribute("aria-selected") === "true"),
      showIndex: options.findIndex((option) => /always show|\u59cb\u7ec8\u663e\u793a/i.test(option.textContent)),
      options: options.map((option) => option.textContent.trim()),
    };
  }, control.label);
  assert(menu.showIndex >= 0, "The overview menu has an Always show option");
  for (let activeIndex = menu.selectedIndex; activeIndex < menu.showIndex; activeIndex++)
    await page.key("ArrowDown", { code: "ArrowDown", keyCode: 40 });
  for (let activeIndex = menu.selectedIndex; activeIndex > menu.showIndex; activeIndex--)
    await page.key("ArrowUp", { code: "ArrowUp", keyCode: 38 });
  await page.key("Enter", { code: "Enter", keyCode: 13 });
  await page.waitFor((label) => ![...document.querySelectorAll('.a-listbox[role="listbox"]')].some((listbox) => listbox.getAttribute("aria-label") === label), control.label);
  const selectedMode = await page.eval((label) => {
    const combo = [...document.querySelectorAll('button[role="combobox"]')].find((candidate) => candidate.getAttribute("aria-label") === label);
    const selected = [...(combo?.querySelectorAll(".a-select-labels span") ?? [])].find((choice) => !choice.hasAttribute("aria-hidden"));
    return selected?.textContent.trim() ?? null;
  }, control.label);
  assert.match(selectedMode ?? "", /Always show|\u59cb\u7ec8\u663e\u793a/);
  return { label: selectedMode, menu: menu.options };
}

async function setInterfaceScaleFromSettings(page, scalePercent) {
  const input = await page.eval(() => {
    const setting = [...document.querySelectorAll(".a-setting")].find((candidate) => /interface scale|\u754c\u9762\u7f29\u653e/i.test(candidate.innerText ?? candidate.textContent ?? ""));
    const field = setting?.querySelector("input");
    if (!field) return false;
    field.scrollIntoView({ block: "center" });
    field.focus();
    field.select();
    return true;
  });
  assert(input, "The interface scale control is visible");
  await page.type(String(scalePercent));
  await page.key("Enter", { code: "Enter", keyCode: 13 });
  await page.waitFor((expected) => Math.abs((Number(getComputedStyle(document.querySelector(".a-window")).zoom) || 1) - expected / 100) < 0.001, scalePercent);
}

async function processOverviewRowState(page, selectedKey = null) {
  return page.eval((requestedKey) => {
    const frame = document.querySelector(".stage .window");
    const body = document.querySelector(".a-tbody");
    const appGroup = [...(body?.querySelectorAll('[role="row"][data-group]') ?? [])].find((row) => row.getAttribute("data-group") === "g:app");
    const appGroupIndex = Number(appGroup?.getAttribute("data-row") ?? -1);
    const firstAppProcess = [...(body?.querySelectorAll('[role="row"][data-key]') ?? [])].find((row) => Number(row.getAttribute("data-row")) > appGroupIndex);
    const selectedProcess = requestedKey
      ? [...(body?.querySelectorAll('[role="row"][data-key]') ?? [])].find((row) => row.getAttribute("data-key") === requestedKey)
      : firstAppProcess;
    const band = document.querySelector(".a-vitals-band");
    const groupBounds = appGroup?.getBoundingClientRect();
    const processBounds = selectedProcess?.getBoundingClientRect();
    const nameCell = selectedProcess?.querySelector(".a-col-name");
    const nameBounds = nameCell?.getBoundingClientRect();
    const bodyBounds = body?.getBoundingClientRect();
    const frameBounds = frame?.getBoundingClientRect();
    const visibleArea = (bounds) => {
      if (!bounds) return { width: 0, height: 0, point: null };
      const left = Math.max(bounds.left, bodyBounds?.left ?? bounds.left, frameBounds?.left ?? bounds.left, 0);
      const right = Math.min(bounds.right, bodyBounds?.right ?? bounds.right, frameBounds?.right ?? bounds.right, innerWidth);
      const top = Math.max(bounds.top, bodyBounds?.top ?? bounds.top, frameBounds?.top ?? bounds.top, 0);
      const bottom = Math.min(bounds.bottom, bodyBounds?.bottom ?? bounds.bottom, frameBounds?.bottom ?? bounds.bottom, innerHeight);
      const width = Math.max(0, right - left);
      const height = Math.max(0, bottom - top);
      return { width, height, point: width > 0 && height > 0 ? { x: left + width / 2, y: top + height / 2 } : null };
    };
    const groupVisible = visibleArea(groupBounds);
    const processVisible = visibleArea(processBounds);
    const nameVisible = visibleArea(nameBounds);
    const nameHit = nameVisible.point ? document.elementFromPoint(nameVisible.point.x, nameVisible.point.y) : null;
    const header = groupVisible.point ? document.elementFromPoint(groupVisible.point.x, groupVisible.point.y) : null;
    const app = document.querySelector(".argus-app");
    const layoutBox = (selector) => {
      const element = document.querySelector(selector);
      const bounds = element?.getBoundingClientRect();
      return {
        clientHeight: element?.clientHeight ?? null,
        offsetHeight: element?.offsetHeight ?? null,
        renderedHeight: bounds?.height ?? null,
        top: bounds?.top ?? null,
        bottom: bounds?.bottom ?? null,
      };
    };
    return {
      window: { width: frame?.offsetWidth ?? null, height: frame?.offsetHeight ?? null },
      zoom: Number(getComputedStyle(document.querySelector(".a-window")).zoom) || 1,
      processPageHeight: document.querySelector(".a-processes")?.clientHeight ?? null,
      layout: {
        body: layoutBox(".a-body"),
        pageBar: layoutBox(".a-page-bar"),
        content: layoutBox(".a-content"),
        processPage: layoutBox(".a-processes"),
        tableHeader: layoutBox(".a-thead"),
        firstRow: processBounds ? {
          key: selectedProcess?.getAttribute("data-key") ?? null,
          clientHeight: selectedProcess?.clientHeight ?? null,
          offsetHeight: selectedProcess?.offsetHeight ?? null,
          renderedHeight: processBounds.height,
          visibleHeight: processVisible.height,
        } : null,
      },
      groupHeaders: [...(body?.querySelectorAll('[role="row"][data-group]') ?? [])].map((groupRow) => ({
        key: groupRow.getAttribute("data-group"),
        label: groupRow.querySelector(".a-group-name")?.textContent.trim() ?? "",
        expanded: groupRow.getAttribute("aria-expanded") === "true",
        dataRow: groupRow.getAttribute("data-row"),
      })),
      groupHeader: appGroup ? {
        key: appGroup.getAttribute("data-group"),
        label: appGroup.querySelector(".a-group-name")?.textContent.trim() ?? "",
        expanded: appGroup.getAttribute("aria-expanded") === "true",
        rowHeight: groupBounds?.height ?? 0,
        visibleHeight: groupVisible.height,
        hitTarget: !!header && (header === appGroup || appGroup.contains(header)),
      } : null,
      processRow: selectedProcess ? {
        key: selectedProcess.getAttribute("data-key"),
        label: selectedProcess.querySelector(".a-name")?.textContent.trim() ?? "",
        groupKey: appGroup?.getAttribute("data-group") ?? null,
        selected: selectedProcess.getAttribute("aria-selected") === "true",
        rowHeight: processBounds?.height ?? 0,
        visibleHeight: processVisible.height,
        nameWidth: nameVisible.width,
        nameHeight: nameVisible.height,
        nameHitTarget: !!nameHit && !!nameCell?.contains(nameHit),
        namePoint: nameVisible.point,
      } : null,
      vitals: band ? {
        folded: band.classList.contains("is-folded"),
        height: band.offsetHeight,
        fullCardHeight: band.querySelector(".a-vitals")?.offsetHeight ?? 0,
        cardCount: band.querySelectorAll(".a-vital").length,
      } : null,
    };
  }, selectedKey);
}

async function selectAppGroupProcessRow(page, rowState) {
  assert(rowState.groupHeader?.key === "g:app", "The real row is under the Apps group");
  assert(rowState.groupHeader.expanded, "The Apps group is expanded");
  assert(rowState.groupHeader.visibleHeight >= rowState.groupHeader.rowHeight - 1, "The Apps group heading is visible: " + JSON.stringify({ groupHeader: rowState.groupHeader, layout: rowState.layout }));
  assert(rowState.groupHeader.hitTarget, "The Apps group heading receives pointer hits: " + JSON.stringify({ groupHeader: rowState.groupHeader, layout: rowState.layout }));
  const processRow = rowState.processRow;
  assert(processRow?.key, "An actual process row exists under the Apps group: " + JSON.stringify({ groupHeader: rowState.groupHeader, layout: rowState.layout }));
  assert(processRow.visibleHeight >= processRow.rowHeight - 1, "The actual process row is fully visible by height: " + JSON.stringify({ processRow, layout: rowState.layout }));
  assert(processRow.nameWidth >= 44 && processRow.nameHeight >= processRow.rowHeight - 1 && processRow.nameHitTarget, "The process name has a visible clickable area: " + JSON.stringify({ processRow, layout: rowState.layout }));
  await clickAt(page, processRow.namePoint);
  await page.waitFor((processKey) => {
    const row = [...document.querySelectorAll('.a-tbody [role="row"][data-key]')].find((candidate) => candidate.getAttribute("data-key") === processKey);
    return row?.getAttribute("aria-selected") === "true";
  }, processRow.key);
  const selected = await processOverviewRowState(page, processRow.key);
  assert.equal(selected.processRow.key, processRow.key);
  assert(selected.processRow.selected, "Pointer selection marks the actual process row");
  return selected;
}

export async function checkProcessOverviewCompact(browser, base, output) {
  const runs = [];
  // The smallest window (640×480) leaves the band no room once the interface is zoomed in.
  for (const scalePercent of [125, 150]) {
    const page = await browser.newPage({ width: 1920, height: 1080, reducedMotion: true });
    const run = { scalePercent, requestedWindow: { width: 640, height: 480 } };
    try {
      await page.goto(base + "/");
      await page.waitFor(demoOpen);
      await page.eval(() => document.querySelector(".stage").scrollIntoView({ block: "center", behavior: "instant" }));
      await clickFullScreen(page);
      await page.waitFor(() => document.querySelector(".stage")?.classList.contains("is-full"));
      run.overviewMode = await setVitalsModeToShow(page);
      await setInterfaceScaleFromSettings(page, scalePercent);
      await clickSelector(page, '[data-tour="nav-processes"]');
      await resizeWindow(page, 640, 480);
      await page.waitFor(() => {
        const band = document.querySelector(".a-vitals-band.is-folded:not(.is-moving)");
        return band?.offsetHeight === 0 && !band.querySelector(".a-vital");
      });
      run.small = await processOverviewRowState(page);
      run.smallScreenshot = await captureWindow(page, output, "process-vitals-" + scalePercent + "-640x480.png");
      run.selection = await selectAppGroupProcessRow(page, run.small);
      run.selectedScreenshot = await captureWindow(page, output, "process-vitals-" + scalePercent + "-640x480-selected.png");
      if (scalePercent === 150)
        await page.send("Emulation.setDeviceMetricsOverride", { width: 3200, height: 1800, deviceScaleFactor: 1, mobile: false });
      await resizeWindow(page, 1600, 900);
      await page.waitFor(() => {
        const band = document.querySelector(".a-vitals-band:not(.is-folded):not(.is-moving)");
        return band?.offsetHeight >= 138 && !!band.querySelector(".a-vital");
      });
      run.expanded = await processOverviewRowState(page, run.selection.processRow.key);
      run.expandedScreenshot = await captureWindow(page, output, "process-vitals-" + scalePercent + "-expanded-1600x900.png");
      assert(run.expanded.vitals.height >= 138, "The full overview returns after the window expands");
      assert.equal(run.expanded.processRow.key, run.selection.processRow.key, "The selected process key survives expansion");
      assert(run.expanded.processRow.selected, "The process remains selected after expansion");
      assert(run.expanded.groupHeader.expanded, "The Apps group remains expanded after expansion");
      assert.deepEqual(page.consoleErrors, [], "The process overview flow completes without browser errors");
      run.passed = true;
    } catch (error) {
      run.passed = false;
      run.error = error.message;
    } finally {
      await page.close();
    }
    runs.push(run);
  }
  return { requestedMode: "show", passed: runs.every((run) => run.passed), runs };
}

export async function checkWindowCaptionWithExpandedSideNavigation(browser, base, output) {
  const scenarios = [];
  for (const [scalePercent, fontSize] of [[100, 13], [150, 13], [150, 20]]) {
    const page = await browser.newPage({ width: 1920, height: 1080, reducedMotion: true });
    const scenario = { scalePercent, fontSize, requestedWindow: { width: 640, height: 480 } };
    const screenshotScale = fontSize === 13 ? String(scalePercent) : `${scalePercent}-font${fontSize}`;
    try {
      await page.goto(base + "/");
      await page.waitFor(demoOpen);
      await page.eval(() => document.querySelector(".stage")?.scrollIntoView({ block: "center", behavior: "instant" }));
      await clickFullScreen(page);
      await page.waitFor(() => document.querySelector(".stage")?.classList.contains("is-full"));
      scenario.pinBefore = await page.eval(() => document.querySelector('.a-caption button[aria-pressed]')?.getAttribute("aria-pressed"));
      await clickSelector(page, '.a-caption button[aria-pressed="false"]');
      scenario.pinAfter = await page.eval(() => document.querySelector('.a-caption button[aria-pressed]')?.getAttribute("aria-pressed"));
      await page.waitFor(() => !!document.querySelector('.a-caption button[aria-pressed="true"]'));
      await clickSelector(page, '[data-tour="nav-settings"]');
      await page.waitFor(() => !!document.querySelector('[role="radiogroup"][aria-label="导航栏位置"]'));
      const selectedSideNavigation = await page.eval(() => {
        const group = document.querySelector('[role="radiogroup"][aria-label="导航栏位置"]');
        const side = [...(group?.querySelectorAll('[role="radio"]') ?? [])].find((option) => option.textContent.trim().startsWith("侧边"));
        if (!side) return false;
        side.click();
        return true;
      });
      assert(selectedSideNavigation, "The settings page offers side navigation");
      await page.waitFor(() => document.querySelector(".argus-app")?.classList.contains("is-nav-left"));
      if (fontSize !== 13) {
        await page.eval(() => {
          const fontInput = document.querySelector('input[aria-label="字体大小"]');
          fontInput.scrollIntoView({ block: "center" });
          fontInput.focus();
          fontInput.select();
        });
        await page.type(String(fontSize));
        await page.key("Enter", { keyCode: 13 });
        await page.waitFor((size) => Math.abs(parseFloat(getComputedStyle(document.querySelector(".argus-app")).fontSize) - size) < 0.01, fontSize);
      }
      await setInterfaceScaleFromSettings(page, scalePercent);
      await clickSelector(page, ".a-nav-toggle");
      await page.waitFor(() => document.querySelector(".argus-app")?.classList.contains("is-nav-open"));
      // The smallest window (640×480) is at least 427 px wide even at 150 %:
      // the caption keeps all its buttons and the side navigation stays beside the page.
      await resizeWindow(page, 640, 480);
      scenario.narrow = await page.eval(() => {
        const app = document.querySelector(".argus-app");
        const appWindow = app.querySelector(".a-window");
        const windowFrame = document.querySelector(".stage .window");
        const windowBounds = windowFrame.getBoundingClientRect();
        const appWindowBounds = appWindow.getBoundingClientRect();
        const titleBrand = app.querySelector(".a-brand");
        const caption = app.querySelector(".a-caption");
        const appScale = appWindowBounds.width / appWindow.offsetWidth;
        const visibleCaptionButtons = [...caption.querySelectorAll("button")]
          .filter((button) => getComputedStyle(button).display !== "none" && button.getClientRects().length)
          .map((button) => {
            const bounds = button.getBoundingClientRect();
            return {
              pressed: button.getAttribute("aria-pressed"),
              close: button.classList.contains("is-close"),
              width: bounds.width / appScale,
              height: bounds.height / appScale,
              insideWindow: bounds.left >= windowBounds.left - 1 && bounds.right <= windowBounds.right + 1 &&
                bounds.top >= windowBounds.top - 1 && bounds.bottom <= windowBounds.bottom + 1,
              hit: button.contains(document.elementFromPoint(bounds.left + bounds.width / 2, bounds.top + bounds.height / 2)),
            };
          });
        const pinButton = caption.querySelector("button[aria-pressed]");
        const closeButton = caption.querySelector(".is-close");
        const closeBounds = closeButton.getBoundingClientRect();
        return {
          windowWidth: windowFrame.offsetWidth,
          windowHeight: windowFrame.offsetHeight,
          appScale,
          brandMinWidth: Number.parseFloat(getComputedStyle(titleBrand).minWidth),
          brandTextVisible: getComputedStyle(titleBrand.querySelector("span")).display !== "none",
          brandLogoVisible: getComputedStyle(titleBrand.querySelector("img")).display !== "none",
          pinVisible: !!pinButton.getClientRects().length && getComputedStyle(pinButton).display !== "none",
          pinPressed: pinButton.getAttribute("aria-pressed"),
          statusControls: [...app.querySelectorAll(".a-status button, .a-privilege")].map((control) => {
            const bounds = control.getBoundingClientRect();
            return { label: control.getAttribute("aria-label") ?? control.title, insideWindow: bounds.left >= windowBounds.left && bounds.right <= windowBounds.right };
          }),
          closeInsideWindow:
            closeBounds.left >= windowBounds.left - 1 && closeBounds.right <= windowBounds.right + 1 &&
            closeButton.getClientRects().length > 0,
          allCaptionButtonsInsideWindow: visibleCaptionButtons.every((button) => button.insideWindow),
          captionButtons: visibleCaptionButtons,
          navLeft: app.classList.contains("is-nav-left"),
          navOpen: app.classList.contains("is-nav-open"),
          navDirection: getComputedStyle(app.querySelector(".a-frame")).flexDirection,
          appWindowWidth: appWindowBounds.width,
        };
      });
      assert(scenario.narrow.statusControls.every((control) => control.label && control.insideWindow), "The status controls fit and keep their accessible names");
      assert.equal(scenario.narrow.windowWidth, 640, "The window keeps the 640px minimum width");
      assert.equal(scenario.narrow.windowHeight, 480, "The window keeps the 480px minimum height");
      // offsetWidth is whole pixels: 640 px at 150 % reads 640 / 427.
      assert(Math.abs(scenario.narrow.appScale - scalePercent / 100) < 0.005, "The selected interface scale reaches the window");
      // navDirection is recorded, not asserted: below 760 px the demo moves the
      // side navigation to the top (replica.css), where the app keeps it beside
      // the page down to its width plus 160 px.
      assert(scenario.narrow.navLeft && scenario.narrow.navOpen, "The selected and expanded side navigation stays saved");
      assert(scenario.narrow.closeInsideWindow, "The close button stays fully inside the window");
      assert(scenario.narrow.allCaptionButtonsInsideWindow, "Every caption button stays inside the window");
      assert(scenario.narrow.captionButtons.every((button) => button.hit), "Every caption button can receive a pointer click");
      assert.equal(scenario.narrow.pinPressed, "true", "The pin state stays enabled through the narrow layout");
      assert(scenario.narrow.pinVisible, "The caption keeps its pin button");
      assert.equal(scenario.narrow.captionButtons.length, 4, "The caption keeps all four buttons");
      assert(
        scenario.narrow.captionButtons.every((button) => Math.abs(button.width - 46) < 0.5 && Math.abs(button.height - 32) < 0.5),
        "Native caption controls stay 46×32 logical pixels",
      );
      assert(scenario.narrow.brandTextVisible, "The title keeps the app name visible");
      assert(scenario.narrow.brandLogoVisible, "The title keeps its logo");
      scenario.narrowScreenshot = await captureWindow(page, output, `window-caption-side-nav-${screenshotScale}-640x480.png`);
      await clickSelector(page, '[data-tour="more"]');
      await page.waitFor(() => !!document.querySelector('.a-menu[role="menu"]'));
      scenario.narrow.morePinChecked = await menuEntryChecked(page, "置顶显示");
      assert.equal(scenario.narrow.morePinChecked, null, "More does not duplicate the visible pin button");
      await dismissDeviceMenu(page);
      if (scalePercent === 150)
        await page.send("Emulation.setDeviceMetricsOverride", { width: 3200, height: 1800, deviceScaleFactor: 1, mobile: false });
      await resizeWindow(page, 1200, 600);
      await page.waitFor(() => getComputedStyle(document.querySelector(".a-brand")).minWidth === "176px");
      scenario.wide = await page.eval(() => {
        const app = document.querySelector(".argus-app");
        const appWindow = app.querySelector(".a-window");
        const windowFrame = document.querySelector(".stage .window");
        const windowBounds = windowFrame.getBoundingClientRect();
        const appWindowBounds = appWindow.getBoundingClientRect();
        const titleBrand = app.querySelector(".a-brand");
        const caption = app.querySelector(".a-caption");
        const appScale = appWindowBounds.width / appWindow.offsetWidth;
        const visibleCaptionButtons = [...caption.querySelectorAll("button")]
          .filter((button) => getComputedStyle(button).display !== "none" && button.getClientRects().length)
          .map((button) => {
            const bounds = button.getBoundingClientRect();
            return {
              close: button.classList.contains("is-close"),
              width: bounds.width / appScale,
              height: bounds.height / appScale,
              insideWindow: bounds.left >= windowBounds.left - 1 && bounds.right <= windowBounds.right + 1,
            };
          });
        const pinButton = caption.querySelector("button[aria-pressed]");
        return {
          windowWidth: windowFrame.offsetWidth,
          windowHeight: windowFrame.offsetHeight,
          appScale,
          brandMinWidth: Number.parseFloat(getComputedStyle(titleBrand).minWidth),
          pinVisible: !!pinButton.getClientRects().length && getComputedStyle(pinButton).display !== "none",
          pinPressed: pinButton.getAttribute("aria-pressed"),
          allCaptionButtonsInsideWindow: visibleCaptionButtons.every((button) => button.insideWindow),
          captionButtons: visibleCaptionButtons,
          navLeft: app.classList.contains("is-nav-left"),
          navOpen: app.classList.contains("is-nav-open"),
          navDirection: getComputedStyle(app.querySelector(".a-frame")).flexDirection,
          navWidth: getComputedStyle(app).getPropertyValue("--a-rail").trim(),
          railWidth: app.querySelector(".a-nav-pane").getBoundingClientRect().width / appScale,
        };
      });
      assert.equal(scenario.wide.windowWidth, 1200, "The expanded window reaches 1200px");
      assert.equal(scenario.wide.windowHeight, 600, "The expanded window reaches 600px");
      assert.equal(scenario.wide.brandMinWidth, 176, "The title restores the expanded rail's native 176px minimum");
      assert(scenario.wide.navLeft && scenario.wide.navOpen, "The expanded window restores the saved side navigation state");
      assert.equal(scenario.wide.navDirection, "row", "The expanded window restores the left navigation layout");
      assert.equal(scenario.wide.navWidth, "184px", "The expanded navigation restores its saved 184px width");
      assert(Math.abs(scenario.wide.railWidth - 184) < 0.5, "The restored rail occupies its saved width");
      assert(scenario.wide.pinVisible, "The expanded caption restores its pin button");
      assert.equal(scenario.wide.pinPressed, "true", "The restored button reflects the last pin choice");
      assert(scenario.wide.allCaptionButtonsInsideWindow, "The expanded caption buttons stay inside the window");
      assert.equal(scenario.wide.captionButtons.length, 4, "The expanded caption restores all four buttons");
      assert(
        scenario.wide.captionButtons.every((button) => Math.abs(button.width - 46) < 0.5 && Math.abs(button.height - 32) < 0.5),
        "The expanded caption keeps the native 46×32 logical pixel dimensions",
      );
      scenario.wideScreenshot = await captureWindow(page, output, `window-caption-side-nav-${screenshotScale}-1200x600.png`);
      await clickSelector(page, '[data-tour="more"]');
      await page.waitFor(() => !!document.querySelector('.a-menu[role="menu"]'));
      scenario.wide.morePinChecked = await menuEntryChecked(page, "置顶显示");
      assert.equal(scenario.wide.morePinChecked, null, "More does not duplicate the visible pin button");
      assert.deepEqual(page.consoleErrors, [], "The side navigation and caption flow completes without browser errors");
      scenario.passed = true;
    } catch (error) {
      scenario.passed = false;
      scenario.error = error.message;
    } finally {
      await page.close();
    }
    scenarios.push(scenario);
  }
  return { passed: scenarios.every((scenario) => scenario.passed), scenarios };
}

async function revealHistoryTable(page) {
  await page.eval(() => {
    const history = document.querySelector(".a-history");
    if (history) history.scrollTop = history.scrollHeight;
  });
}

async function shiftWheelTable(page, selector, deltaY = 260) {
  const point = await page.eval((targetSelector) => {
    const body = document.querySelector(targetSelector + " .a-tbody");
    const appWindow = document.querySelector(".a-window");
    if (!body || !appWindow) return null;
    const bounds = body.getBoundingClientRect();
    const win = appWindow.getBoundingClientRect();
    const left = Math.max(bounds.left, win.left);
    const right = Math.min(bounds.right, win.right);
    const top = Math.max(bounds.top, win.top);
    const bottom = Math.min(bounds.bottom, win.bottom);
    if (right - left < 8 || bottom - top < 8) return null;
    return { x: left + (right - left) * 0.65, y: top + (bottom - top) * 0.5 };
  }, selector);
  assert(point, `Missing visible scrollable table body: ${selector}`);
  await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: point.x, y: point.y });
  await page.send("Input.dispatchMouseEvent", {
    type: "mouseWheel",
    x: point.x,
    y: point.y,
    deltaX: 0,
    deltaY,
    modifiers: 8,
  });
}

function inspectTableScroll(selector) {
  const table = document.querySelector(selector);
  if (!table) return null;
  const head = table.querySelector(".a-thead");
  const body = table.querySelector(".a-tbody");
  const appWindow = document.querySelector(".a-window");
  const scale = appWindow ? appWindow.getBoundingClientRect().width / appWindow.offsetWidth : 1;
  const headers = [...table.querySelectorAll(".a-thead-row > .a-th")];
  const row = table.querySelector(".a-tbody > .a-tr");
  const cells = row ? [...row.querySelectorAll(":scope > .a-td")] : [];
  const firstHead = headers[0]?.getBoundingClientRect();
  const lastHead = headers.at(-1)?.getBoundingClientRect();
  const firstCell = cells[0]?.getBoundingClientRect();
  const lastCell = cells.at(-1)?.getBoundingClientRect();
  return {
    overflowAttr: table.hasAttribute("data-overflow"),
    scrolledAttr: table.hasAttribute("data-scrolled"),
    clientWidth: body.clientWidth,
    scrollWidth: body.scrollWidth,
    bodyScrollLeft: body.scrollLeft,
    headScrollLeft: head.scrollLeft,
    scale,
    firstHeadLeft: firstHead ? firstHead.left : null,
    firstHeadWidth: firstHead ? firstHead.width / scale : null,
    firstCellLeft: firstCell ? firstCell.left : null,
    lastHeadLeft: lastHead ? lastHead.left : null,
    lastCellLeft: lastCell ? lastCell.left : null,
    lastHeadRight: lastHead ? lastHead.right : null,
    bodyRight: body.getBoundingClientRect().right,
  };
}

export async function checkNarrowTablesHorizontalScroll(browser, base, output) {
  const page = await browser.newPage({ width: 1920, height: 1080, reducedMotion: true });
  const report = { passed: false, history: {}, lists: {} };
  try {
    await openPreview(page, base + "/");
    // Wait for the demo window to be ready, then switch to History.
    await clickSelector(page, '[data-tour="nav-history"]');
    await page.waitFor(() => !!document.querySelector(".a-busy-card .h-table .a-tr"));
    const wide = await page.eval(inspectTableScroll, ".a-busy-card .h-table");
    assert(wide && !wide.overflowAttr, "History table does not overflow in a wide 1600×900 window");
    assert(wide.scrollWidth <= wide.clientWidth + 1, "History table fits without horizontal overflow when wide");
    report.history.wide = wide;

    // Shrink to minimum window size (640×480): History table freezes name column and scrolls horizontally.
    await resizeWindow(page, 640, 480);
    await revealHistoryTable(page);
    await page.waitFor(() => {
      const t = document.querySelector(".a-busy-card .h-table");
      const b = t?.querySelector(".a-tbody");
      return !!t?.hasAttribute("data-overflow") && !!b && b.scrollWidth > b.clientWidth;
    });
    const histBefore = await page.eval(inspectTableScroll, ".a-busy-card .h-table");
    assert(histBefore.overflowAttr, "History table enables overflow layout at 640×480");
    assert(histBefore.scrollWidth > histBefore.clientWidth, "History table body overflows horizontally at 640×480");
    await captureWindow(page, output, "narrow-history-640x480-initial.png");

    await shiftWheelTable(page, ".a-busy-card .h-table", 320);
    await page.waitFor(() => {
      const b = document.querySelector(".a-busy-card .h-table .a-tbody");
      return !!b && b.scrollLeft > 0;
    });
    const histAfter = await page.eval(inspectTableScroll, ".a-busy-card .h-table");
    assert(histAfter.scrolledAttr, "History table marks data-scrolled once scrolled horizontally");
    assert(Math.abs(histAfter.headScrollLeft - histAfter.bodyScrollLeft) < 1, "History header tracks body scrollLeft");
    assert(Math.abs(histAfter.firstHeadLeft - histBefore.firstHeadLeft) < 1, "History name header stays frozen");
    assert(Math.abs(histAfter.firstCellLeft - histBefore.firstCellLeft) < 1, "History name cell stays frozen");
    assert(histAfter.lastHeadLeft < histBefore.lastHeadLeft - 10, "History value columns scroll left");
    assert(Math.abs(histAfter.lastHeadLeft - histAfter.lastCellLeft) < 1.5, "History header and row cells stay aligned");
    await captureWindow(page, output, "narrow-history-640x480-scrolled.png");
    report.history.narrow = { before: histBefore, after: histAfter };

    // Range mode also overflows and scrolls cleanly.
    const switchedToRange = await page.eval(() => {
      const btn = [...document.querySelectorAll('.a-busy-head [role="radio"]')].find((el) => el.textContent?.trim() === "区间");
      if (!btn) return false;
      btn.click();
      return true;
    });
    assert(switchedToRange, "History table can switch to range mode");
    await page.waitFor(() => document.querySelectorAll(".a-busy-card .h-table .a-thead-row > .a-th").length >= 9);
    const rangeState = await page.eval(inspectTableScroll, ".a-busy-card .h-table");
    assert(rangeState.overflowAttr && rangeState.scrollWidth > rangeState.clientWidth, "Range mode overflows at 640×480");
    report.history.range = rangeState;

    // Empty search results still preserve horizontal scroll width so headers remain scrollable.
    await page.eval(() => {
      const input = document.querySelector(".a-busy-head .a-input");
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
      setter.call(input, "__no_matching_process__");
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await page.waitFor(() => !!document.querySelector(".a-busy-card .a-empty"));
    const emptyState = await page.eval(inspectTableScroll, ".a-busy-card .h-table");
    assert(emptyState.scrollWidth > emptyState.clientWidth, "Empty history table keeps horizontal scroll track when overflowing");
    report.history.empty = emptyState;
    await page.eval(() => {
      const input = document.querySelector(".a-busy-head .a-input");
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
      setter.call(input, "");
      input.dispatchEvent(new Event("input", { bubbles: true }));
      const momentBtn = [...document.querySelectorAll('.a-busy-head [role="radio"]')].find((el) => el.textContent?.trim() === "此刻");
      momentBtn?.click();
    });
    await page.waitFor(() => !!document.querySelector(".a-busy-card .h-table .a-tr"));

    // Services, Startup, and Connections at 640×480: frozen first column + synced header + horizontal scrollbar.
    for (const [id, selector] of [
      ["services", ".a-services"],
      ["startup", ".a-startup"],
      ["connections", ".a-connections"],
    ]) {
      await clickSelector(page, `[data-tour="nav-${id}"]`);
      await page.waitFor((sel) => {
        const b = document.querySelector(sel + " .a-tbody");
        return !!b && !!b.querySelector(".a-tr") && b.scrollWidth > b.clientWidth;
      }, selector);
      const before = await page.eval(inspectTableScroll, selector);
      assert(before.scrollWidth > before.clientWidth, `${id} overflows horizontally at 640×480`);
      await shiftWheelTable(page, selector, 400);
      await page.waitFor((sel) => {
        const b = document.querySelector(sel + " .a-tbody");
        return !!b && b.scrollLeft > 0;
      }, selector);
      const after = await page.eval(inspectTableScroll, selector);
      assert(after.scrolledAttr, `${id} marks data-scrolled once scrolled horizontally`);
      assert(Math.abs(after.headScrollLeft - after.bodyScrollLeft) < 1, `${id} header tracks body scrollLeft`);
      assert(Math.abs(after.firstHeadLeft - before.firstHeadLeft) < 1, `${id} first header stays frozen`);
      assert(Math.abs(after.firstCellLeft - before.firstCellLeft) < 1, `${id} first cell stays frozen`);
      assert(after.lastHeadLeft < before.lastHeadLeft - 10, `${id} trailing columns scroll left`);
      assert(Math.abs(after.lastHeadLeft - after.lastCellLeft) < 1.5, `${id} header and row cells align after scrolling`);
      await captureWindow(page, output, `narrow-${id}-640x480-scrolled.png`);
      report.lists[id] = { before, after };
    }

    // Ultra-narrow logical viewport (640×480 at 150% scale): History name column yields below 200 px.
    await zoomFromSettings(page, 150);
    await clickSelector(page, '[data-tour="nav-history"]');
    await page.waitFor(() => !!document.querySelector(".a-busy-card .h-table[data-overflow] .a-tr"));
    await revealHistoryTable(page);
    const zoomed = await page.eval(inspectTableScroll, ".a-busy-card .h-table");
    // Name cell includes the 6 px left inset, so logical width < 206 px means nameWidth < 200 px.
    assert(zoomed.firstHeadWidth >= 86 && zoomed.firstHeadWidth < 206, "Ultra-narrow history table yields frozen name width below 200px");
    report.history.zoomed150 = zoomed;

    // Reset zoom and widen window: History table exits overflow and resets scrollLeft to 0.
    await zoomFromSettings(page, 100);
    await clickSelector(page, '[data-tour="nav-history"]');
    await page.waitFor(() => !!document.querySelector(".a-busy-card .h-table .a-tr"));
    await revealHistoryTable(page);
    await shiftWheelTable(page, ".a-busy-card .h-table", 200);
    await page.waitFor(() => (document.querySelector(".a-busy-card .h-table .a-tbody")?.scrollLeft ?? 0) > 0);
    await resizeWindow(page, 1200, 600);
    await page.waitFor(() => {
      const t = document.querySelector(".a-busy-card .h-table");
      const h = t?.querySelector(".a-thead");
      const b = t?.querySelector(".a-tbody");
      return !!t && !t.hasAttribute("data-overflow") && !t.hasAttribute("data-scrolled") && h.scrollLeft === 0 && b.scrollLeft === 0;
    });
    report.history.widenedReset = await page.eval(inspectTableScroll, ".a-busy-card .h-table");

    // Dragged frozen first columns must yield when the window narrows (leaving
    // trailing columns visible and scrollable) and restore when widened again.
    report.draggedFirst = {};
    for (const [id, selector, edgeSelector] of [
      ["services", ".a-services", ".a-services .a-thead-row > .a-th:first-child .a-list-edge"],
      ["startup", ".a-startup", ".a-startup .a-thead-row > .a-th:first-child .a-list-edge"],
      ["connections", ".a-connections", ".a-connections .a-thead-row > .a-th:first-child .a-list-edge"],
      ["processes", ".a-ptable", ".a-ptable .a-thead-row > .a-col-name .a-col-edge"],
    ]) {
      await resizeWindow(page, 1600, 900);
      await clickSelector(page, `[data-tour="nav-${id}"]`);
      await page.waitFor((sel) => !!document.querySelector(sel + " .a-tbody > .a-tr"), selector);
      const beforeDrag = await page.eval(inspectTableScroll, selector);
      const grip = await page.eval((sel) => {
        const edge = document.querySelector(sel);
        const appWindow = document.querySelector(".a-window");
        if (!edge || !appWindow) return null;
        const bounds = edge.getBoundingClientRect();
        const scale = appWindow.getBoundingClientRect().width / appWindow.offsetWidth;
        return {
          x: bounds.left + bounds.width / 2,
          y: bounds.top + bounds.height / 2,
          scale,
        };
      }, edgeSelector);
      assert(grip, `Missing first-column resize handle for ${id}`);
      await dragPointer(page, { x: grip.x, y: grip.y }, { x: grip.x + 420 * grip.scale, y: grip.y });
      await page.waitFor(
        ({ sel, prev }) => {
          const head = document.querySelector(sel + " .a-thead-row > .a-th");
          const appWindow = document.querySelector(".a-window");
          if (!head || !appWindow) return false;
          const scale = appWindow.getBoundingClientRect().width / appWindow.offsetWidth;
          return head.getBoundingClientRect().width / scale > prev + 120;
        },
        { sel: selector, prev: beforeDrag.firstHeadWidth },
      );
      const dragged = await page.eval(inspectTableScroll, selector);
      assert(
        dragged.firstHeadWidth > 540,
        `${id} dragged first column should exceed narrow table width (got ${dragged.firstHeadWidth})`,
      );

      await resizeWindow(page, 640, 480);
      await page.waitFor((sel) => {
        const table = document.querySelector(sel);
        const body = table?.querySelector(".a-tbody");
        const head = table?.querySelector(".a-thead-row > .a-th");
        const appWindow = document.querySelector(".a-window");
        if (!body || !head || !appWindow) return false;
        const scale = appWindow.getBoundingClientRect().width / appWindow.offsetWidth;
        return head.getBoundingClientRect().width / scale <= Math.ceil(body.clientWidth * 0.55) + 2;
      }, selector);
      const narrowed = await page.eval(inspectTableScroll, selector);
      assert(
        narrowed.firstHeadWidth <= Math.ceil(narrowed.clientWidth * 0.55) + 2,
        `${id} frozen first column must stay within 55% cap at 640×480 (got ${narrowed.firstHeadWidth} of ${narrowed.clientWidth})`,
      );
      assert(
        narrowed.scrollWidth > narrowed.clientWidth,
        `${id} remains horizontally scrollable after narrowing with a dragged first column`,
      );
      await shiftWheelTable(page, selector, 360);
      await page.waitFor((sel) => (document.querySelector(sel + " .a-tbody")?.scrollLeft ?? 0) > 0, selector);
      const scrolled = await page.eval(inspectTableScroll, selector);
      assert(Math.abs(scrolled.firstHeadLeft - narrowed.firstHeadLeft) < 1, `${id} capped first header stays frozen while scrolling`);
      assert(scrolled.lastHeadLeft < narrowed.lastHeadLeft - 10, `${id} trailing columns remain scrollable after narrowing`);
      await captureWindow(page, output, `narrow-${id}-dragged-640x480.png`);

      await resizeWindow(page, 1600, 900);
      await page.waitFor(
        ({ sel, target }) => {
          const head = document.querySelector(sel + " .a-thead-row > .a-th");
          const appWindow = document.querySelector(".a-window");
          if (!head || !appWindow) return false;
          const scale = appWindow.getBoundingClientRect().width / appWindow.offsetWidth;
          return Math.abs(head.getBoundingClientRect().width / scale - target) <= 2.5;
        },
        { sel: selector, target: dragged.firstHeadWidth },
      );
      const restored = await page.eval(inspectTableScroll, selector);
      assert(
        Math.abs(restored.firstHeadWidth - dragged.firstHeadWidth) <= 2.5,
        `${id} restores dragged first-column width on widening (got ${restored.firstHeadWidth}, expected ${dragged.firstHeadWidth})`,
      );
      report.draggedFirst[id] = { beforeDrag, dragged, narrowed, scrolled, restored };
    }

    assert.deepEqual(page.consoleErrors, [], "Narrow table horizontal scroll checks complete without console errors");
    report.passed = true;
  } catch (error) {
    report.error = error.message;
  } finally {
    await page.close();
  }
  return report;
}
