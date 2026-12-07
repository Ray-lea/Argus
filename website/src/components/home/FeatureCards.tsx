"use client";
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { FeatureDemo } from "@/lib/site";

// On a phone held upright the desktop demo is too small to read, so the
// README's feature demos take its place (home.css, .feature-cards): one to the
// page's width, swiped sideways, each with the README's caption. The dots say
// which one is on show and move to another.
export default function FeatureCards({ demos, children }: { demos: FeatureDemo[]; children?: ReactNode }) {
  const track = useRef<HTMLUListElement>(null);
  const [shown, setShown] = useState(0);
  useEffect(() => {
    const list = track.current;
    if (!list) return;
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries)
          if (entry.isIntersecting) setShown(Number((entry.target as HTMLElement).dataset.index));
      },
      { root: list, threshold: 0.6 },
    );
    for (const card of list.children) observer.observe(card);
    return () => observer.disconnect();
  }, []);
  // The track scrolls by itself, so the page stays where it is.
  const go = (index: number) => {
    const list = track.current;
    const card = list?.children[index] as HTMLElement | undefined;
    if (!list || !card) return;
    list.scrollTo({
      left: card.offsetLeft - parseFloat(getComputedStyle(list).scrollPaddingLeft),
      behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth",
    });
  };
  return (
    <div className="feature-cards">
      <ul className="fc-track" ref={track}>
        {demos.map((demo, index) => (
          <li className="fc-card" key={demo.light} data-index={index}>
            <img className="fc-light" src={demo.light} alt={demo.alt} width={440} height={260} loading="lazy" decoding="async" fetchPriority={index === 0 ? "high" : undefined} />
            <img className="fc-dark" src={demo.dark} alt={demo.alt} width={440} height={260} loading="lazy" decoding="async" fetchPriority={index === 0 ? "high" : undefined} />
            <p>
              <b>{demo.title}</b>
              {demo.separator}
              {demo.text}
            </p>
          </li>
        ))}
      </ul>
      <div className="fc-dots">
        {demos.map((demo, index) => (
          <button
            key={demo.light}
            type="button"
            aria-label={demo.title}
            aria-current={index === shown ? "true" : undefined}
            onClick={() => go(index)}
          />
        ))}
      </div>
      {children}
    </div>
  );
}
