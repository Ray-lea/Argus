/** @jsxImportSource @/components/replica/i18n */
"use client";
import { useMemo, useRef, useState } from "react";
import { textWidth } from "./Columns";
import { translate } from "./i18n";
import { Icon, ProcessIcon } from "./icons";
import { memory, percent, sampleAt, totalMemory, type Reading } from "./model";
import type { Row } from "./Processes";
import { useIsoLayoutEffect } from "./widgets";

export type MapMode = "cpu" | "mem" | "sideBySide" | "stacked";
type Metric = "cpu" | "mem";
interface Props {
  mode: MapMode;
  rows: Row[];
  now: Map<number, Reading>;
  tick: number;
  scale: number;
  selected: string | null;
  onSelect: (key: string | null) => void;
}
interface Block {
  key: string;
  name: string;
  weight: number;
  count: number;
  row?: Row;
}

// Neutral shares keep the scale constant while searching or filtering
// (argus_view_logic::treemap::tiles).
function shares(rows: Row[], now: Props["now"], used: number, metric: Metric) {
  const blocks: Block[] = [];
  const omitted = new Set(now.keys());
  for (const row of rows) {
    if (row.kind !== "unit" || row.depth) continue;
    for (const pid of row.pids) omitted.delete(pid);
    if (row.values[metric] > 0) blocks.push({ key: row.key, name: row.label, weight: row.values[metric], count: row.count, row });
  }
  blocks.sort((a, b) => b.weight - a.weight || a.key.localeCompare(b.key));
  let filtered = 0;
  for (const pid of omitted) filtered += now.get(pid)![metric];
  blocks.push({ key: "filtered", name: "未匹配", weight: filtered, count: 0 });
  const attributed = blocks.reduce((n, b) => n + b.weight, 0);
  if (attributed > used) for (const b of blocks) b.weight *= used / attributed;
  if (metric === "mem") blocks.push({ key: "unattributed", name: "未归属", weight: Math.max(0, used - attributed), count: 0 });
  blocks.push({ key: "idle", name: "空闲", weight: metric === "cpu" ? Math.max(0, 100 - attributed) : totalMemory - used, count: 0 });
  const minimum = 0.004 * Math.max(...blocks.map(b => b.weight));
  const other = { key: "other", name: "其他", weight: 0, count: 0 };
  const kept = blocks.filter(b => {
    if (b.weight >= minimum) return true;
    other.weight += b.weight;
    other.count += b.count;
    return false;
  });
  if (other.weight > 0) kept.push(other);
  return kept;
}

// Squarify in a unit square, as in treemap.rs. Sorted weights give the
// shortest and longest side of each proposed strip in constant time.
function layout(blocks: Block[]) {
  const total = blocks.reduce((n, b) => n + b.weight, 0);
  const order = blocks.map((_, i) => i).sort((a, b) => blocks[b].weight - blocks[a].weight);
  const rects = new Array<{ x: number; y: number; w: number; h: number }>(blocks.length);
  let x = 0, y = 0;
  for (let start = 0; start < order.length;) {
    const vertical = x <= y;
    const side = 1 - Math.max(x, y);
    let sum = 0, worst = Infinity, end = start;
    while (end < order.length) {
      const next = sum + blocks[order[end]].weight;
      const factor = side * side * total / (next * next);
      const ratio = Math.max(blocks[order[start]].weight * factor, 1 / (blocks[order[end]].weight * factor));
      if (ratio > worst) break;
      worst = ratio;
      sum = next;
      end++;
    }
    const thickness = sum / total / side;
    let offset = 0;
    for (; start < end; start++) {
      const index = order[start];
      const length = side * blocks[index].weight / sum;
      rects[index] = vertical
        ? { x, y: y + offset, w: thickness, h: length }
        : { x: x + offset, y, w: length, h: thickness };
      offset += length;
    }
    if (vertical) x += thickness;
    else y += thickness;
  }
  return rects;
}

