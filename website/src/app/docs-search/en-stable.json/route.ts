import { editionIndex } from "@/lib/search-index";

export const revalidate = false;

export const GET = editionIndex("en-stable");
