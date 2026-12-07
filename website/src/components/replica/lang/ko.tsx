"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-ko.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageKo({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="ko" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
