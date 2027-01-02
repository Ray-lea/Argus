import { gpus } from "./model";
import type { Presets } from "./store";

// The history page's presets: named layouts of its lanes, shown as tabs, as
// the app keeps them (crates/argus-view-logic/src/history_presets.rs). Every
// change to a layout is kept with its preset at once, apart from its default,
// so that the default can always be given back. Nothing here changes what it
// is given: each edit returns the presets after it, or the same ones.
/** A process table's order: a column's key and whether it descends. */
export type Order = { id: string; desc: boolean };
/** A lane: its reading, the one laid over it, and its share of the height.
 * Its id tells it from the layout's others; the first lanes of all presets
 * share theirs, so that the curves of one fade into the next one's. */
export type Lane = { id: number; key: string; overlay?: string; weight: number };
export type Layout = { lanes: Lane[]; sort: Order };
/** What was changed of a preset: each half only where it differs from the default. */
export type Change = { lanes?: Lane[]; sort?: Order };
export type Own = { id: string; name: string; default: Layout; change: Change };
export type Tab = { id: string; name?: string; lead?: string; own: boolean; changed: boolean; hidden: boolean };

const MAX_OWN = 60,
  MAX_NAME = 32,
  START = "cpu";
type BuiltIn = { id: string; lead?: string; default: Layout };
const preset = (id: string, lead: string | undefined, sort: string, ...lanes: [key: string, overlay?: string, weight?: number][]): BuiltIn => ({
  id,
  lead,
  default: {
    lanes: lanes.map(([key, overlay, weight = 1], n) => ({ id: n + 1, key, overlay, weight })),
    sort: { id: sort, desc: true },
  },
});
// The built-in ones on the demo machine (`built_in`): one for each of its
// graphics adapters, one for its NPU, and a laptop's battery.
const builtIn: BuiltIn[] = [
  preset("overview", undefined, "cpu", ["cpu"], ["mem"], ["disk"], ["net"], ["gpu"]),
  preset("cpu", "cpu", "cpu", ["cpu", "temp", 1.4], ["clock", "power"]),
  preset("memory", "mem", "mem", ["mem"], ["commit"]),
  preset("disk", "disk", "disk", ["disk"], ["diskActive", "diskResponse"]),
  preset("network", "net", "net", ["net"]),
  ...gpus.map((g) =>
    preset(
      "gpu." + g.id,
      g.id + "Util",
      "gpu",
      [g.id + "Util", g.id + "Temp", 1.2],
      g.dedicated ? [g.id + "Mem", g.id + "Power"] : [g.id + "Power"],
    ),
  ),
  preset("npu", "npu", "npu", ["npu"]),
  preset("battery", "battery", "power", ["battery", "charge"]),
];

/** Whether two lists of lanes look the same: the same readings in the same order, sharing the height alike. */
function sameLanes(a: Lane[], b: Lane[]) {
  const total = (lanes: Lane[]) => lanes.reduce((n, lane) => n + lane.weight, 0);
  return (
    a.length === b.length &&
    a.every(
      (lane, i) =>
        lane.key === b[i].key &&
        lane.overlay === b[i].overlay &&
        Math.abs(lane.weight / total(a) - b[i].weight / total(b)) < 0.004,
    )
  );
}
const ownOf = (p: Presets, id: string) => p.own.find((own) => own.id === id);
const changeOf = (p: Presets, id: string): Change => ownOf(p, id)?.change ?? p.changes[id] ?? {};
const defaultOf = (p: Presets, id: string) => (builtIn.find((b) => b.id === id) ?? ownOf(p, id) ?? builtIn[1]).default;
export function layoutOf(p: Presets, id: string): Layout {
  const was = defaultOf(p, id),
    change = changeOf(p, id);
  return { lanes: change.lanes ?? was.lanes, sort: change.sort ?? was.sort };
}
/** Whether its lanes are other than its default's: the dot on its tab. */
export const isChanged = (p: Presets, id: string) => !!changeOf(p, id).lanes;
/** Whether `restore` would change anything, its table's order included. */
export const restorable = (p: Presets, id: string) => Object.keys(changeOf(p, id)).length > 0;
/** Whether any built-in preset is changed, hidden or out of its place. */
export const builtInTouched = (p: Presets) => Object.keys(p.changes).length + p.hidden.length + p.order.length > 0;

