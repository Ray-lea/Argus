/** @jsxImportSource @/components/replica/i18n */
"use client";
import { useEffect, useRef, useState, type CSSProperties } from "react";
import { setLanguage, translate, type Language } from "../replica/i18n";
import { watchCover } from "../replica/sight";
import { store, useShared } from "../replica/store";

// A guided demo of the window above it, in chapters the visitor can pick: a
// cursor walks through each page, its menus and dialogs, then the tray, until
// the visitor clicks in the window or presses a key there. A pointer resting
// or moving over it, or the page scrolled under it, leaves the tour playing.
type Find = (app: HTMLElement, stage: HTMLElement) => Element | null | undefined;
interface Step {
  label: string;
  find?: Find;
  // What the cursor does there: a click by default.
  type?: string;
  menu?: boolean;
  sort?: "descending" | "ascending";
  at?: number;
  sweep?: [number, number];
  run?: () => void;
  hold?: number;
}
interface Chapter {
  label: string;
  steps: Step[];
}
// Targets are found by their text as the page shows it, in its language.
const byText = (root: ParentNode, selector: string, text: string) =>
  [...root.querySelectorAll(selector)].find((el) => el.textContent?.trim().startsWith(translate(text)));
const labelled = (selector: string, label: string) => `${selector}[aria-label="${translate(label)}"]`;
const nav = (id: string, text: string): Find => (app) =>
  app.querySelector(`[data-tour="nav-${id}"]`) ?? byText(app, ".a-nav button", text);
const tour = (id: string): Find => (app) => app.querySelector(`[data-tour="${id}"]`);
const segment = (text: string): Find => (app) => byText(app, ".a-window button[aria-checked]", text);
let startupItem = "";

