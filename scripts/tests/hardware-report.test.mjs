// scripts/lib/hardware-report.mjs on made-up reports: which blocks are read, which
// are refused, how a table is held against the other sensors. No network.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { checkLayout, collectReports, fixtures, readReport, reportIndex, reportLines, reportsIn, searchTable, usedBytes } from "../lib/hardware-report.mjs";

const VERSION = 0x4c0007;
const LAYOUT = { version: VERSION, bytes: 256, fclk: 0x10, uclk: 0x14, mclk: 0x18, soc_voltage: 0x1c, vddp: -1, vddg_iod: -1, vddg_ccd: -1, misc_voltage: -1, svi3: 0x20, stride: 16, rails: 2 };
const CORES = 4;

/** One moment at `load` (0–1): what the sensors read, and a table that holds the same. */
function moment(load, change = () => {}) {
  const readings = { packageWatts: 12 + 60 * load, controlCelsius: 40 + 35 * load, ccdCelsius: [], coreWatts: [], coreMhz: [] };
  for (let core = 0; core < CORES; core++) {
    readings.coreWatts.push(0.5 + (8 + core) * load);
    readings.coreMhz.push(1400 + core * 150 + 3000 * load);
  }
  readings.coreIds = Array.from({ length: CORES }, (_, id) => id);
  const words = new Array(64).fill(0);
  words[4] = 2000;
  words[5] = 1400;
  words[6] = 2800;
  words[7] = 1.05;
  words.splice(8, 7, 1.1, 1.1, (readings.packageWatts * 0.8) / 1.1, 0, 1.05, 1.05, 2);
  words[20] = readings.packageWatts + 0.1;
  words[21] = readings.controlCelsius;
  readings.coreWatts.forEach((watts, core) => (words[30 + core] = watts));
  readings.coreMhz.forEach((mhz, core) => (words[40 + core] = mhz / 1000));
  change(words, readings);
  return { ms: 500, referenceOffsetMs: -20, packageIntervalMs: 502, table: Buffer.from(new Float32Array(words).buffer).toString("base64"), readings };
}

const report = (change) => ({
  format: 1,
  argus: "1.2.3",
  service: "1.2.3",
  windows: "10.0.26100",
  cpu: { name: "AMD Ryzen 9 7940HS", vendor: "AuthenticAMD", family: 0x19, model: 0x74, stepping: 1, cores: CORES, logical: CORES * 2, sockets: 1 },
  board: { manufacturer: "Contoso", product: "Board", bios: "1.0" },
  memory: { kind: "DDR5", speed: 5600 },
  items: [{ code: "amd-smu:004C0007", reason: "tableVersion" }],
  disks: [],
  sampleState: "sampled",
  samples: [
    { version: "004C0007", bytes: 256, frames: [moment(0, change), moment(0.02, change)] },
    { version: "004C0007", bytes: 256, frames: [moment(0.9, change), moment(1, change)] },
  ],
});
const fenced = (value) => `text\n\n\`\`\`json\n${JSON.stringify(value)}\n\`\`\`\n`;
const verdicts = (value, layout = LAYOUT) => Object.fromEntries(checkLayout(readReport(value), layout).map((each) => [each.field, each.verdict]));

test("only a Super I/O report can name its EC firmware customer", () => {
  const value = report();
  value.items[0].ecCustomerId = "0x0202";
  value.items.push({ code: "superio:D592", reason: "boardFirmware", ecCustomerId: "0x0202" });
  const parsed = readReport(value);
  assert.equal(parsed.items[0].ecCustomerId, undefined);
  assert.equal(parsed.items[1].ecCustomerId, "0x0202");
  assert.ok(reportLines(parsed, { layouts: [], candidates: [] }).some((line) => line.includes("EC 0x0202")));
  for (const id of [null, undefined, "0x0000", "0xffff", "0x123456", "0x0202\npath", 514, ["0x0202"]]) {
    value.items[1].ecCustomerId = id;
    assert.equal(readReport(value).items[1].ecCustomerId, undefined);
  }
});

