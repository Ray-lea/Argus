// On a phone held upright the home page hides the desktop and shows the
// README's feature demos in its place (home.css, .feature-cards). The demo then
// holds still, as when it is scrolled away: the cards, beside the stage, only
// have a size while they are shown.
export function watchCover(el: Element, onChange: (covered: boolean) => void) {
  const cards = el.closest(".stage")?.parentElement?.querySelector(".feature-cards");
  if (!cards) return () => {};
  const observer = new ResizeObserver(([entry]) => onChange(entry.contentRect.width > 0));
  observer.observe(cards);
  return () => observer.disconnect();
}
