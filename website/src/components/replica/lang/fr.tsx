"use client";
import type { ReactNode } from "react";
import dictionary from "../../../../content/replica-fr.json";
import { DemoLanguage } from "../DemoLanguage";
import type { Dictionary } from "../i18n";

export function DemoLanguageFr({ children }: { children: ReactNode }) {
  return <DemoLanguage lang="fr" dictionary={dictionary as unknown as Dictionary}>{children}</DemoLanguage>;
}
