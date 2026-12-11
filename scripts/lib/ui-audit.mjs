// Automatic UI checks and findings report for scripts/ui-shots.mjs and scripts/ui-steps.mjs:
// text audit severity and deduplication, four general guards (logs, unsettled steps, blank
// captures, menu viewport), allowlist matching and staleness, and annotated crop PNGs.
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pixels } from "./capture-pixels.mjs";
import { encodePng } from "./png.mjs";

export { encodePng };

export const TEXT_FINDING_KINDS = ["overflow", "clipped", "truncated"];
export const FINDING_KINDS = [...TEXT_FINDING_KINDS, "log", "unsettled", "blank", "menu"];
const MATCH_FIELDS = ["key", "text", "pattern", "window", "language", "step"];
const ALLOWED_ENTRY_KEYS = new Set(["kind", "reason", ...MATCH_FIELDS]);

export const INK_COLOR = [255, 0, 255]; // #FF00FF magenta
export const CLIP_COLOR = [0, 255, 255]; // #00FFFF cyan
export const CROP_PADDING = 24;
export const MAX_CROP_DIMENSION = 1600;

/**
 * Severity of a host `ui-text` finding: overflow and clipped are errors, and so is
 * truncation of an interface text as the catalog has it (`key`, not `filled`) outside a
 * table's cells. Truncation of data, of a template filled with data (`filled`: as long
 * as the data is) and of a cell (`role: "cell"`: as wide as the user makes its column)
 * is a note.
 */
export function severityOf(finding) {
  assert(finding && TEXT_FINDING_KINDS.includes(finding.kind), `unknown text finding kind: ${JSON.stringify(finding?.kind)}`);
  if (finding.kind === "overflow" || finding.kind === "clipped") return "error";
  const label = typeof finding.key === "string" && finding.key.length > 0 && finding.filled !== true;
  return label && finding.role !== "cell" ? "error" : "note";
}

const roundBox = (box) => box.map((n) => Math.round(n) || 0);

/**
 * Deduplicates `ui-text` findings across a run by window title + kind + text + key +
 * rounded ink, recording every capture in which each finding appeared.
 *
 * Each observation in `audits` is `{ event, capture?, mainCapture?, step? }`.
 */
export function collectTextFindings(audits) {
  const bySignature = new Map();
  for (const { event, capture = null, mainCapture = false, step } of audits) {
    if (!event || !Array.isArray(event.windows)) continue;
    for (const win of event.windows) {
      const title = win.title ?? "";
      const scale = Number.isFinite(win.scale) && win.scale > 0 ? win.scale : 1;
      for (const item of win.findings ?? []) {
        const ink = Array.isArray(item.ink) && item.ink.length === 4 ? item.ink : null;
        const signature = JSON.stringify([title, item.kind, item.text ?? "", item.key ?? null, ink ? roundBox(ink) : null]);
        let entry = bySignature.get(signature);
        if (!entry) {
          entry = {
            kind: item.kind,
            severity: severityOf(item),
            captures: [],
            ...(step !== undefined ? { firstStep: step } : {}),
            window: title,
            text: item.text ?? "",
            shown: item.shown ?? null,
            key: item.key ?? null,
            filled: item.filled === true,
            role: item.role ?? null,
            ink,
            clip: Array.isArray(item.clip) && item.clip.length === 4 ? item.clip : null,
            edges: Array.isArray(item.edges) ? item.edges : [],
            crop: null,
            cropSource: null,
          };
          bySignature.set(signature, entry);
        }
        if (capture && !entry.captures.includes(capture)) entry.captures.push(capture);
        if (!entry.cropSource && win.main === true && mainCapture && capture && ink) {
          entry.cropSource = { capture, scale };
        }
      }
    }
  }
  return [...bySignature.values()].map(({ firstStep, ...entry }) => {
    if (!entry.captures.length && firstStep !== undefined) return { ...entry, step: firstStep };
    return entry;
  });
}

/**
 * Guard 1 (logs): scans `argus.log` text (`<timestamp> <LEVEL> <message>`) and turns
 * every ERROR line into a `log` error finding and every WARN line into a note: the
 * warnings test instances write come from the machine's load (a sample or query over
 * its time budget) or its graphics driver, not from the step file.
 */
