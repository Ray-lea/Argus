import { translate } from "./i18n";

// A fixed, fictional timeline. Ages in minutes keep the example independent of
// the viewer's clock, log contents and permissions. Each age identifies one row.
// Messages stay in the Chinese source, as the demo's other text does: the JSX
// runtime translates them as they render. Translating them up front would hand
// it text it cannot tell from the source (French and Ukrainian ’ is in its
// Chinese range), and would keep the old language after a switch.
export const levels = {
  critical: "关键",
  error: "错误",
  warning: "警告",
  information: "信息",
  verbose: "详细",
};
export const logs = { application: "应用程序", system: "系统" };
type Level = keyof typeof levels;
type Log = keyof typeof logs;
export interface EventRecord {
  age: number;
  log: Log;
  level: Level;
  source: string;
  provider: string;
  id: number;
  message: string;
  crash: boolean;
}
export interface EventView {
  span: "day" | "week" | "month" | "all";
  level: Level | "all";
  log: Log | "all";
  crashes: boolean;
  errorsOnly: boolean;
  selected: number | null;
  mode: "auto" | "open" | "closed";
}

const days = { day: 1, week: 7, month: 30, all: Infinity };
export function exampleEvents(): EventRecord[] {
  const records: EventRecord[] = [];
  function add(age: number, log: Log, level: Level, source: string, id: number, message: string, crash = false, provider = source) {
    records.push({ age, log, level, source, provider, id, message, crash });
  }
  add(3, "system", "critical", "Kernel-Power", 41, "系统已重新启动，但未先正常关机。", true, "Microsoft-Windows-Kernel-Power");
  add(4, "system", "error", "BugCheck", 1001, "计算机已经从检测错误后重新启动。\n0x0000009F · DRIVER_POWER_STATE_FAILURE\nC:\\Windows\\MEMORY.DMP", true, "Microsoft-Windows-WER-SystemErrorReporting");
  add(5, "system", "information", "EventLog", 6005, "事件日志服务已启动。");
  add(6, "system", "error", "EventLog", 6008, "上一次系统关机是意外的。", true);
  add(12, "system", "warning", "DNS-Client", 1014, "名称解析超时。\nupdate.contoso.example", false, "Microsoft-Windows-DNS-Client");
  add(22, "application", "error", "Application Error", 1000, "故障应用程序名称: Contoso.Studio.exe\n故障模块名称: Fabrikam.Render.dll\n0xc0000005 · ACCESS_VIOLATION", true);
  add(23, "application", "information", "Windows Error Reporting", 1001, "APPCRASH · Contoso.Studio.exe\nFabrikam.Render.dll · 0xc0000005", true);
  add(45, "application", "error", ".NET Runtime", 1026, "Contoso.Indexer.exe\nSystem.IO.FileNotFoundException", true);
  add(56, "system", "information", "Service Control Manager", 7036, "Contoso Update Service · Running");
  add(88, "application", "warning", "Contoso Sync", 1001, "Sync timeout · sync.contoso.example");
  add(95, "application", "verbose", "Contoso Sync", 220, "Retry 1/3 · sync.contoso.example");
  add(140, "application", "error", "Application Hang", 1002, "Fabrikam.Design.exe · AppHangB1", true);
  add(217, "system", "warning", "Disk", 153, "Disk 1 · I/O retry · LBA 0x00004120");
  add(312, "system", "information", "Time-Service", 35, "NTP · time.contoso.example", false, "Microsoft-Windows-Time-Service");
  add(430, "application", "information", "MsiInstaller", 11707, "Contoso Studio · 4.2.0");
  add(622, "system", "information", "Power-Troubleshooter", 1, "Sleep → Resume", false, "Microsoft-Windows-Power-Troubleshooter");
  add(850, "application", "information", "Contoso Backup", 300, "Archive · 8.4 GB");
  add(1200, "system", "information", "EventLog", 6005, "事件日志服务已启动。");
  for (const day of [2, 4, 6, 12, 24, 36, 45]) {
    add(day * 1440, "system", "information", "EventLog", 6005, "事件日志服务已启动。");
    add(day * 1440 + 15, "application", "warning", "Contoso Sync", 1001, "Sync timeout · sync.contoso.example");
    add(day * 1440 + 50, "application", "error", "Application Hang", 1002, "Fabrikam.Design.exe · AppHangB1", true);
  }
  return records;
}

// The overview counts every level under the other filters. The footer counts
// the whole time range, including critical events in its error total. Search
// reads the description as the visitor sees it.
export function filterEvents(records: EventRecord[], view: EventView, query: string) {
  const needle = query.trim().toLowerCase();
  const range = records.filter((r) => r.age <= days[view.span] * 1440);
  const matches = range.filter((r) =>
    (view.log === "all" || r.log === view.log) &&
    (!view.crashes || r.crash) &&
    (!view.errorsOnly || r.level === "error" || r.level === "warning") &&
    (!needle || r.id === Number(needle) || [r.source, r.provider, translate(r.message)].some((text) => text.toLowerCase().includes(needle))),
  );
  return {
    total: range.length,
    errors: range.filter((r) => r.level === "critical" || r.level === "error").length,
    warnings: range.filter((r) => r.level === "warning").length,
    matches,
    rows: matches.filter((r) => view.level === "all" || r.level === view.level),
  };
}
