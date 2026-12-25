// scripts/lib/drivedb-upstream.mjs on a short made-up database: the forms the
// parser reads, the ones it must refuse, and what counts as a difference. No network.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import test from "node:test";
import { alternatives, attributes, bridgeDifferences, changes, expand, localBridges, lookup, lookupLines, parseDrivedb, reportLines } from "../lib/drivedb-upstream.mjs";

const root = resolve(import.meta.dirname, "../..");
const HEAD = `/* a header with { "braces" } */
/*
const drive_settings builtin_knowndrives[] = {
 */
  { "VERSION: 8.0", "-", "-", "Version information", "" },
  { "DEFAULT", "-", "-", "Default settings",
    "-v 9,raw24(raw8),Power_On_Hours "
    "-v 13,raw48,Read_Soft_Error_Rate "
    "-v 241,raw48,Total_LBAs_Written"
  },`;
const entry = (name, model, { firmware = "", warning = "", presets = "" } = {}) => `  { "${name}", // comment, with "quotes"\n    "${model}|" // tested with\n      // more\n    "${model}2", "${firmware}", "${warning}",\n    ${presets ? `"${presets}"` : '""'}\n  },`;
const usb = (name, id, type, revision = "") => `  { "USB: ${name}", "${id}", "${revision}", "", "-d ${type}" },`;
const database = (...entries) => parseDrivedb(`${HEAD}\n${entries.join("\n")}\n/*\n}; // end\n */\n`);

test("reads entries across comments and joined strings", () => {
  const { version, entries } = database(entry("Contoso SSDs", "Contoso S5\\\\.0", { firmware: "A[0-9]+", warning: 'line\\n\\"two\\"', presets: "-v 231,raw48,SSD_Life_Left -F none" }));
  assert.equal(version, "8.0");
  assert.equal(entries.length, 1);
  assert.equal(entries[0].model, "Contoso S5\\.0|Contoso S5\\.02");
  assert.equal(entries[0].warning, 'line\n"two"');
  assert.equal(entries[0].line, 11);
  assert.deepEqual([...attributes(entries[0].presets)], [[231, "raw48 SSD_Life_Left"]]);
});

test("refuses a form it does not know", () => {
  const refused = (text) => assert.throws(() => parseDrivedb(`${HEAD}\n${text}`), text);
  refused('{ "a", "b", "c", "d" },');
  refused('{ "a", "b", "c", "d", "e", "f" },');
  refused('{ "a", "b", "c", "d", MACRO },');
  refused('{ "a", "b", , "d", "e" },');
  refused('{ "a", "b\\x41", "c", "d", "e" },');
  refused('{ "a", "b", "c", "d", "e"');
  refused("#ifdef X");
  assert.throws(() => parseDrivedb('{ "a", "b", "c", "d", "e" },'));
});

test("splits a pattern only at its top level, and expands USB IDs", () => {
  assert.deepEqual(alternatives("a(b|c)|d\\|e|f"), ["a(b|c)", "d\\|e", "f"]);
  assert.deepEqual(expand("0x21c4:0x(00(03|30)|b06a)"), ["0x21c4:0x0003", "0x21c4:0x0030", "0x21c4:0xb06a"]);
  assert.deepEqual(expand("0x152d:0x[ab]5[7-9]1").length, 6);
  for (const wrong of ["0x1234:0x....", "0x1234:0x5[", "0x1234:(0x5678", "0x1234:0x567+"]) assert.throws(() => expand(wrong), wrong);
});

