// scripts/lib/hardware-report.mjs on made-up reports: which blocks are read, which
// are refused, how a table is held against the other sensors. No network.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { checkLayout, fixtures, readReport, reportLines, reportsIn, searchTable, usedBytes } from "../lib/hardware-report.mjs";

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

test("finds the reports of an issue and passes over other blocks", () => {
  const text = `${fenced({ theme: "dark" })}\`\`\`json\nnot json\n\`\`\`\n${fenced(report())}> quoted\n${fenced(report())}`;
  assert.equal(reportsIn(text).length, 2);
  assert.equal(reportsIn(text.replaceAll("\n", "\r\n")).length, 2);
  assert.equal(reportsIn(JSON.stringify(report())).length, 1);
  assert.deepEqual(reportsIn("no block at all"), []);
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
  assert.equal(verdicts(r, layout).ppt, "alone");
  first.packageIntervalMs = 500;
  first.referenceOffsetMs = 251;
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
