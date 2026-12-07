"use client";

import { useTreePath } from "fumadocs-ui/contexts/tree";
import { usePathname } from "next/navigation";
import { useEffect } from "react";

// Fumadocs opens a sidebar folder when the page being read moves into it, but
// not when the reader closed it earlier and then opens another page inside it.
// After every change of page this opens the folders that lead to the page,
// outermost first; the sidebar then scrolls the page's entry into view itself.

const nextFrame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));

// The folder named `name` in the sidebar: its root carries data-open or
// data-closed, its first child is the trigger (a button, or the link of a
// folder with a page of its own). Uses textContent to avoid forcing layout.
function findFolder(name: string) {
  for (const root of document.querySelectorAll("#nd-sidebar [data-open], #nd-sidebar [data-closed]")) {
    const trigger = root.firstElementChild;
    if (trigger instanceof HTMLElement && trigger.textContent?.trim() === name) return { root, trigger };
  }
}

export function SidebarFollow() {
  // Every change of page, not only of folder: a folder closed while reading one
  // of its pages opens again for the next page in it.
  const pathname = usePathname();
  const path = useTreePath();
  const namesKey = path
    .filter((node) => node.type === "folder" && !node.root && typeof node.name === "string")
    .map((node) => node.name as string)
    .join("\0");

  useEffect(() => {
    if (!namesKey) return;
    const names = namesKey.split("\0");
    let cancelled = false;
    (async () => {
      for (const name of names) {
        // An outer folder that just opened renders its children on a later frame.
        let folder = findFolder(name);
        for (let frame = 0; !folder && frame < 30 && !cancelled; frame++) {
          await nextFrame();
          folder = findFolder(name);
        }
        if (cancelled || !folder) return;
        if (!folder.root.hasAttribute("data-closed")) continue;
        // A folder link toggles from its chevron without leaving the page.
        const toggle = folder.trigger.tagName === "A" ? folder.trigger.querySelector("[data-icon]") : folder.trigger;
        toggle?.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
        await nextFrame();
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [pathname, namesKey]);
  return null;
}
