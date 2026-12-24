/** @jsxImportSource @/components/replica/i18n */
"use client";
import { useRef, useState, type CSSProperties, type ReactNode } from "react";
import { machine, thousands } from "./model";
import { scaleOf, Segments, useIsoLayoutEffect } from "./widgets";

// The disk's details page as the app draws it (performance/disk_details.rs):
// health, device information and the NVMe SMART/health log as cards, read
// once each time the page opens and again from the head's button.

// The demo's clock: 21:36 when the window opened (Pages.tsx's history).
const START = 21 * 3600 + 36 * 60;
// An NVMe data unit is a thousand 512-byte sectors.
const UNIT = 512_000;
const TB = 1024 ** 4;
// Health tiles three a row where each gets 170 px, else one a row.
const TILE_MIN = 170;
const TILE_GAP = 24;
// Space between a table's columns, and between tables side by side.
const CELL_GAP = 12;
const GROUP_GAP = 28;
// Once no further table may stand beside it, a table is drawn at most this
// many times as wide as its text needs: width beyond that goes between the
// tables instead of between a name and its figures.
const TABLE_STRETCH = 2;
// How far names may be squeezed into wrapping before a row puts its figures
// under the name: down to this share of the widest name.
const NAME_SQUEEZE = 0.6;
// Groups side by side need the shortest column to reach this share of the
// tallest, as two parts of three.
const EVEN_COLUMNS = [2, 3];
// Remaining life at or below which the drive counts as worn.
const WORN = 10;

// What the drive reports. The live temperature is the overview's; the log
// is as it was when read, its counters moving on with the disk's activity.
const identity = {
  // Protocol identity first: Windows' generic serial can be the namespace's
  // EUI-64 instead of the manufacturer's SN (fictional values).
  sources: [
    { model: machine.disk, firmware: "4B2QJXD7", serial: "S7DPNJ0X402719K" },
    { model: "Samsung SSD 990 PRO 2TB", firmware: "4B2QJXD7", serial: "0025_3852_41B0_7C1E." },
  ],
  capacity: 2_000_398_934_016,
  warning: 90,
  critical: 95,
};
const pick = (field: "model" | "firmware" | "serial") =>
  identity.sources.map((s) => s[field].trim()).find(Boolean) ?? "—";
function healthLog(seconds: number) {
  const t = Math.max(0, seconds);
  return {
    criticalWarning: 0,
    availableSpare: 100,
    spareThreshold: 10,
    percentageUsed: 3,
    mediaErrors: 0,
    errorLogEntries: 0,
    dataUnitsRead: 38_215_904 + Math.floor(t * 61),
    dataUnitsWritten: 29_604_118 + Math.floor(t * 23),
    hostReadCommands: 412_906_537 + Math.floor(t * 1_480),
    hostWriteCommands: 318_442_091 + Math.floor(t * 620),
    controllerBusyMinutes: 1_734 + Math.floor(t / 600),
    powerCycles: 612,
    powerOnHours: 2_846 + Math.floor(t / 3600),
    unsafeShutdowns: 23,
    kelvin: 314,
    sensors: [314, 320],
    warningMinutes: 0,
    criticalMinutes: 0,
    transitions: [3, 0],
    thermalSeconds: [127, 0],
  };
}
type Log = ReturnType<typeof healthLog>;

