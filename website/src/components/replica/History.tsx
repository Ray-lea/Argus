/** @jsxImportSource @/components/replica/i18n */
"use client";
import {
  createContext,
  memo,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { createPortal } from "react-dom";
import { Icon } from "./icons";
import { store, useShared, type Presets } from "./store";
import { localRect, scaleOf, Select } from "./widgets";
import { translate } from "./i18n";
import { historyRanges, type HistoryRange, type Process } from "./model";
import { byMetric, metrics, groups, type Metric } from "./metrics";
import { glide } from "./HistoryRaster";
import { sampleTimes } from "./historySeries";
import motionConfig from "../../../../resources/motion.json";
import { DAY, durationLabel, tickLabel, type Span } from "./historyTime";
import "./history-layer.css";
import { Navigator, Plot } from "./HistoryPlot";
import { LaneTitle } from "./HistoryLane";
import { PresetBar, presetName, say, type Tell } from "./HistoryTabs";
import { dropped, laneTarget, measure, nextId, readingTarget, type Before, type Target } from "./historyDrag";
import { currentOf, keepLanes, keepSort, layoutOf, type Lane } from "./historyPresets";
import { HistoryTable, WatchPanel } from "./HistoryTable";
import RangeDialog from "./HistoryRangeDialog";
import type { MenuEntry } from "./Pages";
type Choice = "lane" | "add" | "overlay";
/** What a notice offers: its buttons. */
export type Notice = { text: string; actions: { label: string; run: () => void }[] };
export type HistoryProps = {
  onMenu: (event: React.MouseEvent, items: MenuEntry[]) => void;
  range: HistoryRange;
  tick: number;
  interval: number;
  running: boolean;
  pace: string;
  smooth: boolean;
  animate: boolean;
  cursor: number | null;
  onCursor: (n: number | null) => void;
  onRange: (r: HistoryRange) => void;
  onOpen: (pid: number) => void;
  /** Says what was done to the presets, or takes that notice away. */
  onNotice: (notice: Notice | null) => void;
  /** Opens the history's settings. */
  onSettings: () => void;
  alive: Process[];
};
// The drop-down's ranges (navigator.rs QUICK); others read as "Custom…".
const quick: HistoryRange[] = ["5m", "3h", "1d", "3d"];
// The replica re-renders on every sample, but the page follows its own clock
// (`now` below): only the watch card takes the replica's tick, through a
// context, so the charts and the table are not rendered a second time a second.
const Tick = createContext(0);
function LiveWatch({ alive }: { alive: Process[] }) {
  return <WatchPanel tick={useContext(Tick)} alive={alive} />;
}
export default function History(props: HistoryProps) {
  const { tick, onMenu, onOpen, onNotice, onSettings, ...rest } = props;
  const latest = useRef({ onMenu, onOpen, onNotice, onSettings });
  useLayoutEffect(() => {
    latest.current = { onMenu, onOpen, onNotice, onSettings };
  });
  const [calls] = useState(() => ({
    onMenu: (event: React.MouseEvent, items: MenuEntry[]) => latest.current.onMenu(event, items),
    onOpen: (pid: number) => latest.current.onOpen(pid),
    onNotice: (notice: Notice | null) => latest.current.onNotice(notice),
    onSettings: () => latest.current.onSettings(),
  }));
  return (
    <Tick.Provider value={tick}>
      <HistoryPage {...rest} {...calls} />
    </Tick.Provider>
  );
}
// What is dragged onto the lanes: a reading, or with `moved` a lane, by its grip.
type Drag = { key: string; moved?: number; x: number; y: number; target: Target; before: Before };
const MIN_LANE = 46;
const HistoryPage = memo(function HistoryPage({
  range,
  interval,
  running,
  pace,
  smooth,
  animate,
  cursor,
  onCursor,
  onRange,
  onOpen,
  alive,
  onMenu,
  onNotice,
  onSettings,
}: Omit<HistoryProps, "tick">) {
  const page = useRef<HTMLDivElement>(null);
  const [ratio, setRatio] = useState(0.6);
  const [chooserAnchor, setAnchor] = useState({ left: 0, top: 0, bottom: 0 });
  const [choiceIndex, setChoiceIndex] = useState<number | null>(null);
  const { watch, recording, presets } = useShared();
  const [followSpan, setFollowSpan] = useState<number | null>(null);
  const [rangeName, setRangeName] = useState<string | null>(null);
  const [zoomSpan, setZoomSpan] = useState<number | null>(null);
  const [custom, setCustom] = useState<Span | null>(null),
    [picker, setPicker] = useState(false);
  const [view, setView] = useState<Span | null>(null),
    [selection, setSelection] = useState<Span | null>(null);
  // The lanes of the preset on screen; while something is dragged, as letting it go there would leave them.
  const shownPreset = currentOf(presets),
    layout = layoutOf(presets, shownPreset);
  const [drag, setDrag] = useState<Drag | null>(null),
    [shares, setShares] = useState<Lane[] | null>(null);
  const lanes = drag ? dropped(drag.before, drag.key, drag.target, drag.moved) : (shares ?? layout.lanes);
  const lanesBox = useRef<HTMLDivElement>(null);
  const [chooser, setChooser] = useState<{ kind: Choice; lane: number } | null>(null),
    [query, setQuery] = useState(""),
    [group, setGroup] = useState("");
  const [drawProgram, setDrawProgram] = useState<string | null>(null);
  const [pinned, setPinned] = useState<{ lane: number; time: number } | null>(null);
  const [hoverTime, setHoverTime] = useState<number | null>(null);
  const [dragging, setDragging] = useState(false);
  const [toast, setToast] = useState<{ text: string; at: number } | null>(null);
  const [mode, setMode] = useState<"moment" | "range">("moment");
  const clearCursor = () => {
    setPinned(null);
    setSelection(null);
    setMode("moment");
  };
  const flash = (text: string) => setToast({ text, at: Date.now() });
  const tell = useMemo<Tell>(
    () => (text, before, more) =>
      onNotice(
        text === null
          ? null
          : { text, actions: [...(more ? [more] : []), ...(before ? [{ label: "撤销", run: () => store.set({ presets: before }) }] : [])] },
      ),
    [onNotice],
  );
  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 1500);
    return () => clearTimeout(t);
  }, [toast]);
  const length = Math.min(historyRanges.find((r) => r.value === range)!.hours * 3600, (recording.days || 30) * DAY);
  const whole = followSpan ?? (custom ? custom[1] - custom[0] : length);
  const duration = view ? view[1] - view[0] : (cursor === null && zoomSpan) || whole;
  const flow =
    cursor === null &&
    running &&
    recording.enabled &&
    duration <= 900 &&
    smooth &&
    animate &&
    !matchMedia("(prefers-reduced-motion: reduce)").matches;
  const lag = (motionConfig.chartLagIntervals * interval + motionConfig.chartLagSlackMs) / 1000;
  const [now, setNow] = useState(() => Math.floor(performance.now() / 1000));
  const cadence = duration > 21600 ? 60 : 1;
  useEffect(() => {
    if (!running || !recording.enabled) return;
    let timer: ReturnType<typeof setTimeout>;
    const update = () => {
      const t = performance.now() / 1000;
      const step = Math.floor(t / cadence) * cadence;
      setNow(step);
      timer = setTimeout(update, Math.max(8, (step + cadence - t) * 1000));
    };
    update();
    return () => clearTimeout(timer);
  }, [running, recording.enabled, cadence]);
  const latest = recording.until ?? now;
  const end = cursor === null ? latest - (flow ? lag : 0) : (view?.[1] ?? cursor);
  const span: Span =
    view ??
    (cursor === null && zoomSpan ? [end - zoomSpan, end] : null) ??
    (followSpan !== null ? [end - followSpan, end] : custom) ?? [end - length, end];
  const [start, stop] = span;
  const anchor = flow ? (stop + lag) * 1000 : null;
  const instant = () => (anchor === null ? 0 : Math.min(2, Math.max(0, (performance.now() - anchor) / 1000)));
  const [width, setWidth] = useState(1200);
  useEffect(() => {
    const parent = page.current!;
    const resize = () =>
      setWidth(Math.max(100, parent.querySelector<HTMLElement>(".a-history-plot")?.offsetWidth ?? parent.clientWidth - 120));
    resize();
    const obs = new ResizeObserver(resize);
    obs.observe(parent);
    return () => obs.disconnect();
  }, []);
  const times = useMemo(() => sampleTimes([start, stop], width), [start, stop, width]);
  const [fixedExtent, setFixedExtent] = useState<Span | null>(null);
  const extent: Span = fixedExtent ?? custom ?? [end - whole, end];
  const trackTimes = useMemo(
    () => (extent[0] === start && extent[1] === stop ? times : sampleTimes(extent, width)),
    [extent[0], extent[1], times, start, stop, width],
  );
  const gridStep =
    [5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 10800, 21600, 43200, 86400, 172800, 604800].find(
      (step) => step >= ((stop - start) * 86) / width,
    ) ?? 604800;
  const grid = useMemo(() => {
    const first = Math.ceil((start - gridStep) / gridStep) * gridStep;
    return Array.from({ length: Math.ceil((stop - start) / gridStep) + 4 }, (_, i) => first + i * gridStep);
  }, [start, stop, gridStep]);
  const axis = useRef<HTMLDivElement>(null);
  // The axis's width as its observer reports it: read after each sample's render,
  // it would lay the whole page out again.
  const [axisWidth, setAxisWidth] = useState(0);
  useEffect(() => {
    const el = axis.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setAxisWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  useEffect(() => {
    if (!axis.current) return;
    const el = axis.current,
      pps = axisWidth / (stop - start),
      lagged = instant();
    glide(el, -lagged * pps, anchor === null ? 0 : -2 * pps, anchor === null ? 0 : (2 - lagged) * 1000, pace);
  }, [start, stop, anchor, axisWidth, pace]);
  const at = hoverTime ?? pinned?.time ?? (cursor === null ? latest : stop);
  // Cursor changes from the live button and from the lanes.
  const was = useRef(cursor);
  const shown = useRef(stop - start);
  shown.current = stop - start;
  useEffect(() => {
    if (was.current === cursor) return;
    if (cursor === null) {
      setZoomSpan(shown.current < whole - 1 ? shown.current : null);
      setPinned(null);
      setView(null);
      setFixedExtent(null);
      if (custom) setFollowSpan(custom[1] - custom[0]);
      setCustom(null);
      setSelection(null);
      setMode("moment");
      flash("已回到最新");
    } else if (was.current === null) flash("已暂停自动更新");
    was.current = cursor;
  }, [cursor]);
  const reset = () => {
    if (cursor === null) {
      setZoomSpan(null);
      setView(null);
      return;
    }
    setView(extent);
    onCursor(extent[1]);
  };
  // A range chosen: the whole of it, following the clock.
  const choose = (follow: number | null, name: string | null = null) => {
    setFixedExtent(null);
    setFollowSpan(follow);
    setRangeName(name);
    setZoomSpan(null);
    setPinned(null);
    setCustom(null);
    setView(null);
    setSelection(null);
    setMode("moment");
    onCursor(null);
  };
  const live = () => onCursor(null);
  // Stops where the curve is: what is shown, and how far it is zoomed, stay.
  const pause = () => {
    const sub = instant();
    setFixedExtent([extent[0] + sub, extent[1] + sub]);
    setView([start + sub, stop + sub]);
    onCursor(stop + sub);
  };
  const openChooser = (kind: Choice, id: number, button: HTMLElement) => {
    const box = localRect(button);
    setAnchor({ left: box.left, top: box.top, bottom: box.bottom });
    setChoiceIndex(null);
    setChooser({ kind, lane: id });
    setQuery("");
    setGroup("");
  };
  // The lanes were arranged another way: kept with the preset at once. What
  // was taken away (`removed` says what) can be brought back from its notice;
  // the first change of all says that changes are kept (presets.rs `history_keep_lanes`).
  const keep = (next: Lane[], removed?: string) => {
    const before = store.get().presets,
      id = currentOf(before),
      after = keepLanes(before, id, next);
    if (after === before) return;
    const kept: Presets = { ...after, told: before.told || removed === undefined };
    store.set({ presets: kept });
    const text = removed ?? (before.told ? null : `布局已自动保存到预设“${presetName(before, id)}”，右键单击该标签可还原默认`);
    tell(text && say(text), { ...before, told: kept.told });
  };
  const long = (key: string) => translate(byMetric[key].long);
  const removeLane = (id: number) =>
    keep(
      lanes.filter((lane) => lane.id !== id),
      `已移除轨道“${long(lanes.find((lane) => lane.id === id)!.key)}”`,
    );
  const showReading = (id: number, key: string) =>
    keep(lanes.map((lane) => (lane.id === id ? { ...lane, key, overlay: lane.overlay === key ? undefined : lane.overlay } : lane)));
  const overlay = (id: number, key?: string) => {
    const was = lanes.find((lane) => lane.id === id)?.overlay;
    keep(
      lanes.map((lane) => (lane.id === id ? { ...lane, overlay: key === lane.key ? undefined : key } : lane)),
      !key && was ? `已取消叠加“${long(was)}”` : undefined,
    );
  };
  // Carries a reading from the list, or a lane by its grip, over the lanes:
  // they show what letting it go leaves, and Esc puts it back.
  const carry = (e: React.PointerEvent, key: string, moved?: number) => {
    if (e.button) return;
    const area = lanesBox.current!,
      from = [e.clientX, e.clientY],
      near = 6 * scaleOf(area);
    let now: Drag | null = null;
    const move = ({ clientX: x, clientY: y }: globalThis.PointerEvent) => {
      if (!now && Math.hypot(x - from[0], y - from[1]) <= near) return;
      const before = now?.before ?? measure(area, lanes);
      now = { key, moved, x, y, before, target: moved === undefined ? readingTarget(before, key, x, y) : laneTarget(before, moved, y) };
      setDrag(now);
    };
    const done = (event: Event) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", done);
      window.removeEventListener("pointercancel", done);
      window.removeEventListener("keydown", cancel, true);
      if (now && event.type === "pointerup") keep(dropped(now.before, key, now.target, moved));
      setDrag(null);
    };
    const cancel = (event: globalThis.KeyboardEvent) => {
      if (!now || event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      done(event);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", done);
    window.addEventListener("pointercancel", done);
    window.addEventListener("keydown", cancel, true);
  };
  // Moves the line over lane `n`: the two beside it share their height another way.
  const resize = (e: React.PointerEvent<HTMLDivElement>, n: number) => {
    const grip = e.currentTarget,
      y = e.clientY,
      least = MIN_LANE * scaleOf(grip);
    const [a, b] = [...lanesBox.current!.querySelectorAll(".h-lane")].slice(n - 1, n + 1).map((el) => el.getBoundingClientRect().height);
    const both = lanes[n - 1].weight + lanes[n].weight;
    let next: Lane[] | null = null;
    grip.setPointerCapture(e.pointerId);
    const move = (p: globalThis.PointerEvent) => {
      const over = (Math.max(least, Math.min(a + b - least, a + p.clientY - y)) / (a + b)) * both;
      next = lanes.map((lane, i) => (i === n - 1 ? { ...lane, weight: over } : i === n ? { ...lane, weight: both - over } : lane));
      setShares(next);
    };
    const done = () => {
      grip.removeEventListener("pointermove", move);
      grip.removeEventListener("lostpointercapture", done);
      if (next) keep(next);
      setShares(null);
    };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("lostpointercapture", done);
  };
  const point = (lane: number, t: number) => {
    const sub = instant();
    setFixedExtent([extent[0] + sub, extent[1] + sub]);
    setView([start + sub, stop + sub]);
    onCursor(t);
    setPinned({ lane, time: t });
    setSelection(null);
    setMode("moment");
  };
  const zoomRef = useRef((_x: number, _delta: number, _pan: boolean, _keys?: boolean) => {});
  zoomRef.current = (x: number, delta: number, pan: boolean, keys = false) => {
    const phase = instant(),
      a = extent[0] + phase,
      b = extent[1] + phase,
      whole = b - a,
      shown = stop - start;
    const desired = pan ? shown : Math.min(whole, Math.max(Math.min(600, Math.max(30, whole / 5)), shown * (delta > 0 ? 1.4 : 0.7)));
    if (keys && cursor === null) {
      setZoomSpan(desired < whole - 1 ? desired : null);
      return;
    }
    const from = Math.min(b - desired, Math.max(a, start + phase + (pan ? Math.sign(delta) * shown * 0.1 : x * (shown - desired))));
    if (!keys) setPinned(null);
    setFixedExtent([a, b]);
    setView([from, from + desired]);
    onCursor(keys && pinned ? pinned.time : from + x * desired);
    if (!keys) setSelection(null);
  };
  const zoom = useMemo(() => (x: number, delta: number, pan: boolean, keys = false) => zoomRef.current(x, delta, pan, keys), []);
  useEffect(() => {
    if (cursor === null) setPinned(null);
  }, [cursor]);
  // The reading chooser's lines: each group, its readings of no device, then each device's.
  const current = chooser && lanes.find((l) => l.id === chooser.lane);
  const adding = chooser?.kind === "add";
  const settings = chooser && {
    title: chooser.kind === "overlay" ? "叠加第二个读数（右侧纵轴）" : "",
    current: chooser.kind === "overlay" ? current?.overlay : chooser.kind === "add" ? undefined : current?.key,
    exclude: chooser.kind === "overlay" ? [current?.key] : [],
    none: chooser.kind === "overlay" && !!current?.overlay,
  };
  const found = (m: Metric) =>
    [m.long, m.name, m.device ?? "", m.part ?? "", translate(m.long), translate(m.group)].join(" ").toLowerCase().includes(query.trim().toLowerCase());
  const offered = chooser ? metrics.filter((m) => m.listed && !settings?.exclude.includes(m.id)) : [];
  type Line = { kind: "group" | "device"; text: string } | { kind: "none" } | { kind: "reading"; m: Metric; indent: boolean };
  const searching = !!query.trim();
  const lines: Line[] = [];
  if (chooser) {
    if (settings?.none && !searching) lines.push({ kind: "none" });
    for (const g of groups) {
      if (!searching && group && group !== g) continue;
      const of = offered.filter((m) => m.group === g && (!searching || found(m)));
      if (!of.length) continue;
      if (searching || !group) lines.push({ kind: "group", text: g });
      for (const m of of.filter((m) => !m.device)) lines.push({ kind: "reading", m, indent: false });
      for (const device of [...new Set(of.filter((m) => m.device).map((m) => m.device!))]) {
        lines.push({ kind: "device", text: device });
        for (const m of of.filter((m) => m.device === device)) lines.push({ kind: "reading", m, indent: true });
      }
    }
  }
  const choices = lines.filter((l) => l.kind === "none" || l.kind === "reading");
  const highlight =
    choiceIndex ??
    Math.max(
      0,
      choices.findIndex((l) => (l.kind === "none" ? !settings?.current : l.kind === "reading" && l.m.id === settings?.current)),
    );
  // A choice closes the list; listing what the preset shows, it stays, each
  // click adding a reading's lane or taking it off. The last lane stays too.
  const pick = (line: Line | undefined) => {
    if (!line || !chooser || (line.kind !== "none" && line.kind !== "reading")) return;
    if (line.kind === "reading" && adding) {
      const lane = lanes.find((l) => l.key === line.m.id);
      if (!lane) keep([...lanes, { id: nextId(lanes), key: line.m.id, weight: 1 }]);
      else if (lanes.length > 1) removeLane(lane.id);
      return;
    }
    if (line.kind === "none") overlay(chooser.lane);
    else if (chooser.kind === "overlay") overlay(chooser.lane, line.m.id);
    else showReading(chooser.lane, line.m.id);
    setChooser(null);
  };
  const panel = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = panel.current,
      frame = page.current?.closest<HTMLElement>(".a-window");
    if (!el || !frame) return;
    const win = localRect(frame),
      w = el.offsetWidth,
      h = el.offsetHeight;
    const left = Math.max(8, Math.min(chooserAnchor.left - win.left, frame.clientWidth - w - 8));
    const below = chooserAnchor.bottom - win.top + 4 + h <= frame.clientHeight - 8 || chooserAnchor.top - win.top - 4 - h < 8;
    el.style.left = left + "px";
    el.style.top = (below ? chooserAnchor.bottom - win.top + 4 : chooserAnchor.top - win.top - 4 - h) + "px";
  }, [chooser, chooserAnchor]);
  const away = !!drag && drag.moved === undefined;
  const choosable = quick.includes(range) && !custom && followSpan === null;
  const pillName =
    rangeName ??
    (custom
      ? "自定义"
      : followSpan !== null
        ? (historyRanges.find((r) => r.hours * 3600 === followSpan && r.value !== "all")?.label ?? durationLabel(followSpan))
        : historyRanges.find((r) => r.value === range)!.label);
  const multi = lanes.length > 1,
    share = lanes.length / lanes.reduce((n, lane) => n + lane.weight, 0);
  // What letting the reading go here does, beside its name by the pointer (dropping.rs `history_ghost`).
  const target = drag?.target;
  const does =
    drag &&
    (!target
      ? "拖到图表上"
      : "over" in target
        ? `叠加到“${long(drag.before.lanes.find((lane) => lane.id === target.over)!.key)}”`
        : drag.before.lanes.some((lane) => lane.key === drag.key)
          ? "移到此处"
          : "新建轨道");
  const win = page.current?.closest<HTMLElement>(".a-window");
  const local = (x: number, y: number) => {
    const k = scaleOf(win!),
      box = localRect(win!);
    return { left: x / k - box.left + 14, top: y / k - box.top + 12 };
  };
  const following = cursor === null,
    off = following && !recording.enabled;
  return (
    <div className="a-page a-history" ref={page} style={{ "--chart-share": ratio * 100 + "%" } as CSSProperties}>
      {watch && <LiveWatch alive={alive} />}
      <PresetBar
        presets={presets}
        at={Math.floor(at)}
        animate={animate}
        tell={tell}
        onMenu={onMenu}
        onAdd={(button) => openChooser("add", lanes[0].id, button)}
      />
      <section className="a-history-card">
        <div className="h-lanes a-scroll" ref={lanesBox}>
          {lanes.map((l, n) => [
            n > 0 && (
              <div key={"d" + l.id} className="h-divider" role="separator" onPointerDown={(e) => resize(e, n)}>
                <i />
              </div>
            ),
            <section
              key={l.id}
              className="h-lane"
              style={{ flexGrow: l.weight * share } as CSSProperties}
              data-carried={drag?.moved === l.id || undefined}
            >
              <LaneTitle
                lane={l}
                multi={multi}
                at={Math.floor(at)}
                times={times}
                span={span}
                program={drawProgram}
                onProgram={setDrawProgram}
                onGrip={(e) => carry(e, l.key, l.id)}
                onReading={(button) => openChooser("lane", l.id, button)}
                onOverlay={(button) => openChooser("overlay", l.id, button)}
                onClearOverlay={() => overlay(l.id)}
                onRemove={() => removeLane(l.id)}
              />
              <Plot
                lane={l}
                first={n === 0}
                program={drawProgram}
                span={span}
                anchor={anchor}
                grid={grid}
                animate={animate}
                pace={pace}
                times={times}
                pinned={pinned && (pinned.lane === l.id || (n === 0 && !lanes.some((o) => o.id === pinned.lane))) ? pinned.time : null}
                dragging={dragging || !!drag}
                target={!!target && drag!.moved === undefined && ("over" in target ? target.over === l.id : l.key === drag!.key)}
                onHoverTime={setHoverTime}
                onClear={clearCursor}
                selection={selection}
                onPick={(t) => point(l.id, t)}
                onDrag={(a, b) => {
                  point(l.id, b);
                  setPinned(null);
                  setSelection([a, b]);
                  setMode("range");
                }}
                onZoom={zoom}
                onLive={live}
                onReset={reset}
                onZoomSelection={() => {
                  if (!selection) return;
                  setView(selection);
                  setSelection(null);
                  setMode("range");
                }}
              />
            </section>,
          ])}
          {toast && (
            <div className="h-toast" key={toast.at}>
              <span>{toast.text}</span>
            </div>
          )}
        </div>
        <div className="h-axis">
          <div ref={axis}>
            {grid
              .filter((t) => {
                // Labels clear of the ends, as the app paints them.
                const x = ((t - start) / (stop - start)) * width;
                return x > 18 && x < width - 18;
              })
              .map((t) => (
                <span key={t} translate="no" style={{ left: ((t - start) / (stop - start)) * 100 + "%" }}>
                  {tickLabel(t, gridStep)}
                </span>
              ))}
          </div>
        </div>
        <div className="h-navigator">
          <Select
            reselect
            label="时间范围"
            value={choosable ? range : "custom"}
            displayLabel={pillName}
            options={[
              ...quick.map((value) => ({ value, label: historyRanges.find((r) => r.value === value)!.label })),
              { value: "custom", label: "自定义…" },
            ]}
            onChange={(v) => {
              if (v === "custom") setPicker(true);
              else {
                onRange(v as HistoryRange);
                choose(null);
              }
            }}
          />
          <Navigator
            span={span}
            extent={extent}
            times={trackTimes}
            anchor={anchor}
            animate={animate}
            pace={pace}
            metric={byMetric[lanes[0].key]}
            now={latest}
            following={following}
            change={(next) => {
              setPinned(null);
              setFixedExtent(extent);
              setView(next);
              onCursor(next[1]);
              setSelection(null);
            }}
            reset={reset}
          />
          {/* As wide in every state, so that the track keeps its width (navigator.rs `history_live_button`). */}
          <button
            className="h-follow"
            aria-pressed={off ? undefined : following}
            data-off={off || undefined}
            title={off ? "历史记录已关闭" : following ? "暂停跟随最新读数" : "继续跟随最新读数（右键单击图表或按 End）"}
            onClick={off ? onSettings : following ? pause : live}
          >
            {(
              [
                ["实时", <i key="mark" />],
                ["回到最新", <Icon key="mark" name="arrowRight" size={14} />],
                ["未在记录", <Icon key="mark" name="circlePause" size={14} />],
              ] as const
            ).map(([text, mark], n) => (
              <span key={text} data-i18n="history" aria-hidden={n !== (off ? 2 : following ? 0 : 1) || undefined}>
                {mark}
                {text}
              </span>
            ))}
          </button>
        </div>
      </section>
      <div
        className="h-split"
        role="separator"
        aria-orientation="horizontal"
        tabIndex={0}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            setRatio((v) => Math.max(0.34, Math.min(0.82, v + (e.key === "ArrowDown" ? 0.03 : -0.03))));
          }
        }}
        onPointerDown={(e) => {
          const grip = e.currentTarget,
            box = page.current!.getBoundingClientRect(),
            start = e.clientY;
          grip.setPointerCapture(e.pointerId);
          setDragging(true);
          const move = (p: PointerEvent) => setRatio(Math.max(0.34, Math.min(0.82, ratio + (p.clientY - start) / box.height)));
          const done = () => {
            setDragging(false);
            grip.removeEventListener("pointermove", move);
            grip.removeEventListener("lostpointercapture", done);
          };
          grip.addEventListener("pointermove", move);
          grip.addEventListener("lostpointercapture", done);
        }}
      >
        <i />
      </div>
      <HistoryTable
        program={drawProgram}
        onProgram={setDrawProgram}
        sort={layout.sort}
        onSort={(order) => {
          const now = store.get().presets;
          store.set({ presets: keepSort(now, currentOf(now), order) });
        }}
        onMenu={onMenu}
        trend={byMetric[lanes[0].key].process ?? "cpu"}
        span={selection ?? span}
        view={span}
        at={pinned?.time ?? stop}
        live={cursor === null}
        latest={cursor === null && !pinned}
        mode={mode}
        setMode={setMode}
        alive={alive}
        onOpen={onOpen}
        clearable={!!pinned || !!selection}
        onClear={clearCursor}
      />
      {chooser &&
        settings &&
        page.current &&
        createPortal(
          <div
            className="h-chooser-layer"
            // Out of the way of the chart while one of its readings is dragged.
            data-away={away || undefined}
            onPointerDown={(e) => e.target === e.currentTarget && setChooser(null)}
            onKeyDown={(e) => {
              if (e.key === "Escape") setChooser(null);
            }}
          >
            <div ref={panel} className="a-dialog h-chooser" role="dialog" aria-label="搜索读数">
              <div className="h-chooser-head">
                {adding && (
                  <div className="h-chooser-title">
                    <b translate="no">{say(`“${presetName(presets, shownPreset)}”显示的读数`)}</b>
                    <small>单击添加或移除轨道；拖到图表上可叠加或指定位置</small>
                  </div>
                )}
                {settings.title && <h3>{settings.title}</h3>}
                <input
                  className="a-input"
                  autoFocus
                  placeholder="搜索读数"
                  value={query}
                  onChange={(e) => {
                    setChoiceIndex(e.target.value.trim() ? 0 : null);
                    setQuery(e.target.value);
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") pick(choices[highlight]);
                    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                      e.preventDefault();
                      const index = Math.min(choices.length - 1, Math.max(0, highlight + (e.key === "ArrowUp" ? -1 : 1)));
                      setChoiceIndex(index);
                      e.currentTarget
                        .closest(".h-chooser")
                        ?.querySelectorAll(".h-choice")
                        [index]?.scrollIntoView({ block: "nearest" });
                    }
                  }}
                />
              </div>
              <div className="h-choices">
                <aside>
                  {["", ...groups.filter((g) => offered.some((m) => m.group === g))].map((g) => {
                    const count = offered.filter((m) => (!g || m.group === g) && (!searching || found(m))).length;
                    return (
                      <button
                        key={g}
                        aria-pressed={!searching && group === g}
                        data-empty={!count || undefined}
                        onClick={() => {
                          setQuery("");
                          setGroup(g);
                          setChoiceIndex(null);
                        }}
                      >
                        <span>{g || "全部"}</span>
                        <small>{count}</small>
                      </button>
                    );
                  })}
                </aside>
                <div className="a-scroll">
                  {!lines.length && <p>没有匹配的读数</p>}
                  {lines.map((line, n) => {
                    if (line.kind === "group")
                      return (
                        <small key={"g" + line.text} className="h-group-head" data-first={n === 0 || undefined}>
                          {line.text}
                        </small>
                      );
                    if (line.kind === "device")
                      return (
                        <b key={"d" + line.text} className="h-device">
                          <span>{line.text}</span>
                        </b>
                      );
                    const index = (choices as Line[]).indexOf(line);
                    const m = line.kind === "reading" ? line.m : null;
                    const checked = m ? (adding ? lanes.some((l) => l.key === m.id) : m.id === settings.current) : !settings.current;
                    return (
                      <div
                        key={m?.id ?? "none"}
                        className="h-choice"
                        data-indent={(line.kind === "reading" && line.indent) || undefined}
                        data-highlight={index === highlight || undefined}
                        onPointerEnter={() => setChoiceIndex(index)}
                        onPointerDown={adding && m ? (e) => carry(e, m.id) : undefined}
                        // The search box keeps the keys.
                        onMouseDown={(e) => e.preventDefault()}
                        onClick={() => pick(line)}
                      >
                        <i style={m ? { background: m.color } : undefined} />
                        <span>{m ? (line.kind === "reading" && line.indent ? m.part : m.long) : "不叠加"}</span>
                        {m?.service && (
                          <span className="h-service" title="由特权服务提供">
                            <Icon name="shieldCheck" size={13} />
                          </span>
                        )}
                        {adding && m && lanes.some((l) => l.overlay === m.id) && <small>已叠加</small>}
                        <span className="h-check" data-last={(adding && lanes.length < 2) || undefined}>
                          {checked && <Icon name="check" size={14} />}
                        </span>
                      </div>
                    );
                  })}
                </div>
              </div>
            </div>
          </div>,
          page.current.closest(".a-window")!,
        )}
      {drag &&
        away &&
        win &&
        createPortal(
          <div className="h-ghost" style={local(drag.x, drag.y)}>
            <i style={{ background: byMetric[drag.key].color }} />
            <span>{byMetric[drag.key].long}</span>
            <span data-on={!!target || undefined}>{does}</span>
          </div>,
          win,
        )}
      {picker &&
        page.current &&
        createPortal(
          <RangeDialog
            now={latest}
            span={span}
            following={cursor === null}
            current={rangeName ?? (custom ? null : followSpan !== null ? followSpan : length)}
            close={() => setPicker(false)}
            apply={(s, follow, name) => {
              setPicker(false);
              if (follow) {
                choose(s[1] - s[0], name ?? null);
                return;
              }
              choose(null);
              setRangeName(name ?? null);
              setCustom(s);
              setView(s);
              onCursor(s[1]);
            }}
          />,
          page.current.closest(".a-window")!,
        )}
    </div>
  );
});
