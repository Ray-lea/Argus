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

function ids(value, count, name) {
  if (value == null) return undefined;
  const row = list(value, MAX_CORES, name);
  if (row.length !== count || new Set(row).size !== count || row.some((id) => whole(id) === null || id >= MAX_CORES))
    throw refuse(`${name} 长度、编号或唯一性错误`, `invalid length, ID or duplicate in ${name}`);
  return row;
}

// Old reports predate the anomaly marker. Only this exact version has the
// verified startup signature (same check as cpu/smu/dragon_range.rs).
function repeatedRails(version, w) {
  return version === 0x540208 && w.length > 61 && w[11] > 0 &&
    [51, 56, 61].every((i) => w[i] === w[11]) && w[53] === w[58] && w[54] === w[55] && w[59] === w[60];
}

function attempts(value) {
  return list(value, 3, "attempts").map((s) => {
    if (!["read", "failed", "empty", "busBusy"].includes(s)) throw refuse("读取结果无效", "invalid read status");
    return s;
  });
}

function sample(value) {
  const version = typeof value?.version === "string" && /^[0-9A-F]{8}$/i.test(value.version) ? Number.parseInt(value.version, 16) : null;
  const bytes = whole(value?.bytes);
  const frames = list(value?.frames, 3, "frames");
  if (!frames.length) throw refuse("采样没有数据帧", "a sample has no frames");
  if (version === null || !bytes) throw refuse("采样没有表版本或大小", "a sample without its version or size");
  const outcomes = attempts(value.attempts);
  if (outcomes.length && outcomes.filter((a) => a === "read").length !== frames.length)
    throw refuse("成功读取次数与帧数不符", "read count and frame count disagree");
  return {
    version,
    bytes,
    receivedMs: whole(value.receivedMs),
    attempts: outcomes,
    frames: frames.map((frame) => {
      const offset = Number.isSafeInteger(frame?.referenceOffsetMs) ? frame.referenceOffsetMs : null;
      const interval = whole(frame?.packageIntervalMs);
      const timely = offset !== null && Math.abs(offset) <= MAX_OFFSET_MS;
      const table = words(frame?.table, bytes);
      const anomaly = repeatedRails(version, table.words) ? "repeatedRails" : null;
      const readings = frame.readings ?? {};
      const reference = timely && !anomaly;
      const powerSkip = anomaly ?? (!timely ? "referenceTime" : !interval || interval > 1000 ? "energyInterval"
        : !(number(readings.packageWatts) > 0) ? "missingPower" : null);
      const values = (name) => list(readings[name], MAX_CORES, name).map((v) => reference ? number(v) : null);
      const coreWatts = values("coreWatts"), coreMhz = values("coreMhz"), ccdCelsius = values("ccdCelsius");
      const count = Math.max(coreWatts.length, coreMhz.length);
      const coreIds = ids(readings.coreIds, count, "coreIds");
      const smuSlots = ids(readings.smuSlots, count, "smuSlots");
      if ((smuSlots && !coreIds) || (coreIds && [coreWatts, coreMhz].some((a) => a.length && a.length !== count)))
        throw refuse("核心编号与读数不一致", "inconsistent core references");
      return {
        ms: whole(frame?.ms),
        referenceOffsetMs: offset,
        packageIntervalMs: interval,
        ...table,
        anomaly,
        powerSkip,
        readings: {
          packageWatts: powerSkip ? null : number(readings.packageWatts),
          controlCelsius: reference ? number(readings.controlCelsius) : null,
          ccdCelsius, coreWatts, coreMhz, coreIds, smuSlots,
          ccdIds: ids(readings.ccdIds, ccdCelsius.length, "ccdIds"),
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
    logicalSectorBytes: whole(value?.logicalSectorBytes),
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
  const items = list(value.items, 64, "items").map((item) => {
    const result = { code: plain(item?.code), reason: plain(item?.reason) };
    const id = item?.ecCustomerId;
    if (/^superio:[\da-f]{4}$/iu.test(result.code) && typeof id === "string" && /^0x[\da-f]{4}$/iu.test(id) && Number(id) > 0 && Number(id) < 0xffff) {
      result.ecCustomerId = id;
    }
    return result;
  });
  if (!items.length || items.some(({ code, reason }) => !code || !reason)) throw refuse("缺少适配项、特征码或原因", "missing item, hardware code or reason");
  const primary = plain(value.primary) ?? items[0].code;
  if (!items.some((item) => item.code === primary)) throw refuse("主问题不在项目中", "primary code is not listed");
  const samples = list(value.samples, 2, "samples").map((value, index) => ({ ...sample(value), number: index + 1 }));
  if (new Set(samples.map((s) => s.version)).size > 1) throw refuse("两组采样的表版本不同", "samples of different table versions");
  if (!samples.length && value.sampleState === "sampled") throw refuse("已采样的报告缺少数据", "sampled report with no samples");
  return {
    argus: plain(value.argus),
    service: plain(value.service),
    cpu: { name: plain(cpu.name), vendor: plain(cpu.vendor), family: whole(cpu.family), model: whole(cpu.model), stepping: whole(cpu.stepping), cores: whole(cpu.cores), logical: whole(cpu.logical), sockets: whole(cpu.sockets) },
    board: [board.manufacturer, board.product, board.bios].map((each) => plain(each)),
    memory: { kind: plain(memory.kind), speed: whole(memory.speed) },
    items,
    primary,
    reading: value.reading && {
      device: plain(value.reading.device), metric: plain(value.reading.metric),
      value: plain(value.reading.value) ?? number(value.reading.value), unit: plain(value.reading.unit, 20),
      source: plain(value.reading.source), state: plain(value.reading.state), firmware: plain(value.reading.firmware),
      sensorState: plain(value.reading.sensorState),
      attribute: whole(value.reading.attribute), tableVersion: plain(value.reading.tableVersion), queriedAt: whole(value.reading.queriedAt),
    },
    lastAttempts: attempts(value.lastAttempts),
    sampleFailure: plain(value.sampleFailure),
    disks: list(value.disks, 32, "disks").map(disk),
    sampleState: plain(value.sampleState),
    samples,
  };
}

/**
 * The reports in a text: a file of nothing but the JSON, or the fenced blocks of
 * an issue. Blocks that are no report, such as a settings file, are passed over.
 */
export function reportsIn(text, onError, onReport) {
  if (text.length > MAX_TEXT) throw refuse("文字过长", "too much text");
  const blocks = text.trimStart().startsWith("{") ? [text] : [...text.replace(/\r\n?/g, "\n").matchAll(/^ *(`{3,})json[^\n]*\n([\s\S]*?)\n *\1`* *$/gim)].map((match) => match[2]);
  const reports = [];
  for (const [index, block] of blocks.entries()) {
    let value;
    try {
      // #1120 masks the optional microcode number with unquoted @ signs.
      // Keep it unknown and let JSON.parse reject any other malformed values.
      value = JSON.parse(block.replace(/("microcode"\s*:\s*)@{3,}(?=\s*[,}])/, "$1null"));
    } catch {
      if (onError && /"format"\s*:/.test(block)) onError(index + 1, refuse("无法解析 JSON", "invalid JSON"));
      continue;
    }
    if (value && typeof value === "object" && "format" in value && "items" in value) {
      try {
        const report = readReport(value);
        reports.push(report);
        onReport?.(report, value, index + 1);
      } catch (error) {
        if (!onError) throw error;
        onError(index + 1, error);
      }
    }
  }
  return reports;
}

/** Equal JSON in an issue and in a comment counts once, with both citations. */
export function collectReports(texts, onError) {
  const byContent = new Map();
  let occurrence = 0;
  const canonical = (_, value) => value && typeof value === "object" && !Array.isArray(value)
    ? Object.fromEntries(Object.keys(value).sort().map((k) => [k, value[k]])) : value;
  for (const { origin, text } of texts) {
    reportsIn(text, onError && ((block, error) => onError(origin, block, error)), (report, value, block) => {
      const key = JSON.stringify(value, canonical);
      const record = byContent.get(key) ?? { report, origins: [], number: byContent.size + 1 };
      record.origins.push({ origin: plain(origin), block });
      record.lastSeen = ++occurrence;
      byContent.set(key, record);
    });
  }
  return [...byContent.values()];
}

export function reportIndex(records) {
  const byCode = new Map();
  for (const { number, report } of records) {
    for (const code of new Set(report.items.map((item) => item.code.toLowerCase()))) {
      if (!byCode.has(code)) byCode.set(code, []);
      byCode.get(code).push(number);
    }
  }
  return {
    byCode: Object.fromEntries(byCode),
    reports: records.map(({ number, origins, report: r }) => ({
      number, origins, primary: r.primary, cpu: r.cpu.name, items: r.items,
      groups: r.samples.map(groupSummary),
    })),
  };
}

function groupSummary(sample, index) {
  const watts = sample.frames.map((f) => f.readings.packageWatts).filter(Number.isFinite);
  return {
    group: sample.number ?? index + 1, version: hex(sample.version, 8), receivedMs: sample.receivedMs,
    frames: sample.frames.length, comparable: watts.length, attempts: sample.attempts,
    rangeWatts: watts.length ? [Math.min(...watts), Math.max(...watts)] : null,
  };
}

export function groupLines(samples) {
  return samples.map(groupSummary).map(({group, version, receivedMs, frames, comparable, rangeWatts, attempts}) => {
    const power = rangeWatts ? rangeWatts.map(short).join("–") + " W" : "—";
    const when = receivedMs === null ? "" : ` +${receivedMs} ms`;
    const reads = attempts.length ? ` [${attempts.join(", ")}]` : "";
    return t(`  第 ${group} 组 ${version}${when}，${frames} 帧，${comparable} 帧可核对功耗，${power}${reads}`,
      `  Group ${group} ${version}${when}, ${frames} frames, ${comparable} power references, ${power}${reads}`);
  });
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
  const frames = report.samples.flatMap((each) => each.frames).filter((f) => !f.anomaly);
  if (!frames.length) return [];
  const paired = frames.flatMap((frame, i) => frame.readings.packageWatts > 0 ? [i] : []);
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
      } else if (field === "ppt" && paired.length) {
        const agrees = paired.every((i) => values[i] > 0 && near(values[i], frames[i].readings.packageWatts, 0.05, 0.5));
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
    if (complete && paired.length) {
      const fits = paired.every((i) => watts[i] <= frames[i].readings.packageWatts * 1.15 + 2 && watts[i] >= frames[i].readings.packageWatts * 0.3);
      add(t("各供电轨功耗之和", "rails together"), null, "W", paired.map((i) => watts[i]), fits ? "agrees" : "differs", t("封装功耗的 30%–115%", "30%–115% of the package power"));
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
  const frames = samples.flatMap((each) => each.frames).filter((frame) => !frame.anomaly);
  const result = { found: [], still: [], missing: [] };
  if (!frames.length || frames.some((frame) => frame.words.length !== frames[0].words.length)) return result;
  const note = (rule, hits) => {
    const label = `${rule.name}${rule.scale ? ` (${rule.unit})` : ""}`;
    if (hits === null) result.still.push(label);
    else if (hits.length) result.found.push({ reading: label, unit: rule.unit, offsets: hits.map((at) => at * 4) });
    else result.missing.push(label);
  };
  for (const rule of SCALARS) {
    const paired = frames.filter((frame) => Number.isFinite(frame.readings[rule.name]));
    note(rule, followers(paired, paired.map((frame) => frame.readings[rule.name]), rule));
  }
  for (const rule of SERIES) {
    const rows = frames.filter((f) => f.readings[rule.name].some(Number.isFinite));
    if (!rows.length) continue;
    const key = rule.name === "ccdCelsius" ? "ccdIds" : "coreIds";
    const mapped = key === "coreIds" && rows.some((f) => f.readings.smuSlots !== undefined);
    const lanes = new Map(), owners = new Map();
    let conflict = false;
    for (const frame of rows) {
      const r = frame.readings;
      // Older reports retain scalar comparisons and the raw data. Without
      // IDs a short row cannot be safely aligned, even with the same length.
      if (!r[key] || (mapped && !r.smuSlots)) {
        conflict = true;
        break;
      }
      r[rule.name].forEach((value, i) => {
        const id = r[key][i];
        const slot = mapped ? r.smuSlots[i] : id;
        const lane = lanes.get(id) ?? { slot, frames: [], values: [] };
        if (slot !== lane.slot || (owners.has(slot) && owners.get(slot) !== id)) conflict = true;
        owners.set(slot, id);
        lanes.set(id, lane);
        if (Number.isFinite(value)) {
          lane.frames.push(frame);
          lane.values.push(value);
        }
      });
    }
    if (conflict) {
      note(rule, null);
      continue;
    }
    // Find a common base without compacting holes. A missing lane in a frame
    // contributes no measurement, and never borrows its neighbour's value.
    let starts = null;
    for (const { slot, frames: paired, values } of lanes.values()) {
      const hits = followers(paired, values, rule);
      if (hits === null) continue;
      const bases = new Set(hits.filter((i) => i >= slot).map((i) => i - slot));
      starts = starts === null ? [...bases] : starts.filter((start) => bases.has(start));
    }
    // A lane measured only once cannot nominate a base, but it can reject
    // one found through another lane with varying readings.
    if (starts) starts = starts.filter((base) => [...lanes.values()].every(({ slot, frames: paired, values }) =>
      paired.every((frame, i) => near(frame.words[base + slot] / (rule.scale ?? 1), values[i], rule.share, rule.least))));
    note(rule, starts);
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
export function fixtures(report, local, { group, prefix = "" } = {}) {
  if (!report.samples.length) return [];
  const layout = [...local.layouts, ...local.candidates].find((item) => item.version === report.samples[0].version);
  validateTable(report, layout);
  if (!eligible(report.cpu, layout)) throw refuse("此处理器型号尚未核实，请先核对布局", "verify the layout on this processor before exporting fixtures");
  const { family, model, cores } = report.cpu;
  return report.samples.flatMap((each, index) => {
    if (group !== undefined && group !== index + 1) return [];
    const frame = each.frames.findLast((f) => !f.anomaly);
    if (!frame) throw refuse("该组全为异常帧，保留原始报告供检查", "this group only has anomalous frames; inspect the original report");
    const name = `${prefix}smu-${each.version.toString(16).padStart(6, "0")}-${index ? "last" : "first"}`;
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
    ...report.items.map((item) => {
      const ec = item.ecCustomerId ? ` · EC ${item.ecCustomerId}` : "";
      return `${item.code === report.primary ? t("主问题", "Primary") : t("其他项目", "Related")}: ${known(item.code)} (${known(item.reason)})${ec}`;
    }),
  ];

  if (report.reading) {
    const r = report.reading;
    lines.push(`${r.device} · ${r.metric}: ${r.value ?? "—"} ${r.unit} (${r.source} / ${r.state})`);
    if (r.sensorState) lines.push(`  ${t("内核传感器", "Kernel sensors")}: ${r.sensorState}`);
    if (r.firmware) lines.push(`  ${t("固件", "Firmware")}: ${r.firmware}`);
    if (r.attribute !== null) lines.push(`  SMART: ${hex(r.attribute)}`);
    if (r.tableVersion) lines.push(`  SMU: ${r.tableVersion}`);
    if (r.queriedAt !== null && r.queriedAt <= 8.64e15) lines.push(`  ${t("读取时间", "Read at")}: ${new Date(r.queriedAt).toISOString()}`);
  }
  if (report.sampleFailure) lines.push(`${t("传感器状态", "Sensor status")}: ${report.sampleFailure}`);
  if (report.lastAttempts.length) lines.push(`${t("最近读取", "Latest reads")}: ${report.lastAttempts.join(", ")}`);
  for (const each of report.disks) {
    lines.push("", `${t("磁盘", "Disk")}: ${known(each.model)}; ${t("固件", "firmware")} ${known(each.firmware)}; ${known(each.bus)}${each.usb ? `; USB ${each.usb}` : ""}`);
    if (each.logicalSectorBytes) lines.push(`  ${t("逻辑扇区", "Logical sector")}: ${each.logicalSectorBytes} B`);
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
    lines.push(...groupLines(samples));
    if (frames.some(({ readings: r }) => (!r.coreIds && (r.coreWatts.length || r.coreMhz.length)) || (!r.ccdIds && r.ccdCelsius.length)))
      lines.push(t("  旧报告缺少核心或 CCD 编号，跳过对应数组的位置搜索。", "  Missing core or CCD IDs, skipping the corresponding array search."));
    for (const [i, f] of frames.entries()) if (f.powerSkip) {
      const reason = {
        repeatedRails: t("供电字段异常重复，跳过该帧的所有比较", "repeated rail fields, all comparisons skipped"),
        referenceTime: t("参考时间未知或相差超过 250 ms", "unknown reference time or over 250 ms apart"),
        energyInterval: t("功耗计量间隔未知或超出 1–1000 ms", "energy interval missing or outside 1–1000 ms"),
        missingPower: t("缺少有效的封装功耗", "no valid package power"),
      }[f.powerSkip];
      lines.push(t(`  第 ${i+1} 帧跳过功耗对照，${reason}`, `  Frame ${i+1} skipped for power comparison, ${reason}`));
    }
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
