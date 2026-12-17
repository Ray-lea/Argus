"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-ar.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageAr({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="ar" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
