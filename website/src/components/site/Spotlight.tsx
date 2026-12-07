"use client";
import { useEffect } from "react";

// Cards marked data-spotlight take a soft light under the pointer. Only cards
// on screen are measured; all bounding rects are read before writing CSS vars
// so multiple visible cards never trigger interleaved forced reflows.
export function Spotlight() {
  useEffect(() => {
    const visible = new Set<HTMLElement>();
    const lit = new Set<HTMLElement>();
    const off = (card: HTMLElement) => {
      if (lit.delete(card)) card.style.setProperty("--lit", "0");
    };
    const observer = new IntersectionObserver((entries) => {
      for (const entry of entries) {
        const card = entry.target as HTMLElement;
        if (entry.isIntersecting) visible.add(card);
        else {
          visible.delete(card);
          off(card);
        }
      }
    });
    for (const card of document.querySelectorAll<HTMLElement>("[data-spotlight]")) observer.observe(card);
    let frame = 0,
      x = 0,
      y = 0;
    const update = () => {
      frame = 0;
      if (!visible.size) return;
      const measured: [HTMLElement, DOMRect][] = [];
      for (const card of visible) measured.push([card, card.getBoundingClientRect()]);
      for (const [card, box] of measured) {
        if (x < box.left - 80 || x > box.right + 80 || y < box.top - 80 || y > box.bottom + 80) {
          off(card);
          continue;
        }
        card.style.setProperty("--x", x - box.left + "px");
        card.style.setProperty("--y", y - box.top + "px");
        if (!lit.has(card)) {
          lit.add(card);
          card.style.setProperty("--lit", "1");
        }
      }
    };
    const move = (event: PointerEvent) => {
      if (event.pointerType !== "mouse" || !visible.size) return;
      x = event.clientX;
      y = event.clientY;
      if (!frame) frame = requestAnimationFrame(update);
    };
    document.addEventListener("pointermove", move, { passive: true });
    return () => {
      cancelAnimationFrame(frame);
      observer.disconnect();
      document.removeEventListener("pointermove", move);
    };
  }, []);
  return null;
}
