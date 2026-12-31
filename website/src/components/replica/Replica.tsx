/** @jsxImportSource @/components/replica/i18n */
"use client";
import {
  lazy,
  Suspense,
  memo,
  useCallback,
  useEffect,
  useEffectEvent,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type DragEvent,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
} from "react";
import { flushSync } from "react-dom";
import {
  ColumnsDialog,
  columnSortValue,
  commandLine,
  defaultPrefs,
  descendingFirst,
  headerMenu,
  moveBefore,
  setSelected as selectColumn,
  setWidth,
  visibleColumns,
  type ColumnPrefs,
} from "./Columns";
import { advanceClock, freezeClock, sampleClock, setPaneVisible, type Motion } from "./Curve";
import { registerDictionary, setLanguage, translate, type Dictionary, type Language } from "./i18n";
import { watchCover } from "./sight";
import FileLock, { inspect, type LockResult } from "./FileLock";
import { hoverIcons, setIconsStill } from "./iconMotion";
import { CaptionIcon, Icon, Logo, type UiIcon } from "./icons";
import {
  appVersion,
  defaultVisibility,
  hidesProcess,
  processes,
  readings,
  sampleAt,
  services as serviceList,
  servicePath,
  span,
  startupItems,
  thousands,
  type Process,
  type Reading,
  type Service,
  type VisibilityRules,
} from "./model";
import type {
  AnchorMenu,
  Ask,
  ConnectionFilter,
  HistoryRange,
  MenuEntry,
  ServiceFilter,
  ServiceState,
  ThemeChoice,
  UserGrouping,
  VitalsMode,
} from "./Pages";
import type { PerformancePages } from "./Performance";
import {
  buildRows,
  columnUnder,
  Details,
  detailsText,
  exitedDetails,
  LEAK_PID,
  ProcessTable,
  startWatch,
  treeParents,
  Vitals,
  type Device,
  type Row,
  type SheetContext,
  type SortKey,
  type TypeGrouping,
  type View,
} from "./Processes";
import { setWidgets, store, useShared, type Page } from "./store";
import type { MapMode } from "./Treemap";
import { exportTable, copyEntries, listCopy, rowCopy } from "./tableActions";
import { Button, revealMenuRow, scaleOf, Segments, Select, slideIn, useIsoLayoutEffect } from "./widgets";

// Only the processes page shows at first; the others' code loads off the
// first paint's path. React.lazy would hold a page that loads late behind a
// fallback for another 300 ms, so the modules are kept in state instead:
// loaded when the browser is idle, or at once when their page opens first.
const IS_PROD = process.env.NODE_ENV === "production";
const loadPages = () => import("./Pages");
const Treemap = lazy(() => import("./Treemap"));
const mapOptions: { value: MapMode; label: string }[] = [
  { value: "cpu", label: "CPU" }, { value: "mem", label: "内存" },
  { value: "sideBySide", label: "左右" }, { value: "stacked", label: "上下" },
];
const loadHistory = () => import("./History");
const loadComponents = () => import("./Components");
const loadPerformance = () => import("./Performance");
const preloadPage = (id: Page) => {
  if (id === "performance") void loadPerformance();
  else if (id === "history") void loadHistory();
  else if (id === "components") void loadComponents();
  else if (id !== "processes") void loadPages();
};
const EMPTY_READINGS = new Map<number, Reading>();
const EMPTY_ROWS: Row[] = [];
// Freeze heavy kept-alive tabs (Processes, Performance) while hidden so ticks
// on another tab trigger zero reconciliation and hidden tables never clear rows
// (the processes page is handed empty rows while hidden). A tab that needs to
// see itself become inactive (`seesHiding`, given real props while hidden)
// still gets the render that hides it, and only that one.
const FreezeWhenHidden = memo(
  function FreezeWhenHidden({ children }: { active: boolean; seesHiding?: boolean; children: ReactNode }) {
    return <>{children}</>;
  },
  (previous, next) => !next.active && !(next.seesHiding && previous.active),
);
function useLater<T>(load: () => Promise<T>, needed: boolean, prefetch = true): T | null {
  const [loaded, setLoaded] = useState<T | null>(null);
  useEffect(() => {
    if (loaded) return;
    let live = true;
    let timerId: ReturnType<typeof setTimeout> | undefined;
    let idleId: number | undefined;
    const get = () => void load().then((m) => live && setLoaded(() => m));
    if (needed) {
      get();
      return () => {
        live = false;
      };
    }
    if (!prefetch) return;
    const schedule = () => {
      if (!live) return;
      // Wait until page load and hydration have settled before warming secondary chunks.
      timerId = setTimeout(() => {
        if (!live) return;
        if (typeof requestIdleCallback === "function") idleId = requestIdleCallback(get, { timeout: 3000 });
        else get();
      }, 1200);
    };
    if (document.readyState === "complete") schedule();
    else window.addEventListener("load", schedule, { once: true });
    return () => {
      live = false;
      window.removeEventListener("load", schedule);
      if (timerId !== undefined) clearTimeout(timerId);
      if (idleId !== undefined && typeof cancelIdleCallback === "function") cancelIdleCallback(idleId);
    };
  }, [load, needed, loaded, prefetch]);
  return loaded;
}

const pages: [Page, string, UiIcon][] = [
  ["processes", "进程", "processes"],
  ["performance", "性能", "pulse"],
  ["services", "服务", "services"],
  ["startup", "启动", "power"],
  ["connections", "连接", "globe"],
  ["history", "历史", "history"],
  ["components", "组件", "blocks"],
  ["settings", "设置", "settings"],
  ["about", "关于", "info"],
];
const critical = new Set([4, 148, 2864, 520, 812, 916, 904, 1004, 1068, 1088]);
// Executables that host other programs: a rule on one reaches them all (dialogs.rs `SHARED_HOSTS`).
const SHARED_HOSTS = new Set([
  "msedgewebview2.exe", "svchost.exe", "dllhost.exe", "rundll32.exe", "conhost.exe", "runtimebroker.exe",
  "applicationframehost.exe", "taskhostw.exe", "taskhost.exe", "wudfhost.exe", "node.exe", "python.exe",
  "pythonw.exe", "java.exe", "javaw.exe", "dotnet.exe", "wscript.exe", "cscript.exe", "cmd.exe",
  "powershell.exe", "pwsh.exe",
]);
const searchHint: Partial<Record<Page, string>> = {
  processes: "搜索名称、PID、路径或服务",
  services: "搜索服务名称、描述或 PID",
  startup: "搜索名称、发布者或命令",
  connections: "端口、地址或进程，例如 8080",
};
const priorities: [string, string][] = [
  ["realtime", "实时"],
  ["high", "高"],
  ["aboveNormal", "高于正常"],
  ["normal", "正常"],
  ["belowNormal", "低于正常"],
  ["idle", "低"],
];
interface MenuState {
  x: number;
  y: number;
  items: MenuEntry[];
  keyboard: boolean;
  anchor?: string;
  id: number;
}
type Dialog =
  | { kind: "closeQuit"; message: string }
  | { kind: "lock" }
  | { kind: "run" }
  | { kind: "end"; row: Row; tree: boolean }
  | { kind: "realtime"; row: Row }
  | { kind: "suspend"; row: Row; pids: number[] }
  | { kind: "signOut"; row: Row }
  | { kind: "rule"; row: Row }
  | { kind: "columns" }
  | { kind: "shortcuts"; history?: boolean }
  | { kind: "welcome" }
  | { kind: "whatsnew" }
  | ({ kind: "ask" } & Ask)
  | { kind: "delete"; title: string; body: string; accept: () => void }
  | { kind: "visibility" };
interface Toast {
  text: string;
  id: number;
  tone: "ok" | "info" | "error";
  /** Buttons under the text, as the app's toasts with actions (dialogs.rs `toast_with`). */
  actions?: { label: string; run: () => void }[];
  /** How long it stays, 4.2 s by default. */
  ms?: number;
}

type DetailsMode = "open" | "auto" | "closed";
const DETAILS_MODES: DetailsMode[] = ["open", "auto", "closed"];
const DETAILS_MODE_NAMES: Record<DetailsMode, string> = {
  open: "始终显示",
  auto: "选中进程时显示",
  closed: "隐藏",
};
const nextDetails = (mode: DetailsMode): DetailsMode =>
  DETAILS_MODES[(DETAILS_MODES.indexOf(mode) + 1) % DETAILS_MODES.length];