// Critical warning bits, the reason each names and how bad it is: running
// hot is a caution, the rest mean the drive is failing.
const WARNINGS: [number, string, number][] = [
  [0x01, "可用备用空间低于阈值", 2],
  [0x02, "温度超出阈值", 1],
  [0x04, "可靠性下降", 2],
  [0x08, "介质已转为只读", 2],
  [0x10, "易失性存储备份设备故障", 2],
  [0x20, "持久性内存区域已转为只读", 2],
];
const STATUS = ["良好", "注意", "异常"];
// Each condition's colour, which the health bars share: the life bar the
// status's, the temperature its condition against the drive's thresholds,
// the spare green until it falls below its threshold.
const TONE = ["var(--a-net)", "var(--a-io)", "var(--a-danger)"];
const life = (log: Log) => Math.max(0, 100 - log.percentageUsed);
const spareLow = (log: Log) => log.availableSpare < log.spareThreshold;
function warnings(log: Log) {
  const named = WARNINGS.filter(([bit]) => log.criticalWarning & bit);
  // A later revision may define more bits: worth a look, not a verdict.
  if (log.criticalWarning & ~0x3f) named.push([0, "其他严重警告", 1]);
  return named;
}
// The drive's condition and the reasons for it; the warning bits are kept
// apart from the remaining life.
function assess(log: Log): [number, string[]] {
  const found = warnings(log);
  if (spareLow(log) && !(log.criticalWarning & 0x01)) found.push([0x01, "可用备用空间低于阈值", 2]);
  if (log.mediaErrors > 0) found.push([0, "存在介质与数据完整性错误", 1]);
  if (life(log) <= WORN) found.push([0, "剩余寿命不高于 10%", 1]);
  return [Math.max(0, ...found.map(([, , level]) => level)), found.map(([, reason]) => reason)];
}
// How hot the drive runs against the thresholds it reports: a condition, as
// the health status's, so that the bar takes the same colours.
const temperatureCondition = (celsius: number, warning?: number, critical?: number) =>
  critical !== undefined && celsius >= critical ? 2 : warning !== undefined && celsius >= warning ? 1 : 0;
// Reasons in a list, each translated on its own.
const list = (reasons: string[]) => reasons.flatMap((reason, i) => (i ? ["、", reason] : [reason]));
const capacity = (bytes: number) => (bytes >= TB ? (bytes / TB).toFixed(1) + " TB" : Math.round(bytes / 1024 ** 3) + " GB");
const celsius = (kelvin: number) => Math.round(kelvin - 273.15) + " °C";
function clockText(seconds: number) {
  const s = ((Math.round(seconds) % 86400) + 86400) % 86400;
  const pad = (v: number) => String(Math.floor(v)).padStart(2, "0");
  return `${pad(s / 3600)}:${pad((s % 3600) / 60)}:${pad(s % 60)}`;
}

// Splits weights into at most `columns` runs, in order, keeping the tallest
// run as short as possible: its height and the run lengths.
function balance(weights: number[], columns: number): [number, number[]] {
  const sum = (w: number[]) => w.reduce((a, b) => a + b, 0);
  if (columns <= 1 || weights.length <= 1) return [sum(weights), [weights.length]];
  let best: [number, number[]] = [Infinity, []];
  for (let first = 1; first < weights.length; first++) {
    const [rest, runs] = balance(weights.slice(first), columns - 1);
    const tallest = Math.max(rest, sum(weights.slice(0, first)));
    if (tallest < best[0]) best = [tallest, [first, ...runs]];
  }
  return best;
}

// How many rows each table of a band takes when a group of `rows` is laid
// across `tables` tables: no table of a single row while another has several.
function bandRows(rows: number, tables: number): number {
  const used = Math.max(1, Math.min(tables, Math.ceil(rows / 2)));
  return Math.max(1, Math.ceil(rows / used));
}

// How groups of rows share the tables that fit side by side: whole groups
// in each column where that leaves the columns about even, or where laying
// each group's rows across the width would come out taller (how many each
// takes), otherwise null, for each group's rows across the width, so that a
// short group does not leave the space under it empty.
function arrange(rows: number[], tables: number): number[] | null {
  if (tables <= 1 || rows.length <= 1) return [rows.length];
  // Each group's rows plus its header and the gap under it.
  const weights = rows.map((count) => count + 2);
  const bands = rows.reduce((sum, count) => sum + bandRows(count, tables) + 2, 0);
  const [tallest, runs] = balance(weights, tables);
  let taken = 0;
  const heights = runs.map((run) => {
    const height = weights.slice(taken, taken + run).reduce((a, b) => a + b, 0);
    taken += run;
    return height;
  });
  const [part, whole] = EVEN_COLUMNS;
  const even = Math.min(...heights) * whole >= tallest * part;
  return runs.length === tables && (even || tallest < bands) ? runs : null;
}
// How tables are drawn in the width there is: how many stand side by side,
// the widest one is drawn, how wide each column of figures is, and whether
// the figures go under the name. Columns are as wide as their text, so a name
// and its figures sit as close as the width allows; width left over goes
// evenly to the columns of figures, which are right-aligned.
function fitTables(width: number, name: number, cells: number[], most: number) {
  const figures = cells.reduce((a, b) => a + b, 0) + CELL_GAP * cells.length;
  const natural = name + figures;
  const tables = Math.max(1, Math.min(most, Math.floor((width + GROUP_GAP) / (natural + GROUP_GAP))));
  const share = (width - GROUP_GAP * (tables - 1)) / tables;
  const limit = tables === most && share > natural * TABLE_STRETCH ? natural * TABLE_STRETCH : undefined;
  const each = limit ?? share;
  const spare = Math.max(0, (each - natural) / Math.max(1, cells.length));
  return { tables, limit, cells: cells.map((cell) => Math.floor(cell + spare)), stacked: each < figures + name * NAME_SQUEEZE };
}

