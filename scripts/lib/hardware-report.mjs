// Reads the hardware support reports that users attach to issues
// (crates/argus-view-logic/src/hardware_report.rs) and checks an SMU table
// against what the other sensors read at the same moment
// (scripts/hardware-report.mjs). Pure, so that it can be tested without GitHub.
//
// A report is whatever somebody posted: every value is checked for its type and
// its size before it is used, and text goes out without control characters.
import { t } from "./console-language.mjs";

const FORMAT = 1;
/** The signed module maps one page, whatever the size of the table. */
const PAGE = 4096;
// Half the spacing between table reads in smu_sample.rs.
const MAX_OFFSET_MS = 250;
const MAX_TEXT = 1 << 20;
const MAX_CORES = 256;

function refuse(zh, en) {
  return new Error(t(`报告的格式不符：${zh}`, `not a valid report: ${en}`));
}

/** One line of printable text, short enough for a terminal. */
export function plain(value, length = 120) {
  if (typeof value !== "string") return null;
  return (
    value
      .replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]+/gu, " ")
      .trim()
      .slice(0, length) || null
  );
}

const list = (value, most, name) => {
  if (value === undefined || value === null) return [];
  if (!Array.isArray(value) || value.length > most) throw refuse(`${name} 不是数组或过长`, `${name} is no array or too long`);
  return value;
};
const number = (value) => (typeof value === "number" && Number.isFinite(value) ? value : null);
const whole = (value) => (Number.isSafeInteger(value) && value >= 0 ? value : null);

/** The words of a table, or an error for what is no Base64 of whole floats. */
function words(text, bytes) {
  if (typeof text !== "string" || text.length > PAGE * 2 || !/^[A-Za-z0-9+/]*={0,2}$/.test(text)) throw refuse("table 不是 Base64", "table is no Base64");
  const raw = Buffer.from(text, "base64");
  if (raw.toString("base64") !== text || !raw.some(Boolean)) throw refuse("table 编码错误或全为零", "invalid or all-zero table");
  if (bytes % 4 || raw.length !== Math.min(bytes, PAGE)) throw refuse(`table 为 ${raw.length} 字节，表大小为 ${bytes}`, `a table of ${raw.length} bytes where ${bytes} are expected`);
  return { raw, words: Array.from({ length: raw.length / 4 }, (_, at) => raw.readFloatLE(at * 4)) };
}

function sample(value) {
  const version = typeof value?.version === "string" && /^[0-9A-F]{8}$/i.test(value.version) ? Number.parseInt(value.version, 16) : null;
  const bytes = whole(value?.bytes);
  const frames = list(value?.frames, 3, "frames");
  if (!frames.length) throw refuse("采样没有数据帧", "a sample has no frames");
  if (version === null || !bytes) throw refuse("采样没有表版本或大小", "a sample without its version or size");
  return {
    version,
    bytes,
    frames: frames.map((frame) => {
      const offset = Number.isSafeInteger(frame?.referenceOffsetMs) ? frame.referenceOffsetMs : null;
      const interval = whole(frame?.packageIntervalMs);
      const timely = offset !== null && Math.abs(offset) <= MAX_OFFSET_MS;
      const readings = timely ? frame.readings ?? {} : {};
      const values = (name) => list(readings[name], MAX_CORES, name).map(number);
      return {
        ms: whole(frame?.ms),
        referenceOffsetMs: offset,
        packageIntervalMs: interval,
        ...words(frame?.table, bytes),
        readings: {
          packageWatts: interval && interval <= 1000 ? number(readings.packageWatts) : null,
          controlCelsius: number(readings.controlCelsius),
          ccdCelsius: values("ccdCelsius"),
          coreWatts: values("coreWatts"),
          coreMhz: values("coreMhz"),
        },
      };
    }),
  };
}

