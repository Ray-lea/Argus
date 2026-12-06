"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-en.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageEn({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="en" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
