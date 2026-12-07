"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-ja.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageJa({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="ja" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
