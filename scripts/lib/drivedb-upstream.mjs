// smartmontools' drive database: its entries, what changed between two states of
// it, and the USB-NVMe bridges that Argus does not carry
// (scripts/drivedb-upstream.mjs). Pure, so that it can be tested without the
// network.
//
// The parser accepts only the form it knows and throws on anything else: an
// entry skipped in silence would read as "no difference".
import { t } from "./console-language.mjs";

export const SOURCE = { repo: "smartmontools/smartmontools", path: "drivedb/drivedb.h" };

function unexpected(zh, en) {
  return new Error(t(`上游格式已变化，无法解析：${zh}`, `the upstream format changed: ${en}`));
}

const FIELDS = ["name", "model", "firmware", "warning", "presets"];
const ESCAPES = { "\\": "\\", '"': '"', n: "\n" };

/** The entries in their order, which decides between two that match, each with its line. */
export function parseDrivedb(text) {
  const token = /(\s+|\/\/[^\n]*|\/\*[\s\S]*?\*\/)|"((?:\\.|[^"\\\n])*)"|([{},])/y;
  const entries = [];
  let line = 1;
  let entry = null;
  let field = null;
  while (token.lastIndex < text.length) {
    const at = token.lastIndex;
    const [whole, blank, string, sign] = token.exec(text) ?? [];
    const wrong = () => unexpected(`第 ${line} 行的“${(whole ?? text.slice(at, at + 20)).trim()}”`, `"${(whole ?? text.slice(at, at + 20)).trim()}" on line ${line}`);
    if (whole === undefined) throw wrong();
    if (string !== undefined) {
      if (!entry || entry.closed) throw wrong();
      // Adjacent strings are one, as in C.
      field = (field ?? "") + string.replace(/\\(.)/g, (_, char) => {
        if (!Object.hasOwn(ESCAPES, char)) throw wrong();
        return ESCAPES[char];
      });
    } else if (sign === "{") {
      if (entry) throw wrong();
      entry = { line, values: [] };
    } else if (sign === "," && entry?.closed) {
      entry = null;
    } else if (sign) {
      if (!entry || entry.closed || field === null) throw wrong();
      entry.values.push(field);
      field = null;
      if (sign === "}") {
        if (entry.values.length !== FIELDS.length) throw unexpected(`第 ${entry.line} 行的条目有 ${entry.values.length} 项`, `an entry of ${entry.values.length} fields on line ${entry.line}`);
        entries.push({ line: entry.line, ...Object.fromEntries(FIELDS.map((name, index) => [name, entry.values[index]])) });
        entry = { closed: true };
      }
    }
    if (blank || whole.includes("\n")) line += whole.split("\n").length - 1;
  }
  if (entry && !entry.closed) throw unexpected(`第 ${entry.line} 行的条目不完整`, `an entry without its end on line ${entry.line}`);
  if (entries.length < 2 || !entries[0].name.startsWith("VERSION: ") || entries[1].name !== "DEFAULT") throw unexpected("缺少 VERSION 与 DEFAULT 条目", "no VERSION and DEFAULT entries");
  return { version: entries[0].name.slice("VERSION: ".length), defaults: entries[1], entries: entries.slice(2) };
}

/** Attribute IDs with their format and name, as the `-v` options give them. */
export function attributes(presets) {
  const found = new Map();
  for (const [, id, format, name] of presets.matchAll(/-v (\d+),([^,\s]+)(?:,([^,\s]+))?/g)) found.set(Number(id), `${format}${name ? ` ${name}` : ""}`);
  return found;
}

const deviceType = (presets) => /(?:^|\s)-d (\S+)/.exec(presets)?.[1] ?? "";
const isUsb = (entry) => entry.name.startsWith("USB:");

/** The alternatives of a pattern at its top level. */
export function alternatives(pattern) {
  const parts = [""];
  let depth = 0;
  for (let at = 0; at < pattern.length; at++) {
    const char = pattern[at];
    if (char === "\\") parts[parts.length - 1] += char + pattern[++at];
    else if (char === "|" && depth === 0) parts.push("");
    else {
      if (char === "(") depth++;
      else if (char === ")") depth--;
      parts[parts.length - 1] += char;
    }
  }
  return parts.filter(Boolean);
}

