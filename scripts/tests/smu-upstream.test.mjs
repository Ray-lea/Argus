// scripts/lib/smu-upstream.mjs on short made-up sources: the forms the parsers
// read, the ones they must refuse, and what counts as a difference. No network.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import test from "node:test";
import { differences, parseSizeSwitch, parseZenStates, reportLines, SOURCES, sortKnown, ZENSTATES } from "../lib/smu-upstream.mjs";

const COLUMNS = ["tableVersion", "tableSize", "offsetFclk", "offsetUclk", "offsetMclk", "offsetVddcrSoc", "offsetCldoVddp", "offsetCldoVddgIod", "offsetCldoVddgCcd", "offsetCoresPower", "offsetVddMisc"];
const SVI3 = ["offsetSvi3Block", "svi3RailStride", "svi3Rails"];
const signature = (names) => `public void Add(${names.map((name) => `int ${name}`).join(", ")}) { }`;

function powerTable(rows, { columns = COLUMNS, fallback = "case A: version = 0x9; break;" } = {}) {
  return `
    class Table {
      private const int WIDE = 0x14;
      class Rows : List<Row> { ${signature(columns)} ${signature([...columns, ...SVI3])} }
      static readonly Rows PowerTables = new Rows
      {
${rows}
      };
      private Row? GetDefaultTableDef(uint tableVersion) { uint version = 0; switch (name) { ${fallback} } return Find(version); }
    }`;
}
const ROW = "{ 0xA0001, 0x100, 0x10, 0x14, 0x18, 0x1C, -1, -1, -1, 0x40, -1 },";

test("reads sizes and offsets, without comments and generic rows", () => {
  const tables = parseZenStates(
    powerTable(`
      // { 0xA0009, 0x900, 0x10 } is not a row }
      ${ROW}
      /* { 0xA0008 } */
      { 0xA0002, 260, 0x10, 0x14, 0x18, 0x1C, -1, -1, -1, -1, 0x2C, 0x20, WIDE, Svi3Rails.VddSocMisc }, // last
      { 0x000009, 0x100, 0x10, 0x14, 0x18, 0x1C, -1, -1, -1, -1, -1 },`),
  );
  assert.deepEqual([...tables.keys()], [0xa0001, 0xa0002]);
  const [plain] = tables.get(0xa0001);
  assert.equal(plain.bytes, 0x100);
  assert.equal(plain.offsets.fclk, 0x10);
  assert.equal(plain.offsets.vddp, -1);
  assert.deepEqual([plain.offsets.svi3, plain.offsets.stride, plain.offsets.rails], [-1, 0, 0]);
  const [svi3] = tables.get(0xa0002);
  assert.equal(svi3.bytes, 260);
  assert.deepEqual([svi3.offsets.misc_voltage, svi3.offsets.svi3, svi3.offsets.stride, svi3.offsets.rails], [0x2c, 0x20, 0x14, 3]);
});

test("follows the parameter names when upstream reorders the columns", () => {
  const columns = [...COLUMNS];
  [columns[2], columns[3]] = [columns[3], columns[2]];
  const [{ offsets }] = parseZenStates(powerTable(ROW, { columns })).get(0xa0001);
  assert.deepEqual([offsets.uclk, offsets.fclk], [0x10, 0x14]);
});

test("refuses ZenStates-Core source it does not understand", () => {
  const refused = {
    "no table": "class Table { }",
    "empty table": powerTable(""),
    "only generic rows": powerTable("{ 0x9, 0x100, 0x10, 0x14, 0x18, 0x1C, -1, -1, -1, -1, -1 }"),
    "another column count": powerTable(`${ROW} { 0xA0002, 0x100, 0x10 },`),
    "unknown constant": powerTable(ROW.replace("0x10,", "FCLK,")),
    "unknown rails": powerTable("{ 0xA0002, 260, 0x10, 0x14, 0x18, 0x1C, -1, -1, -1, -1, 0x2C, 0x20, WIDE, Svi3Rails.Other },"),
    "size of zero": powerTable(ROW.replace("0x100", "0")),
    "row of another form": powerTable(`${ROW} new Row(0xA0002, 0x100),`),
    "renamed parameter": powerTable(ROW, { columns: COLUMNS.map((name) => name.replace("offsetFclk", "fabricClock")) }),
    "missing parameter": powerTable("{ 0xA0001, 0x100, 0x10, 0x14, 0x18, 0x1C, -1, -1, -1, 0x40 },", { columns: COLUMNS.slice(0, -1) }),
    "no generic versions": powerTable(ROW, { fallback: "" }),
    "unbalanced braces": powerTable(ROW).slice(0, 700),
  };
  for (const [name, source] of Object.entries(refused)) assert.throws(() => parseZenStates(source), Error, name);
});

