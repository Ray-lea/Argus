"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-de.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageDe({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="de" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