interface Attribute {
  name: string;
  value: ReactNode;
  raw: string;
  alert?: boolean;
}
// The SMART/health log's fields in three groups: health, usage and
// temperature, raw values in the regional grouping or in hexadecimal.
function attributes(log: Log, hex: boolean): [string, Attribute[]][] {
  const n = thousands;
  const raw = (v: number) => (hex ? "0x" + v.toString(16).toUpperCase() : thousands(v));
  const named = warnings(log).map(([, reason]) => reason);
  return [
    [
      "健康",
      [
        {
          name: "严重警告",
          value: named.length ? list(named) : "无",
          // A bit field: both digits even in hexadecimal.
          raw: hex ? "0x" + log.criticalWarning.toString(16).toUpperCase().padStart(2, "0") : String(log.criticalWarning),
          alert: log.criticalWarning !== 0,
        },
        { name: "可用备用空间", value: log.availableSpare + "%", raw: raw(log.availableSpare), alert: spareLow(log) },
        { name: "可用备用空间阈值", value: log.spareThreshold + "%", raw: raw(log.spareThreshold) },
        { name: "已用寿命", value: log.percentageUsed + "%", raw: raw(log.percentageUsed), alert: life(log) <= WORN },
        { name: "介质与数据完整性错误", value: n(log.mediaErrors), raw: raw(log.mediaErrors), alert: log.mediaErrors > 0 },
        { name: "错误日志条目", value: n(log.errorLogEntries), raw: raw(log.errorLogEntries) },
      ],
    ],
    [
      "使用情况",
      [
        { name: "读取数据单位", value: capacity(log.dataUnitsRead * UNIT), raw: raw(log.dataUnitsRead) },
        { name: "写入数据单位", value: capacity(log.dataUnitsWritten * UNIT), raw: raw(log.dataUnitsWritten) },
        { name: "主机读取命令", value: n(log.hostReadCommands), raw: raw(log.hostReadCommands) },
        { name: "主机写入命令", value: n(log.hostWriteCommands), raw: raw(log.hostWriteCommands) },
        { name: "控制器忙碌时间", value: n(log.controllerBusyMinutes) + " 分钟", raw: raw(log.controllerBusyMinutes) },
        { name: "通电次数", value: n(log.powerCycles), raw: raw(log.powerCycles) },
        { name: "通电时间", value: n(log.powerOnHours) + " 小时", raw: raw(log.powerOnHours) },
        { name: "不安全关机次数", value: n(log.unsafeShutdowns), raw: raw(log.unsafeShutdowns) },
      ],
    ],
    [
      "温度",
      [
        { name: "综合温度", value: celsius(log.kelvin), raw: raw(log.kelvin) },
        ...log.sensors.map((kelvin, i) => ({ name: `温度传感器 ${i + 1}`, value: celsius(kelvin), raw: raw(kelvin) })),
        { name: "警告温度时间", value: n(log.warningMinutes) + " 分钟", raw: raw(log.warningMinutes) },
        { name: "严重温度时间", value: n(log.criticalMinutes) + " 分钟", raw: raw(log.criticalMinutes) },
        ...log.transitions.map((count, i) => ({ name: `热管理温度 ${i + 1} 转换次数`, value: n(count), raw: raw(count) })),
        ...log.thermalSeconds.map((s, i) => ({ name: `热管理温度 ${i + 1} 总时间`, value: n(s) + " 秒", raw: raw(s) })),
      ],
    ],
  ];
}

