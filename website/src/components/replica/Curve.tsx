/** @jsxImportSource @/components/replica/i18n */
"use client";
import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { DASH, MARGIN, OVERRUN, heightAt, pathOf, tangents, type Frame, type Geometry, type Message } from "./curve-math";
import { translate } from "./i18n";
import { watchCover } from "./sight";

export interface Series {
  values: number[];
  color: string;
  dashed?: boolean;
  /** The area fill's opacity at the top, fading out downwards (0.3), or none. */
  fill?: boolean | number;
  /** A compact chart's secondary series: solid, at 55% (dashes break up at preview sizes). */
  faint?: boolean;
}
export type Motion = "smooth" | "balanced" | "pixel" | "step";
const fillOf = (s: Series) => (s.fill === false ? 0 : s.fill === true || s.fill === undefined ? 0.3 : s.fill);

/**
 * When the latest sample's scroll began (a curve that mounts between samples
 * joins it there), or that the curves rest at the end of their step until
 * the first sample after a pause.
 */
export interface SampleClock {
  at: number;
  rest: boolean;
  heldPhase?:number;
}
/** The window's clock: the window advances it, its charts follow it. */
export const sampleClock: SampleClock = { at: 0, rest: true };

/**
 * A sample has arrived. Its scroll begins one interval after the last one's,
 * however late the timer fired: began at the firing, the curves would step
 * back by the lateness. A tenth of the lateness is taken in, so the clock
 * keeps up with a timer that runs slow; a sample later than the overrun
 * covers carries on from where the scroll stopped.
 */
export function advanceClock(clock: SampleClock, interval: number) {
  const now = performance.now();
  if (clock.rest) clock.at = now;
  else {
    const late = now - (clock.at + interval);
    clock.at = Math.max(clock.at + interval + Math.max(0, late) * 0.1, now - OVERRUN * interval);
  }
  clock.rest = false;
  clock.heldPhase=undefined;
}
/** How far into its step a curve on this clock is, in ms. */
const elapsed = (clock: SampleClock, interval: number) =>
  Math.min(interval * (1 + OVERRUN), clock.rest ? interval : Math.max(0, performance.now() - clock.at));
// Seconds as the app's readout shows them: tenths below ten.
export function freezeClock(clock:SampleClock,interval:number){
  if(!clock.rest)clock.heldPhase=elapsed(clock,interval)/interval;
  clock.rest=true;
}
const ago = (seconds: number) => (seconds < 10 ? String(Math.round(seconds * 10) / 10) : String(Math.round(seconds)));

/*
 * The curves are drawn by a worker (curve.worker.ts), each on a canvas laid
 * on whole device pixels. One that scrolls is drawn again on every display
 * frame where its clock puts it, as the app draws its charts. A texture moved
 * by the compositor instead would show the line's antialiasing and the clip
 * at its ends shifting from frame to frame, and its scroll, restarted for
 * every sample, could start a frame late and step back.
 */
