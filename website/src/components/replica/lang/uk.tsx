"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-uk.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageUk({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="uk" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