export function scanLogs(content) {
  if (!content) return [];
  const findings = [];
  for (const rawLine of String(content).split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line) continue;
    const match = /^(\S+)\s+(WARN|ERROR)\s+(.*)$/.exec(line);
    if (!match) continue;
    findings.push({
      kind: "log",
      severity: match[2] === "ERROR" ? "error" : "note",
      captures: [],
      window: null,
      text: match[3],
      line,
      shown: null,
      key: null,
      ink: null,
      clip: null,
      edges: null,
      crop: null,
    });
  }
  return findings;
}

/** Reads `logs/argus.log` if present and scans it for WARN and ERROR lines. */
export function scanLogFile(logPath) {
  if (!logPath || !existsSync(logPath)) return [];
  return scanLogs(readFileSync(logPath, "utf8"));
}

/**
 * Guard 2 (unsettled): under a fixture (`!live`), `start` in `unsettled` is a note
 * and every other unsettled step is an `unsettled` error. Ignored under live data.
 */
export function scanUnsettled(unsettled, { live = false } = {}) {
  if (live || !Array.isArray(unsettled)) return [];
  return unsettled.map((item) => {
    const name = String(item);
    if (name === "start") {
      return {
        kind: "unsettled",
        severity: "note",
        captures: [],
        window: null,
        text: "start",
        shown: null,
        key: null,
        ink: null,
        clip: null,
        edges: null,
        crop: null,
      };
    }
    const stepMatch = /^step-(\d+)$/.exec(name);
    return {
      kind: "unsettled",
      severity: "error",
      ...(stepMatch ? { step: Number(stepMatch[1]) } : { captures: [] }),
      window: null,
      text: name,
      shown: null,
      key: null,
      ink: null,
      clip: null,
      edges: null,
      crop: null,
    };
  });
}

function pixelKey(data, offset, channels) {
  if (channels === 3) return (data[offset] << 16) | (data[offset + 1] << 8) | data[offset + 2];
  return ((data[offset] << 24) | (data[offset + 1] << 16) | (data[offset + 2] << 8) | data[offset + 3]) >>> 0;
}

/**
 * How many pixels of a decoded RGB/RGBA image have the colour that covers more than half
 * of it (Boyer-Moore majority vote, no allocation), and the total; `dominantCount` is at
 * most half the total when no colour does, which is all the blank threshold needs.
 */
export function dominantColorStats({ width, height, channels, data }) {
  const total = width * height;
  if (total <= 0) return { dominantCount: 0, total: 0 };
  let candidate = 0;
  let votes = 0;
  for (let i = 0; i < total; i++) {
    const color = pixelKey(data, i * channels, channels);
    if (votes === 0) {
      candidate = color;
      votes = 1;
    } else if (color === candidate) {
      votes++;
    } else {
      votes--;
    }
  }
  let exact = 0;
  for (let i = 0; i < total; i++) {
    if (pixelKey(data, i * channels, channels) === candidate) exact++;
  }
  return { dominantCount: exact, total };
}

/** Whether 99.5% or more of a decoded image's pixels share the single most frequent colour. */
export function isBlankImage(image) {
  const { dominantCount, total } = dominantColorStats(image);
  return total > 0 && dominantCount * 1000 >= total * 995;
}

/**
 * Guard 3 (blank captures): checks window captures (`capture`, `captureFlyout`,
 * `captureWindow` PNGs; not crops, sheets or recording frames).
 */
export function scanBlankCaptures(captures, decode = pixels) {
  const findings = [];
  for (const { name, path } of captures) {
    if (!existsSync(path)) continue;
    if (isBlankImage(decode(path))) {
      findings.push({
        kind: "blank",
        severity: "error",
        captures: [name],
        window: null,
        text: name,
        shown: null,
        key: null,
        ink: null,
        clip: null,
        edges: null,
        crop: null,
      });
    }
  }
  return findings;
}

