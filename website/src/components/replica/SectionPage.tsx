/** @jsxImportSource @/components/replica/i18n */
"use client";
import { useCallback, useRef, useState, type ReactNode } from "react";
import { Icon, type UiIcon } from "./icons";
import { scaleOf, useIsoLayoutEffect } from "./widgets";

/** The rail's least width (section_rail.rs `MIN_RAIL`), and the window's width
 *  at most that hides a rail that narrow (the `@container argus` rule in
 *  replica.css). */
const RAIL = 180;
const NARROW = 930;

export default function SectionPage({
  title,
  entries,
  target,
  children,
}: {
  title: string;
  entries: [string, string, UiIcon][];
  target?: string;
  children: ReactNode;
}) {
  const root = useRef<HTMLDivElement>(null);
  const [current, setCurrent] = useState(0);
  const picked = useRef(false);
  const jump = useCallback((index: number, animate: boolean) => {
    const el = root.current;
    const node = el?.querySelectorAll<HTMLElement>(".a-settings-body > section")[index];
    if (!el || !node) return;
    picked.current = true;
    setCurrent(index);
    const top = el.scrollTop + (node.getBoundingClientRect().top - el.getBoundingClientRect().top) / scaleOf(el) - 4;
    el.scrollTo({
      top,
      behavior: animate && !el.closest("[data-motion-off]") && !matchMedia("(prefers-reduced-motion: reduce)").matches ? "smooth" : "instant",
    });
  }, []);
  // The rail is as wide as its longest name, 180 px at least, and the column of
  // rail and cards widens by as much, so that it moves left and stays centred;
  // the window hides the rail that much sooner (section_rail.rs `rail_width`).
  // Hidden this way the rail keeps its width, so a change of the font size is
  // still seen; only the container rule takes it out of the layout.
  useIsoLayoutEffect(() => {
    const el = root.current;
    const inner = el?.firstElementChild as HTMLElement | null;
    const rail = inner?.firstElementChild as HTMLElement | null;
    const app = el?.closest<HTMLElement>(".argus-app") ?? el;
    if (!el || !inner || !rail || !app) return;
    let width = RAIL;
    const update = () => {
      // Out of the layout, it keeps the width it last had.
      if (rail.offsetWidth > 0) width = rail.offsetWidth;
      inner.style.setProperty("--rail", width + "px");
      const style = getComputedStyle(app);
      const room = app.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
      el.toggleAttribute("data-narrow", width > RAIL && room <= NARROW + width - RAIL);
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(app);
    observer.observe(rail);
    return () => observer.disconnect();
  }, []);
  useIsoLayoutEffect(() => {
    const i = entries.findIndex(([id]) => id === target);
    if (i >= 0) jump(i, false);
  }, [entries, target, jump]);
  const follow = () => {
    const el = root.current;
    if (!el || picked.current) return;
    const h = el.clientHeight,
      y = el.scrollTop,
      max = el.scrollHeight - h;
    const line = h * (0.1 + 0.25 * Math.min(y / (h / 2), 1) + 0.6 * Math.max(0, 1 - (max - y) / (h / 2)));
    const top = el.getBoundingClientRect().top + line * scaleOf(el);
    let selected = 0;
    el.querySelectorAll(".a-settings-body > section").forEach((node, i) => {
      if (node.getBoundingClientRect().top <= top) selected = i;
    });
    setCurrent(selected);
  };
  return (
    <div
      ref={root}
      className="a-page a-settings a-scroll"
      onScroll={follow}
      onWheel={() => (picked.current = false)}
      onPointerDown={() => (picked.current = false)}
    >
      <div className="a-settings-inner">
        <nav className="a-settings-rail" role="tablist" aria-label={title}>
          <span className="a-settings-mark" style={{ transform: "translateY(" + current * 38 + "px)" }} />
          {entries.map(([id, name, icon], i) => (
            <button
              key={id}
              data-i18n={id === "阈值" ? "limit" : undefined}
              type="button"
              role="tab"
              aria-selected={i === current}
              aria-current={i === current || undefined}
              onClick={() => jump(i, true)}
            >
              <Icon name={icon} />
              {name}
            </button>
          ))}
        </nav>
        <div className="a-settings-body">{children}</div>
      </div>
    </div>
  );
}