const chapters: Chapter[] = [
  {
    label: "进程",
    steps: [
      { label: "打开进程页", find: nav("processes", "进程") },
      { label: "按 CPU 占用排序", find: tour("col-cpu"), sort:"descending" },
      { label: "选中占用最高的进程，查看详细信息", find: (a) => a.querySelector(".a-tbody .a-tr[data-key]") },
      { label: "右键菜单：结束进程树、设置优先级、效率模式与规则", find: (a) => a.querySelector(".a-tbody .a-tr.is-selected") ?? a.querySelector(".a-tbody .a-tr[data-key]"), menu: true, hold: 2200 },
      { label: "为该进程开启效率模式", find: (a) => byText(a, ".a-menu [role^=menuitem]", "效率模式") },
      { label: "切换到进程树，按父子关系查看", find: tour("view-tree") },
      // The tree starts folded to its roots: the header's menu opens every branch.
      { label: "展开所有", find: tour("col-name"), menu: true },
      { label: "展开所有", find: (a) => byText(a, ".a-menu [role^=menuitem]", "展开所有") },
      { label: "回到按应用分组", find: tour("view-apps") },
      { label: "按名称排序", find: tour("col-name"), sort:"ascending" },
    ],
  },
  {
    label: "性能",
    steps: [
      { label: "打开性能页", find: nav("performance", "性能") },
      { label: "CPU：利用率、频率、温度与功耗", find: tour("device-cpu") },
      { label: "悬停曲线，查看任一时刻的读数", find: (a) => a.querySelector(".a-chart .curve.is-readout"), sweep: [0.92, 0.3], hold: 2600 },
      // The graph in .a-cpu-graphs, which has no box of its own (display: contents).
      { label:"CPU 图表", find:(a)=>a.querySelector(".a-cpu-graphs > .a-chart, .a-cpu-graphs > .a-cores-grid"), menu:true },
      { label: "每个逻辑处理器一张曲线，区分性能核与能效核", find: (a) => byText(a,".a-menu [role^=menuitem]","多核视图") },
      { label: "查看内存的使用情况", find: tour("device-memory") },
      { label: "查看磁盘的读写速率与活动时间", find: tour("device-disk") },
      { label: "磁盘详情：健康状况、剩余寿命与 SMART 属性", find: (a) => [...a.querySelectorAll<HTMLElement>(".a-disk-controls .a-seg button")].at(-1), hold: 2600 },
      { label: "查看显卡的引擎占用与专用显存", find: tour("device-gpu") },
    ],
  },
  {
    label: "连接",
    steps: [
      { label: "打开连接页", find: nav("connections", "连接") },
      { label: "按端口查找占用它的进程", find: (a) => a.querySelector('[data-tour="search"]') ?? a.querySelector(".a-search input"), type: "443" },
      { label: "选中连接，查看本地与远程端点", find: (a) => a.querySelector(".a-connections .a-tr") },
    ],
  },
  {
    label: "服务",
    steps: [
      { label: "打开服务页", find: nav("services", "服务") },
      // The status column's filter drops its choices down as a menu.
      { label: "状态", find: (a) => a.querySelector('.a-services [data-tour="filter-service-state"]') },
      { label: "正在运行", find: (a) => byText(a, ".a-menu [role^=menuitem]", "正在运行") },
      {
        label: "选中正在运行的服务",
        find: (a) => [...a.querySelectorAll(".a-services .a-tr")].find((row) => row.textContent?.includes(translate("正在运行"))),
      },
      { label: "重新启动服务，状态随即更新", find: (a) => a.querySelector(labelled("button", "重新启动服务")), hold: 2400 },
    ],
  },
  {
    label: "启动项",
    steps: [
      { label: "打开启动页", find: nav("startup", "启动") },
      {
        label: "禁用登录时启动的项目，下次登录时生效",
        find: (a) => {
          const toggle = a.querySelector<HTMLElement>('.a-startup button[role="switch"][aria-checked="true"]');
          startupItem = toggle?.dataset.startup ?? "";
          return toggle;
        },
      },
      {
        label: "重新启用该项目",
        find: (a) => a.querySelector(`.a-startup button[data-startup="${CSS.escape(startupItem)}"][aria-checked="false"]`),
      },
    ],
  },
  {
    label: "历史",
    steps: [
      { label: "历史", find: nav("history", "历史") },
      { label:"时间范围",find:(a)=>a.querySelector(".h-navigator [role=combobox]") },
      { label: "切换时间范围", find:(a)=>byText(a,".h-navigator [role=option]","1 天") },
      { label: "选择任一时刻，查看当时最忙的进程", find: (a) => a.querySelector(".a-history-plot"), at: 0.36, hold: 2600 },
    ],
  },
  {
    label: "事件",
    steps: [
      { label: "打开事件页，查看应用程序和系统日志", find: nav("events", "事件") },
      { label: "切换时间范围", find: tour("event-week") },
      { label: "搜索 BugCheck，查看蓝屏停止代码", find: tour("search"), type: "BugCheck" },
      { label: "查看详细信息", find: tour("event-bugcheck"), hold: 2600 },
      { label: "清除筛选", find: tour("search"), type: "" },
    ],
  },
  {
    label: "工具",
    steps: [
      { label:"更多操作",find:tour("more") },
      { label: "运行新任务，可选择以管理员身份运行", find:(a)=>byText(a,".a-menu [role^=menuitem]","运行新任务…") },
      { label: "输入程序名称或路径", find: (a) => a.querySelector("#a-task-input"), type: "notepad.exe" },
      { label: "关闭对话框", find: (a) => byText(a, ".a-dialog.is-task .a-dialog-foot button", "取消") },
      { label:"更多操作",find:tour("more") },
      { label: "查找占用文件的进程，也可将文件拖放到窗口", find:(a)=>byText(a,".a-menu [role^=menuitem]","查找占用文件的进程…") },
      {
        label: "列出占用该文件的进程，可直接结束",
        find: (a) => a.querySelector(".a-dialog.is-lock"),
        run: () => store.set({ command: { action: "lock", names: [translate("会议记录.txt")], at: Date.now() } }),
        hold: 2800,
      },
      { label: "关闭对话框", find: (a) => a.querySelector(".a-dialog.is-lock .a-dialog-foot [data-primary]") },
    ],
  },
  { label:"组件", steps:[
    {label:"组件",find:nav("components","组件")},
    {label:"桌面监控",find:(a)=>byText(a,".a-settings-rail button","桌面监控")},
    {label:"任务栏监控",find:(a)=>byText(a,".a-settings-rail button","任务栏监控")},
    {label:"托盘",find:(a)=>byText(a,".a-settings-rail button","托盘")},
  ]},
  {
    label: "设置",
    steps: [
      { label: "打开设置页", find: nav("settings", "设置") },
      { label: "切换浅色主题", find: segment("浅色") },
      { label: "切换深色主题", find: segment("深色") },
      { label: "主题跟随系统", find: segment("跟随系统") },
      { label: "打开关于页，查看版本、当前权限与项目信息", find: nav("about", "关于"), hold: 2200 },
    ],
  },
  {
    label: "AI 访问",
    steps: [
      { label: "打开设置页", find: nav("settings", "设置") },
      { label: "AI 访问", find: (a) => byText(a, ".a-settings-rail button", "AI 访问") },
      {
        label: "允许本机的 AI 客户端通过 MCP 只读查询",
        find: (a) => a.querySelector(labelled('button[role="switch"][aria-checked="false"]', "允许 AI 客户端访问")),
      },
      // The demo answers a query four seconds after the switch is turned on.
      {
        label: "访问状态显示最近一次查询的客户端与时间",
        find: (a) => a.querySelector('.a-pill[data-i18n="ai-state"]')?.closest(".a-setting"),
        sweep: [0.1, 0.55],
        hold: 3600,
      },
      {
        label: "复制一句指令，交给 AI 客户端完成配置",
        find: (a) => a.querySelector('[data-tour="ai-copy-prompt"]')?.closest(".a-setting-card")?.querySelector(".a-copied"),
        sweep: [0.05, 0.9],
        hold: 2600,
      },
      {
        label: "关闭后，AI 客户端无法再连接",
        find: (a) => a.querySelector(labelled('button[role="switch"][aria-checked="true"]', "允许 AI 客户端访问")),
      },
    ],
  },
  {
    label: "托盘",
    steps: [
      { label: "最大化窗口", find: (a) => a.querySelector(labelled(".a-caption ", "最大化")) },
      { label: "向下还原", find: (a) => a.querySelector(labelled(".a-caption ", "向下还原")) },
      { label: "关闭后留在托盘，采样、历史记录与规则继续运行", find: (a) => a.querySelector(labelled(".a-caption ", "关闭")), hold: 2400 },
      { label: "打开任务栏的隐藏图标", find: (_, s) => s.querySelector(".tb-tray > .tb-small") },
      { label: "单击托盘图标显示窗口，也可按 Ctrl+Alt+Esc", find: (_, s) => s.querySelector(".tb-flyout .tb-small") },
    ],
  },
];

