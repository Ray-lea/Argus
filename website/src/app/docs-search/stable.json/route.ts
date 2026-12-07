import { editionIndex } from "@/lib/search-index";

export const revalidate = false;

// Exported once at build time; the dialog searches it in the browser.
export const GET = editionIndex("stable");