let painter: Worker | null | undefined;
const charts = new Map<number, { repaint: () => void; drawn: () => void }>();
const given = new WeakMap<HTMLCanvasElement, number>();
const leaving = new Map<number, ReturnType<typeof setTimeout>>();
let ids = 0;
function getPainter() {
  if (painter !== undefined) return painter;
  painter = null;
  try {
    if (typeof OffscreenCanvas === "undefined" || !("transferControlToOffscreen" in HTMLCanvasElement.prototype)) return null;
    const worker = new Worker(new URL("./curve.worker.ts", import.meta.url), { type: "module" });
    worker.onmessage = ({ data }) => {
      if (data?.kind === "drawn") charts.get(data.id)?.drawn();
    };
    worker.onerror = () => {
      painter = null;
    };
    painter = worker;
    // The site's theme changes the curves' colours without a render, and so
    // does the system's where the site follows it.
    const repaint = () => charts.forEach((c) => c.repaint());
    new MutationObserver(repaint).observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class", "style", "data-theme"],
    });
    matchMedia("(prefers-color-scheme: dark)").addEventListener("change", repaint);
  } catch {
    painter = null;
  }
  return painter;
}
const post = (message: Message, transfer: Transferable[] = []) => painter?.postMessage(message, transfer);
// The canvases are placed, and the server's drawings set scrolling, once
// every curve mounting or rendering together has measured its box: done as
// each one measured, each change made the next measurement update the page's
// style and layout again.
const placing: (() => void)[] = [];
function placeLater(place: () => void) {
  if (placing.push(place) > 1) return;
  queueMicrotask(() => {
    for (const next of placing.splice(0)) next();
  });
}
let reducedMotion: MediaQueryList | undefined;
const reduced = () => (reducedMotion ??= matchMedia("(prefers-reduced-motion: reduce)")).matches;
// A CSS colour as [r, g, b, a], read once per colour.
const colors = new Map<string, number[]>();
let probe: CanvasRenderingContext2D | null = null;
function rgba(css: string) {
  const known = colors.get(css);
  if (known) return known;
  probe ??= document.createElement("canvas").getContext("2d");
  if (!probe) return [0, 0, 0, 1];
  probe.fillStyle = "#000";
  probe.fillStyle = css;
  const value = String(probe.fillStyle);
  const hex = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(value);
  const numbers = (value.match(/[\d.]+/g) ?? []).map(Number);
  const parts = hex
    ? [parseInt(hex[1], 16), parseInt(hex[2], 16), parseInt(hex[3], 16), 1]
    : value.startsWith("color(")
      ? [...numbers.slice(0, 3).map((n) => Math.round(n * 255)), numbers[3] ?? 1]
      : numbers.concat(1).slice(0, 4);
  colors.set(css, parts);
  return parts;
}

/** A performance chart's hover readout: series names and how values read. */
export interface Readout {
  names?: string[];
  format: (value: number) => string;
}
interface Props {
  series: Series[];
  max: number;
  tick: number;
  interval: number;
  motion?: Motion;
  running?: boolean;
  className?: string;
  label?: string;
  readout?: Readout;
  /** The clock of this curve's samples, if not the window's (sampleClock). */
  clock?: SampleClock;
}