test("finds the reports of an issue and passes over other blocks", () => {
  const text = `${fenced({ theme: "dark" })}\`\`\`json\nnot json\n\`\`\`\n${fenced(report())}> quoted\n${fenced(report())}`;
  assert.equal(reportsIn(text).length, 2);
  assert.equal(reportsIn(text.replaceAll("\n", "\r\n")).length, 2);
  assert.equal(reportsIn(JSON.stringify(report())).length, 1);
  assert.deepEqual(reportsIn("no block at all"), []);
});

test("accepts a masked microcode number without repairing other report fields", () => {
  const r = report();
  r.cpu.microcode = 1234;
  r.board.product = "@@@@@@";
  const text = fenced(r).replace('"microcode":1234', '"microcode":@@@@@@@@');
  const [record] = collectReports([{ origin: "issue", text }]);
  assert.equal(record.report.cpu.model, r.cpu.model);
  assert.equal(record.report.board[1], "@@@@@@");
  const errors = [];
  for (const invalid of [text.replace('"cores":4', '"cores":@@@@'), text.replace("@@@@@@@@", "@@@1")]) {
    assert.equal(reportsIn(invalid, (block) => errors.push(block)).length, 0);
  }
  assert.deepEqual(errors, [1, 1]);
});

test("refuses what a report cannot contain", () => {
  const broken = (change) => {
    const value = report();
    change(value);
    return () => readReport(value);
  };
  assert.throws(broken((r) => (r.format = 2)));
  assert.throws(broken((r) => (r.samples[0].frames[0].table = "../..")));
  assert.throws(broken((r) => (r.samples[0].frames[0].table = "AAAA")));
  assert.throws(broken((r) => (r.samples[0].version = "../../x")));
  assert.throws(broken((r) => (r.samples[0].bytes = 8192)));
  assert.throws(broken((r) => (r.samples = new Array(9).fill(r.samples[0]))));
  assert.throws(broken((r) => (r.disks = [{ smart: [[300, "0000", 1, 1, null, "000000000000"]] }])));
  assert.throws(broken((r) => (r.disks = "disk")));
});

test("text of a report reaches the terminal without control characters", () => {
  const value = report();
  value.cpu.name = "\u001b[2J\u202eevil\nname";
  value.items[0].code = "\u0007amd-smu:004C0007";
  const text = reportLines(readReport(value), { layouts: [], candidates: [LAYOUT] }).join("\n");
  assert.ok(text.includes("evil name"));
  assert.doesNotMatch(text, /[\u0000-\u0009\u000b-\u001f\u202e]/);
});

test("HX 470 power table uses the exact layout and compares PPT only with timely energy samples", () => {
  const layouts = JSON.parse(readFileSync(new URL("../../crates/argus-service/vendor/cpu-layouts/amd-smu.json", import.meta.url), "utf8"));
  const layout = layouts.find((l) => l.version === 0x5d000c);
  assert.equal(layout.bytes, 0xd68);
  const r = report();
  r.cpu = { ...r.cpu, name: "Contoso", family: 0x1a, model: 0x24, cores: 12, logical: 24 };
  r.items[0].code = "amd-smu:005D000C";
  // Synthetic input using #1073's idle and load readings.
  r.samples = [[15.648, 9.648, 92], [70.023, 61.271, 75.5]].map(([ppt, tdc, edc]) => {
    const raw = Buffer.alloc(0xd68);
    for (const [i, value] of [[2, 70], [7, ppt], [14, 70], [15, tdc], [30, 140], [35, edc]]) raw.writeFloatLE(value, 4 * i);
    const frame = { ms: 0, table: raw.toString("base64"), referenceOffsetMs: 12, packageIntervalMs: 500, readings: { packageWatts: ppt } };
    return { version: "005D000C", bytes: raw.length, frames: [frame] };
  });
  const fields = checkLayout(readReport(r), layout);
  assert.deepEqual(fields.map(({ field, offset }) => [field, offset]), [
    ["ppt_limit", 8], ["ppt", 28], ["tdc_limit", 56], ["tdc", 60], ["edc_limit", 120], ["edc", 140],
  ]);
  assert.deepEqual(fields.find((f) => f.field === "edc").values, [92, 75.5]);
  assert.equal(verdicts(r, layout).ppt, "agrees");
  const first = r.samples[0].frames[0];
  first.readings.packageWatts = 9;
  assert.equal(verdicts(r, layout).ppt, "differs");
  first.packageIntervalMs = 1001;
  assert.equal(verdicts(r, layout).ppt, "agrees"); // the second sample remains valid
  assert.equal(readReport(r).samples[0].frames[0].powerSkip, "energyInterval");
  first.packageIntervalMs = 500;
  first.referenceOffsetMs = 251;
  assert.equal(verdicts(r, layout).ppt, "agrees");
  r.samples[1].frames[0].referenceOffsetMs = null;
  assert.equal(verdicts(r, layout).ppt, "alone");
});