// Headless checks can advance the complete tour without changing app timings.
const tourScale = () => Math.min(1, Math.max(0.1, (globalThis as { __argusTourTestScale?: number }).__argusTourTestScale ?? 1));
const wait = (ms: number, signal: AbortSignal) =>
  new Promise<void>((resolve, reject) => {
    const id = setTimeout(resolve, Math.max(80, ms * tourScale()));
    signal.addEventListener("abort", () => {
      clearTimeout(id);
      reject(new DOMException("stopped", "AbortError"));
    });
  });
function setValue(input: HTMLInputElement, value: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}
// Runs step on every frame for ms, with progress from 0 to 1 eased in and out.
const glide = (ms: number, signal: AbortSignal, step: (progress: number) => void) =>
  new Promise<void>((resolve, reject) => {
    const begin = performance.now();
    let frame = requestAnimationFrame(function next(now) {
      const t = Math.min(1, (now - begin) / (ms * tourScale()));
      step((1 - Math.cos(Math.PI * t)) / 2);
      if (t < 1) frame = requestAnimationFrame(next);
      else resolve();
    });
    signal.addEventListener("abort", () => {
      cancelAnimationFrame(frame);
      reject(new DOMException("stopped", "AbortError"));
    });
  });
// A point across the element, in the middle of its height.
const pointIn = (el: Element, fx: number) => {
  const r = el.getBoundingClientRect();
  return { clientX: r.left + r.width * fx, clientY: r.top + r.height / 2 };
};

