import assert from "node:assert/strict";
import { mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { pixels } from "../lib/capture-pixels.mjs";
import {
  CLIP_COLOR,
  INK_COLOR,
  applyAllowlist,
  chooseCropZoom,
  collectTextFindings,
  cropFindingImage,
  encodePng,
  findingsSummary,
  formatFindingFailure,
  formatStaleAllowFailure,
  isBlankImage,
  loadAllowlist,
  logicalToImageRect,
  matchesAllowEntry,
  parseAllowlist,
  scanBlankCaptures,
  scanLogs,
  scanMenuInspections,
  scanUnsettled,
  serializeFindingsReport,
  severityOf,
  staleGlobalAllowEntries,
  writeFindingCrops,
} from "../lib/ui-audit.mjs";

const root = join(import.meta.dirname, "..", "..");

function makeSolidImage(width, height, color, channels = 4) {
  const data = Buffer.alloc(width * height * channels);
  for (let i = 0; i < width * height; i++) {
    for (let c = 0; c < channels; c++) data[i * channels + c] = color[c];
  }
  return { width, height, channels, data };
}

function readRgb(image, x, y) {
  const at = (y * image.width + x) * image.channels;
  return [image.data[at], image.data[at + 1], image.data[at + 2]];
}

test("severity: overflow, clipped and truncated interface text are errors; truncated data, filled templates and cells are notes", () => {
  assert.equal(severityOf({ kind: "overflow", key: null }), "error");
  assert.equal(severityOf({ kind: "overflow", key: "settings.language" }), "error");
  assert.equal(severityOf({ kind: "clipped", key: null }), "error");
  assert.equal(severityOf({ kind: "clipped", key: "nav.processes" }), "error");
  assert.equal(severityOf({ kind: "truncated", key: "settings.language" }), "error");
  assert.equal(severityOf({ kind: "truncated", key: null }), "note");
  assert.equal(severityOf({ kind: "truncated", key: "" }), "note");
  // A template filled with data, and a table's cell, are as long as the data and the column.
  assert.equal(severityOf({ kind: "truncated", key: "processes.vitals.netRates", filled: true }), "note");
  assert.equal(severityOf({ kind: "truncated", key: "startup.location.userFolder", role: "cell" }), "note");
  assert.equal(severityOf({ kind: "clipped", key: "startup.location.userFolder", role: "cell" }), "error");
  assert.throws(() => severityOf({ kind: "unknown" }), /unknown text finding kind/);
});

test("deduplication collapses same window + kind + text + key + rounded ink and tracks captures", () => {
  const makeEvent = (label, ink, extraFindings = []) => ({
    event: "ui-text",
    label,
    windows: [
      {
        main: true,
        title: "Argus",
        scale: 1.25,
        size: [1240, 860],
        texts: 200,
        findings: [
          {
            kind: "truncated",
            text: "界面语言与区域格式",
            shown: "界面语言…",
            key: "settings.language",
            bounds: [20, 40, 80, 18],
            ink,
            clip: null,
            edges: ["right"],
          },
          ...extraFindings,
        ],
      },
    ],
  });

  const findings = collectTextFindings([
    // First seen on an audit:true step with no capture, then on a flyout, then on two main captures.
    { event: makeEvent("step-1", [20.2, 40.4, 80.1, 17.9]), capture: null, mainCapture: false, step: 1 },
    { event: makeEvent("flyout", [19.8, 39.6, 80.4, 18.2]), capture: "flyout", mainCapture: false, step: 2 },
    {
      event: makeEvent("settings-a", [20.1, 40.0, 80.0, 18.0], [
        {
          kind: "truncated",
          text: "C:\\Program Files\\Contoso\\LongServiceName.exe",
          shown: "C:\\Program Files\\Contoso…",
          key: null,
          bounds: [100, 120, 160, 18],
          ink: [100, 120, 160, 18],
          clip: null,
          edges: ["right"],
        },
      ]),
      capture: "settings-a",
      mainCapture: true,
      step: 3,
    },
    {
      // Shifted by 10 px vertically: distinct rounded ink, must be kept separate.
      event: makeEvent("settings-b", [20.1, 50.0, 80.0, 18.0]),
      capture: "settings-b",
      mainCapture: true,
      step: 4,
    },
  ]);

  assert.equal(findings.length, 3);
  assert.equal(findings[0].severity, "error");
  assert.deepEqual(findings[0].captures, ["flyout", "settings-a"]);
  assert.deepEqual(findings[0].cropSource, { capture: "settings-a", scale: 1.25 });
  assert.equal(findings[1].severity, "note");
  assert.deepEqual(findings[1].captures, ["settings-a"]);
  assert.deepEqual(findings[2].captures, ["settings-b"]);
});

test("allowlist validation rejects empty matches and validates repository audit-allow.json", () => {
  assert.throws(() => parseAllowlist([]), /must be an object/);
  assert.throws(() => parseAllowlist({ a: [{ kind: "truncated", reason: "no selector" }] }), /empty match/);
  assert.throws(() => parseAllowlist({ a: [{ kind: "truncated", key: "k", reason: "   " }] }), /reason is required/);
  assert.throws(() => parseAllowlist({ a: [{ kind: "bad", key: "k", reason: "why" }] }), /kind must be one of/);
  assert.throws(() => parseAllowlist({ a: [{ kind: "log", pattern: "[unclosed", reason: "why" }] }), /Invalid regular expression/);
  assert.throws(() => parseAllowlist({ a: [{ kind: "unsettled", step: 0, reason: "why" }] }), /positive integer/);
  assert.throws(() => parseAllowlist({ a: [{ kind: "truncated", key: "k", extra: 1, reason: "why" }] }), /unknown field/);
  assert.throws(
    () => parseAllowlist({ missing: [{ kind: "truncated", key: "k", reason: "why" }] }, { stepFiles: ["existing"] }),
    /not a step file/,
  );

  assert.deepEqual(loadAllowlist(join(root, "tools/window-probe/non-existent-allow.json")), {});
  const stepFiles = readdirSync(join(root, "tools/window-probe/steps"))
    .filter((f) => f.endsWith(".json"))
    .map((f) => f.slice(0, -5));
  const repoAllowlist = loadAllowlist(join(root, "tools/window-probe/audit-allow.json"), { stepFiles });
  assert.equal(typeof repoAllowlist, "object");
});

test("allowlist matching checks every selector field and downgrades matched errors to allowed", () => {
  const truncatedDe = {
    kind: "truncated",
    severity: "error",
    captures: ["page"],
    window: "Argus - Settings",
    text: "Hintergrundaktualisierung",
    key: "settings.refresh",
  };
  assert.equal(
    matchesAllowEntry(
      truncatedDe,
      {
        kind: "truncated",
        key: "settings.refresh",
        text: "Hintergrundaktualisierung",
        pattern: "^Hintergrund",
        window: "Settings",
        language: "de-DE",
        reason: "German label under narrow width",
      },
      "de-DE",
    ),
    true,
  );
  assert.equal(matchesAllowEntry(truncatedDe, { kind: "truncated", key: "settings.refresh", language: "de-DE", reason: "r" }, "zh-CN"), false);
  assert.equal(matchesAllowEntry(truncatedDe, { kind: "truncated", key: "other", reason: "r" }, "de-DE"), false);
  assert.equal(matchesAllowEntry(truncatedDe, { kind: "truncated", text: "Other", reason: "r" }, "de-DE"), false);
  assert.equal(matchesAllowEntry(truncatedDe, { kind: "truncated", window: "Monitor", reason: "r" }, "de-DE"), false);
  assert.equal(matchesAllowEntry(truncatedDe, { kind: "clipped", key: "settings.refresh", reason: "r" }, "de-DE"), false);

  const unsettledFour = { kind: "unsettled", severity: "error", step: 4, text: "step-4" };
  assert.equal(matchesAllowEntry(unsettledFour, { kind: "unsettled", step: 4, reason: "heavy step" }), true);
  assert.equal(matchesAllowEntry(unsettledFour, { kind: "unsettled", step: 5, reason: "heavy step" }), false);

  const [logWarn] = scanLogs("2026-12-11T08:00:00.000+08:00 ERROR DirectX renderer creation failed: fallback");
  assert.equal(matchesAllowEntry(logWarn, { kind: "log", pattern: "DirectX renderer creation failed", reason: "software CI" }), true);
  assert.equal(matchesAllowEntry(logWarn, { kind: "log", pattern: "\\bERROR\\b.*DirectX", reason: "matches full log line" }), true);
});

test("staleness: file-level entries fail when unmatched in applicable language; * entries checked globally", () => {
  const allowlist = parseAllowlist({
    "*": [
      { kind: "log", pattern: "DirectX renderer", reason: "CI software adapter" },
      { kind: "log", pattern: "Never happens", reason: "obsolete global entry" },
      { kind: "truncated", key: "de.only", language: "de-DE", reason: "German only" },
    ],
    "header-menu": [
      { kind: "truncated", key: "menu.header", reason: "narrow column test" },
      { kind: "clipped", text: "Already fixed", reason: "obsolete file entry" },
      { kind: "truncated", key: "menu.de", language: "de-DE", reason: "other locale" },
    ],
  });

  const findings = [
    { kind: "truncated", severity: "error", captures: ["open"], window: "Argus", text: "列标题", key: "menu.header" },
    { kind: "truncated", severity: "note", captures: ["open"], window: "Argus", text: "long-process.exe", key: null },
    ...scanLogs("2026-12-11T08:00:00.000Z ERROR DirectX renderer fallback"),
  ];

  const report = applyAllowlist(findings, allowlist, { stepFile: "header-menu", language: "zh-CN", audit: "on" });
  assert.equal(report.errors.length, 0);
  assert.equal(report.allowed.length, 2);
  assert.equal(report.notes.length, 1);
  // Only the zh-CN applicable unmatched entry of `header-menu` is stale here; `*` is not checked per file.
  assert.equal(report.stale.length, 1);
  assert.equal(report.stale[0].scope, "header-menu");
  assert.equal(report.stale[0].text, "Already fixed");
  assert.match(formatStaleAllowFailure(report.stale[0]), /stale clipped entry/);

  // When text audit did not run (`off` or `unsupported`), text allowlist entries are not falsely marked stale.
  const auditOffReport = applyAllowlist([], allowlist, { stepFile: "header-menu", language: "zh-CN", audit: "unsupported" });
  assert.deepEqual(auditOffReport.stale, []);

  // Across a full suite run, `*` entries that never matched in any file (for this language) are stale.
  const serialized = serializeFindingsReport(report);
  const otherFileReport = serializeFindingsReport(applyAllowlist([], allowlist, { stepFile: "about-links", language: "zh-CN", audit: "on" }));
  const globalStale = staleGlobalAllowEntries(allowlist, [serialized, otherFileReport], { language: "zh-CN" });
  assert.equal(globalStale.length, 1);
  assert.equal(globalStale[0].scope, "*");
  assert.equal(globalStale[0].pattern, "Never happens");
});

test("guards: logs, unsettled steps, blank captures, and menu viewport", () => {
  // 1. Logs
  const logs = scanLogs(
    [
      "2026-12-11T08:00:00.001+08:00 INFO startup complete",
      "2026-12-11T08:00:01.050+08:00 WARN slow shader cache",
      "2026-12-11T08:00:02.100+08:00 ERROR pipe disconnected",
    ].join("\n"),
  );
  assert.deepEqual(
    logs.map((f) => [f.kind, f.severity, f.text]),
    [
      ["log", "note", "slow shader cache"],
      ["log", "error", "pipe disconnected"],
    ],
  );

  // 2. Unsettled
  assert.deepEqual(scanUnsettled(["start", "step-4"], { live: true }), []);
  const unsettled = scanUnsettled(["start", "step-4"], { live: false });
  assert.deepEqual(
    unsettled.map((f) => ({ kind: f.kind, severity: f.severity, step: f.step, text: f.text })),
    [
      { kind: "unsettled", severity: "note", step: undefined, text: "start" },
      { kind: "unsettled", severity: "error", step: 4, text: "step-4" },
    ],
  );

  // 3. Blank captures (99.5% threshold)
  const makeThresholdImage = (sameCount) => {
    const img = makeSolidImage(100, 10, [24, 24, 27, 255], 4); // 1000 pixels
    for (let i = sameCount; i < 1000; i++) {
      img.data[i * 4] = (i & 255) || 1;
      img.data[i * 4 + 1] = 200;
    }
    return img;
  };
  assert.equal(isBlankImage(makeThresholdImage(995)), true);
  assert.equal(isBlankImage(makeThresholdImage(994)), false);

  const dir = mkdtempSync(join(tmpdir(), "argus-ui-audit-blank-"));
  try {
    const blankPath = join(dir, "blank.png");
    const drawnPath = join(dir, "drawn.png");
    writeFileSync(blankPath, encodePng(makeThresholdImage(996)));
    writeFileSync(drawnPath, encodePng(makeThresholdImage(700)));
    const blankFindings = scanBlankCaptures([
      { name: "blank", path: blankPath },
      { name: "drawn", path: drawnPath },
    ]);
    assert.equal(blankFindings.length, 1);
    assert.equal(blankFindings[0].kind, "blank");
    assert.deepEqual(blankFindings[0].captures, ["blank"]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }

  // 4. Menu viewport
  const menuFindings = scanMenuInspections([
    // Closed menu: ignored.
    { step: 1, label: "closed", event: { event: "ui-menu", state: { open: false } } },
    // Ordinary non-scrolling menu: ScrollHandle stays untracked at [0, 0, 0, 0], submenu is null.
    {
      step: 2,
      label: "ordinary",
      event: {
        event: "ui-menu",
        state: {
          open: true,
          submenu: null,
          menuScroll: { withinViewport: false, left: 0, top: 0, right: 0, bottom: 0, offsetY: 0, maxY: 0 },
          submenuScroll: { withinViewport: false, left: 0, top: 0, right: 0, bottom: 0, offsetY: 0, maxY: 0 },
        },
      },
    },
    // Scrollable submenu overflowing viewport: caught!
    {
      step: 3,
      label: "overflow-sub",
      capture: "sub-shot",
      event: {
        event: "ui-menu",
        state: {
          open: true,
          submenu: 4,
          menuScroll: { withinViewport: true, left: 8, top: 8, right: 200, bottom: 300, offsetY: 0, maxY: 80 },
          submenuScroll: { withinViewport: false, left: 196, top: 20, right: 380, bottom: 300, offsetY: 0, maxY: 40 },
        },
      },
    },
  ]);
  assert.equal(menuFindings.length, 1);
  assert.equal(menuFindings[0].kind, "menu");
  assert.equal(menuFindings[0].step, 3);
  assert.deepEqual(menuFindings[0].captures, ["sub-shot"]);
  assert.match(menuFindings[0].text, /submenuScroll outside viewport/);
});

test("coordinate conversion accounts for scale (1 and 1.25) and 1px window border", () => {
  assert.deepEqual(logicalToImageRect([10, 20, 100, 18], 1), [11, 21, 100, 18]);
  assert.deepEqual(logicalToImageRect([10, 20, 100, 18], 1.25), [14, 26, 125, 23]);
  assert.equal(chooseCropZoom(200, 100), 4);
  assert.equal(chooseCropZoom(401, 100), 2);
  assert.equal(chooseCropZoom(801, 100), 1);
});

test("PNG encoder round-trips RGB and RGBA images through capture-pixels decoder", () => {
  const dir = mkdtempSync(join(tmpdir(), "argus-ui-audit-png-"));
  try {
    for (const channels of [3, 4]) {
      const width = 17;
      const height = 11;
      const data = Buffer.alloc(width * height * channels);
      for (let i = 0; i < data.length; i++) data[i] = (i * 73 + 19) & 255;
      const file = join(dir, `sample-${channels}.png`);
      writeFileSync(file, encodePng({ width, height, channels, data }));
      const decoded = pixels(file);
      assert.equal(decoded.width, width);
      assert.equal(decoded.height, height);
      assert.equal(decoded.channels, channels);
      assert.deepEqual(decoded.data, data);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("cropping pads by 24px, upscales nearest-neighbour, and draws 1px ink (#FF00FF) and clip (#00FFFF) boxes", () => {
  const source = makeSolidImage(200, 160, [30, 32, 36, 255], 4);
  // Paint one distinct pixel at the logical ink top-left (logical [40, 50] -> image [41, 51] at scale 1).
  const insideAt = (51 * source.width + 41) * 4;
  source.data[insideAt] = 200;
  source.data[insideAt + 1] = 210;
  source.data[insideAt + 2] = 220;

  // Logical ink [40, 50, 30, 10] -> image [41, 51, 30, 10]; logical clip [40, 50, 20, 10] -> image [41, 51, 20, 10].
  const cropped = cropFindingImage(source, {
    ink: [40, 50, 30, 10],
    clip: [40, 50, 20, 10],
    scale: 1,
  });
  assert.equal(cropped.zoom, 4);
  // Padded region: [41 - 24, 51 - 24, 30 + 48, 10 + 48] = [17, 27, 78, 58].
  assert.deepEqual(cropped.cropRegion, [17, 27, 78, 58]);
  assert.equal(cropped.width, 78 * 4);
  assert.equal(cropped.height, 58 * 4);

  // In magnified space, ink sits at x0 = 24*4 = 96 .. x1 = (24+30)*4 - 1 = 215, y0 = 96 .. y1 = (24+10)*4 - 1 = 135.
  assert.deepEqual(readRgb(cropped, 96, 96), INK_COLOR);
  assert.deepEqual(readRgb(cropped, 215, 96), INK_COLOR);
  assert.deepEqual(readRgb(cropped, 96, 135), INK_COLOR);
  assert.deepEqual(readRgb(cropped, 215, 135), INK_COLOR);
  // 1 magnified pixel inside top-left corner still shows the 4x magnified source pixel [200, 210, 220].
  assert.deepEqual(readRgb(cropped, 97, 97), [200, 210, 220]);
  // 1 magnified pixel outside top-left corner shows the background [30, 32, 36].
  assert.deepEqual(readRgb(cropped, 95, 96), [30, 32, 36]);

  // Clip right edge is at x = (24 + 20)*4 - 1 = 175: cyan #00FFFF inside ink's vertical span (y = 97..134).
  assert.deepEqual(readRgb(cropped, 175, 110), CLIP_COLOR);
  assert.deepEqual(readRgb(cropped, 174, 110), [30, 32, 36]);

  // End-to-end writeFindingCrops writes only main-window capture errors/allowed, not notes or non-main windows.
  const dir = mkdtempSync(join(tmpdir(), "argus-ui-audit-crops-"));
  try {
    writeFileSync(join(dir, "main-shot.png"), encodePng(source));
    const collected = collectTextFindings([
      {
        capture: "main-shot",
        mainCapture: true,
        step: 1,
        event: {
          event: "ui-text",
          label: "main-shot",
          windows: [
            {
              main: true,
              title: "Argus",
              scale: 1,
              size: [200, 160],
              texts: 10,
              findings: [
                { kind: "clipped", text: "设置项名称过长", shown: null, key: "settings.item", bounds: [40, 50, 20, 10], ink: [40, 50, 30, 10], clip: [40, 50, 20, 10], edges: ["right"] },
                { kind: "truncated", text: "data.exe", shown: "da…", key: null, bounds: [10, 10, 20, 10], ink: [10, 10, 20, 10], clip: null, edges: ["right"] },
              ],
            },
            {
              main: false,
              title: "桌面监控",
              scale: 1,
              size: [180, 120],
              texts: 5,
              findings: [
                { kind: "overflow", text: "CPU", shown: null, key: "cpu", bounds: [4, 4, 10, 10], ink: [4, 4, 20, 10], clip: null, edges: ["right"] },
              ],
            },
          ],
        },
      },
    ]);
    const report = applyAllowlist(collected, {}, { stepFile: "sample", language: "zh-CN", audit: "on" });
    writeFindingCrops(report, dir);
    const serialized = serializeFindingsReport(report);
    assert.equal(serialized.errors[0].crop, "findings/1-main-shot-clipped.png");
    assert.equal(serialized.errors[1].crop, null, "non-main window findings are recorded without cropping");
    assert.equal(serialized.notes[0].crop, null, "notes are not cropped");
    const decodedCrop = pixels(join(dir, serialized.errors[0].crop));
    assert.equal(decodedCrop.width, 78 * 4);
    assert.deepEqual(findingsSummary(report), { errors: 2, allowed: 0, notes: 1, stale: 0, audit: "on", file: "findings.json" });
    assert.match(formatFindingFailure(serialized.errors[0]), /finding clipped \(main-shot\) \[settings\.item\]: "设置项名称过长"/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