// A card whose head ends in a control in place of the summary: the control
// overhangs the title's line, and takes a line of its own where the title
// leaves it too little room.
function Card({
  title,
  note,
  summary,
  control,
  alert,
  children,
}: {
  title: string;
  note?: string;
  summary?: string;
  control?: ReactNode;
  alert?: boolean;
  children: ReactNode;
}) {
  return (
    <section className={"a-card" + (alert ? " is-alert" : "")}>
      <div className={"a-card-head" + (control ? " has-control" : "")}>
        <b>
          {title}
          {note && <small className="a-card-note">{note}</small>}
        </b>
        {control ? <div className="a-card-control">{control}</div> : <span>{summary}</span>}
      </div>
      {children}
    </section>
  );
}
// A figure, a level bar (0–1) with an optional mark such as a threshold, and a line or two under it.
function Tile({
  label,
  figure,
  level,
  mark,
  color,
  caption,
  alert,
}: {
  label: string;
  figure: ReactNode;
  level: number;
  mark?: number;
  color: string;
  caption?: ReactNode;
  alert?: [ReactNode, string];
}) {
  const unit = (v: number) => (Number.isFinite(v) ? Math.min(1, Math.max(0, v)) * 100 + "%" : "0%");
  return (
    <div className="a-disk-tile">
      <span className="a-disk-label">{label}</span>
      <div className="a-disk-figure">{figure}</div>
      <div className="a-disk-meter" style={{ "--c": color } as CSSProperties}>
        <i style={{ width: unit(level) }} />
        {mark !== undefined && <b style={{ left: unit(mark) }} />}
      </div>
      {caption && <p>{caption}</p>}
      {alert && <p style={{ color: alert[1] }}>{alert[0]}</p>}
    </div>
  );
}
function Reading({ label, value, unit }: { label: string; value: string; unit?: string }) {
  return (
    <div className="a-disk-reading">
      <span>{label}</span>
      <b>
        {value}
        {unit && <small>{unit}</small>}
      </b>
    </div>
  );
}
// "17.8 TB" as a reading's figure and unit.
const reading = (text: string) => {
  const at = text.lastIndexOf(" ");
  return { value: text.slice(0, at), unit: text.slice(at + 1) };
};

// The card column's width, less a card's padding and border, and the text scale.
function useCardWidth() {
  const ref = useRef<HTMLDivElement>(null);
  const [box, setBox] = useState({ width: 1240, text: 1 });
  useIsoLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      const width = el.offsetWidth - 34;
      const text = parseFloat(getComputedStyle(el).fontSize) / 13 || 1;
      setBox((b) => (b.width === width && b.text === text ? b : { width, text }));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  return [ref, box] as const;
}

interface DetailsProps {
  read: number;
  interval: number;
  /** Raw values in hexadecimal, for every disk (the window keeps the choice). */
  hex: boolean;
  onHex: (hex: boolean) => void;
}
/** The raw values' radix, in the SMART card's head. */
const RawSwitch = ({ hex, onHex }: Pick<DetailsProps, "hex" | "onHex">) => (
  <Segments
    label="原始值"
    value={hex ? "hex" : "decimal"}
    onChange={(v) => onHex(v === "hex")}
    items={[
      { value: "decimal", label: "十进制" },
      { value: "hex", label: "十六进制" },
    ]}
  />
);
/** The details of disk `disk` (its number): the NVMe drive's or the hard disk's. */
export default function DiskDetails({ disk, ...props }: DetailsProps & { disk: number }) {
  return disk === 1 ? <HardDiskDetails {...props} /> : <NvmeDetails {...props} />;
}