// Non-scrolling menus never attach GPUI's ScrollHandle (`src-gpui/src/frontend/menus.rs`),
// leaving its bounds at [0, 0, 0, 0] with `withinViewport: false`.
function isUntrackedScrollBox(scroll) {
  return scroll.left === 0 && scroll.top === 0 && scroll.right === 0 && scroll.bottom === 0;
}

/**
 * Guard 4 (menu viewport): checks `inspect: "menu"` answers when the menu is open.
 */
export function scanMenuInspections(inspections) {
  const findings = [];
  for (const { step, label, capture = null, event } of inspections) {
    const state = event?.state ?? event;
    if (state?.open !== true) continue;
    const menuBad = state.menuScroll?.withinViewport === false && !isUntrackedScrollBox(state.menuScroll);
    const submenuBad =
      state.submenu !== null &&
      state.submenuScroll?.withinViewport === false &&
      !isUntrackedScrollBox(state.submenuScroll);
    if (!menuBad && !submenuBad) continue;
    const which = menuBad && submenuBad ? "menuScroll and submenuScroll" : menuBad ? "menuScroll" : "submenuScroll";
    const where = label ?? event?.label ?? (step !== undefined ? `step-${step}` : "menu");
    findings.push({
      kind: "menu",
      severity: "error",
      ...(capture ? { captures: [capture] } : {}),
      ...(step !== undefined ? { step } : {}),
      window: null,
      text: `${where}: ${which} outside viewport`,
      shown: null,
      key: null,
      ink: null,
      clip: null,
      edges: null,
      crop: null,
    });
  }
  return findings;
}

/**
 * Validates `tools/window-probe/audit-allow.json`. Every entry requires `kind`,
 * a non-empty `reason`, and at least one selector field so a bare `{ kind }` entry
 * cannot silence every finding of that kind.
 */
export function parseAllowlist(raw, { stepFiles = null } = {}) {
  assert(raw && typeof raw === "object" && !Array.isArray(raw), "audit-allow.json must be an object");
  const knownFiles = stepFiles ? new Set(stepFiles) : null;
  const validated = {};
  for (const [scope, entries] of Object.entries(raw)) {
    assert(scope === "*" || /^[\w-]+$/.test(scope), `audit-allow.json: invalid key ${JSON.stringify(scope)}`);
    if (knownFiles && scope !== "*") {
      assert(knownFiles.has(scope), `audit-allow.json: ${scope} is not a step file`);
    }
    assert(Array.isArray(entries), `audit-allow.json [${scope}]: entries must be an array`);
    validated[scope] = entries.map((entry, index) => {
      const where = `audit-allow.json [${scope}][${index}]`;
      assert(entry && typeof entry === "object" && !Array.isArray(entry), `${where} must be an object`);
      for (const key of Object.keys(entry)) {
        assert(ALLOWED_ENTRY_KEYS.has(key), `${where}: unknown field ${JSON.stringify(key)}`);
      }
      assert(FINDING_KINDS.includes(entry.kind), `${where}: kind must be one of ${FINDING_KINDS.join(", ")}`);
      assert(typeof entry.reason === "string" && entry.reason.trim().length > 0, `${where}: reason is required`);
      if ("key" in entry) assert(typeof entry.key === "string" && entry.key.length > 0, `${where}: key must be a non-empty string`);
      if ("text" in entry) assert(typeof entry.text === "string" && entry.text.length > 0, `${where}: text must be a non-empty string`);
      if ("pattern" in entry) {
        assert(typeof entry.pattern === "string" && entry.pattern.length > 0, `${where}: pattern must be a non-empty regex`);
        new RegExp(entry.pattern);
      }
      if ("window" in entry) assert(typeof entry.window === "string" && entry.window.length > 0, `${where}: window must be a non-empty string`);
      if ("language" in entry) assert(typeof entry.language === "string" && entry.language.length > 0, `${where}: language must be a non-empty locale tag`);
      if ("step" in entry) assert(Number.isInteger(entry.step) && entry.step > 0, `${where}: step must be a positive integer`);
      const selectors = MATCH_FIELDS.filter((field) => field in entry);
      assert(selectors.length > 0, `${where}: empty match is not allowed; specify at least one of ${MATCH_FIELDS.join(", ")}`);
      return { ...entry };
    });
  }
  return validated;
}

