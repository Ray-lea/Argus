"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-es.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageEs({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="es" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