export default function Curve({
  series,
  max,
  tick,
  interval,
  motion = "smooth",
  running = true,
  className,
  label,
  readout,
  clock = sampleClock,
}: Props) {
  const id = useId().replace(/:/g, "");
  const box = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const track=useRef<HTMLDivElement>(null);
  const ring = useRef<HTMLElement>(null);
  const inks = useRef<(HTMLElement | null)[]>([]);
  const chart = useRef<number | null>(null);
  // The canvas shows on the page's frames: the server's drawing is gone.
  const [live, setLive] = useState(false);
  const count = series[0]?.values.length ?? 2;
  const margin = count >= 2 * MARGIN + 4 ? MARGIN : 0;
  const drawn = Math.max(2, count - 1);
  const shown = drawn - 2 * margin - 1;
  const at = (phase: number) => `translateX(-${((margin + phase) / drawn) * 100}%)`;
  const y = (v: number) => 100 - (Math.max(0, Math.min(max, v)) / max) * 100;
  const lines = useMemo(
    () =>
      series.map((s) => {
        const ys = s.values.map(y);
        const m = ys.length > 1 ? tangents(ys) : [0];
        return { ys, m, path: ys.length > 1 && !live ? pathOf(ys, m) : "" };
      }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [series, max, live],
  );
  // The curve scrolls unless it is held, stepped or motion is reduced. Held
  // while it scrolls, it stays where it is (the worker keeps it there too).
  const still = () => clock.rest || !running || motion === "step" || reduced();
  const phase = () => motion==="step"||reduced() ? 1
    :clock.rest ? clock.heldPhase??1 : elapsed(clock,interval)/interval;

  // The demo is drawn scaled, so a curve's box seldom starts or ends on a
  // whole screen pixel. The canvas lies on whole device pixels around the box,
  // with room for the readout's dots beyond its edges, and the curve is cut
  // exactly at the box's edges: the column the edge crosses shows the curve
  // in the part inside the box, next to the border in the rest (cut at the
  // first whole pixel inside, a column of background showed between them).
  // Each sample re-renders the curve, so a move that changes no size is caught
  // within one interval.
  const geometry = useRef("");
  const snap = useCallback(() => {
    const outer = box.current,
      surface = canvas.current;
    if (!outer || !surface || !outer.offsetWidth || chart.current === null) return;
    const r = outer.getBoundingClientRect(),
      ratio = devicePixelRatio,
      k = r.width / outer.offsetWidth;
    const left = r.left * ratio,
      right = r.right * ratio,
      top = r.top * ratio,
      bottom = r.bottom * ratio;
    const scale = k * ratio,
      room = Math.ceil(7 * scale);
    const x = Math.floor(left) - room,
      y = Math.floor(top) - room;
    const g: Geometry = {
      width: Math.ceil(right) + room - x,
      height: Math.ceil(bottom) + room - y,
      left: left - x,
      top: top - y,
      boxWidth: right - left,
      boxHeight: bottom - top,
      clipLeft: left - x,
      clipRight: right - x,
      scale,
    };
    const key = JSON.stringify(g);
    if (key === geometry.current) return;
    geometry.current = key;
    const id = chart.current;
    placeLater(() => {
      const css = (px: number) => (px / scale).toFixed(4) + "px";
      Object.assign(surface.style, { left: css(x - left), top: css(y - top), width: css(g.width), height: css(g.height) });
      post({ kind: "geometry", id, geometry: g });
    });
  }, []);
  // The series' colours and the dots' ring, read once until the colours or
  // a theme change: each reading forced a style recalculation, for every
  // curve on every sample.
  const palette = useRef<{ key: string; series: number[][]; ring: number[] } | null>(null);
  // The server's drawing's scroll, replaced with each sample.
  const scroll = useRef<Animation | null>(null);
  // The latest data, its clock and colours, sent together.
  const send = useRef(() => {});
  useLayoutEffect(() => {
    send.current = () => {
      const position=phase();
      const strip = track.current;
      if (strip && !box.current?.hasAttribute("data-live")) {
        const moving = !still();
        placeLater(() => {
          scroll.current?.cancel();
          strip.style.transform = at(position);
          scroll.current = moving
            ? strip.animate([{ transform: at(position) }, { transform: at(1 + OVERRUN) }], {
                duration: Math.max(1, (1 + OVERRUN - position) * interval),
                easing: "linear",
                fill: "forwards",
              })
            : null;
        });
      }
      if (chart.current === null) return;
      const key = series.map((s) => s.color).join("\n");
      if (palette.current?.key !== key)
        palette.current = {
          key,
          series: series.map((_, i) => rgba(inks.current[i] ? getComputedStyle(inks.current[i]).color : "#000")),
          ring: rgba(ring.current ? getComputedStyle(ring.current).color : "#000"),
        };
      const colors = palette.current;
      const frame: Frame = {
        series: series.map((s, i) => ({
          ys: lines[i].ys,
          color: colors.series[i],
          fill: fillOf(s),
          faint: !!s.faint,
          dashed: !!s.dashed,
        })),
        drawn,
        shown,
        margin,
        interval,
        phase:position, mode:motion,
        at: still() ? null : performance.timeOrigin + clock.at,
        tick,
        ring: colors.ring,
      };
      post({ kind: "frame", id: chart.current, frame });
    };
  });
  useLayoutEffect(() => {
    snap();
    send.current();
  });
  useEffect(() => {
    const outer = box.current,
      surface = canvas.current;
    if (!outer || !surface) return;
    const worker = getPainter();
    let number: number | undefined;
    if (worker) {
      number = given.get(surface);
      if (number === undefined) {
        number = ++ids;
        given.set(surface, number);
        const offscreen = surface.transferControlToOffscreen();
        post({ kind: "add", id: number, canvas: offscreen }, [offscreen]);
      } else clearTimeout(leaving.get(number));
      chart.current = number;
      geometry.current = "";
      charts.set(number, {
        repaint: () => {
          palette.current = null;
          send.current();
        },
        // The worker has drawn the canvas. Its first frame reaches the page's
        // own frames a little later, once the browser has told the page about
        // it: hidden at the worker's word, the server's drawing left the chart
        // empty for a frame. Two frames on, they change places in one frame.
        drawn: () =>
          requestAnimationFrame(() =>
            requestAnimationFrame(() => {
              outer.setAttribute("data-live", "");
              setLive(true);
            }),
          ),
      });
      snap();
      send.current();
    }
    const observer = new ResizeObserver(snap);
    observer.observe(outer);
    addEventListener("resize", snap);
    // So does the demo's own theme or accent, on its window.
    const restyle = new MutationObserver(() => {
      palette.current = null;
      send.current();
    });
    const app = outer.closest(".argus-app");
    if (app) restyle.observe(app, { attributes: true, attributeFilter: ["class", "style", "data-mode"] });
    let seen: boolean | undefined,
      covered = false;
    const tell = () => {
      if (number !== undefined && seen !== undefined) post({ kind: "visible", id: number, visible: seen && !covered });
    };
    const sight = new IntersectionObserver(([entry]) => {
      seen = entry.isIntersecting;
      tell();
    });
    sight.observe(outer);
    const uncover = watchCover(outer, (on) => {
      covered = on;
      tell();
    });
    return () => {
      observer.disconnect();
      restyle.disconnect();
      sight.disconnect();
      uncover();
      removeEventListener("resize", snap);
      if (number === undefined) return;
      const gone = number;
      charts.delete(gone);
      chart.current = null;
      // Re-mounted at once (React's strict mode), the canvas stays with the worker.
      leaving.set(
        gone,
        setTimeout(() => post({ kind: "remove", id: gone })),
      );
    };
  }, [snap]);

  // The readout: a line at the pointer, a dot on each curve and text that
  // reads the curve ten times a second, and at once when the pointer moves or
  // a sample arrives. The worker draws the dots with the curve; the text reads
  // the same clock.
  const [hovering, setHovering] = useState(false);
  const pointer = useRef(0);
  const readoutBox = useRef<HTMLDivElement>(null);
  const tip = useRef<HTMLDivElement>(null);
  const age = useRef<HTMLSpanElement>(null);
  const dots = useRef<(HTMLElement | null)[]>([]);
  const values = useRef<(HTMLElement | null)[]>([]);
  const lastRead = useRef(0);
  const place = useRef<(read: boolean) => void>(() => {});
  useLayoutEffect(() => {
    place.current = (read) => {
      const el = readoutBox.current;
      if (!el || !readout) return;
      const fraction = pointer.current;
      const x = margin + phase() + fraction * shown;
      el.style.setProperty("--x", String(fraction));
      tip.current?.classList.toggle("is-flipped", fraction > 0.5);
      const heights = lines.map((line) => heightAt(line.ys, line.m, x));
      // Without the worker, the dots are placed here, on their own layer.
      const height = el.offsetHeight;
      heights.forEach((h, i) => {
        const dot = dots.current[i];
        if (dot) dot.style.transform = `translateY(${((h / 100) * height).toFixed(2)}px)`;
      });
      const now = performance.now();
      if (!read && now - lastRead.current < 100) return;
      lastRead.current = now;
      const seconds = ago(((1 - fraction) * shown * interval) / 1000);
      if (age.current) age.current.textContent = translate(seconds === "0" ? "最新" : `${seconds} 秒前`);
      heights.forEach((h, i) => {
        const value = values.current[i];
        if (value) value.textContent = translate(readout.format(((100 - h) / 100) * max));
      });
    };
    place.current(true);
  });
  useEffect(() => {
    if (!hovering) return;
    let frame = requestAnimationFrame(function ride() {
      place.current(false);
      frame = requestAnimationFrame(ride);
    });
    return () => cancelAnimationFrame(frame);
  }, [hovering]);
  const point = (at: number | null) => chart.current !== null && post({ kind: "pointer", id: chart.current, at });

  return (
    <div
      ref={box}
      className={"curve " + (readout ? "is-readout " : "") + (className ?? "")}
      data-live={live ? "" : undefined}
      role={label ? "img" : undefined}
      aria-label={label}
      onPointerMove={
        readout
          ? (event) => {
              const box = event.currentTarget.getBoundingClientRect();
              pointer.current = Math.max(0, Math.min(1, (event.clientX - box.left) / box.width));
              point(pointer.current);
              if (hovering) place.current(true);
              else setHovering(true);
            }
          : undefined
      }
      onPointerLeave={
        readout
          ? () => {
              point(null);
              setHovering(false);
            }
          : undefined
      }
    >
      {/* The server's drawing, and the curve where no worker can draw it. */}
      {!live && (
        <div className="curve-clip">
          <div ref={track} className="curve-track" style={{ width: `${(drawn / shown) * 100}%`, transform: at(1) }}>
            <svg viewBox={`0 0 ${drawn} 100`} preserveAspectRatio="none" aria-hidden="true">
              <defs>
                {series.map((s, i) =>
                  s.fill === false ? null : (
                    <linearGradient key={i} id={`${id}-${i}`} gradientUnits="userSpaceOnUse" x1="0" x2="0" y1="0" y2="100">
                      <stop offset="0" stopColor={s.color} stopOpacity={fillOf(s)} />
                      <stop offset="1" stopColor={s.color} stopOpacity="0" />
                    </linearGradient>
                  ),
                )}
              </defs>
              {series.map((s, i) => (
                <g key={i}>
                  {s.fill !== false && <path d={`${lines[i].path}L${drawn} 100L0 100Z`} fill={`url(#${id}-${i})`} />}
                  <path
                    d={lines[i].path}
                    fill="none"
                    stroke={s.color}
                    strokeWidth="1.5"
                    strokeDasharray={s.dashed ? DASH.join(" ") : undefined}
                    strokeOpacity={s.faint ? 0.55 : undefined}
                    vectorEffect="non-scaling-stroke"
                    strokeLinejoin="round"
                  />
                </g>
              ))}
            </svg>
          </div>
        </div>
      )}
      <canvas className="curve-canvas" ref={canvas} aria-hidden="true" />
      <i className="curve-ring" ref={ring} aria-hidden="true" />
      {/* The series' colours, read by the script for the worker. */}
      {series.map((s, i) => (
        <i
          key={i}
          className="curve-ink"
          ref={(el) => {
            inks.current[i] = el;
          }}
          style={{ color: s.color }}
          aria-hidden="true"
        />
      ))}
      {readout && hovering && (
        <div className="curve-readout" ref={readoutBox} aria-hidden="true">
          <i className="curve-cursor" />
          {lines.map((_, i) => (
            <i
              key={i}
              className="curve-dot"
              ref={(el) => {
                dots.current[i] = el;
              }}
              style={{ background: series[i].color }}
            />
          ))}
          <div className="curve-tip" ref={tip}>
            <span className="curve-age" ref={age} />
            {lines.map((_, i) => (
              <span className="curve-row" key={i}>
                <i className={"curve-swatch" + (series[i].dashed ? " is-dashed" : "")} style={{ color: series[i].color }} />
                {readout.names?.[i] && <span>{readout.names[i]}</span>}
                <b
                  ref={(el) => {
                    values.current[i] = el;
                  }}
                />
              </span>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
