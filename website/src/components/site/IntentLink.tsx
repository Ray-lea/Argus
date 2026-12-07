"use client";
import NextLink from "next/link";
import { useRouter } from "next/navigation";
import type { ComponentProps, FocusEvent, MouseEvent, TouchEvent } from "react";
import { landOn } from "./HashLanding";

function glide(event: MouseEvent<HTMLAnchorElement>, href: string) {
  if (event.defaultPrevented || event.button || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
  const url = new URL(href, location.href);
  if (url.origin !== location.origin || url.pathname !== location.pathname || url.search !== location.search) return;
  const target = url.hash ? document.getElementById(decodeURIComponent(url.hash.slice(1))) : null;
  if (url.hash && !target) return;
  event.preventDefault();
  const behavior = matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth";
  if (!target) {
    history.replaceState(history.state, "", url.pathname + url.search);
    scrollTo({ top: 0, behavior });
    return;
  }
  if (location.hash !== url.hash) history.pushState(history.state, "", url.pathname + url.search + url.hash);
  landOn(target, behavior);
}

const IS_PROD = process.env.NODE_ENV === "production";

// A page is fetched ahead when a visitor points at, focuses or touches its
// link in production, not in local `next dev` where hover would compile routes.
export function IntentLink({
  prefetch,
  onMouseEnter,
  onFocus,
  onTouchStart,
  onClick,
  inPage = false,
  ...props
}: ComponentProps<typeof NextLink> & { inPage?: boolean }) {
  const router = useRouter();
  const intent = () => {
    if (IS_PROD && prefetch !== false && typeof props.href === "string" && props.href.startsWith("/") && !props.href.startsWith("//"))
      router.prefetch(props.href);
  };
  return (
    <NextLink
      {...props}
      prefetch={false}
      onClick={(event: MouseEvent<HTMLAnchorElement>) => {
        onClick?.(event);
        if (inPage && typeof props.href === "string") glide(event, props.href);
      }}
      onMouseEnter={(event: MouseEvent<HTMLAnchorElement>) => {
        onMouseEnter?.(event);
        intent();
      }}
      onFocus={(event: FocusEvent<HTMLAnchorElement>) => {
        onFocus?.(event);
        intent();
      }}
      onTouchStart={(event: TouchEvent<HTMLAnchorElement>) => {
        onTouchStart?.(event);
        intent();
      }}
    />
  );
}

export { DocsLink } from "./DocsLink";
export { HashLanding, landOn } from "./HashLanding";