// The laptop hard disk (disk_details/legacy.rs): ATA SMART attributes, its
// health as the drive reports it, and the counts it keeps.
const HDD = {
  model: "ST2000LM015-2E8174",
  firmware: "SDM1",
  serial: "ZDZ0A1B2",
  capacity: 2_000_398_934_016,
  rpm: 5400,
};
// id, name (the app's attribute names), current, worst, threshold, raw (six bytes as one number).
const HDD_ATTRIBUTES: [number, string, number, number, number, number][] = [
  [0x01, "读取错误率", 78, 64, 6, 68_342_950],
  [0x03, "启动时间", 99, 99, 0, 0],
  [0x04, "启停次数", 97, 97, 20, 3_412],
  [0x05, "重映射扇区", 100, 100, 10, 0],
  [0x07, "寻道错误率", 82, 60, 45, 192_489_038],
  [0x09, "通电时间", 90, 90, 0, 9_512],
  [0x0a, "启动重试", 100, 100, 97, 0],
  [0x0c, "通电次数", 97, 97, 20, 3_301],
  [0xb8, "端到端错误", 100, 100, 99, 0],
  [0xbb, "已报告不可校正错误", 100, 100, 0, 0],
  [0xbc, "命令超时", 100, 99, 0, 0],
  // Airflow temperature: the current reading, and the lowest and highest since power-on.
  [0xbe, "气流温度", 62, 52, 40, 38 + 23 * 2 ** 16 + 41 * 2 ** 24],
  [0xc0, "断电收回次数", 100, 100, 0, 412],
  [0xc1, "磁头加载次数", 79, 79, 0, 42_618],
  [0xc2, "温度", 38, 48, 0, 38 + 16 * 2 ** 32],
  [0xc5, "待映射扇区", 100, 100, 0, 0],
  [0xc6, "离线不可校正扇区", 100, 100, 0, 0],
  [0xc7, "接口 CRC 错误", 200, 200, 0, 0],
  [0xf0, "厂商属性", 100, 253, 0, 7_980],
  [0xf1, "写入总量", 100, 253, 0, 17_968_750_000],
  [0xf2, "读取总量", 100, 253, 0, 50_000_000_000],
];
// The attribute list goes into at most this many tables side by side, each of at least this many rows.
const SPLIT_TABLES = 3;
const SPLIT_ROWS = 5;
function HardDiskDetails({ read, interval, hex, onHex }: DetailsProps) {
  const [ref, { width, text }] = useCardWidth();
  const [serialShown, setSerialShown] = useState(false);
  const seconds = (read * interval) / 1000;
  const raw = (v: number) => (hex ? "0x" + v.toString(16).toUpperCase().padStart(12, "0") : thousands(v));
  const rows = HDD_ATTRIBUTES.map(([id, name, current, worst, threshold, value]) => ({
    id: id.toString(16).toUpperCase().padStart(2, "0"),
    name,
    cells: [String(current), String(worst), String(threshold), raw(value)],
  }));
  const heads = ["当前值", "最差值", "阈值", "原始值"];
  // The widest name and each column of figures, read off a hidden copy.
  const ruler = useRef<HTMLDivElement>(null);
  const [needs, setNeeds] = useState({ name: 170 * text, cells: [44, 44, 36, 96].map((w) => w * text) });
  useIsoLayoutEffect(() => {
    const el = ruler.current;
    if (!el || el.children.length < 5) return;
    const k = scaleOf(el);
    const [name, ...cells] = [0, 1, 2, 3, 4].map((i) => Math.ceil(el.children[i].getBoundingClientRect().width / k) + 1);
    setNeeds((n) => (n.name === name && n.cells.every((cell, i) => cell === cells[i]) ? n : { name, cells }));
  }, [text, hex]);
  const sheet = fitTables(width, needs.name, needs.cells, Math.min(SPLIT_TABLES, Math.max(1, Math.floor(rows.length / SPLIT_ROWS))));
  const per = Math.ceil(rows.length / sheet.tables);
  const row = (name: ReactNode, cells: string[], head: boolean, key: string) => (
    <div className={"a-smart-row" + (head ? " is-head" : "") + (sheet.stacked ? " is-stacked" : "")} key={key}>
      <span className="a-smart-name">{name}</span>
      <span className="a-smart-figures">
        {cells.map((cell, i) => (
          <span key={i} className={"a-smart-cell" + (i === 3 && !head ? " is-raw" : "")} style={{ width: sheet.cells[i] }}>
            {cell}
          </span>
        ))}
      </span>
    </div>
  );
  // A hard disk's summary: hours and counts, without endurance estimates.
  const totals: [string, number, string?][] = [
    ["通电时间", 9_512, "小时"],
    ["通电次数", 3_301],
    ["启停次数", 3_412],
    ["磁头加载次数", 42_618],
    ["重映射扇区", 0],
    ["待映射扇区", 0],
    ["离线不可校正扇区", 0],
    ["接口 CRC 错误", 0],
  ];
  const specs = (list: [string, ReactNode][]) => (
    <dl className="a-specs">
      {list.map(([label, value]) => [<dt key={label + ":t"}>{label}</dt>, <dd key={label + ":d"}>{value}</dd>])}
    </dl>
  );
  const identityRows: [string, ReactNode][] = [
    ["型号", HDD.model],
    ["固件版本", HDD.firmware],
    [
      "序列号",
      <div className="a-disk-serial">
        {serialShown ? HDD.serial : "•".repeat(12)}
        <button type="button" onClick={() => setSerialShown((v) => !v)}>
          {serialShown ? "隐藏" : "显示"}
        </button>
      </div>,
    ],
    ["容量", `${capacity(HDD.capacity)}（${thousands(HDD.capacity)} 字节）`],
    ["卷", "D:"],
  ];
  const linkRows: [string, ReactNode][] = [
    ["接口", "SATA"],
    ["传输模式", "SATA 6 Gb/s"],
    ["标准", "ACS-3"],
    ["扇区大小", "逻辑 512 B，物理 4 KB"],
    [
      "支持的功能",
      <div className="a-disk-tags">
        {["SMART", "易失性写入缓存", "NCQ"].map((feature) => (
          <span key={feature}>{feature}</span>
        ))}
      </div>,
    ],
    ["转速", `${HDD.rpm} 转／分钟`],
  ];
  return (
    <div className="a-cards a-disk" ref={ref}>
      <Card title="健康状况" note="ATA SMART" summary={`读取于 ${clockText(START + seconds)}`}>
        <div className="a-hdd-health">
          <div
            className="a-disk-tiles"
            style={{ gridTemplateColumns: `repeat(${Math.max(1, Math.min(2, Math.floor((width + TILE_GAP) / (TILE_MIN + TILE_GAP))))}, minmax(0, 1fr))` }}
          >
            <div className="a-disk-reading is-good">
              <span>状态</span>
              <b>良好</b>
            </div>
            <Reading label="温度" value="38" unit="°C" />
          </div>
          <div className="a-disk-readings">
            {totals.map(([label, value, unit]) => (
              <Reading key={label} label={label} value={thousands(value)} unit={unit} />
            ))}
            <Reading label="读取总量" {...reading(capacity(50_000_000_000 * 512))} />
            <Reading label="写入总量" {...reading(capacity(17_968_750_000 * 512))} />
          </div>
        </div>
      </Card>
      <Card title="设备信息">
        {width >= 2 * 300 + GROUP_GAP ? (
          <div className="a-disk-device">
            {specs(identityRows)}
            {specs(linkRows)}
          </div>
        ) : (
          specs([...identityRows, ...linkRows])
        )}
      </Card>
      <Card title="SMART 属性" note="ATA SMART" control={<RawSwitch hex={hex} onHex={onHex} />}>
        <div className="a-smart">
          <div className="a-smart-ruler" ref={ruler} aria-hidden="true" style={{ gridTemplateColumns: "repeat(5, max-content)" }}>
            <span>属性</span>
            {heads.map((head) => (
              <span key={head}>{head}</span>
            ))}
            {rows.flatMap((r) => [
              <span key={r.id} data-i18n="smart">
                {r.id + "\u00a0\u00a0"}
                {r.name}
              </span>,
              ...r.cells.map((cell, i) => <span key={r.id + ":" + i}>{cell}</span>),
            ])}
          </div>
          <div className="a-smart-lanes">
            {Array.from({ length: sheet.tables }, (_, lane) => (
              <div className="a-smart-lane" key={lane} style={{ maxWidth: sheet.limit }}>
                <div className="a-smart-table">
                  {row("属性", heads, true, "head")}
                  {rows.slice(lane * per, (lane + 1) * per).map((r) =>
                    row(
                      <span data-i18n="smart">
                        {r.id + "\u00a0\u00a0"}
                        {r.name}
                      </span>,
                      r.cells,
                      false,
                      r.id,
                    ),
                  )}
                </div>
              </div>
            ))}
          </div>
        </div>
      </Card>
    </div>
  );
}

