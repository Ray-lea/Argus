// AMD SMU power table layouts as the upstream projects define them, and where
// they differ from the ones Argus carries (scripts/smu-upstream.mjs). Pure, so
// that it can be tested without the network.
//
// The parsers accept only the forms they know and throw on anything else: a
// row skipped in silence would read as "no difference".
import { isDeepStrictEqual } from "node:util";
import { t } from "./console-language.mjs";

export const hex = (value) => (value < 0 ? String(value) : `0x${value.toString(16).toUpperCase()}`);
export const versionName = (version) => `0x${version.toString(16).toUpperCase().padStart(6, "0")}`;

/** Parameters of ZenStates-Core's `PowerTableDef.Add`, by the names of Argus's layouts. */
const PARAMETERS = {
  tableVersion: "version",
  tableSize: "bytes",
  offsetFclk: "fclk",
  offsetUclk: "uclk",
  offsetMclk: "mclk",
  offsetVddcrSoc: "soc_voltage",
  offsetCldoVddp: "vddp",
  offsetCldoVddgIod: "vddg_iod",
  offsetCldoVddgCcd: "vddg_ccd",
  offsetCoresPower: "cores_power",
  offsetVddMisc: "misc_voltage",
  offsetSvi3Block: "svi3",
  svi3RailStride: "stride",
  svi3Rails: "rails",
};
/** What a row without the SVI3 parameters means. */
const WITHOUT_SVI3 = { svi3: -1, stride: 0, rails: 0 };
const RAILS = { None: 0, VddSoc: 2, VddSocMisc: 3, VddVdd1SocMisc: 4 };

/** The compared fields. Argus reads no `cores_power`, so its offset does not matter. */
const OFFSETS = Object.values(PARAMETERS).filter((name) => !["version", "bytes", "cores_power"].includes(name));

export const ZENSTATES = "ZenStates-Core";
/** ZenStates-Core gives sizes and offsets, the other two confirm the sizes. */
export const SOURCES = [
  { name: ZENSTATES, repo: "irusanov/ZenStates-Core", path: "Hardware/PowerTable.cs", parse: parseZenStates },
  { name: "RyzenAdj", repo: "FlyGoat/RyzenAdj", path: "lib/api.c", parse: (text) => parseSizeSwitch(text, "request_table_ver_and_size", "table_size") },
  { name: "ryzen_smu", repo: "amkillam/ryzen_smu", path: "smu.c", parse: (text) => parseSizeSwitch(text, "smu_update_pmtable_size", "pm_dram_map_size") },
];

function unexpected(zh, en) {
  return new Error(t(`上游格式已变化，无法解析：${zh}`, `the upstream format changed: ${en}`));
}

const lineOf = (text, index) => text.slice(0, index).split("\n").length;

