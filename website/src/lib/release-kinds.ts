// The content reader, changelog filters and release summaries use the same
// kinds. Unrecognised headings, including reverts, are grouped under Other.
export const releaseKinds = ["feature", "device", "fix", "performance", "breaking", "upgrade", "known", "other"] as const;
export type ReleaseKind = (typeof releaseKinds)[number];

export function isHighlight({ kind }: { kind: ReleaseKind }) {
  return kind === "feature" || kind === "device" || kind === "fix" || kind === "performance";
}
