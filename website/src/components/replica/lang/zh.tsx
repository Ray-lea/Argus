"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-zh.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageZh({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="zh" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