test("fields that agree with the other sensors, and those that do not", () => {
  const good = verdicts(report());
  assert.equal(good.mclk, "agrees");
  assert.equal(good.uclk, "agrees");
  assert.equal(good.fclk, "alone");
  assert.equal(good.soc_voltage, "alone");
  assert.equal(Object.values(good).at(-1), "agrees", "the rails stay within the package power");

  assert.equal(verdicts(report(), { ...LAYOUT, mclk: 0x10 }).mclk, "differs");
  assert.equal(verdicts(report(), { ...LAYOUT, mclk: 0x1c }).mclk, "range");
  assert.equal(verdicts(report(), { ...LAYOUT, soc_voltage: 0x400 }).soc_voltage, "range", "an offset behind the table");
  const unknown = report();
  unknown.memory.speed = null;
  assert.equal(verdicts(unknown).mclk, "alone");
  const idle = report((words, readings) => readings.packageWatts < 20 && (words[6] = 800) && (words[5] = 800));
  assert.equal(verdicts(idle).mclk, "agrees", "the memory clock idles lower");
  const rails = verdicts(report((words) => (words[10] *= 3)));
  assert.equal(Object.values(rails).at(-1), "differs");
});

test("finds the words that follow a reading, and none for a steady one", () => {
  const { samples } = readReport(report());
  const { found, still } = searchTable(samples);
  const at = Object.fromEntries(found.map(({ reading, offsets }) => [reading, offsets]));
  assert.deepEqual(at.packageWatts, [80]);
  assert.deepEqual(at.controlCelsius, [84]);
  assert.deepEqual(at.coreWatts, [120]);
  assert.deepEqual(at["coreMhz (GHz)"], [160]);
  assert.deepEqual(still, []);
  assert.deepEqual(searchTable(samples.slice(0, 1)).found, []);
  assert.ok(searchTable(samples.slice(0, 1)).still.includes("packageWatts"));
  // One core elsewhere: the row does not count as found.
  const moved = readReport(report((words) => ([words[33], words[50]] = [0, words[33]])));
  assert.ok(searchTable(moved.samples).missing.includes("coreWatts"));
});

test("tells where the values of a table end", () => {
  assert.equal(usedBytes(readReport(report()).samples), 44 * 4);
});

test("test data holds the last frames and nothing of the computer", () => {
  const files = fixtures(readReport(report()), { layouts: [], candidates: [LAYOUT] });
  assert.deepEqual(
    files.map((file) => file.name),
    ["smu-4c0007-first.bin", "smu-4c0007-first.json", "smu-4c0007-last.bin", "smu-4c0007-last.json"],
  );
  assert.equal(files[0].data.length, 256);
  assert.equal(JSON.parse(files[3].data).readings.packageWatts, 72);
  for (const { data } of files) assert.doesNotMatch(String(data), /Contoso|7940HS|26100/);
});

