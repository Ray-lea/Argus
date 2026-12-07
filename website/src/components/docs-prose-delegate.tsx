"use client";
import { usePathname, useRouter } from "next/navigation";
import { useEffect } from "react";
import { preloadSearch } from "./search";

const IS_PROD = process.env.NODE_ENV === "production";

// One delegated listener on the documentation pages: the search's code loads
// as the pointer or focus reaches a search button, and the previous and next
// pages are fetched once the browser is idle.
export function DocsProseDelegate() {
  const pathname = usePathname();
  const router = useRouter();

  useEffect(() => {
    if (!IS_PROD) return;
    const onSearchIntent = (event: Event) => {
      const target = event.target;
      if (target instanceof Element && target.closest("[data-search], [data-search-full]")) {
        preloadSearch();
      }
    };
    document.addEventListener("pointerenter", onSearchIntent, true);
    document.addEventListener("focusin", onSearchIntent, true);
    return () => {
      document.removeEventListener("pointerenter", onSearchIntent, true);
      document.removeEventListener("focusin", onSearchIntent, true);
    };
  }, []);

  // Warm Prev/Next article routes when the browser is idle in production so sequential
  // reading transitions instantly without triggering dev-server route compilation.
  useEffect(() => {
    if (!IS_PROD) return;
    const schedule = () => {
      const page = document.getElementById("nd-page");
      if (!page) return;
      // Fumadocs spacious footer renders the Prev/Next links as the last grid of links in #nd-page.
      const links = page.querySelectorAll<HTMLAnchorElement>(":scope > div:last-child a[href^='/docs/']");
      for (const link of links) {
        const href = link.getAttribute("href");
        if (href && href !== pathname) router.prefetch(href);
      }
    };
    const ric = window.requestIdleCallback;
    if (typeof ric === "function") {
      const id = ric(schedule, { timeout: 1500 });
      return () => window.cancelIdleCallback(id);
    }
    const id = window.setTimeout(schedule, 600);
    return () => window.clearTimeout(id);
  }, [pathname, router]);

  return null;
}
