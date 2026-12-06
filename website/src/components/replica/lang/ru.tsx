"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-ru.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageRu({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="ru" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