/** Loads and validates `audit-allow.json`; returns `{}` when the file does not exist. */
export function loadAllowlist(path = "tools/window-probe/audit-allow.json", options) {
  if (!existsSync(path)) return {};
  return parseAllowlist(JSON.parse(readFileSync(path, "utf8")), options);
}

/** Whether a single allowlist entry matches `finding` for `language`. */
export function matchesAllowEntry(finding, entry, language = "zh-CN") {
  if (entry.kind !== finding.kind) return false;
  if (entry.language !== undefined && entry.language !== language) return false;
  if (entry.key !== undefined && (finding.key ?? null) !== entry.key) return false;
  if (entry.text !== undefined) {
    const matchesText = finding.text === entry.text || (finding.kind === "log" && finding.line === entry.text);
    if (!matchesText) return false;
  }
  if (entry.pattern !== undefined) {
    const regex = new RegExp(entry.pattern);
    const matchesPattern = regex.test(finding.text ?? "") || (finding.kind === "log" && finding.line != null && regex.test(finding.line));
    if (!matchesPattern) return false;
  }
  if (entry.window !== undefined && !(typeof finding.window === "string" && finding.window.includes(entry.window))) {
    return false;
  }
  if (entry.step !== undefined && finding.step !== entry.step) return false;
  return true;
}

const entryAppliesToRun = (entry, language, audit) =>
  (entry.language === undefined || entry.language === language) &&
  (audit === "on" || !TEXT_FINDING_KINDS.includes(entry.kind));

/**
 * Partitions findings into `errors`, `allowed`, and `notes`, and checks file-scoped
 * allowlist entries under `stepFile` for staleness (`*` entries are checked only by
 * `ui-steps.mjs` across a full suite run).
 */
export function applyAllowlist(findings, allowlist = {}, { stepFile = "", language = "zh-CN", audit = "on" } = {}) {
  const fileEntries = allowlist[stepFile] ?? [];
  const starEntries = allowlist["*"] ?? [];
  const matchedFile = new Set();
  const errors = [];
  const allowed = [];
  const notes = [];

  for (const finding of findings) {
    if (finding.severity === "note") {
      notes.push(finding);
      continue;
    }
    let reason = null;
    fileEntries.forEach((entry, index) => {
      if (matchesAllowEntry(finding, entry, language)) {
        matchedFile.add(index);
        reason ??= entry.reason;
      }
    });
    for (const entry of starEntries) {
      if (matchesAllowEntry(finding, entry, language)) {
        reason ??= entry.reason;
      }
    }
    if (reason !== null) allowed.push({ ...finding, severity: "allowed", reason });
    else errors.push(finding);
  }

  const stale = [];
  fileEntries.forEach((entry, index) => {
    if (!matchedFile.has(index) && entryAppliesToRun(entry, language, audit)) {
      stale.push({ scope: stepFile, ...entry });
    }
  });

  return { errors, allowed, notes, stale, audit };
}

/**
 * Checks `*` entries in `audit-allow.json` after a full `ui-steps.mjs` run (no step names
 * given). `reports` are the per-file `findings.json` objects (and optional `logLines`).
 */
export function staleGlobalAllowEntries(allowlist = {}, reports = [], { language = "zh-CN" } = {}) {
  const starEntries = allowlist["*"] ?? [];
  if (!starEntries.length || !reports.length) return [];
  const anyAuditOn = reports.some((report) => report.audit === "on");
  const audit = anyAuditOn ? "on" : "off";
  const candidates = reports.flatMap((report) => [...(report.allowed ?? []), ...(report.logs ?? [])]);
  return starEntries
    .filter((entry) => entryAppliesToRun(entry, language, audit))
    .filter((entry) => !candidates.some((finding) => matchesAllowEntry(finding, entry, language)))
    .map((entry) => ({ scope: "*", ...entry }));
}

/**
 * Converts a logical client-area box `[x, y, width, height]` to image device pixels
 * `[x, y, width, height]`, accounting for the 1-device-pixel window border around main
 * window captures (`image = round(logical * scale) + 1`).
 */
