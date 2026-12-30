// Upper bounds are guardrails, not deployment settings. Keep headroom for
// maintenance, other users of the account and a partial UTC day.
const bounds = {
  downloadPerMinute: [1, 10000],
  largePerMinute: [1, 10000],
  apiPerMinute: [1, 10000],
  largeBytes: [1, 64 * 1024 * 1024],
  dailyReads: [2, Math.floor(9_000_000 / 32)],
  storageBytes: [1, 9_000_000_000],
  warningPercent: [1, 100],
  alertFailures: [1, 12],
  staleMinutes: [10, 120],
};

const fields = {
  deploy: Object.keys(bounds),
  downloads: ["largeBytes", "dailyReads"],
  api: ["dailyReads", "warningPercent", "alertFailures"],
};

// Neither invalid JSON nor user-supplied values may reach the public logs.
export function parsePolicy(raw, scope) {
  let value;
  try {
    value = JSON.parse(raw);
  } catch {
    return null;
  }
  const names = fields[scope];
  if (!names || !value || typeof value !== "object" || Array.isArray(value)) return null;
  if (Object.keys(value).length !== names.length) return null;
  for (const name of names) {
    const [min, max] = bounds[name];
    if (!Object.hasOwn(value, name) || !Number.isSafeInteger(value[name]) || value[name] < min || value[name] > max)
      return null;
  }
  if (scope === "deploy" && value.largePerMinute > value.downloadPerMinute) return null;
  return value;
}

export function workerPolicy(policy, service) {
  return JSON.stringify(Object.fromEntries(fields[service].map((name) => [name, policy[name]])));
}
