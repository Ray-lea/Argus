"use client";
import NextLink from "next/link";
import { useRouter } from "next/navigation";
import type { AnchorHTMLAttributes, FocusEvent, MouseEvent, TouchEvent } from "react";

const IS_PROD = process.env.NODE_ENV === "production";

// Lightweight intent-prefetched link for Fumadocs without bundling home-page scroll landing code.
export function DocsLink({
  href = "#",
  prefetch,
  onMouseEnter,
  onFocus,
  onTouchStart,
  ...props
}: AnchorHTMLAttributes<HTMLAnchorElement> & { prefetch?: boolean }) {
  const router = useRouter();
  const intent = () => {
    if (IS_PROD && prefetch !== false && href.startsWith("/") && !href.startsWith("//")) router.prefetch(href);
  };
  return (
    <NextLink
      {...props}
      href={href}
      prefetch={false}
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
