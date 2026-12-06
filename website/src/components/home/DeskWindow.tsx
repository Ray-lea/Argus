/** @jsxImportSource @/components/replica/i18n */
"use client";
import { useEffect, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent, type ReactNode } from "react";
import { windowWaitKey } from "./windowWait";

// The demo window on the home page's desktop, whose size follows the page
// (home.css, .desk). It opens at five sixths of the desktop's width in the
// middle of the work area above the 48 px taskbar, a place the style sheet
// works out from the desktop's size. Once moved or resized it keeps its own
// place and size in desktop pixels, between the app's minimum window
// (resources/app.json) and the work area, and is fitted back into the work
// area when the desktop gets smaller (a narrower page, or leaving full screen).
const MIN = { w: 309, h: 312 };
const TASKBAR = 48;
const edges = ["n", "s", "e", "w", "ne", "nw", "se", "sw"] as const;
type Edge = (typeof edges)[number];
type Rect = { x: number; y: number; w: number; h: number };
const clamp = (v: number, low: number, high: number) => Math.max(low, Math.min(high, v));
// The desktop's work area, in desktop pixels (layout sizes, before the scale).
const workArea = (desk: HTMLElement) => ({ w: desk.offsetWidth, h: desk.offsetHeight - TASKBAR });
// Where the window is now: its own place, or the one the style sheet gives it.
const placeOf = (frame: HTMLElement): Rect => ({ x: frame.offsetLeft, y: frame.offsetTop, w: frame.offsetWidth, h: frame.offsetHeight });
const fit = (rect: Rect, area: { w: number; h: number }): Rect => {
  const w = Math.min(rect.w, area.w),
    h = Math.min(rect.h, area.h),
    x = clamp(rect.x, 0, area.w - w),
    y = clamp(rect.y, 0, area.h - h);
  return x === rect.x && y === rect.y && w === rect.w && h === rect.h ? rect : { x, y, w, h };
};

export default function DeskWindow({ resizable = true, children }: { resizable?: boolean; children: ReactNode }) {
  const self = useRef<HTMLDivElement>(null);
  // Null until the visitor moves or resizes the window.
  const [rect, setRect] = useState<Rect | null>(null);
  const placed = rect !== null;
  // The window waited unopened (windowWait.ts) while the server's render would
  // have changed under the visitor. Two frames after hydration the demo's own
  // renders, the columns fitted among them, are on screen: it opens when its
  // opening was due, or at once if that time has passed.
  useEffect(() => {
    const html = document.documentElement;
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(() => {
        if (!(windowWaitKey in html.dataset)) return;
        const opening = self.current
          ?.getAnimations()
          .find((a): a is CSSAnimation => a instanceof CSSAnimation && a.animationName === "window-open");
        const due = Number(opening?.effect?.getTiming().delay ?? 0);
        if (opening && Number(opening.currentTime) > due) opening.currentTime = due;
        delete html.dataset[windowWaitKey];
      });
    });
    return () => cancelAnimationFrame(frame);
  }, []);
  useEffect(() => {
    const desk = self.current?.parentElement;
    if (!placed || !desk) return;
    const observer = new ResizeObserver(() => setRect((r) => r && fit(r, workArea(desk))));
    observer.observe(desk);
    return () => observer.disconnect();
  }, [placed]);
  const move = (event: ReactPointerEvent<HTMLDivElement>) => {
    const node = event.target as Element;
    const frame = event.currentTarget;
    const desk = frame.parentElement;
    if (
      event.button !== 0 ||
      !desk ||
      !node.closest(".a-titlebar") ||
      node.closest("button,input,label") ||
      frame.querySelector(".argus-app.is-max")
    )
      return;
    event.preventDefault();
    const scale = desk.getBoundingClientRect().width / desk.offsetWidth;
    const from = rect ?? placeOf(frame),
      area = workArea(desk);
    const { clientX, clientY, pointerId } = event;
    let pending: Rect | null = null,
      raf = 0;
    const flush = () => {
      raf = 0;
      if (!pending) return;
      const next = pending;
      pending = null;
      setRect(next);
    };
    const drag = (pointer: PointerEvent) => {
      if (pointer.pointerId !== pointerId) return;
      pending = {
        ...from,
        x: clamp(Math.round(from.x + (pointer.clientX - clientX) / scale), 0, area.w - from.w),
        y: clamp(Math.round(from.y + (pointer.clientY - clientY) / scale), 0, area.h - from.h),
      };
      if (!raf) raf = requestAnimationFrame(flush);
    };
    const end = () => {
      if (raf) cancelAnimationFrame(raf);
      flush();
      window.removeEventListener("pointermove", drag, true);
      window.removeEventListener("pointerup", end, true);
      window.removeEventListener("pointercancel", end, true);
      window.removeEventListener("blur", end);
    };
    frame.setPointerCapture(pointerId);
    window.addEventListener("pointermove", drag, true);
    window.addEventListener("pointerup", end, true);
    window.addEventListener("pointercancel", end, true);
    window.addEventListener("blur", end);
  };
  const resize = (edge: Edge) => (event: ReactPointerEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const frame = self.current,
      desk = frame?.parentElement;
    if (!frame || !desk) return;
    // Pointer moves in screen pixels; the desktop is drawn scaled.
    const k = desk.getBoundingClientRect().width / desk.offsetWidth;
    const from = rect ?? placeOf(frame),
      area = workArea(desk),
      x0 = event.clientX,
      y0 = event.clientY;
    const handle = event.currentTarget;
    handle.setPointerCapture(event.pointerId);
    let pending: Rect | null = null,
      raf = 0;
    const flush = () => {
      raf = 0;
      if (!pending) return;
      const next = pending;
      pending = null;
      setRect(next);
    };
    const move = (e: PointerEvent) => {
      const dx = (e.clientX - x0) / k,
        dy = (e.clientY - y0) / k;
      let { x, y, w, h } = from;
      if (edge.includes("e")) w = clamp(from.w + dx, MIN.w, area.w - from.x);
      if (edge.includes("s")) h = clamp(from.h + dy, MIN.h, area.h - from.y);
      if (edge.includes("w")) {
        x = clamp(from.x + dx, 0, from.x + from.w - MIN.w);
        w = from.w + from.x - x;
      }
      if (edge.includes("n")) {
        y = clamp(from.y + dy, 0, from.y + from.h - MIN.h);
        h = from.h + from.y - y;
      }
      pending = { x: Math.round(x), y: Math.round(y), w: Math.round(w), h: Math.round(h) };
      if (!raf) raf = requestAnimationFrame(flush);
    };
    const end = () => {
      if (raf) cancelAnimationFrame(raf);
      flush();
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", end);
      handle.removeEventListener("pointercancel", end);
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", end);
    handle.addEventListener("pointercancel", end);
  };
  return (
    <div
      className="window"
      ref={self}
      onPointerDown={move}
      style={
        rect
          ? ({ "--wx": rect.x + "px", "--wy": rect.y + "px", "--ww": rect.w + "px", "--wh": rect.h + "px" } as CSSProperties)
          : undefined
      }
    >
      {children}
      {resizable &&
        edges.map((edge) => (
          <i key={edge} className={"win-edge is-" + edge} onPointerDown={resize(edge)} aria-hidden="true" />
        ))}
    </div>
  );
}