export default function HeroTour({ lang = "zh" }: { lang?: Language }) {
  setLanguage(lang);
  const self = useRef<HTMLDivElement>(null);
  const cursor = useRef<HTMLDivElement>(null);
  const [mode, setMode] = useState<"waiting" | "playing" | "paused">("waiting");
  const [label, setLabel] = useState("");
  const [visible, setVisible] = useState(false);
  // The chapter on show, how far into it, and where the next run starts.
  const [chapter, setChapter] = useState(0);
  const [progress, setProgress] = useState(0);
  const [start, setStart] = useState({ chapter: 0, at: 0 });
  const touched = useRef(false);
  const [full, setFull] = useState(false);
  // The note on what the demo is: shown under the pointer or focus, and on a tap.
  const [note, setNote] = useState(false);
  // How to take the window, beside the visitor's pointer as it moves onto it.
  const tip = useRef<HTMLDivElement>(null);
  const { request } = useShared();
  // A comparison row asked the window to show a page: the visitor has taken over.
  useEffect(() => {
    if (!request) return;
    touched.current = true;
    setMode((m) => (m === "playing" || m === "waiting" ? "paused" : m));
  }, [request]);

  // Full screen shows the desktop at its own 1920 × 1080 where the screen allows;
  // without the Fullscreen API (iPhone Safari) the stage covers the page instead.
  useEffect(() => {
    const stage = self.current?.closest<HTMLElement>(".stage");
    if (!stage) return;
    stage.classList.toggle("is-full", full);
    document.documentElement.classList.toggle("is-stage-full", full);
    if (full && stage.requestFullscreen && !document.fullscreenElement) stage.requestFullscreen().catch(() => {});
    if (!full && document.fullscreenElement === stage) document.exitFullscreen().catch(() => {});
    const exit = () => document.fullscreenElement !== stage && setFull(false);
    const key = (event: KeyboardEvent) => event.key === "Escape" && setFull(false);
    document.addEventListener("fullscreenchange", exit);
    if (full) document.addEventListener("keydown", key);
    return () => {
      document.documentElement.classList.remove("is-stage-full");
      document.removeEventListener("fullscreenchange", exit);
      document.removeEventListener("keydown", key);
    };
  }, [full]);

  // Watch the stage, and hand over to the visitor at their first real input.
  useEffect(() => {
    const stage = self.current?.closest(".stage") as HTMLElement | null;
    if (!stage) return;
    // Covered on a phone held upright, the tour is hidden and does not play. A
    // background tab or an unfocused window does not count: turning visible again
    // starts the chapter over, so leaving for the address bar or another window
    // would replay it (background tabs throttle the tour's timers anyway).
    let inView = false,
      covered = false;
    const update = () => setVisible(inView && !covered);
    const io = new IntersectionObserver((entries) => {
      inView = entries[entries.length - 1].intersectionRatio > 0.45;
      update();
    }, {
      threshold: [0, 0.45, 0.8],
    });
    io.observe(stage);
    const uncover = watchCover(stage, (on) => {
      covered = on;
      update();
    });
    const win = stage.querySelector<HTMLElement>(".window");
    const give = () => {
      touched.current = true;
      unhint();
      stage.removeAttribute("data-touring");
      setMode((m) => (m === "playing" || m === "waiting" ? "paused" : m));
    };
    const take = (event: Event) => {
      if (!event.isTrusted) return;
      if (event.target instanceof Element && event.target.closest(".tour-bar")) return;
      give();
    };
    // While the tour has the window, a clear sheet lies over it (home.css,
    // [data-touring]): the pointer rests on the sheet, and the wheel scrolls
    // the page past it instead of a list in the window. A press on the sheet
    // hands the window over and goes on to what is under it, as if the sheet
    // were not there; a touch only once it proves a tap, since a swipe
    // scrolls the page. Seen at the window before the page's own listeners,
    // which would otherwise take the sheet for a press outside the window.
    let tap = -1,
      pass = false;
    const onSheet = (event: Event) => event.isTrusted && event.target === win && stage.hasAttribute("data-touring");
    const under = (event: MouseEvent) => {
      const el = document.elementFromPoint(event.clientX, event.clientY);
      return el && el !== win && win?.contains(el) ? el : null;
    };
    const down = (event: PointerEvent) => {
      if (event.isTrusted) pass = false;
      if (!onSheet(event)) return;
      event.stopImmediatePropagation();
      if (event.pointerType !== "mouse") {
        tap = event.pointerId;
        return;
      }
      give();
      pass = true;
      under(event)?.dispatchEvent(new PointerEvent("pointerdown", event));
    };
    const up = (event: PointerEvent) => {
      if (event.pointerId !== tap) return;
      tap = -1;
      if (event.type !== "pointerup") return;
      give();
      pass = true;
    };
    // The mouse press that follows the pointer's, and the click, still land
    // on the window itself: the press on what is under it, which takes the
    // focus as a press would, and the click there too.
    const mouse = (event: MouseEvent) => {
      if (!pass || !event.isTrusted || event.target !== win) return;
      event.stopImmediatePropagation();
      if (event.type === "click") pass = false;
      else event.preventDefault();
      const to = under(event);
      to?.dispatchEvent(new MouseEvent(event.type, event));
      if (event.type !== "mousedown") return;
      // Only move keyboard focus on mouse takeover for text/form controls (and
      // table bodies): calling programmatic `.focus()` on a `<button>` causes
      // Chromium to match `:focus-visible`, painting a keyboard focus ring on a
      // plain mouse click.
      const focus = to?.closest<HTMLElement>("input, select, textarea, [contenteditable], .a-tbody");
      if (focus && win?.contains(focus)) focus.focus({ preventScroll: true });
      else if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    };
    // A file dragged onto the window is meant for it, and so is the wheel in
    // full screen, where there is no page to scroll.
    const drag = (event: Event) => {
      if (onSheet(event)) give();
    };
    const wheel = (event: Event) => {
      if (onSheet(event) && stage.classList.contains("is-full")) give();
    };
    // A mouse moving on the sheet: beside it, a tip says a click takes the
    // window, following it for a few seconds and not again within ten. A
    // pointer the page has scrolled the window under has not moved, and the
    // tip goes as the page scrolls or the pointer leaves the window.
    const aside = tip.current;
    let hinted = -Infinity,
      timer = 0,
      cachedBox: DOMRect | null = null,
      cachedAsideW = 0;
    const place = (event: PointerEvent, fresh = false) => {
      if (!aside) return;
      if (fresh || !cachedBox) {
        cachedBox = stage.getBoundingClientRect();
        cachedAsideW = aside.offsetWidth;
      }
      let x = event.clientX - cachedBox.left + 14;
      if (x + cachedAsideW > cachedBox.width - 8) x = event.clientX - cachedBox.left - cachedAsideW - 10;
      aside.style.transform = `translate(${Math.round(x)}px, ${Math.round(event.clientY - cachedBox.top + 22)}px)`;
    };
    function unhint() {
      clearTimeout(timer);
      cachedBox = null;
      aside?.classList.remove("is-on");
    }
    const hint = (event: PointerEvent) => {
      if (!aside || !event.isTrusted || event.pointerType !== "mouse") return;
      if (aside.classList.contains("is-on")) return place(event);
      if (!(event.movementX || event.movementY) || !onSheet(event) || event.timeStamp - hinted < 10000) return;
      hinted = event.timeStamp;
      place(event, true);
      aside.classList.add("is-on");
      timer = window.setTimeout(unhint, 2500);
    };
    const sheet: [EventTarget, string, EventListener, AddEventListenerOptions][] = [
      [window, "pointerdown", down as EventListener, { capture: true }],
      [window, "pointerup", up as EventListener, { capture: true }],
      [window, "pointercancel", up as EventListener, { capture: true }],
      [window, "mousedown", mouse as EventListener, { capture: true }],
      [window, "click", mouse as EventListener, { capture: true }],
      [stage, "dragenter", drag, { capture: true }],
      [stage, "wheel", wheel, { capture: true, passive: true }],
      [win ?? stage, "pointermove", hint as EventListener, {}],
      [win ?? stage, "pointerleave", unhint, {}],
      [window, "scroll", unhint, { passive: true }],
    ];
    for (const [target, type, listener, options] of sheet) target.addEventListener(type, listener, options);
    // A press or key on what the sheet leaves open (the window's resize
    // borders, the window once focused) takes over, and so do the taskbar's.
    const parts: [Element, string[]][] = [
      [win ?? stage, ["pointerdown", "keydown"]],
      [stage.querySelector(".taskbar") ?? stage, ["pointerdown", "keydown"]],
    ];
    for (const [el, types] of parts) for (const type of types) el.addEventListener(type, take, true);
    return () => {
      io.disconnect();
      uncover();
      unhint();
      for (const [target, type, listener, options] of sheet) target.removeEventListener(type, listener, options);
      for (const [el, types] of parts) for (const type of types) el.removeEventListener(type, take, true);
    };
  }, []);

  // The sheet over the window lies there while the tour has it.
  useEffect(() => {
    self.current?.closest(".stage")?.toggleAttribute("data-touring", mode !== "paused");
  }, [mode]);

  // Start on its own once the window has hydrated and is in view, unless motion is reduced.
  useEffect(() => {
    if (mode !== "waiting" || !visible || touched.current) return;
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
      setMode("paused");
      return;
    }
    // The window hydrates with this component; it only has to be there.
    const id = setTimeout(() => {
      if (document.querySelector(".stage .argus-app")) setMode("playing");
    }, 1800);
    return () => clearTimeout(id);
  }, [mode, visible]);

  useEffect(() => {
    if (mode !== "playing" || !visible) return;
    const stage = self.current?.closest(".stage") as HTMLElement | null;
    const app = stage?.querySelector<HTMLElement>(".argus-app");
    const win = stage?.querySelector(".window");
    const pointer = cursor.current;
    if (!stage || !app || !pointer) return;
    const control = new AbortController();
    const { signal } = control;
    const move = (x: number, y: number) => {
      const box = stage.getBoundingClientRect();
      pointer.style.transform = `translate(${x - box.left}px, ${y - box.top}px)`;
    };
    const press = () => {
      pointer.classList.remove("is-press");
      void pointer.offsetWidth;
      pointer.classList.add("is-press");
    };
    // A list holds its order while a pointer is on it (Processes.tsx), so that
    // rows do not move under it. This pointer is only drawn: tell React when
    // it goes onto a list and off it again, through the pointerout and
    // relatedTarget that React derives pointerenter and pointerleave from.
    let list: HTMLElement | null = null;
    const hover = (el: Element | null) => {
      const next = el && stage.contains(el) ? el.closest<HTMLElement>(".a-tbody") : null;
      if (next === list) return;
      (list?.isConnected ? list : stage).dispatchEvent(new PointerEvent("pointerout", { bubbles: true, relatedTarget: next ?? stage }));
      list = next;
    };
    // Each chapter starts from a quiet window: no menu or dialog, not in the tray.
    const settle = async () => {
      if (app.querySelector(".a-menu, .a-dialog")) {
        app.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
        await wait(300, signal);
      }
      if (app.classList.contains("is-tray")) {
        store.set({ command: { action: "show", at: Date.now() } });
        await wait(500, signal);
      }
    };
    const act = async (step: Step, target: HTMLElement) => {
      const fx = step.sweep?.[0] ?? step.at;
      const aim = () => {
        const r = target.getBoundingClientRect();
        return { x: fx === undefined ? Math.min(r.left + Math.min(r.width / 2, 60), r.right - 6) : r.left + r.width * fx, y: r.top + r.height / 2 };
      };
      // Onto a list as the pointer heads for one of its rows, so that the row
      // stays where the pointer is going; off it when the target is elsewhere.
      hover(target);
      let { x, y } = aim();
      move(x, y);
      await wait(760, signal);
      if (step.sweep) {
        const [from, to] = step.sweep;
        // The pointer glides along the curve and the readout follows it on
        // every frame, as it follows a real pointer; read the curve's place on
        // every frame too, so a page scrolled meanwhile does not leave it behind.
        pointer.style.transition = "opacity 300ms ease";
        await glide(1700, signal, (progress) => {
          const at = pointIn(target, from + (to - from) * progress);
          target.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, ...at }));
          move(at.clientX, at.clientY);
        });
        await wait((step.hold ?? 1500) - 900, signal);
        pointer.style.transition = "";
        target.dispatchEvent(new PointerEvent("pointerout", { bubbles: true, relatedTarget: stage }));
        return;
      }
      // Follow a target that moved or was replaced while the pointer travelled.
      if (!target.isConnected) {
        const again = step.find?.(app, stage);
        if (again instanceof HTMLElement) target = again;
      }
      const there = aim();
      if (target.isConnected && Math.abs(there.x - x) + Math.abs(there.y - y) > 2) {
        ({ x, y } = there);
        move(x, y);
        await wait(400, signal);
      }
      press();
      if (step.run) step.run();
      else if (step.type !== undefined && target instanceof HTMLInputElement) {
        target.focus({ preventScroll: true });
        setValue(target, "");
        for (const ch of step.type) {
          await wait(130, signal);
          setValue(target, target.value + ch);
        }
      } else if (step.menu)
        target.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, clientX: x, clientY: y }));
      else if (step.at !== undefined) target.dispatchEvent(new MouseEvent("click", { bubbles: true, clientX: x, clientY: y }));
      else if(!step.sort || target.getAttribute("aria-sort")!==step.sort) target.click();
      // Resting where a menu over a list has just closed, the pointer is on
      // the list: what is there under the sheet over the window.
      await wait(120, signal);
      hover(document.elementsFromPoint(x, y).find((el) => el !== win) ?? null);
      await wait((step.hold ?? (step.type ? 1700 : 1500)) - 120, signal);
    };
    (async () => {
      pointer.classList.add("is-on");
      for (let c = start.chapter; ; c = (c + 1) % chapters.length) {
        setChapter(c);
        setProgress(0);
        await settle();
        const { steps } = chapters[c];
        for (const [i, step] of steps.entries()) {
          // A step that leads off the page waits for what the step before it opened.
          let target = step.find?.(app, stage);
          if (!target && step.run) target = app;
          (globalThis as { __argusTourTrace?: { chapter: number; step: number; found: boolean; label: string }[] }).__argusTourTrace?.push({ chapter: c, step: i, found: target instanceof HTMLElement, label: translate(step.label) });
          if (!(target instanceof HTMLElement)) continue;
          setLabel(step.label);
          setProgress((i + 1) / steps.length);
          await act(step, target);
        }
      }
    })().catch(() => {});
    return () => {
      control.abort();
      // Hand the list back to the real pointer: off it, unless that pointer is on it.
      if (list?.isConnected) list.dispatchEvent(new PointerEvent("pointerout", { bubbles: true, relatedTarget: [...stage.querySelectorAll(":hover")].at(-1) ?? stage }));
      list = null;
      pointer.classList.remove("is-on");
      pointer.style.transition = "";
    };
  }, [mode, visible, start]);

  const playFrom=(index:number)=>{
    const stage=self.current?.closest(".stage");
    if(!stage)return;
    const box=stage.getBoundingClientRect();
    if(Math.min(innerHeight,box.bottom)-Math.max(0,box.top)<box.height*.45)stage.scrollIntoView({block:"center",behavior:"instant"});
    setVisible(true);touched.current=false;setStart({chapter:index,at:Date.now()});setMode("playing");
  };
  const playing = mode === "playing";
  return (
    <div className="tour" ref={self}>
      <div className="tour-tip" ref={tip} aria-hidden="true">
        <i />
        单击窗口即可操作
      </div>
      <div className="tour-cursor" ref={cursor} aria-hidden="true">
        <svg width="22" height="22" viewBox="0 0 22 22">
          <path d="M4 2.5 17.5 11l-6.2 1.4 3.6 6.6-2.6 1.4-3.6-6.6L4 18.2z" />
        </svg>
        <i />
      </div>
      <div className="tour-bar">
        <div className={"tour-chip" + (playing ? " is-playing" : "")}>
          <span className="tour-dot" aria-hidden="true" />
          <span className="tour-text" aria-live="polite">
            {playing ? label : mode === "paused" ? "演示已暂停，可直接操作窗口" : "界面演示 · 模拟数据"}
          </span>
          <span className="tour-note" data-open={note ? "" : undefined}>
            <button
              type="button"
              className="tour-note-button"
              aria-label="关于此演示"
              aria-describedby="tour-note"
              aria-expanded={note}
              onClick={() => setNote(!note)}
              onBlur={() => setNote(false)}
            >
              <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden="true">
                <circle cx="12" cy="12" r="9" />
                <path d="M12 11v5.5M12 7.6v.1" />
              </svg>
            </button>
            <span className="tour-note-tip" role="tooltip" id="tour-note">
              此演示在网页中重现 Argus 的界面与交互，仅供参考。受浏览器技术所限，动画、流畅度与细节可能不及实际程序，新版本的功能也可能尚未同步。请以实际程序为准。
            </span>
          </span>
          <button
            type="button"
            onClick={() => {
              if(playing){touched.current=true;setMode("paused")}else playFrom(chapter);
            }}
          >
            {playing ? "暂停" : "播放演示"}
          </button>
        </div>
        <div className="tour-chapters" role="group" aria-label="演示章节">
          {chapters.map((c, i) => (
            <button
              type="button"
              key={c.label}
              aria-pressed={i === chapter}
              data-i18n="nav"
              style={{ "--p": i === chapter ? (playing ? progress : 1) : 0 } as CSSProperties}
              onClick={() => {
                playFrom(i);
              }}
            >
              {c.label}
            </button>
          ))}
        </div>
        <button type="button" className="tour-full" aria-pressed={full} onClick={() => setFull(!full)}>
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d={full ? "M9 4v5H4m11-5v5h5M9 20v-5H4m11 5v-5h5" : "M4 9V4h5m6 0h5v5M4 15v5h5m6 0h5v-5"} />
          </svg>
          {full ? "退出全屏" : "全屏预览"}
        </button>
      </div>
    </div>
  );
}