function attribute(row) {
  const [id, flags, current, worst, threshold, raw] = list(row, 6, "smart");
  const byte = (value) => Number.isInteger(value) && value >= 0 && value <= 255;
  if (!byte(id) || !byte(current) || !byte(worst) || !(threshold === null || byte(threshold)) || typeof flags !== "string" || typeof raw !== "string" || !/^[0-9A-F]{4}$/i.test(flags) || !/^[0-9A-F]{12}$/i.test(raw)) throw refuse("smart 的一行", "a row of smart");
  return { id, flags, current, worst, threshold, raw: Buffer.from(raw, "hex").readUIntLE(0, 6), rawHex: raw.toUpperCase() };
}

function disk(value) {
  return {
    code: plain(value?.code),
    model: plain(value?.model),
    firmware: plain(value?.firmware),
    bus: plain(value?.bus),
    usb: value?.usb ? [value.usb.vendor, value.usb.product, value.usb.revision].map((each) => plain(each, 8) ?? "?").join(":") : null,
    smartSource: plain(value?.smartSource),
    smart: list(value?.smart, 64, "smart").map(attribute),
    queries: Object.entries(value?.queries ?? {})
      .slice(0, 32)
      .map(([query, state]) => `${plain(query, 40)} ${plain(state, 40)}`),
  };
}

/** What a report says, with every value checked. */
export function readReport(value) {
  if (value?.format !== FORMAT) throw refuse(`format 为 ${plain(String(value?.format), 20)}，脚本只认识 ${FORMAT}`, `format ${plain(String(value?.format), 20)} where this script knows ${FORMAT}`);
  const { cpu = {}, board = {}, memory = {} } = value;
  const items = list(value.items, 64, "items").map((item) => ({ code: plain(item?.code), reason: plain(item?.reason) }));
  if (!items.length || items.some(({ code, reason }) => !code || !reason)) throw refuse("缺少适配项、特征码或原因", "missing item, hardware code or reason");
  const samples = list(value.samples, 2, "samples").map(sample);
  if (new Set(samples.map((s) => s.version)).size > 1) throw refuse("两组采样的表版本不同", "samples of different table versions");
  if (!samples.length && value.sampleState === "sampled") throw refuse("已采样的报告缺少数据", "sampled report with no samples");
  return {
    argus: plain(value.argus),
    service: plain(value.service),
    cpu: { name: plain(cpu.name), vendor: plain(cpu.vendor), family: whole(cpu.family), model: whole(cpu.model), stepping: whole(cpu.stepping), cores: whole(cpu.cores), logical: whole(cpu.logical), sockets: whole(cpu.sockets) },
    board: [board.manufacturer, board.product, board.bios].map((each) => plain(each)),
    memory: { kind: plain(memory.kind), speed: whole(memory.speed) },
    items,
    disks: list(value.disks, 32, "disks").map(disk),
    sampleState: plain(value.sampleState),
    samples,
  };
}

/**
 * The reports in a text: a file of nothing but the JSON, or the fenced blocks of
 * an issue. Blocks that are no report, such as a settings file, are passed over.
 */
