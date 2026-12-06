"use client";
import type { SharedProps } from "fumadocs-ui/components/dialog/search";
import { lazy, Suspense, useState } from "react";

export interface SearchDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  dialogHandle?: SharedProps["dialogHandle"];
  standalone?: boolean;
}

// The dialog, its search engine and minimal standalone CSS load when search
// is first opened (or hovered in production), not with every page.
const load = () => import("./search-standalone");
const Dialog = lazy(load);
export const preloadSearch = () => void load();

export default function SearchDialog(props: SearchDialogProps) {
  const [used, setUsed] = useState(!props.standalone);
  if ((props.open || !props.standalone) && !used) setUsed(true);
  return used ? (
    <Suspense fallback={null}>
      <Dialog {...props} />
    </Suspense>
  ) : null;
}