export default function Replica({
  initialPage = "processes",
  lang = "zh",
  dictionary,
}: {
  initialPage?: Page;
  lang?: Language;
  dictionary?: Dictionary;
}) {
  // Text below is translated as it renders (./i18n).
  setLanguage(lang);
  if (dictionary) registerDictionary(dictionary);
  const root = useRef<HTMLDivElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const shared = useShared();
  const [page, setPage] = useState<Page>(initialPage);
  const [visitedProcesses, setVisitedProcesses] = useState(initialPage === "processes");
  const [visitedPerformance, setVisitedPerformance] = useState(initialPage === "performance");
  const [dir, setDir] = useState(0);
  const [device, setDevice] = useState<Device>("cpu");
  // The page shown within the CPU and the disk (Performance.tsx).
  const [performancePages, setPerformancePages] = useState<PerformancePages>({
    cpuPage: "overview",
    graph: "overall",
    filter: "all",
    diskPage: "overview",
    // Performance.tsx `defaultDevices` (the page loads later).
    order: ["cpu", "memory", "disk", "disk1", "wifi", "wsl", "gpu", "gpu1", "npu", "battery"],
    hidden: [],
    kernel: true,
  });
  const [compactPerformance, setCompactPerformance] = useState(false);
  const performanceDeviceMenuRef = useRef<((event: MouseEvent<HTMLButtonElement>) => void) | null>(null);
  const publishPerformanceDeviceMenu = useCallback(
    (handler: ((event: MouseEvent<HTMLButtonElement>) => void) | null) => {
      performanceDeviceMenuRef.current = handler;
    },
    [],
  );
  const [view, setView] = useState<View>("apps");
  const [mapMode, setMapMode] = useState<MapMode>("cpu");
  // The list opens sorted by name, as the app's does.
  const [sort, setSort] = useState<SortKey>("name");
  const [descending, setDescending] = useState(false);
  // While a CSV export reads the process table, every row is in the page.
  const [exporting, setExporting] = useState(false);
  // The process columns shown and their order (Columns.tsx).
  const [columnPrefs, setColumnPrefs] = useState<ColumnPrefs>(defaultPrefs);
  const shownColumns = useMemo(() => visibleColumns(columnPrefs), [columnPrefs]);
  const [queries, setQueries] = useState<Partial<Record<Page, string>>>({});
  const [serviceFilter, setServiceFilter] = useState<ServiceFilter>("all");
  const [connectionFilter, setConnectionFilter] = useState<ConnectionFilter>("all");
  const [connectionView, setConnectionView] = useState<"apps" | "list">("list");
  const [historyRange, setHistoryRange] = useState<HistoryRange>("5m");
  const [historyAt, setHistoryAt] = useState<number | null>(null);
  const [selection, setSelected] = useState<string | ReturnType<typeof exitedDetails> | null>(null);
  const selected = typeof selection === "string" ? selection : null;
  const exited = typeof selection === "string" ? null : selection;
  const [service, setService] = useState<string | null>(null);
  // When the details pane shows, as the app's toolbar button cycles it:
  // always, while a process is selected, or never.
  const [detailsMode, setDetailsMode] = useState<DetailsMode>("open");
  // The pane fades in when it is opened, not when the page is shown again.
  const [paneEnters, setPaneEnters] = useState(false);
  const [open, setOpen] = useState<Set<string>>(() => new Set());
  const [closed, setClosed] = useState<Set<string>>(() => new Set());
  // The tree starts folded to its roots; these branches were opened.
  const [treeOpen, setTreeOpen] = useState<Set<string>>(() => new Set());
  // Hiding system processes: a switch for each of the two lists, one set of rules.
  const [hideSystem, setHideSystem] = useState({ processes: false, connections: false });
  const [visibility, setVisibility] = useState<VisibilityRules>(defaultVisibility);
  const [vitalsMode, setVitalsMode] = useState<VitalsMode>("auto");
  // One user is signed in to the demo: "auto" leaves the list ungrouped.
  const [userGroups, setUserGroups] = useState<UserGrouping>("auto");
  const [typeGroups, setTypeGroups] = useState<TypeGrouping>("auto");
  const [uiMotion, setUiMotion] = useState(true);
  const [pauseSorting, setPauseSorting] = useState(true);
  const [hovering, setHold] = useState(false);
  const hold = hovering && pauseSorting && page === "processes" && view !== "treemap";
  const sortSnapshot = useRef<Map<number, Reading> | null>(null);
  const [ended, setEnded] = useState<Set<number>>(() => new Set());
  const [efficiency, setEfficiency] = useState<Set<number>>(() => new Set());
  const [suspension, setSuspension] = useState<Map<number, boolean>>(() => new Map());
  const [priority, setPriority] = useState<Map<number, string>>(() => new Map());
  // I/O and memory priority, by the submenu's name and the PID.
  const [resourcePriority, setResourcePriority] = useState<Record<string, string>>({});
  const [serviceStates, setServiceStates] = useState<Map<string, ServiceState>>(
    () => new Map(serviceList.map((s) => [s.name, s.pid ? "running" : "stopped"])),
  );
  const [startup, setStartup] = useState(startupItems);
  const [interval, setIntervalMs] = useState(1000);
  const paused = shared.paused;
  const setPaused = (on: boolean) => store.set({ paused: on });
  const [ctrlHeld, setCtrlHeld] = useState(false);
  const [motion, setMotion] = useState<Motion>("smooth");
  const [theme, setTheme] = useState<ThemeChoice>("site");
  const [scale, setScale] = useState(100);
  const [compactCaption, setCompactCaption] = useState(false);
  const [fontSize, setFontSize] = useState(13);
  const [navLeft, setNavLeft] = useState(false);
  const [settingsSection, setSettingsSection] = useState("");
  const [navOpen, setNavOpen] = useState(false);
  // The expanded rail's width, dragged at its edge (layout.rs `nav_splitter`).
  const [navWidth, setNavWidth] = useState(184);
  // The window's width in its scaled layout pixels, up to the 576 px (the
  // widest navigation and a 256 px page) beyond which it no longer moves or
  // narrows the side navigation: wider windows resize without a render.
  const [navRoom, setNavRoom] = useState(576);
  const [navDrag, setNavDrag] = useState<{ x: number; width: number } | null>(null);
  const [dialog, setDialogState] = useState<Dialog | null>(null);
  const exitTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const setDialog = useCallback(
    (next: Dialog | null) => {
      clearTimeout(exitTimer.current);
      // The dialog recedes and fades out over 100 ms; the dim behind it takes
      // 167 ms (dialogs/presence.rs, dialogs.rs `Scrim`).
      const scrim = root.current?.querySelector<HTMLElement>(".a-window > .a-scrim");
      if (!next && scrim && uiMotion && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
        scrim.dataset.closing = "";
        scrim.inert = true;
        exitTimer.current = setTimeout(() => setDialogState(null), 167);
      } else {
        if (scrim) {
          delete scrim.dataset.closing;
          scrim.inert = false;
        }
        setDialogState(next);
      }
    },
    [uiMotion],
  );
  useEffect(() => () => clearTimeout(exitTimer.current), []);
  const [lock, setLock] = useState<LockResult | null>(null);
  const [checking, setChecking] = useState(false);
  const [elevated, setElevated] = useState(false);
  const [command, setCommand] = useState("");
  const [dragging, setDragging] = useState(false);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [toast, setToast] = useState<Toast | null>(null);
  const [tray, setTray] = useState<null | "tray" | "exited">(null);
  const quietExit = useRef(false);
  useIsoLayoutEffect(() => {
    const exited = tray === "exited";
    if (store.get().exited !== exited) store.set({ exited });
  }, [tray]);
  const closeWindow = () => {
    const { closeToTray, desktop, taskbar } = shared.widgets;
    if (closeToTray) return setTray("tray");
    if (quietExit.current || (!desktop.enabled && !taskbar.enabled)) return setTray("exited");
    setDialog({
      kind: "closeQuit",
      message: desktop.enabled && taskbar.enabled
        ? "任务栏监控与桌面监控将随 Argus 一并关闭。选择“继续运行”会开启“关闭窗口后继续在后台运行”。"
        : desktop.enabled
          ? "桌面监控将随 Argus 一并关闭。选择“继续运行”会开启“关闭窗口后继续在后台运行”。"
          : "任务栏监控将随 Argus 一并关闭。选择“继续运行”会开启“关闭窗口后继续在后台运行”。",
    });
  };
  // The demo shows everything the app can, run as administrator.
  const [pinned, setPinned] = useState(false);
  const togglePinned = () => setPinned((previous) => !previous);
  const [foreground,setForeground]=useState(true);
  const [hostActive,setHostActive]=useState(true);
  const [maximized, setMaximized] = useState(false);
  const [deletedServices, setDeletedServices] = useState<string[]>([]);
  const [pendingDeletes, setPendingDeletes] = useState<string[]>([]);
  const [starts, setStarts] = useState<Map<string, Service["start"]>>(() => new Map());
  const services = useMemo(
    () =>
      serviceList
        .filter((s) => !deletedServices.includes(s.name))
        .map((s) => (starts.has(s.name) ? { ...s, start: starts.get(s.name)! } : s)),
    [starts, deletedServices],
  );
  const [onScreen, setOnScreen] = useState(true);
  const [tick, setTick] = useState(0);
  const later = useLater(
    loadPages,
    (page !== "processes" && page !== "performance") ||
      ["shortcuts", "welcome", "whatsnew", "visibility"].includes(dialog?.kind ?? ""),
    IS_PROD,
  );
  const { Services, Startup, Connections, Settings, About, VisibilityDialog, Shortcuts, Welcome, WhatsNew } = later ?? {};
  const History = useLater(loadHistory, page === "history", false)?.default;
  const Components = useLater(loadComponents, page === "components", false)?.default;
  const Performance = useLater(loadPerformance, page === "performance", IS_PROD)?.default;
  const sampled = page === "processes" || page === "performance";
  // The clock runs on every page, as the app samples on every page: the About
  // page's logo and the welcome dialog draw from it. Hidden kept-alive pages are
  // frozen (FreezeWhenHidden), so a tick elsewhere costs them nothing.
  const running = !paused && !(ctrlHeld && sampled) && onScreen && !tray;

  useEffect(() => {
    const el = root.current;
    if (!el) return;
    // A background tab shows nothing; an unfocused window may still be in view,
    // and the app keeps sampling when it loses focus.
    let seen = true,
      shown = document.visibilityState === "visible",
      covered = false;
    const update = () => setOnScreen(seen && shown && !covered);
    const io = new IntersectionObserver(([entry]) => {
      seen = entry.isIntersecting;
      update();
    });
    io.observe(el);
    const vis = () => {
      shown = document.visibilityState === "visible";
      update();
    };
    document.addEventListener("visibilitychange", vis);
    const uncover = watchCover(el, (on) => {
      covered = on;
      update();
    });
    return () => {
      io.disconnect();
      uncover();
      document.removeEventListener("visibilitychange", vis);
    };
  }, []);
  useEffect(() => {
    const appWindow = root.current?.querySelector<HTMLElement>(".a-window");
    if (!appWindow) return;
    const updateLayout = () => {
      const width = Number.parseFloat(getComputedStyle(appWindow).width);
      setCompactCaption(width < 280);
      setNavRoom(Math.min(width, 576));
    };
    updateLayout();
    const observer = new ResizeObserver(updateLayout);
    observer.observe(appWindow);
    return () => observer.disconnect();
  }, [scale]);
  // As the app (layout.rs): the side navigation, expanded or the rail, moves
  // to the top while the window is narrower than it plus a 160 px page
  // (`navigation_at_top`); beside the page it narrows, down to the rail,
  // while the page would be under 256 px (`visible_side_nav_width`), its
  // saved width unchanged.
  const navSaved = navOpen ? navWidth : 48;
  const navMoved = navRoom < navSaved + 160;
  const navShown = Math.min(navSaved, Math.max(navRoom - 256, 48));
  const sampledBefore = useRef(false);
  useEffect(() => {
    if (!running) return;
    // A sample at once when sampling resumes, so the curves move as soon as
    // the window comes back into view; while it is held they rest where the
    // last scroll ended. Not on the first start: the window has just been
    // drawn, and drawing it again at once doubled the page's longest task.
    const sample = () => {
      advanceClock(sampleClock, interval);
      setTick((t) => t + 1);
    };
    if (sampledBefore.current) sample();
    sampledBefore.current = true;
    const id = setInterval(sample, interval);
    return () => {
      clearInterval(id);
      freezeClock(sampleClock,interval);
    };
  }, [running, interval]);
  useEffect(() => setIconsStill(!uiMotion), [uiMotion]);
  useEffect(() => {
    if (!toast) return;
    const id = setTimeout(() => setToast(null), toast.ms ?? 4200);
    return () => clearTimeout(id);
  }, [toast]);
  useEffect(() => {
    if (tray !== "tray") return;
    const key = (event: globalThis.KeyboardEvent) => {
      if (event.ctrlKey && event.altKey && event.key === "Escape") {setForeground(true);setTray(null)}
    };
    document.addEventListener("keydown", key);
    return () => document.removeEventListener("keydown", key);
  }, [tray]);
  // Holding Ctrl pauses the updates on the sampled pages until it is released.
  useEffect(() => {
    if (!ctrlHeld) return;
    const up = (event: globalThis.KeyboardEvent) => !event.ctrlKey && setCtrlHeld(false);
    const blur = () => setCtrlHeld(false);
    document.addEventListener("keyup", up);
    window.addEventListener("blur", blur);
    return () => {
      document.removeEventListener("keyup", up);
      window.removeEventListener("blur", blur);
    };
  }, [ctrlHeld]);

  // A new page moves in from the side of its tab (from below with the rail on the left).
  const content = useRef<HTMLElement>(null);
  useIsoLayoutEffect(() => {
    if (dir) slideIn(content.current, navLeft ? { y: dir * 24, duration: 300 } : { x: dir * 32, duration: 300 });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [page]);
  const go = useCallback(
    (next: Page) => {
      setMenu(null);
      setHold(false);
      setPaneEnters(false);
      if (next === "processes") setVisitedProcesses(true);
      else if (next === "performance") setVisitedPerformance(true);
      setPage((current) => {
        if (current !== next) {
          const a = pages.findIndex((p) => p[0] === current);
          const b = pages.findIndex((p) => p[0] === next);
          setDir(Math.sign(b - a));
        }
        return next;
      });
    },
    [],
  );
  // A device opened from the processes page's overview cards, which keep
  // their render when the callback stays the same.
  const openDevice = useCallback(
    (d: Device) => {
      setDevice(d);
      go("performance");
    },
    [go],
  );
  // Another section of the page can ask the window to show one of its
  // places. What was left open or typed there must not hide it: a dialog or
  // menu closes, the page's search empties, and the tree, folded as it
  // starts, opens to show what it is.
  const answer = useEffectEvent((request: NonNullable<typeof shared.request>) => {
    go(request.page);
    setDialog(null);
    setQueries((q) => (q[request.page] ? { ...q, [request.page]: "" } : q));
    if (request.pid !== undefined) showPid(request.pid);
    if (request.view) {
      setView(request.view);
      setSort("name");
      setDescending(false);
      if (request.view === "tree") setTreeOpen(treeParents(listed));
    }
    if (request.device) setDevice(request.device);
    // The page within the device that shows what was asked about.
    if (request.device === "cpu")
      setPerformancePages((pages) => ({
        ...pages,
        cpuPage: request.details ? "details" : "overview",
        ...(request.cores ? { graph: "logical" as const, filter: "all" as const } : {}),
      }));
    if (request.device === "disk") setPerformancePages((pages) => ({ ...pages, diskPage: request.details ? "details" : "overview" }));
    if (request.range) {
      setHistoryRange(request.range);
      setHistoryAt(null);
    }
    // A group of the settings: cleared first, so asking again scrolls to it again.
    if (request.section) {
      const section = request.section;
      setSettingsSection("");
      setTimeout(() => setSettingsSection(section));
    }
    setForeground(true); setTray(null);
    root.current?.scrollIntoView({
      behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth",
      block: "center",
    });
  });
  useEffect(() => {
    if (shared.request) answer(shared.request);
  }, [shared.request]);
  // The taskbar shows the window again or minimizes it; the guided demo drops a file.
  const lookUp = useEffectEvent((names: string[]) => files(names, false));
  useEffect(() => {
    const command = shared.command;
    if (!command) return;
    if (command.action === "lock") lookUp(command.names);
    else if (command.action === "pause") setPaused(!store.get().paused);
    else if (command.action === "exit") setTray("exited");
    else if (command.action === "show") {
      setForeground(true);setTray(null);
      if (store.get().widgets.restore === "打开默认页面") go("processes");
    } else setTray((current) => current ?? "tray");
  }, [shared.command]);
  const closeMenu = useCallback(() => setMenu(null), []);
  // The window keeps the keyboard when what had it goes away (another page,
  // a closed dialog or menu), as a desktop window does.
  const focused = useRef(false);
  useEffect(()=>{
    const focus=()=>setHostActive(document.visibilityState==="visible"&&document.hasFocus());
    const blur=()=>setHostActive(false);
    focus();
    window.addEventListener("focus",focus);window.addEventListener("blur",blur);document.addEventListener("visibilitychange",focus);
    return ()=>{window.removeEventListener("focus",focus);window.removeEventListener("blur",blur);document.removeEventListener("visibilitychange",focus)};
  },[]);

  useEffect(() => {
    const away = (event: Event) => {
      if (!(event.target instanceof Node) || !root.current?.contains(event.target)) {
        focused.current=false;
        if(!(event.target instanceof Element && event.target.closest("[data-argus-toggle]")))setForeground(false);
      }
    };
    document.addEventListener("pointerdown", away, true);
    return () => document.removeEventListener("pointerdown", away, true);
  }, []);
  useEffect(() => {
    if (focused.current && (document.activeElement === document.body || !document.activeElement))
      root.current?.focus({ preventScroll: true });
  }, [page, dialog, menu]);
  // A dialog takes the keyboard as it opens (its own field, if it has one, keeps it).
  const focusDialog = useCallback((el: HTMLElement | null) => {
    const dialog = el?.querySelector<HTMLElement>(".a-dialog");
    if (dialog && !dialog.contains(document.activeElement)) dialog.focus({ preventScroll: true });
  }, []);
  const say = (text: string, tone: Toast["tone"] = "ok", more?: Pick<Toast, "actions" | "ms">) =>
    setToast({ text, id: Date.now(), tone, ...more });
  // Suspending and resuming in the demo overrides the sample's own state.
  const alive = useMemo(
    () =>
      processes
        .filter((p) => !ended.has(p.pid))
        .map((p) => (suspension.has(p.pid) ? { ...p, suspended: suspension.get(p.pid) } : p)),
    [ended, suspension],
  );
  const byPid = useMemo(() => new Map(alive.map((p) => [p.pid, p])), [alive]);
  const isProcesses = page === "processes";
  const isPerformance = page === "performance";
  const now = useMemo(() => (isProcesses ? readings(tick, alive) : EMPTY_READINGS), [isProcesses, tick, alive]);
  const needsProcessHistory = isProcesses && selected !== null && detailsMode !== "closed";
  const past = useMemo(() => {
    const out: Map<number, Reading>[] = [];
    if (!needsProcessHistory) return out;
    for (let t = tick - span - 1; t <= tick; t++) out.push(t === tick ? now : readings(t, alive));
    return out;
  }, [needsProcessHistory, tick, alive, now]);
  const history = useCallback(
    (pids: number[]) => ({
      cpu: past.map((m) => pids.reduce((a, pid) => a + (m.get(pid)?.cpu ?? 0), 0)),
      mem: past.map((m) => pids.reduce((a, pid) => a + (m.get(pid)?.mem ?? 0), 0)),
    }),
    [past],
  );

  const query = queries.processes ?? "";
  // The leak alerts mark the demo's one leaking utility while they are on and it is not set aside.
  const leaks = useMemo(
    () => new Set(shared.leakHints && !shared.ignoreLeak && byPid.has(LEAK_PID) ? [LEAK_PID] : []),
    [shared.leakHints, shared.ignoreLeak, byPid],
  );
  const hides = useCallback((p: Process) => hidesProcess(visibility, p), [visibility]);
  const listed = useMemo(
    () => (hideSystem.processes ? alive.filter((p) => !hides(p)) : alive),
    [alive, hideSystem.processes, hides],
  );
  const holding = hold || (isProcesses && (!!menu || !!dialog));
  if (isProcesses && (!holding || !sortSnapshot.current)) sortSnapshot.current = now;
  const cellContext = useMemo(
    () => ({ byPid, tick, efficiency, priority, resource: resourcePriority, leaks }),
    [byPid, tick, efficiency, priority, resourcePriority, leaks],
  );
  const sheetContext = useMemo<SheetContext>(() => ({ ...cellContext, list: alive, now }), [cellContext, alive, now]);
  const { rows, heldOrder } = useMemo(() => {
    if (!isProcesses) return { rows: EMPTY_ROWS, heldOrder: false };
    const opts = {
      view,
      marks: shared.marks,
      sort,
      descending,
      query,
      list: listed,
      now,
      open,
      closed: view === "treemap" ? new Set<string>() : closed,
      treeOpen,
      sortValue: (row: Row) => columnSortValue(sort, row, cellContext),
      users: userGroups === "on",
      types: typeGroups,
    };
    const currentRows = buildRows({ ...opts, sortReadings: holding ? (sortSnapshot.current ?? undefined) : undefined });
    if (!holding) return { rows: currentRows, heldOrder: false };
    const freshRows = buildRows(opts);
    let diff = currentRows.length !== freshRows.length;
    if (!diff) {
      for (let i = 0; i < currentRows.length; i++) {
        if (currentRows[i].key !== freshRows[i].key) {
          diff = true;
          break;
        }
      }
    }
    return { rows: currentRows, heldOrder: diff };
  }, [isProcesses, view, sort, descending, query, listed, now, open, closed, treeOpen, cellContext, userGroups, typeGroups, holding, shared.marks]);
  // What the column widths measure: the list with every group open and nothing searched.
  // Keep cached across tab switches so returning to Processes never rebuilds 184 rows synchronously.
  const measuredRows = useMemo(
    () =>
      visitedProcesses
        ? buildRows({
            view,
            marks: shared.marks,
            sort,
            descending,
            query: "",
            list: listed,
            now,
            open,
            closed,
            treeOpen,
            sortValue: (row: Row) => columnSortValue(sort, row, cellContext),
            users: userGroups === "on",
            types: typeGroups,
            openAll: true,
          })
        : EMPTY_ROWS,
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [visitedProcesses, view, listed, userGroups, typeGroups, efficiency, priority, resourcePriority, leaks, shared.marks],
  );
  const selectedRow = rows.find((r) => r.key === selected) ?? null;
  const detailsOpen = detailsMode === "open" || (detailsMode === "auto" && (selectedRow !== null || exited !== null));
  // Hidden tabs stop building rows and readings. Keep the selected row and
  // its matching sample together until the selection or pane is cleared.
  const lastSelection = useRef<{ row: Row; context: SheetContext } | null>(null);
  useIsoLayoutEffect(() => {
    if (detailsMode === "closed" || !selected || lastSelection.current?.row.key !== selected) {
      lastSelection.current = null;
    }
    if (selectedRow && detailsOpen) lastSelection.current = { row: selectedRow, context: sheetContext };
  }, [selected, selectedRow, detailsMode, detailsOpen, sheetContext]);
  // A row asked for its details: a hidden pane opens and stays open.
  const revealDetails = () => setDetailsMode((mode) => (mode === "closed" ? "open" : mode));
  const chooseDetails = (mode: DetailsMode) => {
    if (mode === "closed" && exited) setSelected(null);
    setPaneEnters(true);
    setDetailsMode(mode);
  };

  // The band shows where the page has room for it and the rows under the
  // header (the app's vitals.rs): ten in Automatic, and down to the first
  // process even when always shown. It folds over 250 ms.
  const processPage = useRef<HTMLDivElement>(null);
  const performancePane = useRef<HTMLDivElement>(null);
  const rowsThroughFirstProcess = Math.max(1, rows.findIndex((row) => row.kind === "unit") + 1);
  const [bandFits, setBandFits] = useState(true);
  // The value last set. Set again unchanged right after a sort, the state
  // still ran this whole component once more: React cannot drop an update
  // ahead of the render while the previous one is that recent.
  const bandFitsSet = useRef(true);
  const lastProcessVars = useRef({ min: "", max: "", bodyH: 0, barH: 0, headerH: 0 });
  const isProcessesRef = useRef(isProcesses);
  isProcessesRef.current = isProcesses;
  const rowsThroughRef = useRef(rowsThroughFirstProcess);
  if (isProcesses) rowsThroughRef.current = rowsThroughFirstProcess;
  const stableRowsThrough = rowsThroughRef.current;
  const vitalsModeRef = useRef(vitalsMode);
  vitalsModeRef.current = vitalsMode;
  const measureProcessBand = useRef<() => void>(() => {});
  useIsoLayoutEffect(() => {
    setPaneVisible(processPage.current, isProcesses);
    if (isProcesses) {
      const body = processPage.current?.closest<HTMLElement>(".a-body");
      if (body && body.clientHeight !== lastProcessVars.current.bodyH) measureProcessBand.current();
    }
  }, [isProcesses]);
  useIsoLayoutEffect(() => {
    setPaneVisible(performancePane.current, isPerformance);
  }, [isPerformance]);
  useIsoLayoutEffect(() => {
    if (!visitedProcesses) return;
    const el = processPage.current;
    const area = el?.closest<HTMLElement>(".a-content");
    const body = area?.closest<HTMLElement>(".a-body");
    const bar = body?.querySelector<HTMLElement>(".a-page-bar");
    const status = body?.querySelector<HTMLElement>(".a-status");
    const header = el?.querySelector<HTMLElement>(".a-thead");
    if (!el || !area || !body || !bar || !status) return;
    const measure = () => {
      if (!isProcessesRef.current || !el.offsetHeight) return;
      // Read all layout metrics before mutating CSS variables to avoid double forced reflows.
      const rowHeight = el.querySelector<HTMLElement>(".a-tr[data-row]")?.offsetHeight || 30;
      const headerHeight = header?.offsetHeight ?? 0;
      const bodyHeight = body.clientHeight;
      const statusHeight = status.offsetHeight;
      const barHeight = bar.offsetHeight;
      lastProcessVars.current.bodyH = bodyHeight;
      lastProcessVars.current.barH = barHeight;
      lastProcessVars.current.headerH = headerHeight;
      const tableChrome = headerHeight + 10 + 2;
      const tableMinimum = tableChrome + rowsThroughRef.current * rowHeight;
      const barMax = Math.max(38, bodyHeight - statusHeight - tableMinimum);
      const minVar = tableMinimum + "px";
      const maxVar = barMax + "px";
      if (lastProcessVars.current.min !== minVar) {
        lastProcessVars.current.min = minVar;
        area.style.setProperty("--a-process-table-min", minVar);
      }
      if (lastProcessVars.current.max !== maxVar) {
        lastProcessVars.current.max = maxVar;
        bar.style.setProperty("--a-process-bar-max", maxVar);
      }
      const pageHeight = bodyHeight - Math.min(barHeight, barMax) - statusHeight;
      const requiredRows = vitalsModeRef.current === "auto" ? Math.max(10, rowsThroughRef.current) : rowsThroughRef.current;
      const fits = pageHeight >= 138 + tableChrome + requiredRows * rowHeight;
      if (fits !== bandFitsSet.current) {
        bandFitsSet.current = fits;
        setBandFits(fits);
      }
    };
    measureProcessBand.current = measure;
    measure();
    const observer = new ResizeObserver(measure);
    for (const element of [body, bar, status, header]) if (element) observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [visitedProcesses, stableRowsThrough, vitalsMode, view]);
  const bandShown = vitalsMode !== "hide" && bandFits;
  // Clipped only while it folds or opens; the curves keep their usual path at rest.
  const [bandMoving, setBandMoving] = useState(false);
  const bandWas = useRef(bandShown);
  useIsoLayoutEffect(() => {
    if (bandWas.current === bandShown) return;
    bandWas.current = bandShown;
    setBandMoving(true);
    const id = setTimeout(() => setBandMoving(false), 300);
    return () => clearTimeout(id);
  }, [bandShown]);

  const toggleRow = (row: Row) => {
    const heading = row.kind !== "unit";
    const tree = !heading && view === "tree";
    // A search opens the branches of its matches itself.
    if (tree && query.trim()) return;
    const [set, put] = heading ? [closed, setClosed] : tree ? [treeOpen, setTreeOpen] : [open, setOpen];
    const next = new Set(set);
    if (next.has(row.key)) next.delete(row.key);
    else next.add(row.key);
    put(next);
  };
  const sortBy = (key: SortKey) => {
    if (key === sort) setDescending(!descending);
    else {
      setSort(key);
      setDescending(descendingFirst(key));
    }
  };
  // Hiding the column the list is sorted by sorts it by name, as the app does.
  useIsoLayoutEffect(() => {
    if (!columnPrefs.selected.includes(sort)) {
      setSort("name");
      setDescending(false);
    }
  }, [columnPrefs, sort]);
  const toggleColumn = (key: string) => setColumnPrefs((p) => selectColumn(p, key, !p.selected.includes(key)));
  const openHeaderMenu = (event: MouseEvent, column: string | null) =>
    showMenu(
      { x: event.clientX, y: event.clientY },
      headerMenu({
        column,
        prefs: columnPrefs,
        tree:
          view === "tree"
            ? {
                canExpand: !query.trim() && rows.some((r) => r.expandable && !r.expanded),
                canCollapse: !query.trim() && treeOpen.size > 0,
                onAll: (expand) => setTreeOpen(expand ? treeParents(listed) : new Set()),
              }
            : undefined,
        onSort: (key, desc) => {
          setSort(key);
          setDescending(desc);
        },
        onToggle: toggleColumn,
        onChoose: () => setDialog({ kind: "columns" }),
        onAutoWidth: () => setColumnPrefs((p) => ({ ...p, autoWidth: !p.autoWidth })),
        onFullWidth: () => setColumnPrefs((p) => ({ ...p, fullWidth: !p.fullWidth })),
        onFit: (key) => setColumnPrefs((p) => setWidth(p, key, null)),
        onReset: () => setColumnPrefs(defaultPrefs()),
      }),
    );
  const showPid = (pid: number) => {
    // A hidden process is shown again to be found.
    const target = byPid.get(pid);
    if (target && hideSystem.processes && hides(target)) setHideSystem((h) => ({ ...h, processes: false }));
    go("processes");
    setQueries((q) => ({ ...q, processes: "" }));
    setView("list");
    setClosed(new Set());
    setSelected("p:" + pid);
    revealDetails();
    setDialog(null);
    setTimeout(() => root.current?.querySelector(`[data-key="p:${pid}"]`)?.scrollIntoView({ block: "center" }), 60);
  };
  const descendants = (pid: number): number[] => {
    const kids = alive.filter((p) => p.ppid === pid && p.pid !== pid);
    return kids.flatMap((k) => [k.pid, ...descendants(k.pid)]);
  };
  const finish = (row: Row, tree: boolean) => {
    const pids = tree ? [row.pids[0], ...descendants(row.pids[0])] : row.pids;
    const procs = pids.map((pid) => byPid.get(pid)).filter(Boolean) as Process[];
    const name = row.label;
    setDialog(null);
    if (procs.some((p) => critical.has(p.pid))) {
      // As the app says it: what failed, then why (actions.end.failed,
      // actions.endTree.failed, actions.end.error.critical).
      const cause = "该进程是系统关键进程，结束它会导致系统崩溃，操作已阻止。";
      say(tree ? `无法结束 ${name} 的进程树。${cause}` : `无法结束 ${name}。${cause}`, "error");
      return;
    }
    if (pids.includes(16072)) {
      setTray("exited");
      return;
    }
    setEnded((e) => new Set([...e, ...pids]));
    const last = lastSelection.current;
    const affected = selectedRow ?? last?.row;
    if (affected?.pids.some((pid) => pids.includes(pid))) {
      setSelected(last && last.row.count === 1 ? exitedDetails(last.row, last.context) : null);
    }
    say(tree ? `已结束 ${pids.length} 个进程。` : pids.length > 1 ? `已结束 ${name} 的 ${pids.length} 个进程。` : `已结束 ${name}。`);
  };
  const end = (row: Row, confirm: boolean, tree = false) => {
    setMenu(null);
    if (confirm) setDialog({ kind: "end", row, tree });
    else finish(row, tree);
  };
  const rowFor = (proc: Process): Row => ({
    key: "p:" + proc.pid,
    kind: "unit",
    depth: 0,
    label: proc.name,
    exe: proc.exe,
    count: 1,
    pids: [proc.pid],
    glyph: proc.glyph,
    group: proc.group,
    expandable: false,
    expanded: false,
    values: now.get(proc.pid) ?? { cpu: 0, mem: 0, read: 0, write: 0, io: 0, gpu: 0, net: 0 },
  });
  const files = (names: string[], folder: boolean) => {
    setDialog({ kind: "lock" });
    setChecking(true);
    setTimeout(() => {
      setLock(inspect(names, folder, alive));
      setChecking(false);
    }, 520);
  };
  const drop = (event: DragEvent) => {
    event.preventDefault();
    setDragging(false);
    const items = [...event.dataTransfer.items];
    const folder = items.some((item) => item.webkitGetAsEntry?.()?.isDirectory);
    const names = [...event.dataTransfer.files].map((f) => f.name);
    if (names.length) files(names, folder);
  };
  const copy = (text: string, what: string) => {
    void navigator.clipboard?.writeText(text).catch(() => {});
    say(`已复制${what}。`);
  };
  const setPriorityOf = (row: Row, level: string) => {
    setPriority((m) => {
      const next = new Map(m);
      for (const pid of row.pids) next.set(pid, level);
      return next;
    });
  };
  const toggleEfficiency = (row: Row) => {
    const on = !row.pids.every((pid) => efficiency.has(pid));
    setEfficiency((set) => {
      const next = new Set(set);
      for (const pid of row.pids) on ? next.add(pid) : next.delete(pid);
      return next;
    });
    say(on ? `已为 ${row.label} 开启效率模式。` : `已为 ${row.label} 关闭效率模式。`);
  };
  // Each action takes only the members in the other state, as the app's do:
  // suspending nests, so a process suspended twice would stay suspended.
  const suspend = (row: Row, pids: number[], on: boolean) => {
    setDialog(null);
    if (on && pids.some((pid) => critical.has(pid))) {
      say(`${row.label} 是系统关键进程，暂停该进程会使 Windows 停止响应，操作已阻止。`, "error");
      return;
    }
    if (pids.includes(16072)) {
      const cause = "该进程为系统进程、已由 Windows 冻结，或暂停后屏幕或 Argus 会停止响应。";
      say(on ? `无法暂停 ${row.label}。${cause}` : `无法恢复 ${row.label}。${cause}`, "error");
      return;
    }
    setSuspension((m) => {
      const next = new Map(m);
      for (const pid of pids) next.set(pid, on);
      return next;
    });
    say(on ? `已暂停 ${row.label}。` : `已恢复 ${row.label}。`);
  };

  // Menus open at the pointer toward the free side, as Windows menus do.
  const showMenu = (at: { x: number; y: number }, items: MenuEntry[], keyboard = false, anchor?: string) => {
    const frame = root.current!.querySelector(".a-window")!;
    const box = frame.getBoundingClientRect(),
      k = scaleOf(frame);
    setMenu({ x: (at.x - box.left) / k, y: (at.y - box.top) / k, items, keyboard, anchor, id: Date.now() });
  };
  // A list column's filter menu, under its header button; a second press closes it.
  const filterMenu: AnchorMenu = (anchor, at, items, keyboard) =>
    menu?.anchor === anchor ? closeMenu() : showMenu(at, items, keyboard, anchor);
  const processMenu = (row: Row, source: Element): MenuEntry[] => {
    const group = row.count > 1;
    const proc = byPid.get(row.pids[0]);
    const current = new Set(row.pids.map((pid) => priority.get(pid) ?? "正常"));
    const shared = current.size === 1 ? [...current][0] : null;
    const efficient = row.pids.every((pid) => efficiency.has(pid));
    const halted = row.pids.filter((pid) => byPid.get(pid)?.suspended);
    const running = row.pids.filter((pid) => !byPid.get(pid)?.suspended);
    const branch = view === "tree" && row.expandable;
    const path = proc && proc.glyph !== "kernel" ? proc.path : "";
    const command = proc && !group ? commandLine(proc) : "";
    const column = columnUnder(source);
    return [
      ...(branch
        ? ([
            { label: "展开", icon: "chevronDown", disabled: !!query.trim() || row.expanded, run: () => toggleRow(row) },
            {
              label: "折叠",
              icon: "chevronRight",
              disabled: !!query.trim() || !row.expanded,
              run: () => toggleRow(row),
            },
            "-",
          ] satisfies MenuEntry[])
        : []),
      {
        label: group ? `结束全部 ${row.count} 个进程` : "结束进程",
        icon: "end",
        hint: "Del",
        danger: true,
        run: () => end(row, true),
      },
      ...(group ? [] : [{ label: "结束进程树", icon: "branchEnd" as UiIcon, run: () => end(row, true, true) }]),
      ...(proc?.exe === "explorer.exe"
        ? [{ label: "重新启动", icon: "restart" as UiIcon, run: () => say("演示窗口不会重新启动资源管理器。", "info") }]
        : []),
      "-",
      {
        label: "设置优先级",
        icon: "gauge",
        children: priorities.map(([id, label]) => ({
          label,
          checked: shared === label,
          run: () => {
            if (id === "realtime") setDialog({ kind: "realtime", row });
            else {
              setPriorityOf(row, label);
              say(`${row.label} 的优先级已设为“${label}”。`);
            }
          },
        })),
      },
      // The levels a process can be given (menus.rs `IO_PRIORITIES`, `MEMORY_PRIORITIES`).
      ...(
        [
          ["I/O 优先级", ["非常低", "低", "正常"], "disk"],
          ["内存优先级", ["非常低", "低", "中", "低于正常", "正常"], "memory"],
        ] as const
      ).map(([label, levels, icon]) => ({
        label,
        icon,
        children: levels.map((level) => ({
          label: level,
          checked: row.pids.every((pid) => (resourcePriority[label + pid] ?? "正常") === level),
          run: () => {
            setResourcePriority((prev) => ({
              ...prev,
              ...Object.fromEntries(row.pids.map((pid) => [label + pid, level])),
            }));
            say(
              label === "I/O 优先级"
                ? `${row.label} 的 I/O 优先级已设为“${level}”。`
                : `${row.label} 的内存优先级已设为“${level}”。`,
            );
          },
        })),
      })),
      { label: "效率模式", icon: "leaf", checked: efficient, run: () => toggleEfficiency(row) },
      ...(running.length
        ? [
            {
              label: "暂停进程",
              icon: "pause" as UiIcon,
              run: () => setDialog({ kind: "suspend", row, pids: running }),
            },
          ]
        : []),
      ...(halted.length ? [{ label: "恢复进程", icon: "play" as UiIcon, run: () => suspend(row, halted, false) }] : []),
      { label: "添加规则", run: () => addRule(row) },
      { label: "观察进程", icon: "eye" as UiIcon, run: () => startWatch(row.pids[0], tick) },
      "-",
      ...(row.expandable && !branch ? [{ label: row.expanded ? "折叠" : "展开", run: () => toggleRow(row) }] : []),
      // Task Manager's "Debug" and "Create memory dump file", for one process
      // (menus.rs): the demo's machine has a just-in-time debugger registered.
      // The System process and Idle have no program; lsass.exe holds credentials.
      ...(group || !proc
        ? []
        : ([
            {
              label: "调试",
              icon: "bug",
              disabled: proc.pid <= 4,
              run: () => say("演示窗口不会启动调试器。", "info"),
            },
            proc.exe === "lsass.exe"
              ? { label: "创建内存转储文件", icon: "fileDown", disabled: true, detail: "存有登录凭据" }
              : {
                  label: "创建内存转储文件",
                  icon: "fileDown",
                  disabled: proc.pid <= 4,
                  run: () => say(`演示窗口不会为 ${row.label} 创建内存转储文件。`, "info"),
                },
          ] satisfies MenuEntry[])),
      {
        label: "打开文件位置",
        icon: "folder",
        // The kernel's own processes have no file.
        disabled: !path,
        run: () => say(`演示窗口不会打开 ${path}。`, "info"),
      },
      // What a process's row can copy; the details come together as the pane lists them.
      {
        label: "复制",
        icon: "copy",
        children: [
          { label: "名称", hint: "Ctrl+C", run: () => copy(translate(row.label), "名称") },
          { label: "映像名称", run: () => copy(proc?.exe ?? "", "映像名称") },
          ...(group ? [] : [{ label: "PID", run: () => copy(String(row.pids[0]), " PID") }]),
          { label: "映像路径", disabled: !path, run: () => copy(path, "路径") },
          ...(group ? [] : [{ label: "命令行", disabled: !command, run: () => copy(command, "命令行") }]),
          "-",
          { label: "详细信息", hint: "Ctrl+Shift+C", run: () => copy(detailsText(row, sheetContext), "详细信息") },
        ],
      },
      // The column the right press landed on, right after the copies.
      ...(column
        ? [
            {
              label: `复制“${column.label}”`,
              disabled: !column.value || column.value === "—",
              run: () => copy(column.value, `“${column.label}”`),
            },
          ]
        : []),
      "-",
      {
        label: "详细信息",
        icon: "info",
        hint: "Enter",
        run: () => {
          setSelected(row.key);
          revealDetails();
        },
      },
    ];
  };
  // A heading folds or unfolds; a user's also offers the account, as Task
  // Manager's Users page does (users.rs `user_menu`). The demo's one user is
  // the current one, so signing out is always allowed.
  // Only a user's heading has a menu (menus.rs `open_row_menu`); every match
  // shows while searching, so it cannot fold then.
  const headingMenu = (event: MouseEvent, row: Row) =>
    row.kind === "user" &&
    showMenu({ x: event.clientX, y: event.clientY }, [
      { label: row.expanded ? "折叠" : "展开", disabled: !!query.trim(), run: () => toggleRow(row) },
      ...(row.kind === "user" && !row.system
        ? ([
            "-",
            { label: "管理用户账户", icon: "accounts", run: () => say("演示窗口不会打开用户账户页面。", "info") },
            { label: "注销", icon: "signOut", danger: true, run: () => setDialog({ kind: "signOut", row }) },
          ] satisfies MenuEntry[])
        : []),
    ]);
  // A rule matches the executable's name: for a program that hosts others, or
  // one installed in more than one place, the app asks first; otherwise it
  // goes straight to the rules (process_actions.rs `add_rule_for`).
  const openRules = () => {
    setDialog(null);
    setSettingsSection("rules");
    go("settings");
  };
  const addRule = (row: Row) => {
    const exe = byPid.get(row.pids[0])?.exe ?? "";
    const paths = new Set(alive.filter((p) => p.exe.toLowerCase() === exe.toLowerCase()).map((p) => p.path.toLowerCase()));
    if (SHARED_HOSTS.has(exe.toLowerCase()) || paths.size > 1) setDialog({ kind: "rule", row });
    else openRules();
  };
  // The header's leak mark lists each finding, then the way to the setting (leaks.rs `open_leak_menu`).
  const openLeakMenu = (anchor: HTMLElement) => {
    if (menu?.anchor === "leak-mark") return closeMenu();
    const box = anchor.getBoundingClientRect();
    const k = scaleOf(anchor);
    showMenu(
      { x: box.left, y: box.bottom + 4 * k },
      [
        ...[...leaks].map((pid) => ({
          label: byPid.get(pid)?.name ?? "",
          icon: "trendingUp" as UiIcon,
          detail: `${thousands(byPid.get(pid)?.handles ?? 0)} 个句柄`,
          run: () => showPid(pid),
        })),
        "-",
        {
          label: "泄漏提示设置",
          icon: "settings",
          run: () => {
            setSettingsSection("language");
            go("settings");
          },
        },
      ],
      false,
      "leak-mark",
    );
  };
  // Setting a program's finding aside, with a notice that can take it back.
  const ignoreLeak = () => {
    store.set({ ignoreLeak: true });
    say(`不再提示 ${byPid.get(LEAK_PID)?.name ?? ""} 的资源泄漏，可在设置中恢复`, "info", {
      ms: 8000,
      actions: [{ label: "撤销", run: () => store.set({ ignoreLeak: false }) }],
    });
  };
  const openRowMenu = (event: MouseEvent | KeyboardEvent, row: Row) => {
    if ("clientX" in event) showMenu({ x: event.clientX, y: event.clientY }, processMenu(row, event.target as Element));
    else {
      const line = root.current!.querySelector(`[data-key="${CSS.escape(row.key)}"]`)!;
      const el = line.getBoundingClientRect();
      showMenu({ x: el.left + 40 * scaleOf(line), y: el.bottom }, processMenu(row, line), true);
    }
  };
  const control = (name: string, action: "start" | "stop" | "restart") => {
    const target = action === "stop" ? "stopPending" : "startPending";
    setServiceStates((m) => new Map(m).set(name, target));
    setTimeout(() => {
      setServiceStates((m) => new Map(m).set(name, action === "stop" ? "stopped" : "running"));
      if (action === "stop" && pendingDeletes.includes(name)) {
        setDeletedServices((prev) => [...prev, name]);
        setService(null);
      }
      // The list shows the new state; the app says nothing more.
    }, 800);
  };
  const serviceMenu = (event: MouseEvent, s: Service) => {
    const state = serviceStates.get(s.name);
    const pending = !!state?.endsWith("Pending");
    showMenu({ x: event.clientX, y: event.clientY }, [
      { label: "启动", icon: "play", disabled: state === "running" || pending, run: () => control(s.name, "start") },
      { label: "停止", icon: "stop", disabled: state !== "running" || pending, run: () => control(s.name, "stop") },
      {
        label: "重新启动",
        icon: "restart",
        disabled: state !== "running" || pending,
        run: () => control(s.name, "restart"),
      },
      "-",
      ...(["auto", "autoDelayed", "manual", "disabled"] as const).map((type) => ({
        label: `启动类型：${{ auto: "自动", autoDelayed: "自动（延迟启动）", manual: "手动", disabled: "禁用" }[type]}`,
        checked: s.start === type,
        run: () => setStarts((m) => new Map(m).set(s.name, type)),
      })),
      "-",
      { label: "转到进程", icon: "goTo", disabled: !s.pid || state !== "running", run: () => s.pid && showPid(s.pid) },
      { label: "打开文件位置", icon: "folder" },
      ...listCopy(event.target as Element, [{ label: "名称", run: () => copy(s.name, "服务名称") }], copy),
      "-",
      {
        label: "删除",
        icon: "trash",
        danger: true,
        run: () =>
          setDialog({
            kind: "delete",
            title: `删除服务 ${s.display}？`,
            // What else to know: a running service goes once it stops; one of Windows's may be needed.
            body: [
              `将删除服务 ${s.name} 及其配置，此操作无法撤销；服务的程序文件保留。`,
              ...(state !== "stopped" ? ["该服务尚未停止，Windows 将在其停止后移除。"] : []),
              ...(/^"?c:\\windows\\/i.test(servicePath(s))
                ? ["此服务的程序位于 Windows 文件夹中。删除可能导致系统功能失效，甚至使 Windows 无法启动。"]
                : []),
            ].join("\n"),
            accept: () => {
              if (state === "running") {
                setPendingDeletes((names) => [...names, s.name]);
                say(`已将服务 ${s.display} 标记为删除，该服务停止且不再被其他程序使用后由 Windows 移除。`);
              } else {
                setDeletedServices((names) => [...names, s.name]);
                setService(null);
                say(`已删除服务 ${s.display}。`);
              }
            },
          }),
      },
      "-",
      { label: "置顶", icon: "pin" },
      { label: "添加备注", icon: "note" },
    ]);
  };

  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    const target = event.target as HTMLElement;
    const typing = target.closest("input, textarea, [role=combobox], [role=menu]");
    if (event.key === "Control" && !event.repeat && sampled && !dialog) setCtrlHeld(true);
    if (event.ctrlKey && !event.altKey && /^[1-9]$/.test(event.key)) {
      event.preventDefault();
      go(pages[Number(event.key) - 1][0]);
    } else if (event.ctrlKey && !event.altKey && event.key === "Tab" && !dialog) {
      // The next or previous page in the navigation's order, round from the
      // other end (most browsers keep Ctrl+Tab for their own tabs).
      event.preventDefault();
      const at = pages.findIndex(([id]) => id === page);
      go(pages[(at + (event.shiftKey ? pages.length - 1 : 1)) % pages.length][0]);
    } else if (
      // The process list: Ctrl+C copies the selected row's name, Ctrl+Shift+C
      // its details as the pane lists them, unless text is selected (backend.rs).
      event.ctrlKey &&
      !event.altKey &&
      event.key.toLowerCase() === "c" &&
      page === "processes" &&
      !typing &&
      !getSelection()?.toString()
    ) {
      if (exited && event.shiftKey) {
        event.preventDefault();
        copy(exited.text, "详细信息");
      } else if (selectedRow) {
        event.preventDefault();
        if (event.shiftKey) copy(detailsText(selectedRow, sheetContext), "详细信息");
        else copy(translate(selectedRow.label), "名称");
      }
    } else if (
      // The other lists: Ctrl+C copies the selected row's name, Ctrl+Shift+C its
      // details, unless text is selected (list_copy.rs).
      event.ctrlKey &&
      !event.altKey &&
      event.key.toLowerCase() === "c" &&
      (page === "services" || page === "startup" || page === "connections") &&
      !typing &&
      !getSelection()?.toString()
    ) {
      const pane = content.current?.querySelector<HTMLElement>(":scope > :not([data-pane-hidden])") ?? content.current;
      const row = pane?.querySelector<HTMLElement>(".a-tbody > .a-tr.is-selected");
      if (row) {
        event.preventDefault();
        const { name, details } = rowCopy(row);
        if (event.shiftKey) copy(details, "详细信息");
        else copy(name, "名称");
      }
    } else if (event.ctrlKey && event.key.toLowerCase() === "n") {
      event.preventDefault();
      setDialog({ kind: "run" });
    } else if (event.ctrlKey && event.key.toLowerCase() === "f" && searchHint[page]) {
      event.preventDefault();
      search.current?.focus();
      search.current?.select();
    } else if (event.key === "/" && !typing && searchHint[page] && !dialog) {
      event.preventDefault();
      search.current?.focus();
    } else if (
      page === "processes" &&
      !typing &&
      !dialog &&
      !menu &&
      event.key.length === 1 &&
      /[\p{L}\p{N}]/u.test(event.key) &&
      !event.ctrlKey &&
      !event.altKey &&
      !event.metaKey
    ) {
      // On the process page, typing a letter or digit starts the search.
      event.preventDefault();
      setQueries((q) => ({ ...q, processes: (q.processes ?? "") + event.key }));
      search.current?.focus();
    } else if (event.key === "Escape") {
      if (menu) setMenu(null);
      else if (dialog) setDialog(null);
      else if (target === search.current && (queries[page] ?? "")) setQueries((q) => ({ ...q, [page]: "" }));
      else if (page === "processes" && selection) setSelected(null);
    }
  };
  const s = sampleAt(tick);
  const { threads, handles } = useMemo(
    () => ({
      threads: alive.reduce((a, p) => a + p.threads, 1180),
      handles: alive.reduce((a, p) => a + p.handles, 52400),
    }),
    [alive],
  );
  const accent = shared.accent
    ? ({ "--a-accent-l": shared.accent.light, "--a-accent-d": shared.accent.dark } as Record<string, string>)
    : undefined;
  const mode = theme === "site" ? undefined : theme;
  const hasSearch = !!searchHint[page];
  const serviceState = service ? serviceStates.get(service) : undefined;

  const hidden = page === "connections" ? "connections" : "processes";
  const hiding = hideSystem[hidden];
  const hideToggle = (
    <Button
      key="hide-system"
      icon="eyeOff"
      className="a-hide-system"
      title={
        hiding
          ? "显示系统进程"
          : page === "connections"
            ? "隐藏系统进程的连接及 PID 为 0 的无所属进程记录。仅影响列表显示。"
            : "隐藏 Windows 系统组件及额外隐藏名单中的进程，保留始终显示名单。仅影响列表显示。"
      }
      label={hiding ? "显示系统进程" : "隐藏系统进程"}
      pressed={hiding}
      tour="hide-system"
      onClick={() => setHideSystem((h) => ({ ...h, [hidden]: !h[hidden] }))}
    />
  );
  const showAll = (list: "processes" | "connections") => {
    setHideSystem((h) => ({ ...h, [list]: false }));
    setQueries((q) => ({ ...q, [list]: "" }));
  };
  const controls =
    page === "processes" ? (
      <>
        {view === "treemap" && (
          <Select className="a-map-choice" label="分布" value={mapMode} options={mapOptions} onChange={setMapMode} context="treemap" />
        )}
        <Segments
          key="processes"
          label="视图"
          value={view}
          onChange={next => { setHold(false); setView(next); }}
          iconsOnly
          items={[
            // Icons only, each named in its tooltip (layout.rs `page_bar_controls`).
            { value: "apps", label: "按应用", icon: "apps", tour: "view-apps" },
            { value: "tree", label: "进程树", icon: "tree", tour: "view-tree" },
            { value: "list", label: "列表", icon: "list", tour: "view-list" },
            { value: "treemap", label: "分布", icon: "treemap", tour: "view-treemap" },
          ]}
        />
        {hideToggle}
        <span
          data-details
          onContextMenu={(event) => {
            event.preventDefault();
            showMenu(
              { x: event.clientX, y: event.clientY },
              DETAILS_MODES.map((mode) => ({
                label: DETAILS_MODE_NAMES[mode],
                checked: detailsMode === mode,
                run: () => chooseDetails(mode),
              })),
            );
          }}
        >
          <Button
            icon={detailsMode === "auto" ? "panelAuto" : "panel"}
            title={`详细信息面板：${DETAILS_MODE_NAMES[detailsMode]}\n单击改为“${DETAILS_MODE_NAMES[nextDetails(detailsMode)]}”，右键可直接选择`}
            label="详细信息面板"
            pressed={detailsMode !== "closed"}
            onClick={() => chooseDetails(nextDetails(detailsMode))}
          />
        </span>
      </>
    ) : page === "services" ? (
      <>
        {/* The tooltips name the action, the accessible names its object too. */}
        <Button
          icon="play"
          title="启动"
          label="启动服务"
          disabled={!service || serviceState !== "stopped"}
          onClick={() => service && control(service, "start")}
        />
        <Button
          icon="stop"
          title="停止"
          label="停止服务"
          disabled={!service || serviceState !== "running"}
          onClick={() => service && control(service, "stop")}
        />
        <Button
          icon="restart"
          title="重新启动"
          label="重新启动服务"
          disabled={!service || serviceState !== "running"}
          onClick={() => service && control(service, "restart")}
        />
      </>
    ) : page === "connections" ? (
      <>
        <Segments
          key="connection-view"
          label="视图"
          value={connectionView}
          onChange={setConnectionView}
          iconsOnly
          items={[
            { value: "apps", label: "按应用", icon: "apps" },
            { value: "list", label: "列表", icon: "list" },
          ]}
        />
        {hideToggle}
      </>
    ) : page === "history" ? (
      <>
        <Button
          className="h-follow"
          pressed={historyAt === null}
          icon={historyAt === null ? undefined : "arrowRight"}
          title={historyAt === null ? "暂停跟随最新读数" : "继续跟随最新读数（右键单击图表或按 End）"}
          onClick={()=>setHistoryAt(historyAt===null?(shared.recording.until??performance.now()/1000)-(motion!=="step"&&uiMotion&&historyRange==="5m"?(2*interval+250)/1000:0):null)}
        >
          {historyAt === null ? "实时" : "回到最新"}
        </Button>
      </>
    ) : page === "performance" && compactPerformance ? (
      <>
        {performancePages.order.map((id) =>
          (id === "cpu" || id === "memory") && !performancePages.hidden.includes(id) ? (
            <Button
              key={id}
              icon={id === "cpu" ? "chip" : "memory"}
              title={id === "cpu" ? "CPU" : "内存"}
              tour={"compact-device-" + id}
              pressed={device === id}
              onClick={() => setDevice(id)}
            />
          ) : null,
        )}
        <button
          type="button"
          className="a-btn is-icon"
          aria-label="切换设备"
          aria-haspopup="menu"
          aria-expanded={menu?.anchor === "performance-device-picker"}
          title="切换设备"
          data-tour="performance-device-picker"
          onClick={(event) => performanceDeviceMenuRef.current?.(event)}
        >
          <Icon name="ellipsis" size={14} />
        </button>
      </>
    ) : null;
  const searchBox = hasSearch && (
    <label
      className={"a-search" + ((queries[page] ?? "").trim() ? " is-filled" : "")}
    >
      <Icon name="search" />
      <input
        ref={search}
        type="search"
        placeholder={searchHint[page]}
        aria-label={searchHint[page]}
        value={queries[page] ?? ""}
        data-tour="search"
        spellCheck={false}
        autoComplete="off"
        onChange={(e) => setQueries((q) => ({ ...q, [page]: e.target.value }))}
      />
      {!queries[page] && <kbd>Ctrl+F</kbd>}
      {(queries[page] ?? "") && (
        <button
          type="button"
          className="a-search-clear"
          aria-label="清除搜索"
          title="清除搜索"
          onClick={() => {
            setQueries((q) => ({ ...q, [page]: "" }));
            search.current?.focus();
          }}
        >
          <Icon name="dismiss" size={12} />
        </button>
      )}
    </label>
  );
  const navigation = (
    <Navigation page={page} side={navLeft} open={navOpen} onToggle={() => setNavOpen(!navOpen)} onPage={go} />
  );
  const pageBar = useRef<HTMLDivElement>(null);
  usePageBarFit(pageBar, [page, view, navLeft, lang, compactPerformance, performancePages.hidden]);
  // The status bar keeps only the icons of its badges and of the refresh
  // control, closer together, while its column is narrower than the bar with
  // their names (layout.rs `statusbar`, `statusbar_narrow`).
  const statusBar = useRef<HTMLElement>(null);
  const [statusNarrow, setStatusNarrow] = useState(false);
  const readingPaused = paused || (ctrlHeld && sampled);
  const sortHeld = hold && heldOrder && !paused;
  useIsoLayoutEffect(() => {
    const bar = statusBar.current;
    if (!bar) return;
    const reading = readingPaused ? "已暂停刷新" : `每 ${interval / 1000} 秒刷新`;
    const fit = () =>
      setStatusNarrow(statusWithNames(bar, "v" + appVersion, reading, sortHeld) > Number.parseFloat(getComputedStyle(bar).width));
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(bar);
    return () => observer.disconnect();
  }, [lang, fontSize, scale, readingPaused, interval, sortHeld]);
  const goHistorySettings = () => {
    setSettingsSection("data");
    go("settings");
  };
  const pageIndex = pages.findIndex((p) => p[0] === page);

  return (
    <div
      ref={root}
      className={
        "argus-app" +
        (navLeft ? " is-nav-left" : "") +
        (navLeft && navOpen ? " is-nav-open" : "") +
        (navLeft && navMoved ? " is-nav-moved" : "") +
        (navDrag ? " is-nav-resizing" : "") +
        (maximized ? " is-max" : "") +
        (dragging ? " is-dragging" : "") +
        (tray ? " is-tray" : "") +
        (compactCaption ? " is-caption-compact" : "")
      }
      data-ui
      data-motion-off={!uiMotion || undefined}
      data-active={foreground&&hostActive&&!tray?"true":"false"}
      data-performance-compact={page === "performance" && compactPerformance ? "true" : undefined}
      onPointerDownCapture={()=>setForeground(true)}
      onClickCapture={()=>setForeground(true)}
      data-window={tray ?? (maximized ? "maximized" : "normal")}
      data-mode={mode}
      data-pinned={pinned || undefined}
      tabIndex={-1}
      onFocus={()=>{focused.current=true;setForeground(true)}}
      onBlur={(event) => {
        if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget as Node)) {focused.current=false;setForeground(false)}
      }}
      style={{ ...accent, "--a-rail": navLeft ? navShown + "px" : "48px", "--a-text": fontSize / 13 } as CSSProperties}
      onKeyDown={keys}
      onPointerOver={hoverIcons}
      onDragOver={(event) => {
        if (event.dataTransfer.types.includes("Files")) {
          event.preventDefault();
          setDragging(true);
        }
      }}
      onDragLeave={(event) => {
        if (event.currentTarget === event.target) setDragging(false);
      }}
      onDrop={drop}
    >
      <div
        data-pinned={pinned || undefined}
        className="a-window"
        aria-hidden={tray ? true : undefined}
        inert={tray ? true : undefined}
        style={scale === 100 ? undefined : { zoom: scale / 100 }}
      >
        <div className="a-titlebar" onDoubleClick={e=>{if(!(e.target as Element).closest("button,input,label"))setMaximized(v=>!v)}} role="toolbar" aria-label="工具栏">
          <div className="a-brand">
            <Logo size={24} />
            <span>Argus</span>
          </div>
          {searchBox}
          <div className="a-caption">
            <button
              type="button"
              aria-pressed={pinned}
              data-i18n="caption"
              aria-label={pinned ? "取消置顶显示" : "置顶显示"}
              title={pinned ? "取消置顶显示" : "置顶显示"}
              onClick={togglePinned}
            >
              <Icon name={pinned ? "pinFilled" : "pin"} size={14} />
            </button>
            <button type="button" aria-label="最小化" title="最小化" onClick={() => setTray("tray")}>
              <CaptionIcon name="minimize" />
            </button>
            <button type="button" aria-label={maximized ? "向下还原" : "最大化"} title={maximized ? "向下还原" : "最大化"} onClick={() => setMaximized(!maximized)}>
              <CaptionIcon name={maximized ? "restore" : "maximize"} />
            </button>
            <button
              type="button"
              aria-label="关闭"
              title="关闭"
              className="is-close"
              onClick={closeWindow}
            >
              <CaptionIcon name="close" />
            </button>
          </div>
        </div>
        <div className="a-frame">
          {navLeft && navigation}
          {navLeft && navOpen && (
            // The open rail's right edge: drag it, use the arrow keys, Home or
            // End, or double-click for the default width (150–320 px).
            <div
              className={"a-nav-splitter" + (navDrag ? " is-dragging" : "")}
              role="separator"
              aria-orientation="vertical"
              aria-label="调整导航栏宽度"
              aria-valuenow={navWidth}
              aria-valuemin={150}
              aria-valuemax={320}
              tabIndex={0}
              onPointerDown={(event) => {
                event.currentTarget.setPointerCapture(event.pointerId);
                setNavDrag({ x: event.clientX, width: navWidth });
              }}
              onPointerMove={(event) => {
                if (!navDrag) return;
                const k = scaleOf(event.currentTarget);
                setNavWidth(Math.round(Math.min(320, Math.max(150, navDrag.width + (event.clientX - navDrag.x) / k))));
              }}
              onPointerUp={() => setNavDrag(null)}
              onPointerCancel={() => setNavDrag(null)}
              onDoubleClick={() => setNavWidth(184)}
              onKeyDown={(event) => {
                const next = { ArrowLeft: navWidth - 16, ArrowRight: navWidth + 16, Home: 150, End: 320 }[event.key];
                if (next === undefined) return;
                event.preventDefault();
                setNavWidth(Math.min(320, Math.max(150, next)));
              }}
            />
          )}
          <div className={page === "processes" ? "a-body has-process-table" : "a-body"}>
            <div className="a-page-bar" ref={pageBar}>
              {navLeft ? <strong data-i18n="nav">{pages[pageIndex][1]}</strong> : navigation}
              <div className="a-page-actions">{controls}</div>
              <button
                type="button"
                className="a-btn a-more"
                aria-label="更多操作"
                title="更多操作"
                data-tour="more"
                aria-expanded={!!menu && menu.anchor === "more"}
                onClick={(event) => {
                  if (menu?.anchor === "more") {
                    closeMenu();
                    return;
                  }
                  // By the button's right edge, 4 px under it (layout.rs `open_anchored`).
                  const box = event.currentTarget.getBoundingClientRect();
                  showMenu(
                    { x: box.right, y: box.bottom + 4 * scaleOf(event.currentTarget) },
                    [
                      { label: "运行新任务…", icon: "runTask", hint: "Ctrl+N", run: () => setDialog({ kind: "run" }) },
                      {
                        label: "查找占用文件的进程…",
                        icon: "lock",
                        detail: "可拖放文件",
                        run: () => setDialog({ kind: "lock" }),
                      },
                      ...(compactCaption
                        ? [
                            "-" as const,
                            { label: translate("置顶显示", "caption"), icon: "pin" as const, checked: pinned, run: togglePinned },
                          ]
                        : []),
                      ...(hasSearch
                        ? [
                            {
                              label: "导出当前页为 CSV…",
                              icon: "download" as const,
                              // Named after the page (and the process view), as the app names it.
                              run: () => {
                                const views = { apps: "按应用", tree: "进程树", list: "列表", treemap: "分布" };
                                // The process table puts every row in the page for the export to read.
                                flushSync(() => setExporting(true));
                                const pane = content.current?.querySelector<HTMLElement>(":scope > :not([data-pane-hidden])") ?? content.current!;
                                exportTable(pane, pages[pageIndex][1], page === "processes" ? views[view] : undefined);
                                setExporting(false);
                                say("已导出 CSV 文件。");
                              },
                            },
                          ]
                        : []),
                      ...(page === "services"
                        ? [
                            {
                              label: "打开 Windows 服务管理器",
                              icon: "external" as const,
                              run: () => say("演示窗口不会打开 Windows 服务管理器。", "info"),
                            },
                          ]
                        : []),
                      ...(page === "history"
                        ? [
                            "-" as const,
                            {
                              label: "显示最低到最高的范围",
                              checked: shared.historyBand,
                              run: () => store.set({ historyBand: !shared.historyBand }),
                            },
                            { label: "历史记录设置…", icon: "history" as const, run: () => goHistorySettings() },
                          ]
                        : []),
                      "-",
                      { label: "快捷键说明", icon: "keyboard", run: () => setDialog({ kind: "shortcuts", history: page === "history" }) },
                    ],
                    false,
                    "more",
                  );
                }}
              >
                <Icon name="ellipsis" />
              </button>
            </div>
            <main
              ref={content}
              className="a-content"
              aria-label={pages[pageIndex][1]}
            >
              {/* A kept-alive page while another one shows: inert, so Tab, the
                  accessibility tree and find-in-page pass over it. */}
              {visitedProcesses && (
                <div
                  className="a-processes"
                  ref={processPage}
                  data-pane-hidden={isProcesses ? undefined : ""}
                  inert={isProcesses ? undefined : true}
                >
                  <FreezeWhenHidden active={isProcesses}>
                    <div
                      className={"a-vitals-band" + (bandShown ? "" : " is-folded") + (bandMoving ? " is-moving" : "")}
                      inert={bandShown ? undefined : true}
                    >
                      {(bandShown || bandMoving) && (
                        <Vitals
                          tick={tick}
                          interval={interval}
                          running={running && bandShown}
                          motion={motion}
                          onOpen={openDevice}
                        />
                      )}
                    </div>
                    <div className={"a-work" + (query.trim() ? " is-filtered" : "")}>
                      <div className="a-work-clip">
                        {view === "treemap" && !exporting ? (
                          <Suspense fallback={null}>
                            <Treemap mode={mapMode} rows={rows} tick={tick} now={now} scale={fontSize / 13}
                              selected={selected} onSelect={setSelected} />
                          </Suspense>
                        ) : <ProcessTable
                          tick={tick}
                          rows={rows}
                          whole={exporting}
                          measured={measuredRows}
                          total={alive.length}
                          leaks={leaks}
                          onLeak={openLeakMenu}
                          resource={resourcePriority}
                          query={query}
                          onClearSearch={() => setQueries((q) => ({ ...q, processes: "" }))}
                          heldOrder={heldOrder}
                          hiddenCount={hideSystem.processes ? alive.length - listed.length : 0}
                          columns={shownColumns}
                          sizing={columnPrefs}
                          onWidth={(key, width) => setColumnPrefs((p) => setWidth(p, key, width))}
                          text={fontSize / 13}
                          list={alive}
                          priority={priority}
                          sort={sort}
                          descending={descending}
                          selected={selected}
                          filtered={!!query.trim()}
                          hiding={hideSystem.processes ? { run: () => showAll("processes") } : undefined}
                          efficiency={efficiency}
                          onSort={sortBy}
                          onToggle={toggleRow}
                          onSelect={setSelected}
                          onMenu={openRowMenu}
                          onHeadingMenu={headingMenu}
                          onEnd={end}
                          onDetails={revealDetails}
                          onHold={setHold}
                          onHeaderMenu={openHeaderMenu}
                          onMoveColumn={(key, before) => setColumnPrefs((p) => moveBefore(p, key, before))}
                        />}
                        {detailsOpen && (
                          <Details
                            entering={paneEnters}
                            row={selectedRow}
                            exited={exited}
                            list={alive}
                            tick={tick}
                            interval={interval}
                            running={running}
                            motion={motion}
                            history={history}
                            efficiency={efficiency}
                            priority={priority}
                            resourcePriority={resourcePriority}
                            now={now}
                            leaks={leaks}
                            onIgnoreLeak={ignoreLeak}
                            onDeselect={() => setSelected(null)}
                            onEnd={end}
                            onSelectPid={showPid}
                            onDevice={(d) => {
                              setDevice(d);
                              go("performance");
                            }}
                            onService={(name) => {
                              setService(name);
                              go("services");
                            }}
                            onCopy={copy}
                          />
                        )}
                      </div>
                    </div>
                  </FreezeWhenHidden>
                </div>
              )}
              {visitedPerformance && Performance && (
                <div
                  className="a-page-pane"
                  ref={performancePane}
                  data-pane-hidden={isPerformance ? undefined : ""}
                  inert={isPerformance ? undefined : true}
                >
                  <FreezeWhenHidden active={isPerformance} seesHiding>
                    <Performance
                      active={isPerformance}
                      tick={tick}
                      interval={interval}
                      running={running}
                      motion={motion}
                      device={device}
                      pages={performancePages}
                      onPages={(pages) => setPerformancePages((now) => ({ ...now, ...pages }))}
                      processCount={alive.length}
                      threads={threads}
                      handles={handles}
                      onDevice={setDevice}
                      onCompactChange={setCompactPerformance}
                      onCompactDeviceMenu={publishPerformanceDeviceMenu}
                      onAnchorMenu={filterMenu}
                      onMenu={(event, items) => showMenu({ x: event.clientX, y: event.clientY }, items)}
                    />
                  </FreezeWhenHidden>
                </div>
              )}
              {!isProcesses && !isPerformance && (
                <div key={page} className="a-page-pane">
                  {page === "services" && Services && (
                  <Services
                    list={services}
                    states={serviceStates}
                    filter={serviceFilter}
                    onFilter={setServiceFilter}
                    query={queries.services ?? ""}
                    selected={service}
                    onSelect={setService}
                    onMenu={serviceMenu}
                    onFilterMenu={filterMenu}
                    onClear={() => {
                      setServiceFilter("all");
                      setQueries((q) => ({ ...q, services: "" }));
                    }}
                    onOpen={showPid}
                  />
                )}
                {page === "startup" && Startup && (
                  <Startup
                    items={startup}
                    onDelete={(item) =>
                      setDialog({
                        kind: "delete",
                        title: `删除启动项 ${item.name}？`,
                        // A file in a startup folder goes to the Recycle Bin.
                        body: item.triggers
                          ? `将从任务计划程序中删除计划任务“${item.entry ?? item.name}”，此操作无法撤销；程序本身保留。`
                          : item.location.startsWith("启动文件夹")
                          ? `将把${item.location}中的“${item.entry ?? item.name}”移到回收站；程序本身保留。`
                          : `将从${item.location}中删除“${item.entry ?? item.name}”，此操作无法撤销；程序本身保留。`,
                        accept: () => {
                          setStartup((items) => items.filter((i) => i.name !== item.name));
                          say(`已删除启动项 ${item.name}。`);
                        },
                      })
                    }
                    query={queries.startup ?? ""}
                    onMenu={(event, items) => showMenu({ x: event.clientX, y: event.clientY }, items)}
                    onCopy={copy}
                    onToggle={(name) =>
                      setStartup(startup.map((i) => (i.name === name && !i.blocked ? { ...i, enabled: !i.enabled } : i)))
                    }
                  />
                )}
                {page === "connections" && Connections && (
                  <Connections
                    alive={alive}
                    filter={connectionFilter}
                    onFilter={setConnectionFilter}
                    grouped={connectionView === "apps"}
                    query={queries.connections ?? ""}
                    hidden={hideSystem.connections ? hides : undefined}
                    onShowAll={() => showAll("connections")}
                    onOpen={showPid}
                    onMenu={(event, items) => showMenu({ x: event.clientX, y: event.clientY }, items)}
                    onFilterMenu={filterMenu}
                    onClear={() => {
                      setConnectionFilter("all");
                      setQueries((q) => ({ ...q, connections: "" }));
                    }}
                    // The app's end dialog names the process by its image.
                    onEnd={(pid) => {
                      const proc = byPid.get(pid);
                      if (proc) end({ ...rowFor(proc), label: proc.exe }, true);
                    }}
                    onCopy={copy}
                  />
                )}
                {page === "history" && History && (
                  <History onMenu={(e,items)=>showMenu({x:e.clientX,y:e.clientY},items)}
                    range={historyRange} interval={interval} running={running} pace={motion} smooth={motion!=="step"} animate={uiMotion}
                    tick={shared.recording.until ?? tick}
                    alive={alive}
                    cursor={historyAt}
                    onCursor={setHistoryAt}
                    onRange={setHistoryRange}
                    onOpen={showPid}
                  />
                )}
                {page === "components" && Components && <Components tick={tick} />}
                {page === "settings" && Settings && (
                  <Settings
                    pauseSorting={pauseSorting}
                    onPauseSorting={setPauseSorting}
                    section={settingsSection}
                    onComponents={() => go("components")}
                    theme={theme}
                    onTheme={setTheme}
                    motion={motion}
                    onMotion={setMotion}
                    navLeft={navLeft}
                    onNav={setNavLeft}
                    interval={interval}
                    onInterval={setIntervalMs}
                    scale={scale}
                    onScale={setScale}
                    fontSize={fontSize}
                    onFontSize={setFontSize}
                    vitals={vitalsMode}
                    onVitals={setVitalsMode}
                    userGroups={userGroups}
                    onUserGroups={setUserGroups}
                    typeGroups={typeGroups}
                    onTypeGroups={setTypeGroups}
                    uiMotion={uiMotion}
                    onUiMotion={setUiMotion}
                    onShortcuts={() => setDialog({ kind: "shortcuts" })}
                    onVisibility={() => setDialog({ kind: "visibility" })}
                    onSay={(text) => say(text, "info")}
                    onAsk={(ask) => setDialog({ kind: "ask", ...ask })}
                    onWhatsNew={() => setDialog({ kind: "whatsnew" })}
                    onCopy={copy}
                  />
                )}
                  {page === "about" && About && (
                    <About
                      tick={tick}
                      interval={interval}
                      onCopy={copy}
                      onQuit={() => setTray("exited")}
                      onSay={(text) => say(text, "info")}
                      onWelcome={() => setDialog({ kind: "welcome" })}
                      onWhatsNew={() => setDialog({ kind: "whatsnew" })}
                    />
                  )}
                </div>
              )}
            </main>
            <footer ref={statusBar} className={"a-status" + (statusNarrow ? " is-narrow" : "")}>
              {/* This version's notes; a right click copies the version (layout.rs `version_badge`). */}
              <button
                type="button"
                className="a-version"
                title={`Argus ${appVersion} · 稳定版\n单击查看本版本的更新内容，右键复制版本号`}
                onClick={() => setDialog({ kind: "whatsnew" })}
                onContextMenu={(e) => {
                  e.preventDefault();
                  copy(appVersion, "版本号");
                }}
              >
                v{appVersion}
              </button>
              <span className="a-status-figures">
                <span>
                  线程 <b>{thousands(threads)}</b>
                </span>
                <span>
                  句柄 <b>{thousands(handles)}</b>
                </span>
                <span>
                  缓存 <b>7.7 GB</b>
                </span>
                <span>
                  分页缓冲池 <b>640.0 MB</b>
                </span>
                <span>
                  已运行 <b>5 天 14 小时</b>
                </span>
              </span>
              {/* Only while held rows are out of order and the pointer holds them (layout.rs). */}
              {sortHeld && (
                <span
                  className="a-sort-held"
                  title="指针位于进程列表上，行位置保持不变，读数照常刷新；移出列表后按当前排序重新排列。"
                >
                  <Icon name="pointer" size={12} />
                  {!statusNarrow && "排序已暂停"}
                </span>
              )}
              {/* The reading opens the rates above it; the pause button stays at the
                  end as the reading changes length (layout.rs `refresh_control`). */}
              <div className={"a-refresh" + (paused ? " is-paused" : "")}>
                <button
                  type="button"
                  className="a-refresh-rate"
                  title="刷新频率"
                  aria-label="刷新频率"
                  aria-haspopup="menu"
                  aria-expanded={menu?.anchor === "rate"}
                  data-tour="rate"
                  onClick={(event) => {
                    if (menu?.anchor === "rate") {
                      closeMenu();
                      return;
                    }
                    const box = event.currentTarget.parentElement!.getBoundingClientRect();
                    showMenu(
                      { x: box.right, y: box.top - 4 * scaleOf(event.currentTarget) },
                      [500, 1000, 2000, 5000].map((ms) => ({
                        label: `每 ${ms / 1000} 秒`,
                        checked: interval === ms,
                        run: () => setIntervalMs(ms),
                      })),
                      false,
                      "rate",
                    );
                  }}
                >
                  <i className="a-refresh-dot" />
                  {!statusNarrow && (readingPaused ? "已暂停刷新" : `每 ${interval / 1000} 秒刷新`)}
                  <Icon name="chevronUp" size={12} />
                </button>
                <button
                  type="button"
                  className="a-refresh-pause"
                  aria-label={paused ? "继续刷新" : "暂停刷新"}
                  aria-pressed={paused}
                  title={`${paused ? "继续刷新" : "暂停刷新"}\n在进程页和性能页按住 Ctrl 可临时暂停`}
                  data-tour="pause"
                  onClick={() => setPaused(!paused)}
                >
                  <Icon name={paused ? "play" : "pause"} size={12} />
                </button>
              </div>
              <span className="a-privilege" title="正在以管理员身份运行。" role={statusNarrow ? "img" : undefined} aria-label={statusNarrow ? "管理员" : undefined}>
                <Icon name="shield" size={12} />
                {!statusNarrow && "管理员"}
              </span>
            </footer>
          </div>
        </div>
        {menu && <ContextMenu key={menu.id} menu={menu} onClose={closeMenu} />}
        {dialog && (
          <div
            className="a-scrim"
            ref={focusDialog}
            // The column dialog keeps its draft, and the onboarding its step:
            // only their own buttons and Esc close them.
            onPointerDown={(e) => e.target === e.currentTarget && dialog.kind !== "columns" && dialog.kind !== "welcome" && setDialog(null)}
            onKeyDown={(event) => {
              // Enter confirms, as the dialog's primary button would.
              const target = event.target as HTMLElement;
              if (event.key === "Enter" && !target.closest("button, input")) {
                event.preventDefault();
                event.currentTarget.querySelector<HTMLButtonElement>("[data-primary]")?.click();
              }
            }}
          >
            {dialog.kind === "shortcuts" && Shortcuts && (
              <Shortcuts pages={pages} history={!!dialog.history} onClose={() => setDialog(null)} />
            )}
            {dialog.kind === "welcome" && Welcome && (
              <Welcome
                tick={tick}
                interval={interval}
                navLeft={navLeft}
                onNav={setNavLeft}
                onInterval={setIntervalMs}
                theme={theme}
                onTheme={setTheme}
                motion={motion}
                onMotion={setMotion}
                uiMotion={uiMotion}
                onUiMotion={setUiMotion}
                close={() => setDialog(null)}
              />
            )}
            {dialog.kind === "whatsnew" && WhatsNew && <WhatsNew onClose={() => setDialog(null)} />}
            {dialog.kind === "closeQuit" && (
              <div className="a-dialog is-close-quit" role="alertdialog" tabIndex={-1} aria-modal="true" aria-labelledby="a-dialog-title">
                <div className="a-dialog-body">
                  <span className="a-tray-badge"><Icon name="tray" size={20} /></span>
                  <div>
                    <h3 id="a-dialog-title">退出 Argus？</h3>
                    <p className="a-dialog-text">{dialog.message}</p>
                    <label><input type="checkbox" name="quietExit" />不再询问</label>
                  </div>
                </div>
                <div className="a-dialog-foot">
                  <button type="button" className="a-btn is-wide is-accent" data-primary onClick={() => {
                    setWidgets({ closeToTray: true });
                    setDialog(null);
                    setTray("tray");
                  }}>继续运行</button>
                  <button type="button" className="a-btn is-wide" onClick={event => {
                    quietExit.current = !!event.currentTarget.closest(".a-dialog")?.querySelector("input:checked");
                    setDialog(null);
                    setTray("exited");
                  }}>仍然退出</button>
                  <button type="button" className="a-btn is-wide" onClick={() => setDialog(null)}>取消</button>
                </div>
              </div>
            )}
            {dialog.kind === "ask" && (
              // A page's confirmation (dialogs.rs `ask`): the accept button first, then Cancel.
              <div className="a-dialog" role="alertdialog" tabIndex={-1} aria-modal="true" aria-labelledby="a-dialog-title">
                <div className="a-dialog-body">
                  <h3 id="a-dialog-title">{dialog.title}</h3>
                  <p className="a-dialog-text">{dialog.body}</p>
                </div>
                <div className="a-dialog-foot">
                  <button
                    type="button"
                    className={"a-btn is-wide " + (dialog.danger ? "is-danger" : "is-accent")}
                    data-primary
                    onClick={() => {
                      dialog.run();
                      setDialog(null);
                    }}
                  >
                    {dialog.accept}
                  </button>
                  <button type="button" className="a-btn is-wide" onClick={() => setDialog(null)}>
                    取消
                  </button>
                </div>
              </div>
            )}
            {dialog.kind === "delete" && (
              // A confirmation as the app's: the danger button first, then Cancel.
              <div className="a-dialog" role="alertdialog" tabIndex={-1} aria-modal="true" aria-labelledby="a-dialog-title">
                <div className="a-dialog-body">
                  <h3 id="a-dialog-title">{dialog.title}</h3>
                  <p className="a-dialog-text is-lines">{dialog.body}</p>
                </div>
                <div className="a-dialog-foot">
                  <button
                    type="button"
                    className="a-btn is-danger is-wide"
                    data-primary
                    onClick={() => {
                      dialog.accept();
                      setDialog(null);
                    }}
                  >
                    删除
                  </button>
                  <button type="button" className="a-btn is-wide" onClick={() => setDialog(null)}>
                    取消
                  </button>
                </div>
              </div>
            )}
            {dialog.kind === "lock" && (
              <div className="a-dialog is-lock" role="dialog" tabIndex={-1} aria-modal="true" aria-labelledby="a-dialog-title">
                <div className="a-dialog-body a-scroll">
                  <h3 id="a-dialog-title">谁在占用文件</h3>
                  {lock && <p className="a-dialog-text">可将文件或文件夹拖到窗口中查询。</p>}
                  <FileLock
                    result={lock}
                    checking={checking}
                    onFiles={files}
                    onShow={showPid}
                    onEnd={(proc) => end(rowFor(proc), true)}
                    onRestart={() => say("演示窗口不会重新启动资源管理器。", "info")}
                    footer={false}
                  />
                </div>
                <div className="a-dialog-foot">
                  <button type="button" className="a-btn is-wide" onClick={() => setDialog(null)} data-primary>
                    关闭
                  </button>
                </div>
              </div>
            )}
            {dialog.kind === "run" && (
              <form
                className="a-dialog is-task"
                role="dialog"
                aria-modal="true"
                aria-labelledby="a-dialog-title"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (!command.trim()) return;
                  setDialog(null);
                  say(`演示窗口不会运行“${command.trim()}”。`, "info");
                  setCommand("");
                }}
              >
                <div className="a-task-head">
                  <span className="a-task-glyph">
                    <Icon name="runTask" size={24} />
                  </span>
                  <div>
                    <h3 id="a-dialog-title">运行新任务</h3>
                    <p>打开应用、文件夹或文档，也可输入启动参数。</p>
                  </div>
                  <Button icon="dismiss" title="关闭" onClick={() => setDialog(null)} />
                </div>
                <div className="a-task-body">
                  <label htmlFor="a-task-input">打开</label>
                  <div className="a-task-row">
                    <input
                      id="a-task-input"
                      className="a-input"
                      value={command}
                      onChange={(e) => setCommand(e.target.value)}
                      placeholder="explorer.exe 或程序路径"
                      spellCheck={false}
                      autoComplete="off"
                      autoFocus
                    />
                    <Button icon="folder">浏览…</Button>
                  </div>
                  <div className="a-check">
                    <button
                      type="button"
                      role="checkbox"
                      className="a-check-box"
                      aria-checked={elevated}
                      aria-labelledby="a-task-admin"
                      onClick={() => setElevated(!elevated)}
                    >
                      {elevated && <Icon name="check" size={12} />}
                    </button>
                    <div className="a-check-text" onClick={() => setElevated(!elevated)}>
                      <span id="a-task-admin">
                        以管理员身份运行
                        <Icon name="shield" size={14} />
                      </span>
                      {elevated && <small>启动前需经 Windows 授权。</small>}
                    </div>
                  </div>
                  <div style={{ minHeight: 54 }} />
                </div>
                <div className="a-dialog-foot">
                  <button type="button" className="a-btn is-wide" onClick={() => setDialog(null)}>
                    取消
                  </button>
                  <button type="submit" className="a-btn is-accent is-wide" data-primary>
                    运行
                  </button>
                </div>
              </form>
            )}
            {dialog.kind === "end" && (
              <div className="a-dialog" role="alertdialog" tabIndex={-1} aria-modal="true" aria-labelledby="a-dialog-title">
                <div className="a-dialog-body">
                  <h3 id="a-dialog-title">
                    {dialog.tree ? `结束 ${dialog.row.label} 的进程树？` : `结束 ${dialog.row.label}？`}
                  </h3>
                  <p className="a-dialog-text">
                    {dialog.tree
                      ? descendants(dialog.row.pids[0]).length
                        ? `将结束 PID ${dialog.row.pids[0]} 及其 ${descendants(dialog.row.pids[0]).length} 个子进程，未保存的数据会丢失。`
                        : `PID ${dialog.row.pids[0]} 没有子进程，仅结束该进程。`
                      : dialog.row.count > 1
                        ? `将结束 ${dialog.row.label} 的全部 ${dialog.row.count} 个进程，未保存的数据会丢失。`
                        : `PID ${dialog.row.pids[0]}。未保存的数据会丢失。`}
                  </p>
                </div>
                <div className="a-dialog-foot">
                  <button type="button" className="a-btn is-danger is-wide" onClick={() => finish(dialog.row, dialog.tree)} data-primary>
                    {dialog.tree ? "结束进程树" : dialog.row.count > 1 ? "全部结束" : "结束进程"}
                  </button>
                  <button type="button" className="a-btn is-wide" onClick={() => setDialog(null)}>
                    取消
                  </button>
                </div>
              </div>
            )}
            {dialog.kind === "realtime" && (
              <div className="a-dialog" role="alertdialog" tabIndex={-1} aria-modal="true" aria-labelledby="a-dialog-title">
                <div className="a-dialog-body">
                  <h3 id="a-dialog-title">将 {dialog.row.label} 设为实时优先级？</h3>
                  <p className="a-dialog-text">实时优先级的进程优先于系统任务运行，占满处理器时鼠标和键盘可能失去响应。</p>
                </div>
                <div className="a-dialog-foot">
                  <button
                    type="button"
                    className="a-btn is-danger is-wide"
                    data-primary
                    onClick={() => {
                      setPriorityOf(dialog.row, "实时");
                      setDialog(null);
                      say(`${dialog.row.label} 的优先级已设为“实时”。`);
                    }}
                  >
                    设为实时
                  </button>
                  <button type="button" className="a-btn is-wide" onClick={() => setDialog(null)}>
                    取消
                  </button>
                </div>
              </div>
            )}
            {dialog.kind === "suspend" && (
              <div className="a-dialog" role="alertdialog" tabIndex={-1} aria-modal="true" aria-labelledby="a-dialog-title">
                <div className="a-dialog-body">
                  <h3 id="a-dialog-title">{`暂停 ${dialog.row.label}？`}</h3>
                  <p className="a-dialog-text">
                    {dialog.pids.length > 1
                      ? `将暂停 ${dialog.row.label} 的全部 ${dialog.pids.length} 个进程直到恢复，其窗口将无响应，网络连接可能断开。`
                      : `PID ${dialog.pids[0]} 将停止运行直到恢复，其窗口将无响应，网络连接可能断开。`}
                  </p>
                </div>
                <div className="a-dialog-foot">
                  <button
                    type="button"
                    className="a-btn is-danger is-wide"
                    data-primary
                    onClick={() => suspend(dialog.row, dialog.pids, true)}
                  >
                    暂停
                  </button>
                  <button type="button" className="a-btn is-wide" onClick={() => setDialog(null)}>
                    取消
                  </button>
                </div>
              </div>
            )}
            {dialog.kind === "signOut" && (
              <div className="a-dialog" role="alertdialog" tabIndex={-1} aria-modal="true" aria-labelledby="a-dialog-title">
                <div className="a-dialog-body">
                  <h3 id="a-dialog-title">{`注销 ${dialog.row.label}？`}</h3>
                  <p className="a-dialog-text">当前账户运行的全部程序将被关闭，Argus 也随之退出。未保存的数据可能丢失。</p>
                </div>
                <div className="a-dialog-foot">
                  <button
                    type="button"
                    className="a-btn is-danger is-wide"
                    data-primary
                    onClick={() => {
                      setDialog(null);
                      setTray("exited");
                    }}
                  >
                    注销
                  </button>
                  <button type="button" className="a-btn is-wide" onClick={() => setDialog(null)}>
                    取消
                  </button>
                </div>
              </div>
            )}
            {dialog.kind === "rule" && (
              <div className="a-dialog" role="alertdialog" tabIndex={-1} aria-modal="true" aria-labelledby="a-dialog-title">
                <div className="a-dialog-body">
                  <h3 id="a-dialog-title">为所有同名进程添加规则？</h3>
                  <p className="a-dialog-text">
                    规则按可执行文件名 {dialog.row.exe} 匹配，会作用于所有同名进程，不限于当前宿主或安装路径。
                  </p>
                </div>
                <div className="a-dialog-foot">
                  <button
                    type="button"
                    className="a-btn is-accent is-wide"
                    data-primary
                    onClick={openRules}
                  >
                    继续设置规则
                  </button>
                  <button type="button" className="a-btn is-wide" onClick={() => setDialog(null)}>
                    取消
                  </button>
                </div>
              </div>
            )}
            {dialog.kind === "visibility" && VisibilityDialog && (
              <VisibilityDialog
                rules={visibility}
                onSave={(next) => {
                  setVisibility(next);
                  setDialog(null);
                }}
                onClose={() => setDialog(null)}
              />
            )}
            {dialog.kind === "columns" && (
              <ColumnsDialog
                prefs={columnPrefs}
                onApply={(next) => {
                  setColumnPrefs(next);
                  setDialog(null);
                }}
                onClose={() => setDialog(null)}
              />
            )}
          </div>
        )}
        {dragging && (
          <div className="a-dropping">
            <Icon name="lock" size={28} />
            释放鼠标以查找占用这些文件的进程
          </div>
        )}
        {toast && (
          <div className="a-toast" role="status" key={toast.id}>
            <Icon
              name={toast.tone === "error" ? "warning" : toast.tone === "info" ? "info" : "check"}
              className={toast.tone === "error" ? "is-error" : undefined}
            />
            {toast.actions ? (
              <div className="a-toast-body">
                <p>{toast.text}</p>
                <div className="a-toast-actions">
                  {toast.actions.map((action) => (
                    <button
                      type="button"
                      className="a-btn is-small"
                      key={action.label}
                      onClick={() => {
                        setToast(null);
                        action.run();
                      }}
                    >
                      {action.label}
                    </button>
                  ))}
                </div>
              </div>
            ) : (
              <p>{toast.text}</p>
            )}
            <button type="button" className="a-icon-btn" aria-label="关闭" onClick={() => setToast(null)}>
              <Icon name="dismiss" size={12} />
            </button>
          </div>
        )}
      </div>
      {tray && (
        <div className="a-tray">
          <p>
            {tray === "tray" ? "Argus 已隐藏到托盘。界面暂停绘制，采样、历史记录与规则继续运行。" : "Argus 已退出。"}
          </p>
          <button
            type="button"
            className="a-tray-icon"
            onClick={() => setTray(null)}
            title={`Argus · CPU ${Math.round(s.cpu)}% · 内存 ${Math.round(s.mem)}%`}
          >
            <img src="/assets/argus.svg" width="18" height="18" alt="" />
            <span>{tray === "tray" ? "单击托盘图标或按 Ctrl+Alt+Esc 显示" : "重新启动 Argus"}</span>
          </button>
        </div>
      )}
    </div>
  );
}

