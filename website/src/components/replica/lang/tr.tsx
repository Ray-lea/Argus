"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-tr.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageTr({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="tr" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