const sizes = (cases) => `
  int caller(void) { if (table_size_for(version)) { return 1; } }
  static int table_size_for(unsigned version) {
    ${cases}
    return 0;
  }`;
const parseSizes = (cases) => Object.fromEntries([...parseSizeSwitch(sizes(cases), "table_size_for", "size")].map(([version, rows]) => [version, rows.map((row) => row.bytes)]));

test("reads the sizes of a switch, grouped labels included", () => {
  const found = parseSizes(`switch (version) {
      case 0xA0001: t->size = 0x100; break;
      case 0xA0002: // same size
      case 0xA0003: t->size = 0x200; break;
      case 0xA0004:
      default: t->size = 0x1000; break;
    }`);
  assert.deepEqual(found, { [0xa0001]: [0x100], [0xa0002]: [0x200], [0xa0003]: [0x200], [0xa0004]: [0x1000] });
});

test("reads switches nested by processor and skips sizes no version selects", () => {
  const found = parseSizes(`switch (codename) {
      case CODENAME_ONE:
      case CODENAME_TWO:
        switch (version) { case 0xA0001: g.size = 0x100; break; default: goto UNKNOWN; }
        break;
      case CODENAME_THREE:
        g.size_alt = 0x10;
        g.size = 0x80 + g.size_alt;
        break;
      case CODENAME_FOUR:
        switch (version) { case 0xA0001: g.size = 0x104; break; default: goto UNKNOWN; }
        break;
      default:
      UNKNOWN:
        return 1;
    }`);
  assert.deepEqual(found, { [0xa0001]: [0x100, 0x104] });
});

test("refuses a size switch it does not understand", () => {
  const refused = {
    "no version": "switch (version) { default: t->size = 0x1000; break; }",
    "computed size": "switch (version) { case 0xA0001: t->size = base + 4; break; }",
    "named version": "switch (version) { case 0xA0001: t->size = 4; break; case TABLE_B: t->size = 8; break; }",
    "version without a size": "switch (version) { case 0xA0001: break; case 0xA0002: t->size = 8; break; }",
    "size outside the switch": "switch (version) { case 0xA0001: t->size = 4; break; } if (version == 0xA0002) t->size = 8;",
    "missing break": "switch (version) { case 0xA0001: t->size = 4; case 0xA0002: t->size = 8; break; }",
  };
  for (const [name, cases] of Object.entries(refused)) assert.throws(() => parseSizes(cases), Error, name);
  assert.throws(() => parseSizeSwitch("int other(void) { return 0; }", "table_size_for", "size"));
});

test("every source refuses a page that is not its file", () => {
  for (const { name, parse } of SOURCES) for (const page of ["", "404: Not Found", "<!DOCTYPE html><html><body>{}</body></html>"]) assert.throws(() => parse(page), Error, name);
});

const OFFSETS = { fclk: 16, uclk: 20, mclk: 24, soc_voltage: 28, vddp: -1, vddg_iod: -1, vddg_ccd: -1, misc_voltage: -1, svi3: -1, stride: 0, rails: 0 };
const local = (version, bytes, offsets = {}) => ({ version, bytes, ...OFFSETS, cores_power: -1, ...offsets });
const row = (bytes, offsets = {}) => [{ bytes, offsets: { ...OFFSETS, cores_power: 64, ...offsets } }];
const compare = ({ layouts = [], candidates = [], zenstates = [], other = [] }) => differences({ layouts, candidates }, { [ZENSTATES]: new Map(zenstates), other: new Map(other) });

test("equal tables are no difference, and neither is a field Argus does not read", () => {
  assert.deepEqual(compare({ layouts: [local(1, 64)], candidates: [local(2, 80)], zenstates: [[1, row(64)], [2, row(80)]], other: [[1, [{ bytes: 64 }]]] }), []);
});