test("lists the attributes of a disk with their raw value in decimal", () => {
  const value = report();
  value.samples = [];
  value.sampleState = null;
  value.items = [{ code:"disk:Contoso-S500", reason:"diskModel" }];
  value.disks = [{ code: "disk:Contoso-S500", model: "Contoso S500", firmware: "1.0", bus: "sata", usb: null, smartSource: "ata", smart: [[9, "0032", 100, 100, 0, "393000000000"]], queries: { ataAttributes: "ready" } }];
  const lines = reportLines(readReport(value), { layouts: [], candidates: [] });
  assert.ok(lines.some((line) => /^\s+9\s+100 100\s+0\s+393000000000\s+12345$/.test(line)));
});

test("a wrong size, a different code or a wrong CPU cannot validate or seed fixtures", () => {
  for (const change of [
    (r) => { r.items[0].code = "amd-smu:00540208"; },
    (r) => { r.items[0].code = "amd-smu:004C0007:19-75"; },
    (r) => { r.cpu.vendor = "GenuineIntel"; },
    (r) => {
      for (const sample of r.samples) {
        sample.bytes = 28;
        for (const frame of sample.frames) frame.table = Buffer.from(frame.table, "base64").subarray(0, 28).toString("base64");
      }
    },
  ]) {
    const r = report();
    change(r);
    const parsed = readReport(r);
    assert.throws(() => checkLayout(parsed, LAYOUT));
    assert.throws(() => fixtures(parsed, { layouts: [LAYOUT], candidates: [] }));
  }
  assert.throws(() => readReport({ format: 1, items: [] }));
  const r = report();
  r.samples[0].bytes -= 4;
  assert.throws(() => readReport(r));
});

test("a layout measured on a different model only yields tentative comparisons", () => {
  const layout = { ...LAYOUT, processor: { family: 25, first: 96, last: 111 } };
  const r = report();
  r.items = [{ code: "amd-smu:004C0007:19-74", reason: "processorModel" }];
  assert.equal(verdicts(r, layout).mclk, "unverified");
  assert.throws(() => fixtures(readReport(r), { layouts: [layout], candidates: [] }));
  r.cpu.model = 96;
  r.items[0].code = "amd-smu:004C0007:19-60";
  assert.equal(verdicts(r, layout).mclk, "agrees");
});

test("only contemporary readings are compared and old tables remain readable", () => {
  for (const offset of [undefined, null, 251, -908]) {
    const r = report();
    for (const sample of r.samples) for (const frame of sample.frames) frame.referenceOffsetMs = offset;
    const parsed = readReport(r);
    assert.equal(parsed.samples[0].frames[0].readings.packageWatts, null);
    assert.deepEqual(searchTable(parsed.samples).found, []);
    assert.equal(verdicts(r).mclk, "agrees");
    assert.equal(checkLayout(parsed, LAYOUT).some((row) => row.unit === "W"), false);
  }
  const r = report();
  r.samples[0].frames[0].packageIntervalMs = 30000;
  assert.equal(readReport(r).samples[0].frames[0].readings.packageWatts, null);
});

test("bad blocks are identified without losing the adjacent reports", () => {
  const errors = [];
  const good = fenced(report());
  const valid = reportsIn(good + fenced({ format: 2, items: [] }) + good, (block) => errors.push(block));
  assert.deepEqual(errors, [2]);
  assert.equal(valid.length, 2);
});