test("compares the bridges that take NVMe commands", () => {
  const rust = `const TABLE: &[Row] = &[
    // row(0xffff, &[0xffff], None, Nothing),
    row(0x04e8, &[0x61fd], Some(0x0005), Nothing),
    row(0x04e8, &[0x61fd], Some(0x0100), Nvme(Asmedia)),
    row(
        0x152d,
        &[0x0581, 0x0583],
        None,
        SatThenNvme(Jmicron),
    ),
    row(0x0bda, &[0x9210], None, Nvme(Realtek)),
];`;
  const local = localBridges(rust);
  assert.deepEqual(Object.fromEntries(local), { "04E8:61FD": "asmedia", "152D:0581": "jmicron", "152D:0583": "jmicron", "0BDA:9210": "realtek" });
  const { entries } = database(usb("T9; ASMedia", "0x04e8:0x61fd", "sntasmedia", "0x0100"), usb("; JMS58x", "0x152d:0x058[13]", "sat/sntjmicron"), usb("; new", "0x1234:0x5678", "sntrealtek"), usb("; disk", "0xabcd:0x....", "sat"), usb("; card", "0x32ac:0x0005", "sntasmedia"));
  const { open, known, stale } = bridgeDifferences(entries, local, { "32AC:0005": "reason", "0000:0001": "old" });
  assert.deepEqual(open.map(({ id, kind }) => [id, kind]), [
    ["1234:5678", "missing"],
    ["0BDA:9210", "gone"],
  ]);
  assert.deepEqual(known.map(({ id }) => id), ["32AC:0005"]);
  assert.deepEqual(stale, ["0000:0001"]);
  assert.throws(() => localBridges(rust.replace("Some(0x0100)", "REVISION")));
  assert.throws(() => bridgeDifferences([], local, {}));
});

test("lists added, changed and removed drives, and no USB entries", () => {
  const before = database(entry("Gone SSDs", "G1"), entry("Contoso SSDs", "C1", { firmware: "A1", presets: "-v 231,raw48,SSD_Life_Left" }), entry("Same SSDs", "S1"), usb("; x", "0x1234:0x5678", "sat"));
  const after = database(entry("Contoso SSDs", "C1|C3", { firmware: "A1|A2", presets: "-v 231,raw48,SSD_Life_Used" }), entry("New SSDs", "N1"), entry("Same SSDs", "S1"));
  const found = changes(before.entries, after.entries);
  assert.deepEqual(found.map(({ kind, name }) => [kind, name]), [
    ["changed", "Contoso SSDs"],
    ["added", "New SSDs"],
    ["removed", "Gone SSDs"],
  ]);
  assert.deepEqual(found[0].change.firmware, { plus: ["A2"], minus: [] });
  assert.deepEqual(found[0].change.attributes, { plus: ["231 raw48 SSD_Life_Used"], minus: ["231 raw48 SSD_Life_Left"] });
  assert.deepEqual(changes(after.entries, after.entries), []);
  const bridges = { open: [], known: [], stale: [] };
  const text = reportLines({ bridges, drives: found, reviewed: { commit: "0123456789abcdef", bridges: {} } }).join("\n");
  assert.match(text, /\+ New SSDs/);
  assert.match(text, /A2/);
});

test("looks a drive up as smartctl does: the first entry whose firmware fits", () => {
  const data = database(entry("One controller", "Drive", { firmware: "SN[0-9]+" }), entry("Another", "Drive", { firmware: "SB.*", presets: "-v 241,raw48,Host_Writes_GiB -v 231,raw48,SSD_Life_Left" }), entry("Fallback", "Drive"));
  const found = lookup(data, "Drive", "SBFM61");
  assert.deepEqual(found.map(({ name, exact }) => [name, exact]), [
    ["One controller", false],
    ["Another", true],
    ["Fallback", false],
  ]);
  assert.deepEqual(found[1].attributes, [
    [9, "raw24(raw8) Power_On_Hours"],
    [231, "raw48 SSD_Life_Left"],
    [241, "raw48 Host_Writes_GiB"],
  ]);
  assert.equal(lookup(data, "Drive").find(({ exact }) => exact).name, "Fallback");
  assert.deepEqual(lookup(data, "Drive X"), []);
  assert.ok(lookupLines(found, "https://example.com/x").some((line) => line.includes("https://example.com/x#L")));
  assert.equal(lookupLines([]).length, 1);
});

test("the real table can be read, and every accepted bridge has a reason", () => {
  const bridges = localBridges(readFileSync(join(root, "crates/argus-core/src/hardware/disk_details/usb_bridge.rs"), "utf8"));
  assert.ok(bridges.size > 20);
  const { commit, bridges: accepted } = JSON.parse(readFileSync(join(root, "scripts/drivedb-upstream.json"), "utf8"));
  assert.match(commit, /^[0-9a-f]{40}$/);
  for (const [id, reason] of Object.entries(accepted)) {
    assert.match(id, /^[0-9A-F]{4}:[0-9A-F]{4}$/);
    assert.ok(reason.length > 10, id);
    assert.ok(!bridges.has(id), id);
  }
});