/** The texts a pattern of literals, groups and character sets stands for. */
export function expand(pattern) {
  let at = 0;
  const wrong = () => unexpected(`USB ID“${pattern}”`, `USB ID "${pattern}"`);
  const choice = () => {
    const all = [];
    let current = [""];
    for (;;) {
      const char = pattern[at];
      if (char === undefined || char === ")" || char === "|") {
        all.push(...current);
        if (char !== "|") return all;
        at++;
        current = [""];
        continue;
      }
      let next;
      if (char === "(") {
        at++;
        next = choice();
        if (pattern[at++] !== ")") throw wrong();
      } else if (char === "[") {
        const end = pattern.indexOf("]", at);
        const set = pattern.slice(at + 1, end);
        if (end < 0 || !/^(?:[0-9a-f]-[0-9a-f]|[0-9a-f])+$/.test(set)) throw wrong();
        next = [...set.matchAll(/(.)-(.)|(.)/g)].flatMap(([, from, to, one]) => (one ? [one] : [..."0123456789abcdef"].filter((digit) => digit >= from && digit <= to)));
        at = end + 1;
      } else if (/[0-9a-fx:]/.test(char)) {
        next = [char];
        at++;
      } else throw wrong();
      current = current.flatMap((head) => next.map((tail) => head + tail));
    }
  };
  const all = choice();
  if (at < pattern.length) throw wrong();
  return all;
}

const usbId = (text) => {
  const match = /^0x([0-9a-f]{4}):0x([0-9a-f]{4})$/.exec(text);
  if (!match) throw unexpected(`USB ID“${text}”`, `USB ID "${text}"`);
  return `${match[1]}:${match[2]}`.toUpperCase();
};

/** The rows of `TABLE` in usb_bridge.rs: USB ID to the bridge's chip, "" for none. */
export function localBridges(rust) {
  const table = /const TABLE: &\[Row\] = &\[([\s\S]*?)\n\];/.exec(rust)?.[1].replace(/\/\/[^\n]*/g, "");
  const rows = [...(table ?? "").matchAll(/\brow\(\s*0x([0-9a-f]{4}),\s*&\[([^\]]*)\],\s*(?:None|Some\(0x[0-9a-f]+\)),\s*\w+(?:\((\w+)\))?,?\s*\)/g)];
  if (!rows.length || rows.length !== table.match(/\brow\(/g).length) throw new Error(t("无法解析 usb_bridge.rs 中的 TABLE", "cannot read TABLE in usb_bridge.rs"));
  const bridges = new Map();
  for (const [, vendor, products, chip] of rows) {
    for (const [product] of products.matchAll(/[0-9a-f]{4}\b/g)) {
      const id = `${vendor}:${product}`.toUpperCase();
      // Two rows of one ID tell revisions apart; the one with commands counts.
      bridges.set(id, chip?.toLowerCase() || bridges.get(id) || "");
    }
  }
  return bridges;
}

/**
 * USB bridges whose NVMe commands upstream knows, against the local table:
 * `missing` here, another `chip`, or `gone` upstream. `accepted` maps an ID to
 * the reason why its difference stays.
 */
export function bridgeDifferences(entries, local, accepted) {
  const upstream = new Map();
  for (const entry of entries.filter(isUsb)) {
    const chip = /snt(\w+)/.exec(deviceType(entry.presets))?.[1];
    if (chip) for (const id of alternatives(entry.model).flatMap(expand).map(usbId)) upstream.set(id, { chip, name: entry.name.replace(/^USB:\s*/, ""), line: entry.line });
  }
  if (!upstream.size) throw unexpected("没有任何 USB-NVMe 桥接", "no USB-NVMe bridges");
  const found = [];
  for (const [id, { chip, name, line }] of upstream) {
    if (!local.has(id)) found.push({ id, kind: "missing", chip, name, line });
    else if (local.get(id) !== chip) found.push({ id, kind: "chip", chip, local: local.get(id), name, line });
  }
  for (const [id, chip] of local) if (chip && !upstream.has(id)) found.push({ id, kind: "gone", local: chip });
  const given = Object.keys(accepted);
  return { open: found.filter(({ id }) => !given.includes(id)), known: found.filter(({ id }) => given.includes(id)), stale: given.filter((id) => !found.some((each) => each.id === id)) };
}

/** Entries by family; a USB entry's name repeats, so its IDs belong to the key. */
function families(entries) {
  const found = new Map();
  for (const entry of entries) {
    const key = isUsb(entry) ? `${entry.name} ${entry.model}` : entry.name;
    found.set(key, [...(found.get(key) ?? []), entry]);
  }
  return found;
}

const both = (list, field) => new Set(list.flatMap((entry) => alternatives(entry[field])));
const without = (set, other) => [...set].filter((each) => !other.has(each));

