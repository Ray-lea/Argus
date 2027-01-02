/** @jsxImportSource @/components/replica/i18n */
"use client";
import { useRef, useState, type CSSProperties } from "react";
import { Icon } from "./icons";
import { byMetric, formatMetric, widest, type Metric } from "./metrics";
import type { Lane } from "./historyPresets";
import { windowStats } from "./historySeries";
import type { Span } from "./historyTime";
import { say } from "./HistoryTabs";
import { useIsoLayoutEffect } from "./widgets";

// A value in a slot as wide as the reading's widest, so that nothing moves as it changes.
function Value({ m, at }: { m: Metric; at: number }) {
  return (
    <b className="h-slot" translate="no">
      <span>{formatMetric(m.unit, m.read(at) + (m.second?.(at) ?? 0))}</span>
      <span aria-hidden="true">{widest(m.unit)}</span>
    </b>
  );
}
// The highest or the average of the window shown, in a slot of its own.
function Stat({ m, value, name }: { m: Metric; value: number; name: "最高" | "平均" }) {
  return (
    <small className="h-slot h-stat">
      <span>{`${name} ${formatMetric(m.unit, value)}`}</span>
      <span aria-hidden="true">{`${name} ${widest(m.unit)}`}</span>
    </small>
  );
}

// A lane's title, one line over its plot (lanes/header.rs): what the left axis
// is of on the left, the reading laid over it, on the right axis, on the
// right. What moves, changes or removes a lane shows under the pointer, in
// places kept for it, so that nothing moves as it comes.
export function LaneTitle({
  lane,
  multi,
  at,
  times,
  span,
  program,
  onProgram,
  onGrip,
  onReading,
  onOverlay,
  onClearOverlay,
  onRemove,
}: {
  lane: Lane;
  /** Whether there are other lanes. */
  multi: boolean;
  /** The moment its values are of. */
  at: number;
  times: number[];
  span: Span;
  program: string | null;
  onProgram: (name: string | null) => void;
  onGrip: (event: React.PointerEvent) => void;
  onReading: (button: HTMLElement) => void;
  onOverlay: (button: HTMLElement) => void;
  onClearOverlay: () => void;
  onRemove: () => void;
}) {
  const m = byMetric[lane.key],
    o = lane.overlay ? byMetric[lane.overlay] : null;
  const stats = m.parts ? null : windowStats(m, times, span),
    over = !o || o.parts ? null : windowStats(o, times, span);
  const row = useRef<HTMLElement>(null);
  const [tight, setTight] = useState(false);
  // Too narrow for both readings' names and values, the overlay's value goes
  // before either name is cut off (header.rs `history_title_tight`).
  useIsoLayoutEffect(() => {
    const el = row.current!;
    if (!o) return;
    const update = () => {
      const width = (selector: string, whole = false) => {
        const part = el.querySelector<HTMLElement>(selector)!;
        return whole ? part.scrollWidth : part.offsetWidth;
      };
      const own = width(".h-primary > span", true) + width(":scope > .h-slot") + 54,
        other = width(".h-overlay-name", true) + width(".h-overlay .h-slot") + 54;
      setTight(own + other > el.clientWidth - 96);
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);
    return () => observer.disconnect();
  }, [m, o]);
  return (
    <header className="h-title" ref={row}>
      <span className="h-side is-start">
        {multi && (
          <span className="h-grip" title="拖动可调整顺序" onPointerDown={onGrip}>
            <Icon name="grip" size={14} />
          </span>
        )}
      </span>
      <button className="h-primary" onClick={(e) => onReading(e.currentTarget)}>
        <i style={{ background: m.color }} />
        <span>{m.long}</span>
        <Icon name="chevronDown" size={13} />
      </button>
      <Value m={m} at={at} />
      {/* Those that do not fit wrap out of sight whole rather than being cut off. */}
      <div className="h-extras">
        <i />
        {m.parts?.map((name, k) => (
          <span key={name} className="h-part" data-second={k === 1 || undefined}>
            <i style={{ background: m.color }} />
            {name}
            <b className="h-slot" translate="no">
              <span>{formatMetric(m.unit, (k ? m.second! : m.read)(at))}</span>
              <span aria-hidden="true">{widest(m.unit)}</span>
            </b>
          </span>
        ))}
        {stats && <Stat m={m} name="最高" value={stats.highest} />}
        {stats && <Stat m={m} name="平均" value={stats.average} />}
        {program && m.process && (
          <span className="h-curve-chip">
            <i />
            <span translate="no">{program}</span>
            <button onClick={() => onProgram(null)} aria-label="不在图表上显示">
              <Icon name="dismiss" size={12} />
            </button>
          </span>
        )}
      </div>
      {o ? (
        <div className="h-overlay" data-tight={tight || undefined} style={{ "--overlay": o.color } as CSSProperties}>
          {!tight && (
            <button className="h-overlay-remove" title="取消叠加" onClick={onClearOverlay}>
              <Icon name="dismiss" size={12} />
            </button>
          )}
          <button
            className="h-overlay-change"
            translate="no"
            title={say("更换叠加的读数") + (m.unit === o.unit ? " · " + say("共用左轴") : "")}
            onClick={(e) => onOverlay(e.currentTarget)}
          >
            <i />
            <span className="h-overlay-name">{o.long}</span>
            <span className="h-overlay-values">
              <Value m={o} at={at} />
              {over && <Stat m={o} name="最高" value={over.highest} />}
            </span>
          </button>
        </div>
      ) : (
        <button className="h-overlay-add" title="叠加第二个读数，使用右侧纵轴" onClick={(e) => onOverlay(e.currentTarget)}>
          <Icon name="plus" size={12} />
          叠加
        </button>
      )}
      <span className="h-side">
        {multi && (
          <button className="h-remove" title="移除此轨道" onClick={onRemove}>
            <Icon name="dismiss" size={14} />
          </button>
        )}
      </span>
    </header>
  );
}
