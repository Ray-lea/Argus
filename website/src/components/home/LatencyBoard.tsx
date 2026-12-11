"use client";
import { useSiteCopy } from "@/components/site/LocaleProvider";
import type { Language } from "@/lib/languages";
import { useEffect, useRef, useState } from "react";

export interface Latency {
  id: string;
  label: string;
  argus: number;
  native: number;
}
// One measured machine: its name in the switch, a line about it, and its medians.
export interface LatencySet {
  id: string;
  label: string;
  detail: string;
  rows: Latency[];
}
interface Props {
  sets: LatencySet[];
  lang: Language;
}
const text = {
  zh: {
    machines: "测量环境",
    argus: "Argus",
    native: "任务管理器",
    replay: "按实测耗时重放",
    saved: (ms: number) => (ms >= 1000 ? `少等 ${(ms / 1000).toFixed(2)} 秒` : `少等 ${ms} 毫秒`),
    scale: "毫秒",
    caption: (row: Latency) =>
      `${row.label}：Argus ${row.argus} 毫秒，任务管理器 ${row.native} 毫秒。`,
  },
  en: {
    machines: "Test machine",
    argus: "Argus",
    native: "Task Manager",
    replay: "Replay at measured speed",
    saved: (ms: number) => (ms >= 1000 ? `${(ms / 1000).toFixed(2)} s sooner` : `${ms} ms sooner`),
    scale: "ms",
    caption: (row: Latency) => `${row.label}: Argus ${row.argus} ms, Task Manager ${row.native} ms.`,
  },
};
// Three or four labelled ticks whatever the slowest median is.
const ticksFor = (scale: number) => {
  const step = scale <= 2000 ? 500 : scale <= 4000 ? 1000 : 2000;
  return Array.from({ length: Math.floor(scale / step) + 1 }, (_, i) => i * step);
};

/*
 * Every row draws both medians on one time scale. When the board comes into
 * view the bars grow in real time, so the wait for each tool is felt rather
 * than read; it replays on its own until the visitor asks for a replay, and
 * again when another machine is chosen. Playback writes the bars' widths and
 * the figures straight to the DOM, so a frame re-renders nothing in React. The
 * width (not scaleX) keeps the bars' rounded ends round; each bar is absolutely
 * placed, so a frame lays out only the bars themselves.
 */