function NvmeDetails({ read, interval, hex, onHex }: DetailsProps) {
  const [ref, { width, text }] = useCardWidth();
  const [serialShown, setSerialShown] = useState(false);
  const seconds = (read * interval) / 1000;
  const log = healthLog(seconds);
  const [condition, reasons] = assess(log);
  const left = life(log);
  // The live reading, as on the overview; the bar runs to the critical
  // temperature, its mark at the warning one.
  const temperature = 41;
  const top = Math.max(1, identity.critical);
  const tiles = width >= 3 * TILE_MIN + 2 * TILE_GAP ? 3 : 1;
  const wide = width >= 2 * 300 + GROUP_GAP;
  const groups = attributes(log, hex);
  // The widest name (or group title) and the widest of each column of
  // figures, as the page's language and text size draw them: read off a
  // hidden copy of the texts, a pixel to spare.
  const ruler = useRef<HTMLDivElement>(null);
  const [needs, setNeeds] = useState({ name: 150 * text, cells: [72 * text, 88 * text] });
  useIsoLayoutEffect(() => {
    const el = ruler.current;
    if (!el || el.children.length < 3) return;
    const k = scaleOf(el);
    const [name, ...cells] = [0, 1, 2].map((i) => Math.ceil(el.children[i].getBoundingClientRect().width / k) + 1);
    setNeeds((n) => (n.name === name && n.cells.every((cell, i) => cell === cells[i]) ? n : { name, cells }));
  }, [text, hex]);
  const sheet = fitTables(width, needs.name, needs.cells, groups.length);
  const runs = arrange(
    groups.map(([, rows]) => rows.length),
    sheet.tables,
  );
  const figure = (content: ReactNode, column: number, className?: string) => (
    <span className={"a-smart-cell" + (className ? " " + className : "")} style={{ width: sheet.cells[column] }}>
      {content}
    </span>
  );
  // A table continuing a group keeps the header's height without its title.
  const table = (title: string | null, rows: Attribute[]) => (
    <div className="a-smart-table" key={rows[0].name}>
      <div className={"a-smart-row is-head" + (sheet.stacked ? " is-stacked" : "")}>
        <span className="a-smart-name">{title ?? "\u00a0"}</span>
        <span className="a-smart-figures">
          {figure("数值", 0)}
          {figure("原始值", 1)}
        </span>
      </div>
      {rows.map((row) => (
        <div className={"a-smart-row" + (sheet.stacked ? " is-stacked" : "")} key={row.name}>
          <span className="a-smart-name" data-i18n="smart">
            {row.name}
          </span>
          <span className="a-smart-figures">
            {figure(row.value, 0, row.alert ? "is-alert" : undefined)}
            {figure(row.raw, 1, "is-raw")}
          </span>
        </div>
      ))}
    </div>
  );
  const lane = (key: number, children?: ReactNode) => (
    <div className="a-smart-lane" key={key} style={{ maxWidth: sheet.limit }}>
      {children}
    </div>
  );
  const serial = pick("serial");
  const identityRows: [string, ReactNode][] = [
    ["型号", pick("model")],
    ["固件版本", pick("firmware")],
    [
      "序列号",
      // Hidden until asked for: pages like this one end up in screenshots.
      <div className="a-disk-serial">
        {serialShown ? serial : "•".repeat(12)}
        <button type="button" onClick={() => setSerialShown((v) => !v)}>
          {serialShown ? "隐藏" : "显示"}
        </button>
      </div>,
    ],
    ["容量", `${capacity(identity.capacity)}（${thousands(identity.capacity)} 字节）`],
    ["卷", "C:"],
  ];
  const linkRows: [string, ReactNode][] = [
    ["接口", "NVMe"],
    ["传输模式", "PCIe 4.0 ×4"],
    ["标准", "NVMe 2.0"],
    ["扇区大小", "逻辑 512 B，物理 4 KB"],
    [
      "支持的功能",
      <div className="a-disk-tags">
        {["SMART", "TRIM", "易失性写入缓存"].map((feature) => (
          <span key={feature}>{feature}</span>
        ))}
      </div>,
    ],
  ];
  const specs = (rows: [string, ReactNode][]) => (
    <dl className="a-specs">
      {rows.map(([label, value]) => [<dt key={label + ":t"}>{label}</dt>, <dd key={label + ":d"}>{value}</dd>])}
    </dl>
  );
  return (
    <div className="a-cards a-disk" ref={ref}>
      <Card title="健康状况" summary={`读取于 ${clockText(START + seconds)}`} alert={condition === 2}>
        <div className="a-disk-tiles" style={{ gridTemplateColumns: `repeat(${tiles}, minmax(0, 1fr))` }}>
          <Tile
            label="状态"
            figure={
              <span className="a-disk-state" style={{ "--c": TONE[condition] } as CSSProperties}>
                {STATUS[condition]}
              </span>
            }
            level={left / 100}
            color={TONE[condition]}
            caption={`剩余寿命 ${left}%`}
            alert={reasons.length ? [list(reasons), condition === 2 ? "var(--a-danger)" : "var(--a-ink)"] : undefined}
          />
          <Tile
            label="温度"
            figure={
              <>
                {temperature}
                <small>°C</small>
              </>
            }
            level={temperature / top}
            mark={identity.warning / top}
            color={TONE[temperatureCondition(temperature, identity.warning, identity.critical)]}
            caption={[`警告 ${identity.warning} °C`, " · ", `严重 ${identity.critical} °C`]}
          />
          <Tile
            label="可用备用空间"
            figure={
              <>
                {log.availableSpare}
                <small>%</small>
              </>
            }
            level={log.availableSpare / 100}
            mark={log.spareThreshold / 100}
            color={spareLow(log) ? "var(--a-danger)" : TONE[0]}
            caption={`阈值 ${log.spareThreshold}%`}
          />
        </div>
        <div className="a-disk-readings">
          <Reading label="读取总量" {...reading(capacity(log.dataUnitsRead * UNIT))} />
          <Reading label="写入总量" {...reading(capacity(log.dataUnitsWritten * UNIT))} />
          <Reading label="通电时间" value={thousands(log.powerOnHours)} unit="小时" />
          <Reading label="通电次数" value={thousands(log.powerCycles)} />
          <Reading label="不安全关机" value={thousands(log.unsafeShutdowns)} />
          <Reading label="介质错误" value={thousands(log.mediaErrors)} />
        </div>
      </Card>
      <Card title="设备信息">
        {wide ? (
          <div className="a-disk-device">
            {specs(identityRows)}
            {specs(linkRows)}
          </div>
        ) : (
          specs([...identityRows, ...linkRows])
        )}
      </Card>
      <Card
        title="SMART 属性"
        note="NVMe 健康日志"
        control={<RawSwitch hex={hex} onHex={onHex} />}
      >
        <div className="a-smart">
          <div className="a-smart-ruler" ref={ruler} aria-hidden="true">
            {groups.map(([group, rows]) => [
              <b key={group}>{group}</b>,
              <span key={group + ":v"}>数值</span>,
              <span key={group + ":r"}>原始值</span>,
              ...rows.flatMap((row) => [
                <span key={row.name} data-i18n="smart">
                  {row.name}
                </span>,
                <span key={row.name + ":v"}>{row.value}</span>,
                <span key={row.name + ":r"}>{row.raw}</span>,
              ]),
            ])}
          </div>
          {runs ? (
            // Whole groups in each column, in order.
            <div className="a-smart-lanes">
              {runs.map((run, column) => {
                const from = runs.slice(0, column).reduce((a, b) => a + b, 0);
                return lane(
                  column,
                  groups.slice(from, from + run).map(([group, rows]) => table(group, rows)),
                );
              })}
            </div>
          ) : (
            // The groups one under another, each one's rows across the tables.
            <div className="a-smart-bands">
              {groups.map(([group, rows]) => {
                const size = bandRows(rows.length, sheet.tables);
                // Every band keeps the same columns.
                return (
                  <div className="a-smart-lanes" key={group}>
                    {Array.from({ length: sheet.tables }, (_, i) => {
                      const chunk = rows.slice(i * size, (i + 1) * size);
                      return lane(i, chunk.length ? table(i ? null : group, chunk) : undefined);
                    })}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </Card>
    </div>
  );
}
