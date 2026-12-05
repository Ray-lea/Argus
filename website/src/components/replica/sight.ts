// On a phone held upright the home page covers the demo with a hint to turn the
// phone (home.css, .rotate-hint). The demo then holds still, as when it is
// scrolled away: the hint only has a size while it is shown.
export function watchCover(el: Element, onChange: (covered: boolean) => void) {
  const hint = el.closest(".stage")?.querySelector(".rotate-hint");
  if (!hint) return () => {};
  const observer = new ResizeObserver(([entry]) => onChange(entry.contentRect.width > 0));
  observer.observe(hint);
  return () => observer.disconnect();
}