test("a version missing here is listed with every size and its mapped offsets", () => {
  assert.deepEqual(compare({ zenstates: [[1, row(64)]], other: [[1, [{ bytes: 80 }]], [2, [{ bytes: 96 }]]] }), [
    { kind: "new", version: "0x000001", sizes: { [ZENSTATES]: "0x40", other: "0x50" }, offsets: { fclk: "0x10", uclk: "0x14", mclk: "0x18", soc_voltage: "0x1C" } },
    { kind: "new", version: "0x000002", sizes: { other: "0x60" } },
  ]);
});

test("the local size is the smallest one that upstream gives", () => {
  const upstream = { zenstates: [[1, row(80)]], other: [[1, [{ bytes: 64 }]]] };
  const kinds = (found) => found.map((difference) => difference.kind);
  assert.deepEqual(kinds(compare({ candidates: [local(1, 64)], ...upstream })), ["sources"]);
  assert.deepEqual(kinds(compare({ candidates: [local(1, 80)], ...upstream })), ["size", "sources"]);
  assert.deepEqual(kinds(compare({ layouts: [local(1, 64)], ...upstream })), ["sources"]);
  assert.deepEqual(kinds(compare({ layouts: [local(1, 80)], ...upstream })), ["size", "sources"]);
  assert.deepEqual(kinds(compare({ layouts: [local(1, 48)], zenstates: [[1, row(64)]] })), ["size"]);
});

test("a version that upstream lists twice with two sizes is a disagreement", () => {
  const [found, ...rest] = compare({ layouts: [local(1, 64)], zenstates: [[1, [...row(64), ...row(80)]]] });
  assert.deepEqual(rest, []);
  assert.deepEqual(found, { kind: "sources", version: "0x000001", local: "0x40", sizes: { [ZENSTATES]: "0x40 / 0x50" } });
});

test("changed offsets name only the changed fields, and removed versions are listed", () => {
  const moved = [[1, row(64, { fclk: 32 })], [2, row(64, { vddp: 48 })]];
  assert.deepEqual(compare({ layouts: [local(1, 64), local(3, 64)], candidates: [local(2, 64)], zenstates: moved }), [
    { kind: "offsets", version: "0x000001", local: { fclk: "0x10" }, upstream: { fclk: "0x20" } },
    { kind: "offsets", version: "0x000002", candidate: true, local: { vddp: "-1" }, upstream: { vddp: "0x30" } },
    { kind: "removed", version: "0x000003" },
  ]);
});

test("an accepted difference is known only while it stays as accepted", () => {
  const [found] = compare({ zenstates: [[1, row(64)]] });
  const accepted = [{ ...found, reason: "placeholder" }, { kind: "removed", version: "0x000007", reason: "gone" }];
  const same = sortKnown([found], accepted);
  assert.deepEqual([same.open, same.known, same.stale], [[], [accepted[0]], [accepted[1]]]);

  const [filled] = compare({ zenstates: [[1, row(64, { fclk: 32 })]] });
  const changed = sortKnown([filled], accepted);
  assert.deepEqual(changed.known, []);
  assert.deepEqual(changed.open, [{ ...filled, changed: true }]);
});

test("the report names every open difference and, on request, the accepted ones", () => {
  const found = compare({ candidates: [local(2, 64)], zenstates: [[1, row(64)], [2, row(80, { fclk: 32 })]] });
  const text = (result, all) => reportLines(result, all).join("\n");
  const open = text(sortKnown(found, []));
  for (const { version } of found) assert.match(open, new RegExp(version));
  const accepted = found.map((difference) => ({ ...difference, reason: "because" }));
  assert.doesNotMatch(text(sortKnown(found, accepted)), /0x00000|because/);
  assert.match(text(sortKnown(found, accepted), true), /0x000001[\s\S]*because/);
});

test("scripts/smu-upstream.json gives each accepted difference once and with a reason", () => {
  const entries = JSON.parse(readFileSync(join(resolve(import.meta.dirname, "../.."), "scripts/smu-upstream.json"), "utf8"));
  const keys = entries.map(({ kind, version }) => `${kind} ${version}`);
  assert.equal(new Set(keys).size, keys.length);
  for (const { kind, version, reason } of entries) {
    assert.ok(["new", "size", "offsets", "sources", "removed"].includes(kind), kind);
    assert.match(version, /^0x[0-9A-F]{6}$/);
    assert.ok(reason, version);
  }
});