/** Blanks comments, keeping strings and every position. */
function withoutComments(text) {
  return text.replace(/"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|\/\*[\s\S]*?\*\/|\/\/[^\n]*/g, (part) => (part.startsWith("/") ? part.replace(/[^\n]/g, " ") : part));
}

/** The braces that `head` ends with: where the block starts and what is in it. */
function block(code, head, name) {
  const match = head.exec(code);
  if (!match) throw unexpected(`找不到 ${name}`, `${name} not found`);
  const start = match.index + match[0].length;
  for (let depth = 1, at = start; at < code.length; at++) {
    if (code[at] === "{") depth++;
    else if (code[at] === "}" && --depth === 0) return { start, body: code.slice(start, at) };
  }
  throw unexpected(`${name} 的括号不配对`, `unbalanced braces in ${name}`);
}

/** A definition, not a call: only a return type precedes the name on its line. */
const definition = (name) => new RegExp(String.raw`^[\w \t*?<>]+[ \t*]${name}\s*\([^;{)]*\)\s*\{`, "m");

function integer(text) {
  const match = /^(-?)(0x[0-9a-f]+|\d+)[ul]*$/i.exec(text);
  return match ? Number(match[2]) * (match[1] ? -1 : 1) : undefined;
}

function add(tables, version, row) {
  if (!tables.has(version)) tables.set(version, []);
  tables.get(version).push(row);
}

function nonEmpty(tables, name) {
  if (!tables.size) throw unexpected(`${name} 中没有任何表版本`, `no table versions in ${name}`);
  return tables;
}

/**
 * The rows of `PowerTables`, by version. A version listed twice keeps both
 * rows: upstream uses the first, but the sizes then disagree. The generic
 * rows that upstream falls back to for an unknown version are not tables of
 * any processor and are left out.
 */
export function parseZenStates(text) {
  const code = withoutComments(text);
  const constants = new Map();
  for (const [, name, value] of code.matchAll(/\bconst\s+int\s+(\w+)\s*=\s*([^;]+?)\s*;/g)) constants.set(name, integer(value));

  const signatures = new Map();
  for (const [, list] of code.matchAll(/\bvoid\s+Add\s*\(([^)]*)\)/g)) {
    const names = list.split(",").map((parameter) => parameter.trim().split(/\s+/).at(-1));
    const unknown = names.find((name) => !Object.hasOwn(PARAMETERS, name));
    if (unknown !== undefined) throw unexpected(`Add 的参数 ${unknown || "为空"}`, `parameter ${unknown || "(none)"} of Add`);
    const fields = names.map((name) => PARAMETERS[name]);
    const missing = Object.entries(PARAMETERS).find(([, field]) => !fields.includes(field) && !Object.hasOwn(WITHOUT_SVI3, field));
    if (missing) throw unexpected(`Add 缺少参数 ${missing[0]}`, `Add has no parameter ${missing[0]}`);
    if (signatures.has(fields.length)) throw unexpected("两个 Add 的参数个数相同", "two Add overloads of the same length");
    signatures.set(fields.length, fields);
  }

  const cell = (raw, line) => {
    const rail = /^Svi3Rails\.(\w+)$/.exec(raw);
    const value = rail ? RAILS[rail[1]] : (integer(raw) ?? constants.get(raw));
    if (value === undefined) throw unexpected(`第 ${line} 行的“${raw}”`, `"${raw}" on line ${line}`);
    return value;
  };
  const tables = new Map();
  const { start, body } = block(code, /\bPowerTables\s*=[^{;]*\{/, "PowerTables");
  const rest = body.replace(/\{([^{}]*)\}/g, (row, list, at) => {
    const line = lineOf(code, start + at);
    const cells = list.split(",").map((value) => value.trim());
    const fields = signatures.get(cells.length);
    if (!fields) throw unexpected(`第 ${line} 行有 ${cells.length} 列`, `${cells.length} columns on line ${line}`);
    const { version, bytes, ...offsets } = { ...WITHOUT_SVI3, ...Object.fromEntries(fields.map((field, i) => [field, cell(cells[i], line)])) };
    if (!(bytes > 0)) throw unexpected(`第 ${line} 行的表大小 ${bytes}`, `table size ${bytes} on line ${line}`);
    add(tables, version, { bytes, offsets });
    return row.replace(/[^\n]/g, " ");
  });
  const left = /[^\s,]/.exec(rest);
  if (left) throw unexpected(`PowerTables 第 ${lineOf(code, start + left.index)} 行`, `PowerTables on line ${lineOf(code, start + left.index)}`);

  const generic = [...block(code, definition("GetDefaultTableDef"), "GetDefaultTableDef").body.matchAll(/\bversion\s*=\s*(0x[0-9a-f]+)\s*;/gi)];
  if (!generic.length) throw unexpected("GetDefaultTableDef 中没有通用表的版本", "no generic versions in GetDefaultTableDef");
  for (const [, version] of generic) tables.delete(Number(version));
  return nonEmpty(tables, "PowerTables");
}

/**
 * The sizes a C function assigns to `target` in its switches over the table
 * version. A size chosen by processor instead (`CODENAME_…`, as ryzen_smu does
 * for Raven Ridge) belongs to no version and is left out, like the default.
 */
export function parseSizeSwitch(text, name, target) {
  const code = withoutComments(text);
  const { start, body } = block(code, definition(name), name);
  const tables = new Map();
  let labels = [];
  let assigned = false;
  const tokens = new RegExp(String.raw`\bswitch\b|\bcase\b([^:]*):|\bdefault\s*:|\b${target}\s*=(?!=)([^;]*);|\b(?:break|continue|goto\b[^;]*|return\b[^;]*);`, "g");
  for (const token of body.matchAll(tokens)) {
    const [whole, label, value] = token;
    const line = lineOf(code, start + token.index);
    const versions = labels.map(integer).filter((version) => version !== undefined);
    if (label !== undefined) {
      if (assigned) throw unexpected(`第 ${line} 行之前缺少 break`, `no break before line ${line}`);
      labels.push(label.trim());
    } else if (value !== undefined) {
      const named = labels.filter((each) => each !== "default");
      const noVersion = labels.length > 0 && named.every((each) => /^(CODENAME|FAM)_\w+$/.test(each));
      if (!noVersion) {
        const bytes = integer(value.trim());
        if (!(bytes > 0) || !versions.length || versions.length !== named.length) throw unexpected(`第 ${line} 行的“${labels.join("、")}：${value.trim()}”`, `"${labels.join(", ")}: ${value.trim()}" on line ${line}`);
        for (const version of versions) add(tables, version, { bytes });
      }
      assigned = true;
    } else if (whole.startsWith("default")) {
      labels.push("default");
    } else {
      // A switch inside a case, or the end of one.
      if (versions.length && !assigned) throw unexpected(`第 ${line} 行之前的 ${versions.map(versionName).join("、")} 没有大小`, `no size for ${versions.map(versionName).join(", ")} before line ${line}`);
      labels = [];
      assigned = false;
    }
  }
  return nonEmpty(tables, name);
}

const mapped = (layout, fields) => Object.fromEntries(fields.map((field) => [field, hex(layout[field])]));

/**
 * What a reader should look at, in the form that `scripts/smu-upstream.json`
 * keeps: `new` (no local entry), `size` (the local size is not what upstream
 * gives), `offsets`, `sources` (upstream projects disagree on the size of a
 * version Argus has; for a new one its entry lists every size) and `removed`.
 *
 * `local` holds the layouts and the candidates; `upstream` maps the name of a
 * source to its parsed tables.
 */
export function differences({ layouts, candidates }, upstream) {
  const local = new Map([...layouts.map((layout) => [layout.version, { layout }]), ...candidates.map((layout) => [layout.version, { layout, candidate: true }])]);
  const versions = new Set([...local.keys(), ...Object.values(upstream).flatMap((tables) => [...tables.keys()])]);
  const found = [];
  for (const number of [...versions].sort((a, b) => a - b)) {
    const version = versionName(number);
    const given = Object.entries(upstream).flatMap(([name, tables]) => (tables.has(number) ? [[name, [...new Set(tables.get(number).map((row) => row.bytes))]]] : []));
    const sizes = Object.fromEntries(given.map(([name, list]) => [name, list.map(hex).join(" / ")]));
    const all = given.flatMap(([, list]) => list);
    const zenstates = upstream[ZENSTATES].get(number)?.[0].offsets;
    const { layout, candidate } = local.get(number) ?? {};
    if (!layout) {
      const offsets = zenstates && mapped(zenstates, OFFSETS.filter((field) => zenstates[field] > 0));
      found.push({ kind: "new", version, sizes, ...(offsets && { offsets }) });
      continue;
    }
    // A candidate's size bounds what a report may contain, so it is the smallest one given.
    if (all.length && (candidate ? layout.bytes !== Math.min(...all) : !all.includes(layout.bytes))) found.push({ kind: "size", version, local: hex(layout.bytes), sizes });
    if (new Set(all).size > 1) found.push({ kind: "sources", version, local: hex(layout.bytes), sizes });
    if (!zenstates) {
      found.push({ kind: "removed", version });
      continue;
    }
    const changed = OFFSETS.filter((field) => layout[field] !== zenstates[field]);
    if (changed.length) found.push({ kind: "offsets", version, ...(candidate && { candidate }), local: mapped(layout, changed), upstream: mapped(zenstates, changed) });
  }
  return found;
}

/**
 * Splits differences by the accepted ones. One counts as known only while it
 * is exactly as accepted: a placeholder that upstream fills in shows up again
 * (`changed`). `stale` entries match no difference of today.
 */
export function sortKnown(found, accepted) {
  const same = (a, b) => a.kind === b.kind && a.version === b.version;
  const result = { open: [], known: [], stale: accepted.filter((entry) => !found.some((each) => same(each, entry))) };
  for (const difference of found) {
    const entry = accepted.find((each) => same(each, difference));
    const { reason, ...value } = entry ?? {};
    if (entry && isDeepStrictEqual(value, difference)) result.known.push(entry);
    else result.open.push(entry ? { ...difference, changed: true } : difference);
  }
  return result;
}

const SECTIONS = [
  [(d) => d.kind === "new", () => t("本地没有的表版本", "Table versions missing here")],
  [(d) => d.kind === "size", () => t("表大小与上游不同", "Table sizes that differ from upstream")],
  [(d) => d.kind === "offsets" && d.candidate, () => t("候选布局的偏移与上游不同", "Candidate offsets that differ from upstream")],
  [(d) => d.kind === "offsets" && !d.candidate, () => t("已适配布局的偏移与上游不同", "Offsets of confirmed layouts that differ from upstream")],
  [(d) => d.kind === "sources", () => t("上游之间表大小不一致", "Table sizes the upstream projects disagree on")],
  [(d) => d.kind === "removed", () => t(`${ZENSTATES} 中已没有的版本`, `Versions gone from ${ZENSTATES}`)],
];

function describe(difference) {
  const { version, local, sizes, offsets, upstream, changed } = difference;
  const pairs = (object) => Object.entries(object).map(([name, value]) => `${name} ${value}`);
  const parts = [];
  if (difference.kind === "offsets") parts.push(...Object.keys(local).map((field) => `${field} ${local[field]} → ${upstream[field]}`));
  else {
    if (local) parts.push(`${t("本地", "here")} ${local}`);
    if (sizes) parts.push(...pairs(sizes));
    if (offsets) parts.push(...pairs(offsets));
  }
  return `  ${version}  ${parts.join(", ")}${changed ? t("（与已接受的差异不同）", " (not as accepted)") : ""}`.trimEnd();
}

/** The report as lines; `all` also lists the accepted differences with their reasons. */
export function reportLines({ open, known, stale }, all = false) {
  const lines = [];
  for (const [belongs, title] of SECTIONS) {
    const items = open.filter(belongs);
    lines.push(`${title()}${t("：", ": ")}${items.length || t("无", "none")}`, ...items.map(describe));
  }
  if (known.length) lines.push("", all ? t(`已接受的差异：${known.length}`, `Accepted differences: ${known.length}`) : t(`另有 ${known.length} 项已接受的差异，加 --all 列出`, `${known.length} accepted difference(s) not listed, see --all`));
  if (all) for (const entry of known) lines.push(describe(entry), `            ${entry.reason}`);
  if (stale.length) lines.push("", t("scripts/smu-upstream.json 中不再出现的条目，可以删除：", "Entries of scripts/smu-upstream.json that no longer occur and can go:"), ...stale.map((entry) => `  ${entry.version}  ${entry.kind}`));
  return lines;
}
