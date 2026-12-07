"use client";
import { useEffect } from "react";

/**
 * Scrolls to a section, then keeps it there while the sections around it
 * finish their layout: a glide under way turns toward the section's new
 * place as soon as it moves, and whenever the scroll has rested for a moment
 * with the section pushed off its place, it scrolls to it again. Ends once
 * the section has stayed in place for a while, after a few tries, or when
 * the visitor scrolls, presses a key or touches the page; then `onEnd` runs.
 * Returns a function that ends it early (another landing takes over).
 */
export function landOn(target: Element, behavior: ScrollBehavior, onEnd?: () => void): () => void {
  // Where scrollIntoView puts it: below the page's scroll padding and the
  // section's own scroll margin (the changelog's releases have one).
  const padding =
    (parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 0) +
    (parseFloat(getComputedStyle(target).scrollMarginTop) || 0);
  const start = performance.now();
  let moved = start,
    steady = 0,
    tries = 0,
    landing = true,
    aim = NaN,
    turns = 0;
  const place = () => target.getBoundingClientRect().top + scrollY;
  const go = () => {
    aim = place();
    target.scrollIntoView({ behavior, block: "start" });
  };
  const scrolled = () => (moved = performance.now());
  const stop = () => {
    if (!landing) return;
    landing = false;
    clearInterval(timer);
    removeEventListener("scroll", scrolled);
    for (const type of ["wheel", "touchstart", "keydown"]) removeEventListener(type, stop);
    onEnd?.();
  };
  const timer = window.setInterval(() => {
    const now = performance.now();
    if (now - start > 4000) return stop();
    if (now - moved < 150) return;
    if (Math.abs(target.getBoundingClientRect().top - padding) <= 2) {
      if ((steady += 120) >= 600) stop();
      return;
    }
    steady = 0;
    if (++tries > 4) return stop();
    go();
    moved = now;
  }, 120);
  addEventListener("scroll", scrolled, { passive: true });
  for (const type of ["wheel", "touchstart", "keydown"]) addEventListener(type, stop, { passive: true });
  if (behavior !== "smooth") {
    go();
    return stop;
  }
  const follow = () => {
    if (!landing) return;
    if (Number.isFinite(aim) && Math.abs(place() - aim) > 2 && turns++ < 8) go();
    requestAnimationFrame(follow);
  };
  requestAnimationFrame(follow);
  const distance = target.getBoundingClientRect().top - padding;
  if (Math.abs(distance) > innerHeight * 2) {
    scrollBy({ top: distance - Math.sign(distance) * innerHeight, behavior: "instant" });
    requestAnimationFrame(() => requestAnimationFrame(() => landing && go()));
  } else go();
  return stop;
}

// Arriving from another page at a section (/#faq), the landing is checked the same way.
export function HashLanding() {
  useEffect(() => {
    const languageLanding = document.documentElement.getAttribute("data-argus-language-landing");
    if (languageLanding) {
      document.documentElement.removeAttribute("data-argus-language-landing");
      if (languageLanding === location.pathname) {
        try {
          const place = JSON.parse(sessionStorage.getItem("argus-place") || "null");
          sessionStorage.removeItem("argus-place");
          if (place?.to === location.pathname && Date.now() - place.at < 15000) {
            if (typeof place.hash === "string") history.replaceState(history.state, "", location.pathname + location.search + place.hash);
            const root = document.documentElement;
            const padding = parseFloat(getComputedStyle(root).scrollPaddingTop) || 0;
            const target = place.id && document.getElementById(place.id);
            scrollTo({ top: target ? target.getBoundingClientRect().top + scrollY - padding + place.within * target.offsetHeight : place.ratio * (root.scrollHeight - innerHeight), behavior: "instant" });
            return;
          }
        } catch {
          // Normal hash landing remains available if storage was cleared.
        }
      }
    }
    const target = location.hash ? document.getElementById(decodeURIComponent(location.hash.slice(1))) : null;
    if (target) landOn(target, "auto");
  }, []);
  return null;
}