test("sparse physical IDs, a single CCD1 and disabled slots keep the true base", () => {
  const r = report();
  const populated = [0, 1, 4, 5, 6, 7, 8, 9, 11, 13, 14, 15];
  r.cpu.cores = populated.length;
  const frames = r.samples.flatMap((s) => s.frames);
  frames.forEach((f, i) => {
    const raw = Buffer.alloc(256);
    const ids = populated.map((_, core) => core).filter((id) => id !== (i % 2) + 1).reverse();
    const slots = ids.map((id) => populated[id]);
    const watts = slots.map((slot) => 1 + (i + 1) * (slot + 1));
    slots.forEach((s, j) => raw.writeFloatLE(watts[j], 4 * (20 + s)));
    raw.writeFloatLE(40 + i * 9, 4 * 51);
    f.table = raw.toString("base64");
    f.readings = { coreIds: ids, smuSlots: slots, coreWatts: watts, ccdIds: [1], ccdCelsius: [40 + i * 9] };
  });
  const matches = () => Object.fromEntries(searchTable(readReport(r).samples).found.map((m) => [m.reading, m.offsets]));
  assert.deepEqual(matches().coreWatts, [80]);
  assert.deepEqual(matches().ccdCelsius, [200]);
  r.samples.pop();
  assert.deepEqual(matches().coreWatts, [80]);
  const readings = frames[0].readings;
  readings.smuSlots[0] = 12;
  assert.equal(matches().coreWatts, undefined);
  for (const invalid of [[0], Array(11).fill(0), [256, ...readings.smuSlots.slice(1)]]) {
    readings.smuSlots = invalid;
    assert.throws(() => readReport(r));
  }
});

test("known repeated rail frames remain available but do not influence comparisons or fixtures", () => {
  const r = report();
  const layout = { ...LAYOUT, version: 0x540208 };
  r.items[0].code = "amd-smu:00540208";
  for (const s of r.samples) s.version = "00540208";
  const frame = r.samples[0].frames[1];
  const bytes = Buffer.alloc(256);
  for (const n of [11, 51, 56, 61]) bytes.writeFloatLE(24.04, 4 * n);
  frame.table = bytes.toString("base64");
  const parsed = readReport(r);
  assert.equal(parsed.samples[0].frames[1].powerSkip, "repeatedRails");
  assert.deepEqual(parsed.samples[0].frames[1].raw, bytes);
  assert.equal(verdicts(r, layout).mclk, "agrees");
  const files = fixtures(parsed, { layouts: [layout], candidates: [] }, { group: 1 });
  assert.equal(files.length, 2);
  assert.deepEqual(files[0].data, parsed.samples[0].frames[0].raw);
  r.samples[0].version = r.samples[1].version = "00540108";
  assert.equal(readReport(r).samples[0].frames[1].anomaly, null);
});

test("index every issue item once per report and retain duplicate origins", () => {
  const r = report();
  r.items.push({ code: "superio:D592", reason: "boardFirmware" });
  r.primary = r.items[1].code;
  const second = structuredClone(r);
  second.samples = second.samples.slice(0, 1);
  const records = collectReports([{origin: "body", text: fenced(r) + fenced(second)}, {origin: "reply", text: fenced(r)}]);
  const index = reportIndex(records);
  assert.equal(index.reports.length, 2);
  assert.deepEqual(index.byCode["superio:d592"], [1, 2]);
  assert.deepEqual(index.byCode["amd-smu:004c0007"], [1, 2]);
  assert.equal(index.reports[0].primary, "superio:D592");
  assert.deepEqual(index.reports[0].origins, [{origin:"body",block:1},{origin:"reply",block:1}]);
  assert.deepEqual(index.reports[0].groups[1].rangeWatts, [66,72]);
  r.primary = "superio:0000";
  assert.throws(() => readReport(r));
});

test("legacy arrays retain scalar comparisons without assuming a core or CCD position", () => {
  const r = report();
  for (const frame of r.samples.flatMap((s) => s.frames)) {
    delete frame.readings.coreIds;
    frame.readings.ccdCelsius = [frame.readings.controlCelsius];
  }
  const result = searchTable(readReport(r).samples);
  assert.deepEqual(result.found.map((m) => m.reading), ["packageWatts", "controlCelsius"]);
  assert.ok(result.still.includes("ccdCelsius"));
  assert.ok(result.still.includes("coreWatts"));
});