export function logicalToImageRect([x, y, width, height], scale = 1) {
  const left = Math.round(x * scale) + 1;
  const top = Math.round(y * scale) + 1;
  const right = Math.round((x + width) * scale) + 1;
  const bottom = Math.round((y + height) * scale) + 1;
  return [left, top, Math.max(1, right - left), Math.max(1, bottom - top)];
}

/** Nearest-neighbour zoom factor: 4x, falling back to 2x or 1x when width or height exceeds 1600. */
export function chooseCropZoom(width, height, maxDimension = MAX_CROP_DIMENSION) {
  for (const zoom of [4, 2]) {
    if (width * zoom <= maxDimension && height * zoom <= maxDimension) return zoom;
  }
  return 1;
}

function setPixel(data, width, channels, x, y, [r, g, b]) {
  const at = (y * width + x) * channels;
  data[at] = r;
  data[at + 1] = g;
  data[at + 2] = b;
  if (channels === 4) data[at + 3] = 255;
}

function drawBoxOutline(image, [rx, ry, rw, rh], [cropX, cropY], zoom, rgb) {
  const x0 = (rx - cropX) * zoom;
  const y0 = (ry - cropY) * zoom;
  const x1 = (rx + rw - cropX) * zoom - 1;
  const y1 = (ry + rh - cropY) * zoom - 1;
  if (x1 >= 0 && x0 < image.width) {
    const xs = Math.max(0, x0);
    const xe = Math.min(image.width - 1, x1);
    if (y0 >= 0 && y0 < image.height) for (let x = xs; x <= xe; x++) setPixel(image.data, image.width, image.channels, x, y0, rgb);
    if (y1 >= 0 && y1 < image.height) for (let x = xs; x <= xe; x++) setPixel(image.data, image.width, image.channels, x, y1, rgb);
  }
  if (y1 >= 0 && y0 < image.height) {
    const ys = Math.max(0, y0);
    const ye = Math.min(image.height - 1, y1);
    if (x0 >= 0 && x0 < image.width) for (let y = ys; y <= ye; y++) setPixel(image.data, image.width, image.channels, x0, y, rgb);
    if (x1 >= 0 && x1 < image.width) for (let y = ys; y <= ye; y++) setPixel(image.data, image.width, image.channels, x1, y, rgb);
  }
}

/**
 * Crops `ink` with `padding` device pixels on each side from a decoded main-window capture,
 * nearest-neighbour upscales by 4x (or 2x / 1x above 1600 px), and draws 1-magnified-pixel
 * outlines around `clip` (cyan #00FFFF, if any) and `ink` (magenta #FF00FF).
 */
export function cropFindingImage(source, { ink, clip = null, scale = 1, padding = CROP_PADDING }) {
  const inkRect = logicalToImageRect(ink, scale);
  const [ix, iy, iw, ih] = inkRect;
  const cropX = Math.max(0, Math.min(source.width - 1, ix - padding));
  const cropY = Math.max(0, Math.min(source.height - 1, iy - padding));
  const cropRight = Math.min(source.width, Math.max(cropX + 1, ix + iw + padding));
  const cropBottom = Math.min(source.height, Math.max(cropY + 1, iy + ih + padding));
  const cropW = cropRight - cropX;
  const cropH = cropBottom - cropY;
  const zoom = chooseCropZoom(cropW, cropH);

  const width = cropW * zoom;
  const height = cropH * zoom;
  const channels = source.channels;
  const data = Buffer.alloc(width * height * channels);

  for (let dy = 0; dy < height; dy++) {
    const sy = cropY + Math.floor(dy / zoom);
    for (let dx = 0; dx < width; dx++) {
      const sx = cropX + Math.floor(dx / zoom);
      const from = (sy * source.width + sx) * channels;
      const to = (dy * width + dx) * channels;
      for (let c = 0; c < channels; c++) data[to + c] = source.data[from + c];
    }
  }

  const out = { width, height, channels, data };
  const clipRect = clip ? logicalToImageRect(clip, scale) : null;
  if (clipRect) drawBoxOutline(out, clipRect, [cropX, cropY], zoom, CLIP_COLOR);
  drawBoxOutline(out, inkRect, [cropX, cropY], zoom, INK_COLOR);
  return { ...out, zoom, cropRegion: [cropX, cropY, cropW, cropH], inkRect, clipRect };
}