// Tabs under the toolbar, or a rail of icons at the side; the accent mark glides to the chosen page.
const Navigation = memo(function Navigation({
  page,
  side,
  open,
  onToggle,
  onPage,
}: {
  page: Page;
  side: boolean;
  open: boolean;
  onToggle: () => void;
  onPage: (page: Page) => void;
}) {
  const tabs = useRef<HTMLElement>(null);
  const [mark, setMark] = useState<{ at: number; moving: boolean } | null>(null);
  const placed = useRef(false);
  const layout = useRef("");
  useIsoLayoutEffect(() => {
    const el = tabs.current;
    if (!el) return;
    const place = (moving: boolean) => {
      const chosen = el.querySelector<HTMLElement>("button[aria-current]");
      if (!chosen) return;
      const at = side ? chosen.offsetTop + chosen.offsetHeight / 2 - 8 : chosen.offsetLeft + chosen.offsetWidth / 2 - 8;
      setMark((m) => (m && m.at === at ? m : { at, moving }));
    };
    const key = `${side}|${open}`;
    place(placed.current && layout.current === key);
    placed.current = true;
    layout.current = key;
    const observer = new ResizeObserver(() => place(false));
    observer.observe(el);
    return () => observer.disconnect();
  }, [page, side, open]);
  return (
    <div className="a-nav-pane">
      {side && (
        <button
          type="button"
          className="a-nav-toggle"
          aria-label={open ? "收起导航" : "展开导航"}
          title={open ? "收起导航" : "展开导航"}
          aria-expanded={open}
          onClick={onToggle}
        >
          <Icon name="menu" />
        </button>
      )}
      <nav className="a-nav a-nav-tabs" ref={tabs} aria-label="页面" role="tablist">
        {pages.map(([id, label, icon], i) => (
          <span key={id} style={{ display: "contents" }}>
            {/* Components, Settings and About sit apart at the end (layout.rs). */}
            {id === "components" && <span className="a-nav-spacer" />}
            <button
              type="button"
              role="tab"
              aria-selected={page === id}
              aria-current={page === id ? "page" : undefined}
              title={`${label}（Ctrl+${i + 1}）`}
              data-tour={"nav-" + id}
              data-i18n="nav"
              onPointerEnter={IS_PROD ? () => preloadPage(id) : undefined}
              onPointerDown={() => preloadPage(id)}
              onFocus={IS_PROD ? () => preloadPage(id) : undefined}
              onClick={() => onPage(id)}
            >
              <Icon name={icon} className="a-nav-icon" />
              <span className="a-nav-label" data-text={label} data-i18n="nav">
                <span data-i18n="nav">{label}</span>
              </span>
            </button>
          </span>
        ))}
        {mark && (
          <span
            className={"a-nav-mark" + (mark.moving ? " is-moving" : "")}
            style={{ transform: side ? `translateY(${mark.at}px)` : `translateX(${mark.at}px)` }}
            aria-hidden="true"
          />
        )}
      </nav>
    </div>
  );
});