export function reportsIn(text, onError) {
  if (text.length > MAX_TEXT) throw refuse("文字过长", "too much text");
  const blocks = text.trimStart().startsWith("{") ? [text] : [...text.replace(/\r\n?/g, "\n").matchAll(/^ *(`{3,})json[^\n]*\n([\s\S]*?)\n *\1`* *$/gim)].map((match) => match[2]);
  const reports = [];
  for (const [index, block] of blocks.entries()) {
    let value;
    try {
      value = JSON.parse(block);
    } catch {
      if (onError && /"format"\s*:/.test(block)) onError(index + 1, refuse("无法解析 JSON", "invalid JSON"));
      continue;
    }
    if (value && typeof value === "object" && "format" in value && "items" in value) {
      try {
        reports.push(readReport(value));
      } catch (error) {
        if (!onError) throw error;
        onError(index + 1, error);
      }
    }
  }
  return reports;
}

// --- the fields of a layout -------------------------------------------------

/** Name, field of the layout and accepted range, as `decode` in sensors/cpu/smu.rs has them. */
const FIELDS = [
  ["fclk", 50, 10000, "MHz"],
  ["uclk", 50, 10000, "MHz"],
  ["mclk", 50, 10000, "MHz"],
  ["soc_voltage", 0.1, 2.5, "V"],
  ["misc_voltage", 0.1, 2.5, "V"],
  ["vddp", 0.1, 2, "V"],
  ["vddg_iod", 0.1, 2, "V"],
  ["vddg_ccd", 0.1, 2, "V"],
];
const RAILS = { 2: ["core", "soc"], 3: ["core", "soc", "misc"], 4: ["core", "core2", "soc", "misc"] };

const near = (value, expected, share, least = 0) => Math.abs(value - expected) <= Math.max(Math.abs(expected) * share, least);
const word = (frame, offset) => (offset >= 0 && offset % 4 === 0 ? frame.words[offset / 4] : undefined);
const within = (value, low, high) => value !== undefined && value >= low && value <= high;

/** The service uses the same inclusive family/model limits in amd-smu.json. */
function eligible(cpu, layout) {
  const p = layout.processor;
  return cpu.vendor === "AuthenticAMD" && cpu.family !== null && cpu.model !== null &&
    (!p || (cpu.family === p.family && cpu.model >= p.first && cpu.model <= p.last));
}

function validateTable(report, layout) {
  const { cpu, samples, items } = report;
  if (!layout || !samples.length || samples.some((s) => s.version !== layout.version || s.bytes !== layout.bytes || !s.frames.length || s.frames.some((f) => f.raw.length !== Math.min(layout.bytes, PAGE)))) {
    throw refuse(`表版本或大小与本地布局不符（应为 ${layout?.bytes ?? "?"} 字节）`, `version or size differs from local layout (expected ${layout?.bytes ?? "?"} bytes)`);
  }
  const ids = items.filter(({ code }) => /^amd-smu:/i.test(code));
  const code = "amd-smu:" + layout.version.toString(16).padStart(8, "0");
  const suffix = [cpu.family, cpu.model].map((n) => n?.toString(16).padStart(2, "0")).join("-");
  const actual = ids[0]?.code.toLowerCase();
  if (cpu.vendor !== "AuthenticAMD" || cpu.family === null || cpu.model === null || ids.length !== 1 ||
      !(actual === code || actual === code + ":" + suffix) || (ids[0]?.reason === "processorModel" && actual === code)) {
    throw refuse("特征码、处理器与采样版本不一致", "hardware code, CPU and sample version disagree");
  }
}

/**
 * Every field of `layout` in every frame, and what speaks for or against it:
 * `agrees` and `differs` compare with an independent reading, `range` is a value
 * no such field can have, and `alone` has nothing to be compared with.
 */
export function checkLayout(report, layout) {
  validateTable(report, layout);
  const verifiedModel = eligible(report.cpu, layout);
  const frames = report.samples.filter((each) => each.version === layout.version).flatMap((each) => each.frames);
  const series = (offset) => frames.map((frame) => word(frame, offset));
  const result = [];
  const add = (field, offset, unit, values, verdict, against) => result.push({ field, offset, unit, values, verdict: !verifiedModel && verdict === "agrees" ? "unverified" : verdict, against });

  // Byte offsets shared with the service. Check PPT against independent
  // package energy only when both clocks and the measurement interval fit.
  if (layout.power_header) {
    for (const [field, offset] of Object.entries(layout.power_header)) {
      const values = series(offset);
      const unit = field.startsWith("ppt") ? "W" : "A";
      const low = field.endsWith("_limit") ? 1 : 0;
      if (!values.every((v) => within(v, low, 2000))) {
        add(field, offset, unit, values, "range", `${low}–2000`);
      } else if (field === "ppt" && frames.every((f) => f.readings.packageWatts > 0)) {
        const agrees = values.every((v, i) => v > 0 && near(v, frames[i].readings.packageWatts, 0.05, 0.5));
        add(field, offset, unit, values, agrees ? "agrees" : "differs", t("封装功耗", "package power"));
      } else {
        add(field, offset, unit, values, "alone");
      }
    }
    return result;
  }

  // The memory clock idles below the rated one, so the highest frame counts.
  const rated = report.memory.speed ? report.memory.speed / 2 : null;
  const mclk = series(layout.mclk);
  const compared = {
    mclk: (values) => rated && [near(Math.max(...values), rated, 0.03), t(`额定 ${rated} MHz`, `rated ${rated} MHz`)],
    uclk: (values) => mclk.every((clock) => within(clock, 50, 10000)) && [values.every((clock, at) => near(clock, mclk[at], 0.03) || near(clock, mclk[at] / 2, 0.03)), t("内存频率或其一半", "the memory clock or half of it")],
  };
  for (const [field, low, high, unit] of FIELDS) {
    if (!(layout[field] >= 0)) continue;
    const values = series(layout[field]);
    if (!values.every((value) => within(value, low, high))) {
      add(field, layout[field], unit, values, "range", `${low}–${high}`);
      continue;
    }
    const [same, against] = compared[field]?.(values) || [];
    add(field, layout[field], unit, values, same === undefined ? "alone" : same ? "agrees" : "differs", against);
  }

  if (layout.svi3 >= 0) {
    const rails = RAILS[layout.rails] ?? [];
    const watts = frames.map(() => 0);
    let complete = rails.length > 0;
    rails.forEach((rail, index) => {
      const offset = layout.svi3 + index * layout.stride;
      const volts = series(offset + 4);
      const amps = series(offset + 8);
      const valid = volts.every((value) => within(value, 0.1, 2.5)) && amps.every((value) => within(value, 0, 2000));
      complete &&= valid;
      volts.forEach((value, at) => (watts[at] += value * amps[at]));
      add(`svi3.${rail} V`, offset + 4, "V", volts, valid ? "alone" : "range", "0.1–2.5");
      add(`svi3.${rail} A`, offset + 8, "A", amps, valid ? "alone" : "range", "0–2000");
    });
    // The rails end at the package: together they cannot draw much more than it.
    const known = frames.every((frame) => frame.readings.packageWatts > 0);
    if (complete && known) {
      const fits = watts.every((value, at) => value <= frames[at].readings.packageWatts * 1.15 + 2 && value >= frames[at].readings.packageWatts * 0.3);
      add(t("各供电轨功耗之和", "rails together"), null, "W", watts, fits ? "agrees" : "differs", t("封装功耗的 30%–115%", "30%–115% of the package power"));
    }
  }
  return result;
}

// --- fields without an offset -----------------------------------------------

/** How far a word may lie from a reading of the same moment, and by how much the reading must have moved. */
const SCALARS = [
  { name: "packageWatts", unit: "W", share: 0.05, least: 0.5, moved: 2 },
  { name: "controlCelsius", unit: "°C", share: 0, least: 1.5, moved: 5 },
];
const SERIES = [
  { name: "ccdCelsius", unit: "°C", share: 0, least: 1.5, moved: 5 },
  { name: "coreWatts", unit: "W", share: 0.15, least: 0.15, moved: 0.5 },
  { name: "coreMhz", unit: "MHz", share: 0.05, least: 50, moved: 300 },
  // Core clocks stand in GHz in the known tables.
  { name: "coreMhz", unit: "GHz", scale: 0.001, share: 0.05, least: 50, moved: 300 },
];

/** Words that followed `values` through every frame; none when the reading stood still, as chance would find them. */
function followers(frames, values, { share, least, moved, scale = 1 }) {
  if (values.length < 2 || values.some((value) => value === null) || Math.max(...values) - Math.min(...values) < moved) return null;
  const found = [];
  for (let at = 0; at < frames[0].words.length; at++) if (frames.every((frame, index) => near(frame.words[at] / scale, values[index], share, least))) found.push(at);
  return found;
}

/**
 * Where the independent readings turn up in the table: a hint for offsets that
 * no layout names, not a proof. A row of cores counts only as a whole, in words
 * that follow one another; `still` lists what did not change enough to tell.
 */
export function searchTable(samples) {
  const frames = samples.flatMap((each) => each.frames);
  const result = { found: [], still: [], missing: [] };
  if (!frames.length || frames.some((frame) => frame.words.length !== frames[0].words.length)) return result;
  const note = (rule, hits) => {
    const label = `${rule.name}${rule.scale ? ` (${rule.unit})` : ""}`;
    if (hits === null) result.still.push(label);
    else if (hits.length) result.found.push({ reading: label, unit: rule.unit, offsets: hits.map((at) => at * 4) });
    else result.missing.push(label);
  };
  for (const rule of SCALARS)
    note(
      rule,
      followers(
        frames,
        frames.map((frame) => frame.readings[rule.name]),
        rule,
      ),
    );
  for (const rule of SERIES) {
    const count = frames[0].readings[rule.name].length;
    if (!count || frames.some((frame) => frame.readings[rule.name].length !== count)) continue;
    const each = Array.from({ length: count }, (_, core) =>
      followers(
        frames,
        frames.map((frame) => frame.readings[rule.name][core]),
        rule,
      ),
    );
    if (each.some((hits) => hits === null)) note(rule, null);
    else note(rule, each[0].filter((start) => each.every((hits, core) => hits.includes(start + core))));
  }
  return result;
}

/** The byte after the last word that is not zero in any frame: a table shorter than its size ends early. */
export function usedBytes(samples) {
  const frames = samples.flatMap((each) => each.frames);
  let last = 0;
  for (const frame of frames) frame.words.forEach((value, at) => value !== 0 && (last = Math.max(last, at + 1)));
  return last * 4;
}

/**
 * Test data of a report: the last frame of every sample, once the values have
 * settled, with nothing of the computer but what decoding needs.
 */
export function fixtures(report, local) {
  if (!report.samples.length) return [];
  const layout = [...local.layouts, ...local.candidates].find((item) => item.version === report.samples[0].version);
  validateTable(report, layout);
  if (!eligible(report.cpu, layout)) throw refuse("此处理器型号尚未核实，请先核对布局", "verify the layout on this processor before exporting fixtures");
  const { family, model, cores } = report.cpu;
  return report.samples.flatMap((each, index) => {
    const frame = each.frames.at(-1);
    if (!frame) return [];
    const name = `smu-${each.version.toString(16).padStart(6, "0")}-${index ? "last" : "first"}`;
    const data = { version: `0x${each.version.toString(16).toUpperCase().padStart(6, "0")}`, bytes: each.bytes, cpu: { family, model, cores }, memorySpeed: report.memory.speed, referenceOffsetMs: frame.referenceOffsetMs, packageIntervalMs: frame.packageIntervalMs, readings: frame.readings };
    return [
      { name: `${name}.bin`, data: frame.raw },
      { name: `${name}.json`, data: `${JSON.stringify(data, null, 2)}\n` },
    ];
  });
}

// --- output -----------------------------------------------------------------

const hex = (value, digits = 0) => `0x${value.toString(16).toUpperCase().padStart(digits, "0")}`;
const short = (value) => (value === undefined || !Number.isFinite(value) ? "—" : String(Number(value.toPrecision(5))));
const VERDICTS = {
  unverified: () => t("此型号待核对", "unverified on this processor"),
  agrees: () => t("相符", "agrees"),
  differs: () => t("不符", "differs"),
  range: () => t("超出范围", "out of range"),
  alone: () => t("无对照", "nothing to compare"),
};
const known = (value) => value ?? t("未知", "unknown");

/** What the script prints for one report. `layouts` and `candidates` are the local files. */
export function reportLines(report, { layouts, candidates }) {
  const { cpu, board, memory } = report;
  const id = [cpu.family, cpu.model].map((value) => (value === null ? "?" : hex(value))).join(" / ");
  const lines = [
    `${t("处理器", "Processor")}: ${known(cpu.name)} (${known(cpu.vendor)} ${id} / ${cpu.stepping ?? "?"}, ${cpu.cores ?? "?"} / ${cpu.logical ?? "?"})`,
    `${t("主板", "Motherboard")}: ${board.map(known).join("; ")}`,
    `${t("内存", "Memory")}: ${known(memory.kind)}, ${memory.speed ?? "?"} MT/s`,
    `Argus: ${known(report.argus)}, ${t("服务", "service")} ${known(report.service)}`,
    ...report.items.map((item) => `${t("未适配", "Not supported")}: ${known(item.code)} (${known(item.reason)})`),
  ];

  for (const each of report.disks) {
    lines.push("", `${t("磁盘", "Disk")}: ${known(each.model)}; ${t("固件", "firmware")} ${known(each.firmware)}; ${known(each.bus)}${each.usb ? `; USB ${each.usb}` : ""}`);
    if (each.queries.length) lines.push(`  ${each.queries.join(", ")}`);
    for (const row of each.smart) lines.push(`  ${String(row.id).padStart(3)}  ${String(row.current).padStart(3)} ${String(row.worst).padStart(3)} ${String(row.threshold ?? "—").padStart(3)}  ${row.rawHex}  ${row.raw}`);
  }

  if (report.sampleState && report.sampleState !== "sampled" && report.samples.length) {
    lines.push(t(`最近一次采样失败，已保留此前的数据：${report.sampleState}`, `Last attempt failed, previous data retained: ${report.sampleState}`));
  }
  const sampled = report.samples.filter((each) => each.frames.length);
  if (!sampled.length) {
    if (report.sampleState) lines.push("", `${t("没有采样数据", "No sampled table")}: ${report.sampleState}`);
    return lines;
  }
  for (const version of new Set(sampled.map((each) => each.version))) {
    const samples = sampled.filter((each) => each.version === version);
    const frames = samples.flatMap((each) => each.frames);
    lines.push("", `${t("SMU 表", "SMU table")} ${hex(version, 6)}: ${t(`${samples[0].bytes} 字节，末个非零值止于 ${usedBytes(samples)}；${samples.length} 次采样，共 ${frames.length} 帧`, `${samples[0].bytes} bytes, last value ends at ${usedBytes(samples)}; ${samples.length} sample(s), ${frames.length} frames`)}`);
    lines.push(`  ${t("封装功耗", "Package power")}: ${frames.map((frame) => short(frame.readings.packageWatts ?? undefined)).join(" ")} W`);
    lines.push(`  ${t("各组帧数", "Frames per sample")}: ${samples.map((each) => each.frames.length).join(" / ")}`);
    lines.push(`  ${t("对照时间差", "Reference offsets")}: ${frames.map((f) => f.referenceOffsetMs ?? "?").join(" ")} ms`);
    lines.push(`  ${t("封装功耗计量间隔", "Package power intervals")}: ${frames.map((f) => f.packageIntervalMs ?? "?").join(" ")} ms`);
    if (frames.some((f) => f.referenceOffsetMs === null || Math.abs(f.referenceOffsetMs) > MAX_OFFSET_MS)) lines.push(t("  时间差未知或超过 250 ms 的帧跳过同期对照。", "  Skipping comparisons for unknown reference times or offsets beyond 250 ms."));

    const confirmed = layouts.find((layout) => layout.version === version);
    const layout = confirmed ?? candidates.find((each) => each.version === version);
    if (layout) {
      lines.push(`  ${!eligible(cpu, layout) ? t("仅在其他型号核对过，以下为试算", "Verified only on other processors, tentative values") : confirmed ? t("按已适配的布局", "By the confirmed layout") : t("按候选布局", "By the candidate layout")}:`);
      for (const { field, offset, unit, values, verdict, against } of checkLayout(report, layout)) lines.push(`    ${field}${offset === null ? "" : ` @${hex(offset)}`}: ${values.map(short).join(" ")} ${unit}  ${VERDICTS[verdict]()}${against ? ` (${against})` : ""}`);
    } else lines.push(`  ${t("本地没有该版本的布局", "No local layout for this version")}`);

    const { found, still, missing } = searchTable(samples);
    lines.push(`  ${t("与其他传感器同步变化的位置（线索，不是结论）", "Words that follow the other sensors (a hint, no proof)")}:`);
    for (const { reading, offsets } of found) lines.push(`    ${reading}: ${offsets.slice(0, 8).map((offset) => hex(offset)).join(", ")}${offsets.length > 8 ? " …" : ""}`);
    if (missing.length) lines.push(`    ${t("未找到", "not found")}: ${missing.join(", ")}`);
    if (still.length) lines.push(`    ${t("读数变化太小或缺失，无法判断", "missing or too steady to tell")}: ${still.join(", ")}`);
  }
  return lines;
}