/**
 * Writes annotated crop PNGs to `<outputDir>/findings/<seq>-<capture>-<kind>.png`
 * for every error and allowed finding from a main-window `capture` that carries `ink`.
 */
export function writeFindingCrops(report, outputDir, decode = pixels) {
  const decoded = new Map();
  const load = (capture) => {
    if (!decoded.has(capture)) {
      const path = join(outputDir, `${capture}.png`);
      decoded.set(capture, existsSync(path) ? decode(path) : null);
    }
    return decoded.get(capture);
  };
  let sequence = 0;
  for (const list of [report.errors, report.allowed]) {
    for (const finding of list) {
      if (!finding.cropSource || !Array.isArray(finding.ink)) continue;
      const image = load(finding.cropSource.capture);
      if (!image) continue;
      sequence++;
      const relative = `findings/${sequence}-${finding.cropSource.capture}-${finding.kind}.png`;
      const cropped = cropFindingImage(image, {
        ink: finding.ink,
        clip: finding.clip,
        scale: finding.cropSource.scale,
      });
      mkdirSync(join(outputDir, "findings"), { recursive: true });
      writeFileSync(join(outputDir, relative), encodePng(cropped));
      finding.crop = relative;
    }
  }
}

/** Strips internal bookkeeping fields before serializing a finding to `findings.json`. */
export function toPublicFinding(finding) {
  const record = {
    kind: finding.kind,
    severity: finding.severity,
  };
  if (Array.isArray(finding.captures) && finding.captures.length > 0) {
    record.captures = finding.captures;
    if (finding.step !== undefined) record.step = finding.step;
  } else if (finding.step !== undefined) {
    record.step = finding.step;
  } else {
    record.captures = [];
  }
  record.window = finding.window ?? null;
  record.text = finding.text ?? null;
  record.shown = finding.shown ?? null;
  record.key = finding.key ?? null;
  if (finding.filled) record.filled = true;
  if (finding.role) record.role = finding.role;
  record.ink = finding.ink ?? null;
  record.clip = finding.clip ?? null;
  record.edges = finding.edges ?? null;
  record.crop = finding.crop ?? null;
  if (finding.severity === "allowed" && finding.reason) record.reason = finding.reason;
  return record;
}

/** Serializes a report (`{ errors, allowed, notes, stale, audit }`) for `findings.json`. */
export function serializeFindingsReport(report) {
  return {
    errors: report.errors.map(toPublicFinding),
    allowed: report.allowed.map(toPublicFinding),
    notes: report.notes.map(toPublicFinding),
    stale: report.stale,
    audit: report.audit,
  };
}

/** Summary object placed under `results.json`'s `findings` field. */
export function findingsSummary(report, file = "findings.json") {
  return {
    errors: report.errors.length,
    allowed: report.allowed.length,
    notes: report.notes.length,
    stale: report.stale.length,
    audit: report.audit,
    file,
  };
}

/** Single-line failure text for an unexempted error finding (kind, capture, first 40 chars, key). */
export function formatFindingFailure(finding) {
  const where = finding.captures?.length
    ? finding.captures.join(",")
    : finding.step !== undefined
      ? `step-${finding.step}`
      : "-";
  const singleLine = String(finding.text ?? "").replace(/[\r\n]+/g, " ");
  const preview = [...singleLine].slice(0, 40).join("");
  const keyPart = finding.key ? ` [${finding.key}]` : "";
  return `finding ${finding.kind} (${where})${keyPart}: ${JSON.stringify(preview)}`;
}

/** Single-line failure text for a stale allowlist entry that matched nothing. */
export function formatStaleAllowFailure(entry) {
  const selectors = MATCH_FIELDS.filter((field) => field in entry)
    .map((field) => `${field}=${JSON.stringify(entry[field])}`)
    .join(" ");
  return `audit-allow.json [${entry.scope}]: stale ${entry.kind} entry (${selectors}) matched nothing; remove it`;
}