const series = ["cpu", "mem", "io", "net", "gpu", "accent"];
const colours = new Map<string, string>();
function colour(block: Block) {
  if (!block.row) return block.key === "idle" ? "var(--a-layer)" : "var(--a-layer-strong)";
  const cached = colours.get(block.key);
  if (cached) return cached;
  let hash = BigInt("0xcbf29ce484222325");
  for (const byte of new TextEncoder().encode(block.key)) hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * BigInt("0x100000001b3"));
  const shade = [62, 72, 80][Number(hash >> BigInt(32)) % 3];
  const result = "color-mix(in srgb, var(--a-" + series[Number(hash % BigInt(6))] + "), var(--a-surface) " + shade + "%)";
  colours.set(block.key, result);
  return result;
}

function Panel({ metric, rows, now, tick, scale, selected, onSelect }: Props & { metric: Metric }) {
  const panel = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ width: 0, height: 0 });
  const [hover, setHover] = useState<string | null>(null);
  useIsoLayoutEffect(() => {
    const observer = new ResizeObserver(([entry]) => setSize(entry.contentRect));
    observer.observe(panel.current!);
    return () => observer.disconnect();
  }, []);
  const tiles = useMemo(() => {
    const used = metric === "cpu" ? 100 : totalMemory * sampleAt(tick).mem / 100;
    const blocks = shares(rows, now, used, metric);
    const rects = layout(blocks);
    return blocks.map((block, i) => {
      const r = rects[i];
      const name = translate(block.name, "treemap");
      const value = metric === "cpu" ? percent(block.weight) + "%" : memory(block.weight);
      const icon = !!block.row || block.key === "other";
      const width = size.width * r.w, height = size.height * r.h;
      const named = height >= 10 + 36 * scale && width >= 10 + Math.max(textWidth(name, scale), textWidth(value, scale, 11) + (icon ? 26 : 0));
      const length = named ? 20 : Math.min(24, width - 6, height - 6);
      const tip = [name, value, ...(block.count ? [translate(block.count + " 个进程")] : [])].join("   ");
      return { ...block, name, value, named, length, tip, r, background: colour(block) };
    });
  }, [rows, now, tick, size, metric, scale]);
  const card = tiles.find(t => t.key === hover);
  return (
    <div className="a-map-panel" ref={panel} role="group" aria-label={metric === "cpu" ? "CPU" : "内存"} data-metric={metric}>
      {tiles.map(t => {
        const Tile = t.row ? "button" : "div";
        return (
          <Tile
            key={t.key}
            translate="no"
            className={"a-map-tile" + (t.named ? " is-named" : "")}
            style={{ insetInlineStart: t.r.x * 100 + "%", top: t.r.y * 100 + "%", width: t.r.w * 100 + "%", height: t.r.h * 100 + "%", background: t.background }}
            data-key={t.row?.key}
            role={t.row ? undefined : "group"}
            aria-pressed={t.row ? selected === t.key : undefined}
            aria-label={t.tip}
            onClick={t.row ? () => onSelect(selected === t.key ? null : t.key) : undefined}
            onPointerEnter={() => setHover(t.key)}
            onPointerLeave={() => setHover(null)}
            onFocus={() => setHover(t.key)}
            onBlur={() => setHover(null)}
          >
            {t.named && <><span translate="no">{t.name}</span><small>{t.value}</small></>}
            {t.length >= 10 && (t.row || t.key === "other") && (
              <i>{t.row ? <ProcessIcon glyph={t.row.glyph ?? "app"} size={t.length} /> : <Icon name="layers" size={t.length} />}</i>
            )}
          </Tile>
        );
      })}
      {card && (
        <div className="a-map-tip" role="tooltip" translate="no" style={{
          insetInlineStart: Math.max(4, Math.min(card.r.x * size.width + 8, size.width - textWidth(card.tip, scale, 12) - 24)),
          top: Math.max(4, Math.min(card.r.y * size.height + (card.named ? 36 * scale + 9 : 8), size.height - 18 * scale - 16)),
        }}>{card.tip}</div>
      )}
    </div>
  );
}

export default function Treemap(props: Props) {
  return (
    <div className="a-treemap" data-mode={props.mode}>
      {props.mode !== "mem" && <Panel {...props} metric="cpu" />}
      {props.mode !== "cpu" && <Panel {...props} metric="mem" />}
    </div>
  );
}
