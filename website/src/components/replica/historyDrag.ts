import type { Lane } from "./historyPresets";
import { scaleOf } from "./widgets";

// A reading or a lane dragged onto the lanes (dropping.rs): they show at once
// what letting it go there would leave. The pointer's place is told by the
// lanes as they were when the drag began, not by those that have since made
// room for what it carries.
/** Laid over a lane, or a lane of its own at a place among them. */
export type Target = { over: number } | { at: number } | null;
type Place = { id: number; top: number; bottom: number; plot: DOMRect };
export type Before = { area: DOMRect; k: number; places: Place[]; lanes: Lane[] };

export function measure(area: HTMLElement, lanes: Lane[]): Before {
  const places = [...area.querySelectorAll<HTMLElement>(".h-lane")].map((el, i) => {
    const { top, bottom } = el.getBoundingClientRect();
    return { id: lanes[i].id, top, bottom, plot: el.querySelector(".a-history-plot")!.getBoundingClientRect() };
  });
  return { area: area.getBoundingClientRect(), k: scaleOf(area), places, lanes };
}
/** Where a reading goes with the pointer at `x`, `y`: over a plot, laid over
 * its lane; at a title or between lanes, a lane of its own there. */
export function readingTarget({ area, k, places, lanes }: Before, key: string, x: number, y: number): Target {
  if (x < area.left || x > area.right || y < area.top - 20 * k || y > area.bottom + 30 * k) return null;
  const gap = 4 * k;
  for (const [i, { id, top, bottom, plot }] of places.entries()) {
    if (y < top - gap || y > bottom + gap) continue;
    // Laid over itself, it would not show.
    if (x >= plot.left && x <= plot.right && y >= plot.top && y <= plot.bottom) return lanes[i].key === key ? null : { over: id };
    return { at: y >= (top + bottom) / 2 ? i + 1 : i };
  }
  return { at: y > places.at(-1)!.bottom ? places.length : 0 };
}
/** Where a lane goes: among the others, by the middles it has passed. */
export function laneTarget({ places }: Before, lane: number, y: number): Target {
  const from = places.findIndex((place) => place.id === lane);
  const passed = places.filter((place, i) => i !== from && y > (place.top + place.bottom) / 2).length;
  return { at: passed < from ? passed : passed + 1 };
}
export const nextId = (lanes: Lane[]) => Math.max(0, ...lanes.map((lane) => lane.id)) + 1;
/** The lanes with what is dragged on `target`: a reading with a lane of its
 * own already, or a lane (`moved`), moves there. */
export function dropped({ lanes }: Before, key: string, target: Target, moved?: number): Lane[] {
  if (!target) return lanes;
  if ("over" in target) return lanes.map((lane) => (lane.id === target.over ? { ...lane, overlay: key } : lane));
  const from = lanes.findIndex((lane) => (moved === undefined ? lane.key === key : lane.id === moved));
  const next = [...lanes];
  const [lane] = from < 0 ? [{ id: nextId(lanes), key, weight: 1 }] : next.splice(from, 1);
  next.splice(from >= 0 && from < target.at ? target.at - 1 : target.at, 0, lane);
  return next;
}