/** What changed for ATA drives from one state of the database to another. USB bridges are compared with the local table instead. */
export function changes(before, after) {
  const drives = (entries) => families(entries.filter((entry) => !isUsb(entry)));
  const [old, now] = [drives(before), drives(after)];
  const result = [];
  for (const [name, list] of now) {
    const previous = old.get(name);
    const models = both(list, "model");
    const { line } = list[0];
    if (!previous) {
      result.push({ kind: "added", name, line, models: [...models] });
      continue;
    }
    const ids = (entries) => new Set(entries.flatMap((entry) => [...attributes(entry.presets)].map(([id, text]) => `${id} ${text}`)));
    const fields = { models: [models, both(previous, "model")], firmware: [both(list, "firmware"), both(previous, "firmware")], attributes: [ids(list), ids(previous)] };
    const change = {};
    for (const [field, [current, earlier]] of Object.entries(fields)) {
      const [plus, minus] = [without(current, earlier), without(earlier, current)];
      if (plus.length || minus.length) change[field] = { plus, minus };
    }
    if (Object.keys(change).length) result.push({ kind: "changed", name, line, change });
  }
  for (const name of old.keys()) if (!now.has(name)) result.push({ kind: "removed", name });
  return result;
}

/** POSIX extended patterns of the database use nothing JavaScript reads otherwise. */
const matches = (pattern, text) => new RegExp(`^(?:${pattern})$`).test(text);

/** What the health page can show; an entry without them means the names of DEFAULT. */
const SHOWN = [9, 12, 187, 190, 194, 241, 242];

/**
 * The entries for a drive. smartctl takes the first whose model and firmware
 * both match (`exact`); the others name the same model with another controller.
 */
export function lookup({ entries, defaults }, model, firmware) {
  const same = entries.filter((entry) => !isUsb(entry) && matches(entry.model, model));
  const exact = same.find((entry) => !entry.firmware || (firmware && matches(entry.firmware, firmware)));
  const usual = [...attributes(defaults.presets)].filter(([id]) => SHOWN.includes(id));
  return same.map((entry) => ({ name: entry.name, line: entry.line, firmware: entry.firmware, exact: entry === exact, attributes: [...new Map([...usual, ...attributes(entry.presets)])].sort(([a], [b]) => a - b) }));
}

const none = () => t("无", "none");
const colon = () => t("：", ": ");

/** The comparison as lines. */
export function reportLines({ bridges, drives, reviewed }, all = false) {
  const kinds = {
    missing: ({ id, chip, name, line }) => `  ${id}  ${chip}  ${name}  L${line}`,
    chip: ({ id, chip, local, line }) => `  ${id}  ${t("本地", "here")} ${local || none()} → ${chip}  L${line}`,
    gone: ({ id, local }) => `  ${id}  ${local}  ${t("上游已没有", "gone upstream")}`,
  };
  const describe = (each) => kinds[each.kind](each);
  const lines = [`${t("与本地型号表不同的 USB-NVMe 桥接", "USB-NVMe bridges that differ from the local table")}${colon()}${bridges.open.length || none()}`, ...bridges.open.map(describe)];
  if (bridges.known.length) lines.push(t(`另有 ${bridges.known.length} 项已接受的差异${all ? "" : "，加 --all 列出"}`, `${bridges.known.length} accepted difference(s)${all ? "" : " not listed, see --all"}`));
  if (all) lines.push(...bridges.known.map((each) => `${describe(each)}\n             ${reviewed.bridges[each.id]}`));
  if (bridges.stale.length) lines.push(t("scripts/drivedb-upstream.json 中不再出现的桥接，可以删除", "Bridges of scripts/drivedb-upstream.json that no longer differ and can go") + colon() + bridges.stale.join(", "));

  lines.push("", `${t(`自上次核对（${reviewed.commit.slice(0, 12)}）以来变化的磁盘系列`, `Drive families changed since the last review (${reviewed.commit.slice(0, 12)})`)}${colon()}${drives.length || none()}`);
  for (const { kind, name, line, models, change } of drives) {
    lines.push(`  ${{ added: "+", removed: "-", changed: "~" }[kind]} ${name}${line ? `  L${line}` : ""}`);
    for (const model of models ?? []) lines.push(`      + ${model}`);
    for (const [field, { plus, minus }] of Object.entries(change ?? {})) {
      const title = { models: "", firmware: `${t("固件", "firmware")} `, attributes: `${t("属性", "attribute")} ` }[field];
      lines.push(...minus.map((each) => `      - ${title}${each}`), ...plus.map((each) => `      + ${title}${each}`));
    }
  }
  return lines;
}

/** What upstream knows of one drive, as lines. */
export function lookupLines(found, url) {
  if (!found.length) return [t("上游没有该型号的条目。", "Upstream has no entry for this model.")];
  return found.flatMap(({ name, line, firmware, exact, attributes: named }) => [
    `${exact ? "*" : " "} ${name}  ${url}#L${line}`,
    ...(firmware ? [`    ${t("限定固件", "for firmware")}${colon()}${firmware}`] : []),
    ...(exact || found.length === 1 ? named.map(([id, text]) => `    ${String(id).padStart(3)}  ${text}`) : []),
  ]);
}