export default function LatencyBoard({ sets }: Props) {
  const t = useSiteCopy(text);
  const board = useRef<HTMLDivElement>(null);
  const [chosen, setChosen] = useState(0);
  const set = sets[chosen];
  const rows = set.rows;
  const scale = Math.max(1500, ...rows.map((r) => r.native));
  const ticks = ticksFor(scale);
  const [visible, setVisible] = useState(false);
  const [run, setRun] = useState(0);
  const [auto, setAuto] = useState(true);

  const argusFills = useRef<(HTMLSpanElement | null)[]>([]);
  const nativeFills = useRef<(HTMLSpanElement | null)[]>([]);
  const argusVals = useRef<(HTMLSpanElement | null)[]>([]);
  const nativeVals = useRef<(HTMLSpanElement | null)[]>([]);
  const savedRefs = useRef<(HTMLSpanElement | null)[]>([]);

  useEffect(() => {
    const el = board.current;
    if (!el) return;
    // Only the viewport decides: turning visible starts a new race, so a
    // background tab or an unfocused window must not count as leaving.
    const io = new IntersectionObserver(([entry]) => setVisible(entry.isIntersecting), {
      threshold: 0.3,
    });
    io.observe(el);
    return () => io.disconnect();
  }, []);

  const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches;
  useEffect(() => {
    if (visible && !still()) setRun((r) => r + 1);
  }, [visible]);
  useEffect(() => {
    if (!visible || !auto || still()) return;
    // Hold the finished race for a moment before the next one.
    const id = setInterval(() => {
      if (!document.hidden) setRun((r) => r + 1);
    }, Math.max(7000, scale + 2500));
    return () => clearInterval(id);
  }, [visible, auto, scale]);

  useEffect(() => {
    if (!run) return;
    let frame = 0;
    const start = performance.now();
    const lastText = new Int32Array(rows.length * 2).fill(-1);
    const apply = (elapsed: number) => {
      for (let i = 0; i < rows.length; i++) {
        const row = rows[i];
        const aShown = Math.min(elapsed, row.argus);
        const nShown = Math.min(elapsed, row.native);
        const af = argusFills.current[i];
        if (af) af.style.width = `${(aShown / scale) * 100}%`;
        const nf = nativeFills.current[i];
        if (nf) nf.style.width = `${(nShown / scale) * 100}%`;
        const aRound = Math.round(aShown);
        if (lastText[i * 2] !== aRound) {
          lastText[i * 2] = aRound;
          const av = argusVals.current[i];
          if (av) {
            if (av.firstChild) av.firstChild.nodeValue = String(aRound);
            av.classList.toggle("is-done", elapsed >= row.argus);
          }
        }
        const nRound = Math.round(nShown);
        if (lastText[i * 2 + 1] !== nRound) {
          lastText[i * 2 + 1] = nRound;
          const nv = nativeVals.current[i];
          if (nv) {
            if (nv.firstChild) nv.firstChild.nodeValue = String(nRound);
            nv.classList.toggle("is-done", elapsed >= row.native);
          }
        }
        savedRefs.current[i]?.classList.toggle("is-done", elapsed >= row.native);
      }
    };
    apply(0);
    const step = (now: number) => {
      const e = Math.min(now - start, scale);
      apply(e);
      if (e < scale) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [run, rows, scale]);

  return (
    <div className="latency" ref={board}>
      <div className="latency-sets">
        <div className="latency-switch" role="radiogroup" aria-label={t.machines}>
          {sets.map((option, i) => (
            <button
              key={option.id}
              type="button"
              role="radio"
              aria-checked={i === chosen}
              onClick={() => {
                // A new set of rows restarts the race (see the playback effect).
                if (i !== chosen) setChosen(i);
              }}
            >
              {option.label}
            </button>
          ))}
        </div>
        <span className="latency-machine">{set.detail}</span>
      </div>
      <div className="latency-key" aria-hidden="true">
        <span className="latency-legend">
          <i className="is-own" />
          {t.argus}
          <i />
          {t.native}
        </span>
        <span className="latency-ticks">
          {ticks.map((tick) => (
            <span key={tick} style={{ left: `${(tick / scale) * 100}%` }}>
              {tick}
            </span>
          ))}
          <em>{t.scale}</em>
        </span>
      </div>
      {rows.map((row, i) => (
        <button
          type="button"
          className="latency-row"
          key={row.id}
          aria-label={t.caption(row)}
          onClick={() => {
            setAuto(false);
            setRun((r) => r + 1);
          }}
        >
          <span className="latency-op">{row.label}</span>
          <span className="latency-bars">
            <span className="latency-bar is-own">
              <span className="latency-track">
                <span
                  className="latency-fill"
                  ref={(el) => {
                    argusFills.current[i] = el;
                  }}
                  style={{ width: `${(row.argus / scale) * 100}%` }}
                />
              </span>
              <span
                className="latency-value figures is-done"
                ref={(el) => {
                  argusVals.current[i] = el;
                }}
              >
                {row.argus}
                <small> ms</small>
              </span>
            </span>
            <span className="latency-bar">
              <span className="latency-track">
                <span
                  className="latency-fill"
                  ref={(el) => {
                    nativeFills.current[i] = el;
                  }}
                  style={{ width: `${(row.native / scale) * 100}%` }}
                />
              </span>
              <span
                className="latency-value figures is-done"
                ref={(el) => {
                  nativeVals.current[i] = el;
                }}
              >
                {row.native}
                <small> ms</small>
              </span>
            </span>
          </span>
          <span
            className="latency-saved figures is-done"
            ref={(el) => {
              savedRefs.current[i] = el;
            }}
          >
            {t.saved(row.native - row.argus)}
          </span>
        </button>
      ))}
      <button
        type="button"
        className="latency-replay"
        onClick={() => {
          setAuto(false);
          setRun((r) => r + 1);
        }}
      >
        {t.replay}
      </button>
    </div>
  );
}