let statusPen: CanvasRenderingContext2D | null = null;
// The status bar's width with every name shown, the figures left out: they
// make way first (layout.rs `statusbar_narrow`). Measured from the text, as
// the app does, so the bar does not flip between its two forms as it lays out.
function statusWithNames(bar: HTMLElement, version: string, reading: string, sortHeld: boolean) {
  statusPen ??= document.createElement("canvas").getContext("2d");
  const text = (selector: string, value: string) => {
    const style = getComputedStyle(bar.querySelector(selector) ?? bar);
    statusPen!.font = `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
    return Math.ceil(statusPen!.measureText(translate(value)).width);
  };
  // An outlined badge's insets and border, with an icon and a gap before its name.
  const badge = 8 * 2 + 2;
  const named = badge + 12 + 5;
  // The border; the reading's insets, dot, gaps and chevron; the divider; the pause button.
  const refresh = 2 + (7 + 6 + 6 + 6 + 12 + 6) + 1 + (6 + 12 + 6);
  // The insets, and the gaps between the version, the figures, the refresh control and the privilege.
  let need =
    16 * 2 +
    20 * 3 +
    badge +
    text(".a-version", version) +
    refresh +
    text(".a-refresh-rate", reading) +
    named +
    text(".a-privilege", "管理员");
  if (sortHeld) need += 20 + named + text(".a-sort-held", "排序已暂停");
  return need;
}

// The page bar as the app lays it out (layout.rs): when the navigation's tabs,
// the page's controls and "More actions" do not fit in one row, the tabs first
// collapse to their icons (named on hover), and only if that is not enough do
// the controls move to a row of their own. Decided by what actually fits, so
// pages with more controls collapse sooner. Both forms are measured at once,
// before paint, by classes on the bar rather than React state.
function usePageBarFit(bar: { current: HTMLDivElement | null }, deps: unknown[]) {
  useIsoLayoutEffect(() => {
    const el = bar.current;
    if (!el) return;
    const fit = () => {
      const style = getComputedStyle(el);
      const room = el.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      const gap = parseFloat(style.columnGap) || 0;
      const parts = [...el.children] as HTMLElement[];
      // Layout widths (offsetWidth), unaffected by the desktop's scaling.
      const need = () => parts.reduce((sum, part) => sum + part.offsetWidth, 0) + gap * (parts.length - 1);
      el.classList.remove("is-icons", "is-wrapped");
      el.classList.add("is-measuring");
      let icons = false;
      let wrapped = false;
      if (need() > room + 0.5) {
        if (el.querySelector(".a-nav-pane")) {
          el.classList.add("is-icons");
          icons = true;
        }
        wrapped = need() > room + 0.5;
      }
      el.classList.remove("is-measuring");
      el.classList.toggle("is-icons", icons);
      el.classList.toggle("is-wrapped", wrapped);
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(el);
    for (const part of el.children) observer.observe(part);
    return () => observer.disconnect();
  }, deps);
}

// Flips a check that keeps its menu open where it is drawn (menus.rs
// `toggle_in_place`); a submenu's owner showing a count of its checked entries
// counts again.
function flipInPlace(items: MenuEntry[], owner: number | null, index: number): MenuEntry[] {
  const flip = (list: MenuEntry[]) =>
    list.map((entry, i) => (i === index && entry !== "-" ? { ...entry, checked: !entry.checked } : entry));
  if (owner === null) return flip(items);
  return items.map((entry, i) => {
    if (i !== owner || entry === "-") return entry;
    const children = flip(entry.children ?? []);
    const shown = children.filter((c) => c !== "-");
    const detail = entry.detail === undefined ? undefined : `${shown.filter((c) => c.checked).length}/${shown.length}`;
    return { ...entry, children, detail };
  });
}

// A context menu with one level of submenu: 30 px items, 9 px separators; the
// submenu opens beside its item after a short hover, or with → and Enter. Its
// highlight lives here, so moving over it redraws only the menu.
function ContextMenu({ menu, onClose }: { menu: MenuState; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const subBox = useRef<HTMLDivElement>(null);
  // Kept here: a check that leaves the menu open flips where it is drawn.
  const [items, setItems] = useState(menu.items);
  const usable = (list: MenuEntry[]) => list.map((e, i) => (e !== "-" && !e.disabled ? i : -1)).filter((i) => i >= 0);
  const [focus, setFocus] = useState<number | null>(menu.keyboard ? (usable(items)[0] ?? null) : null);
  const [sub, setSub] = useState<number | null>(null);
  const [subFocus, setSubFocus] = useState<number | null>(null);
  const [keyboard, setKeyboard] = useState(menu.keyboard);
  const [place, setPlace] = useState<{ x: number; y: number } | null>(null);
  const [subPlace, setSubPlace] = useState<{ x: number; y: number } | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const subEntry = sub === null ? null : items[sub];
  const subLabel = subEntry && subEntry !== "-" ? subEntry.label : null;
  const children = sub !== null ? ((items[sub] as Exclude<MenuEntry, "-">).children ?? []) : null;
  useIsoLayoutEffect(() => {
    const el = box.current;
    const frame = el?.closest(".a-window") as HTMLElement | null;
    if (!el || !frame) return;
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    const x = menu.x + w > frame.clientWidth - 8 ? Math.max(8, menu.x - w) : menu.x;
    const y = menu.y + h > frame.clientHeight - 8 ? Math.max(8, menu.y - h) : menu.y;
    setPlace((previous) => previous?.x === x && previous.y === y ? previous : { x, y });
  }, [menu, items]);
  const placed = place !== null;
  useIsoLayoutEffect(() => {
    if (placed) box.current?.focus({ preventScroll: true });
  }, [placed]);
  useIsoLayoutEffect(() => {
    if (subLabel === null) {
      setSubPlace(null);
      return;
    }
    const el = box.current;
    const sb = subBox.current;
    const frame = el?.closest(".a-window") as HTMLElement | null;
    const owner = el?.querySelector<HTMLElement>('[aria-expanded="true"]');
    if (!el || !sb || !frame || !owner) return;
    // Keep an open submenu under the pointer when its parent is repositioned.
    const right = el.offsetLeft + el.offsetWidth - 5;
    const x = right + sb.offsetWidth > frame.clientWidth - 8 ? Math.max(8, el.offsetLeft + 5 - sb.offsetWidth + 4) : right - 4;
    const y = Math.max(8, Math.min(frame.clientHeight - 8 - sb.offsetHeight, el.offsetTop + owner.offsetTop - el.scrollTop - 4));
    setSubPlace({ x, y });
    const initialScroll = el.scrollTop;
    const followScroll = () => setSubPlace({
      x, y: Math.max(8, Math.min(frame.clientHeight - 8 - sb.offsetHeight, y + initialScroll - el.scrollTop)),
    });
    el.addEventListener("scroll", followScroll);
    return () => el.removeEventListener("scroll", followScroll);
  }, [subLabel]);
  useEffect(() => {
    const close = (event: Event) => {
      if (event.target instanceof Element && menu.anchor && event.target.closest(`[data-tour="${menu.anchor}"]`))
        return;
      if (!(event.target instanceof Element) || !event.target.closest(".a-menu")) onClose();
    };
    const blur = () => onClose();
    document.addEventListener("pointerdown", close, true);
    window.addEventListener("blur", blur);
    return () => {
      document.removeEventListener("pointerdown", close, true);
      window.removeEventListener("blur", blur);
      clearTimeout(timer.current);
    };
  }, [onClose, menu.anchor]);
  const activate = (entry: MenuEntry, index: number, inSub: boolean) => {
    if (entry === "-" || entry.disabled) return;
    if (!inSub && entry.children) {
      clearTimeout(timer.current);
      setSub(index);
      setSubFocus(keyboard ? 0 : null);
      return;
    }
    if (entry.stay || entry.updateOnToggle) {
      const nextItems = entry.updateOnToggle?.();
      if (nextItems && inSub && subLabel) {
        const owner = nextItems.findIndex((candidate) => candidate !== "-" && candidate.label === subLabel);
        setSub(owner < 0 ? null : owner);
        setFocus(owner < 0 ? null : owner);
      }
      setItems((list) => nextItems ?? flipInPlace(list, inSub ? sub : null, index));
      entry.run?.();
      return;
    }
    onClose();
    entry.run?.();
  };
  // The submenu opens or closes after the pointer rests (Windows waits about as long).
  const later = (next: number | null) => {
    clearTimeout(timer.current);
    if (sub === next) return;
    timer.current = setTimeout(() => {
      setSub(next);
      setSubFocus(null);
    }, 250);
  };
  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    const inSub = sub !== null && (subFocus !== null || event.currentTarget === subBox.current);
    const list = inSub ? children! : items;
    const choices = usable(list);
    const focusedEntry = event.target instanceof HTMLButtonElement ? event.target.dataset.entry : undefined;
    const current = (inSub ? subFocus : focus) ?? (focusedEntry === undefined ? null : Number(focusedEntry));
    const move = (to: number) => {
      setKeyboard(true);
      if (inSub) setSubFocus(to);
      else setFocus(to);
      revealMenuRow(inSub ? subBox.current : box.current, to);
    };
    const at = current === null ? -1 : choices.indexOf(current);
    switch (event.key) {
      case "ArrowDown":
        move(choices[(at + 1) % choices.length]);
        break;
      case "ArrowUp":
        move(choices[(at - 1 + choices.length) % choices.length]);
        break;
      case "Home":
        move(choices[0]);
        break;
      case "End":
        move(choices[choices.length - 1]);
        break;
      case "ArrowRight":
        if (!inSub && current !== null && (items[current] as Exclude<MenuEntry, "-">).children) {
          setKeyboard(true);
          setSub(current);
          setSubFocus(usable((items[current] as Exclude<MenuEntry, "-">).children!)[0] ?? 0);
        }
        break;
      case "ArrowLeft":
        if (inSub) {
          setSub(null);
          setSubFocus(null);
          box.current?.focus({ preventScroll: true });
        }
        break;
      case "Enter":
      case " ":
        if (current !== null) activate(list[current], current, inSub);
        break;
      case "Escape":
        if (inSub) {
          setSub(null);
          setSubFocus(null);
          box.current?.focus({ preventScroll: true });
        } else onClose();
        break;
      case "Tab":
        onClose();
        return;
      default:
        return;
    }
    event.preventDefault();
    event.stopPropagation();
  };
  const render = (list: MenuEntry[], inSub: boolean) =>
    list.map((entry, index) => {
      if (entry === "-") return <hr key={"sep" + index} />;
      const owner = !inSub && !!entry.children;
      const lit = inSub ? subFocus === index : focus === index || (owner && sub === index);
      const glyph: UiIcon | undefined = entry.checked ? "check" : entry.icon;
      return (
        <button
          key={entry.label}
          type="button"
          data-entry={index}
          role={entry.checked !== undefined ? "menuitemcheckbox" : "menuitem"}
          aria-checked={entry.checked}
          aria-haspopup={owner ? "menu" : undefined}
          aria-expanded={owner ? sub === index : undefined}
          aria-keyshortcuts={entry.hint}
          disabled={entry.disabled}
          className={(entry.danger && !entry.disabled ? "is-danger" : "") + (lit ? " is-lit" : "")}
          onPointerEnter={() => {
            if (entry.disabled) return;
            setKeyboard(false);
            if (inSub) {
              clearTimeout(timer.current);
              setSubFocus(index);
            } else {
              setFocus(index);
              later(owner ? index : null);
            }
          }}
          onPointerLeave={() => (inSub ? setSubFocus(null) : setFocus(null))}
          onClick={() => activate(entry, index, inSub)}
          tabIndex={-1}
        >
          <span className="a-menu-icon">{glyph && <Icon name={glyph} />}</span>
          <span className="a-menu-label">{entry.label}</span>
          {entry.hint && <kbd>{entry.hint}</kbd>}
          {entry.detail && <span className="a-menu-detail">{entry.detail}</span>}
          {owner && (
            <span className="a-menu-more">
              <Icon name="chevronRight" size={12} />
            </span>
          )}
        </button>
      );
    });
  return (
    <>
      <div
        ref={box}
        className="a-menu"
        role="menu"
        tabIndex={-1}
        onKeyDown={keys}
        onContextMenu={(event) => event.preventDefault()}
        style={{ left: place?.x ?? menu.x, top: place?.y ?? menu.y, visibility: place ? undefined : "hidden" }}
      >
        {render(items, false)}
      </div>
      {children && (
        <div
          ref={subBox}
          className="a-menu"
          role="menu"
          onKeyDown={keys}
          onPointerEnter={() => clearTimeout(timer.current)}
          onContextMenu={(event) => event.preventDefault()}
          style={{ left: subPlace?.x ?? 0, top: subPlace?.y ?? 0, visibility: subPlace ? undefined : "hidden" }}
        >
          {render(children, true)}
        </div>
      )}
    </>
  );
}
