"use client";
import { useEffect } from "react";

// Sections marked data-motion hold their looping animations while they are
// scrolled out of view (data-still; see global.css), so a page at rest does
// no work for what nobody sees.
export function MotionGate() {
  useEffect(() => {
    const nodes = [...document.querySelectorAll<HTMLElement>("[data-motion]")];
    const inView = new WeakMap<Element, boolean>();
    // A background tab shows nothing; an unfocused window may still be in view.
    const syncNode = (el: Element) => {
      const active = (inView.get(el) ?? false) && !document.hidden;
      el.toggleAttribute("data-still", !active);
    };
    const syncAll = () => {
      for (const el of nodes) syncNode(el);
    };
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          inView.set(entry.target, entry.isIntersecting);
          syncNode(entry.target);
        }
      },
      { rootMargin: "120px 0px" },
    );
    for (const el of nodes) observer.observe(el);
    document.addEventListener("visibilitychange", syncAll);
    return () => {
      observer.disconnect();
      document.removeEventListener("visibilitychange", syncAll);
    };
  }, []);
  return null;
}