test("reading feedback and failed attempts need no raw table", () => {
  const r = report();
  r.samples = [];
  r.sampleState = "unavailable";
  r.sampleFailure = "driverUnavailable";
  r.lastAttempts = ["empty", "failed", "busBusy"];
  const output = () => reportLines(readReport(r), {}).join("\n");
  assert.match(output(), /driverUnavailable/);
  assert.match(output(), /empty, failed, busBusy/);
  r.sampleState = r.sampleFailure = r.lastAttempts = null;
  r.items = [{ code: "reading:disk:Contoso:hostRead", reason: "reading" }];
  r.reading = { device: "Contoso", metric: "hostRead", unit: "B", source: "ata", value: null, state: "notProvided" };
  assert.match(output(), /hostRead: — B .*notProvided/);
  r.reading.value = "18446744073709552000";
  r.reading.state = "ready";
  assert.match(output(), /18446744073709552000 B/);
  r.items = [{ code: "reading:cpu:17-31:core0.clock", reason: "reading" }];
  r.reading = { device: "Contoso", metric: "core0.clock", unit: "MHz", source: "windows", value: "2400", state: "ready", sensorState: "noData" };
  assert.match(output(), /2400 MHz \(windows \/ ready\)\n.*noData/);
});

test("CLI selects a report and group, indexes all codes and preserves the last occurrence", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "argus-hardware-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const script = fileURLToPath(new URL("../hardware-report.mjs", import.meta.url));
  const src = new URL("../../crates/argus-service/vendor/cpu-layouts/fixtures/", import.meta.url);
  const ends = ["first", "last"];
  const r = report();
  r.items = [{ code: "amd-smu:00540208", reason: "tableVersion" }, { code: "superio:D592", reason: "chipId" }];
  r.samples = ends.map((end) => {
    const name = `smu-540208-${end}`;
    const { bytes, cpu, referenceOffsetMs, packageIntervalMs, readings } = JSON.parse(readFileSync(new URL(name + ".json", src)));
    Object.assign(r.cpu, cpu);
    const table = readFileSync(new URL(name + ".bin", src)).toString("base64");
    return { version: "00540208", bytes, frames: [{ table, referenceOffsetMs, packageIntervalMs, readings }] };
  });
  const second = { ...r, items: r.items.slice(0, 1), samples: r.samples.slice(0, 1) };
  writeFileSync(join(dir, "issue.md"), fenced(r) + fenced(second));
  writeFileSync(join(dir, "reply.md"), fenced(r));
  const run = (...args) => spawnSync(process.execPath, [script, "issue.md", ...args], { cwd: dir, encoding: "utf8" });
  const index = JSON.parse(run("reply.md", "--index").stdout);
  assert.deepEqual(index.byCode["superio:d592"], [1]);
  assert.equal(index.reports[0].origins.length, 2);
  assert.deepEqual(index.reports[0].groups[1].rangeWatts, [105.65, 105.65]);
  const selected = run("--list", "--report", "1", "--group", "2", "--fixtures", "selected");
  assert.equal(selected.status, 0, selected.stderr);
  assert.match(selected.stdout, /(?:Group 2|第 2 组).*105\.65/);
  assert.equal(readdirSync(join(dir, "selected")).length, 2);
  assert.deepEqual(readFileSync(join(dir, "selected", "smu-540208-last.bin")), readFileSync(new URL("smu-540208-last.bin", src)));
  assert.equal(run("--code", "superio:d592", "--fixtures", "selected").status, 1);
  assert.equal(readdirSync(join(dir, "selected")).length, 2);
  assert.equal(run("--report", "2", "--group", "2").status, 2);
  assert.equal(run("--report", "all", "--fixtures", "all").status, 0);
  assert.equal(readdirSync(join(dir, "all")).length, 6);
  assert.equal(run("reply.md", "--fixtures", "latest").status, 0);
  assert.equal(readdirSync(join(dir, "latest")).length, 4);
});