/** Every preset, the built-in ones first. */
export function allTabs(p: Presets): Tab[] {
  const turn = (id: string) => (p.order.length ? p.order.indexOf(id) : 0);
  return [
    ...[...builtIn]
      .sort((a, b) => turn(a.id) - turn(b.id))
      .map(({ id, lead }) => ({ id, lead, own: false, changed: isChanged(p, id), hidden: p.hidden.includes(id) })),
    ...p.own.map(({ id, name }) => ({ id, name, own: true, changed: isChanged(p, id), hidden: false })),
  ];
}
export const shownTabs = (p: Presets) => allTabs(p).filter((tab) => !tab.hidden);
/** The preset on screen: the one chosen last, else the first there is a tab for. */
export function currentOf(p: Presets) {
  const shown = shownTabs(p);
  return (shown.find((tab) => tab.id === p.current) ?? shown.find((tab) => tab.id === START) ?? shown[0]).id;
}
export const isFull = (p: Presets) => p.own.length >= MAX_OWN;

function withChange(p: Presets, id: string, change: Change): Presets {
  if (ownOf(p, id)) return { ...p, own: p.own.map((own) => (own.id === id ? { ...own, change } : own)) };
  const { [id]: _, ...changes } = p.changes;
  return { ...p, changes: Object.keys(change).length ? { ...changes, [id]: change } : changes };
}
/** The lanes were arranged another way: kept with the preset. */
export function keepLanes(p: Presets, id: string, lanes: Lane[]): Presets {
  if (!lanes.length || sameLanes(layoutOf(p, id).lanes, lanes)) return p;
  const { lanes: _, ...rest } = changeOf(p, id);
  return withChange(p, id, sameLanes(defaultOf(p, id).lanes, lanes) ? rest : { ...rest, lanes });
}
/** The table was ordered another way: kept with the preset. */
export function keepSort(p: Presets, id: string, sort: Order): Presets {
  const { sort: _, ...rest } = changeOf(p, id),
    was = defaultOf(p, id).sort;
  return withChange(p, id, was.id === sort.id && was.desc === sort.desc ? rest : { ...rest, sort });
}
export const restore = (p: Presets, id: string) => withChange(p, id, {});
/** Every built-in preset as it first was: shown, in place and unchanged. */
export const restoreBuiltIn = (p: Presets): Presets => ({ ...p, changes: {}, hidden: [], order: [] });
/** The layout of a preset of one's own becomes what it goes back to. */
export const makeDefault = (p: Presets, id: string): Presets => ({
  ...p,
  own: p.own.map((own) => (own.id === id ? { ...own, default: layoutOf(p, id), change: {} } : own)),
});
/** A new preset of what `source` shows, last and on screen. */
export function create(p: Presets, source: string, name: (n: number) => string): Presets {
  const last = Math.max(0, ...p.own.map((own) => Number(own.id.slice(4))));
  let n = 1;
  while (p.own.some((own) => own.name === name(n))) n++;
  const id = "own." + (last + 1);
  return { ...p, current: id, own: [...p.own, { id, name: name(n), default: layoutOf(p, source), change: {} }] };
}
/** An empty name leaves it as it was. */
export function rename(p: Presets, id: string, typed: string): Presets {
  const name = [...typed.trim().replace(/\s+/g, " ")].slice(0, MAX_NAME).join("");
  return name ? { ...p, own: p.own.map((own) => (own.id === id ? { ...own, name } : own)) } : p;
}
/** Whether a tab can go: another has to stay. */
export const canDrop = (p: Presets, id: string) => shownTabs(p).some((tab) => tab.id !== id);
/** Deletes a preset of one's own, or takes a built-in one's tab away (its
 * layout is kept). The tab beside it comes on screen if it was. */
export function dropTab(p: Presets, id: string): Presets {
  if (!canDrop(p, id)) return p;
  let current = currentOf(p);
  if (current === id) {
    const shown = shownTabs(p),
      at = shown.findIndex((tab) => tab.id === id);
    current = (shown[at + 1] ?? shown[at - 1]).id;
  }
  return ownOf(p, id)
    ? { ...p, current, own: p.own.filter((own) => own.id !== id) }
    : { ...p, current, hidden: [...p.hidden.filter((known) => known !== id), id] };
}
export const showTab = (p: Presets, id: string): Presets => ({ ...p, hidden: p.hidden.filter((known) => known !== id) });
/** The tabs of one kind (all built-in or all one's own) were dragged into
 * this order; those without a tab keep their places. */
export function arrange(p: Presets, shown: string[]): Presets {
  if (ownOf(p, shown[0])) return { ...p, own: shown.map((id) => ownOf(p, id)!) };
  const next = [...shown];
  const order = allTabs(p)
    .filter((tab) => !tab.own)
    .map((tab) => (shown.includes(tab.id) ? next.shift()! : tab.id));
  return { ...p, order: order.every((id, i) => id === builtIn[i].id) ? [] : order };
}
