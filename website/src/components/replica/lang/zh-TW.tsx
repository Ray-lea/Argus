"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-zh-TW.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageZhTw({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="zh-TW" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
