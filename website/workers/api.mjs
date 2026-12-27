import { prunePackages, site } from "./catalog.mjs";
import { checked, inspectSite, readBounded } from "./probe.mjs";
import { nearLimit, throttle } from "./limits.mjs";

const repo = "https://api.github.com/repos/Ray-lea/Argus";
const number = (n) => {
  if (!Number.isSafeInteger(n) || n < 0) throw Error("Invalid counter");
  return n;
};

async function github(env, path, request) {
  const headers = { Accept: "application/vnd.github+json" };
  if (env.GITHUB_READ_TOKEN) headers.Authorization = "Bearer " + env.GITHUB_READ_TOKEN;
  const r = await checked(repo + path, { headers }, request);
  return {
    data: JSON.parse(await readBounded(r, 8 * 1024 * 1024)),
    more: /rel="next"/.test(r.headers.get("link") ?? ""),
  };
}

async function releaseCounts(env, request) {
  let downloads = 0,
    releases = 0;
  for (let page = 1; page <= 50; page++) {
    const { data, more } = await github(env, "/releases?per_page=20&page=" + page, request);
    if (!Array.isArray(data) || !data.length) throw Error("Missing releases");
    for (const r of data) {
      if (r.draft) continue;
      if (!r.prerelease) releases++;
      for (const a of r.assets) if (a.name.endsWith(".exe")) downloads += number(a.download_count);
    }
    if (!more) return { downloads, releases };
  }
  throw Error("Incomplete pagination");
}

export async function refresh(env, previous, now, request = fetch) {
  const stats = { ...previous };
  const failures = [];
  const due = (at, minutes) => !at || now - Date.parse(at) >= minutes * 60000;
  const at = new Date(now).toISOString();
  try {
    const { data } = await github(env, "", request);
    Object.assign(stats, {
      stars: number(data.stargazers_count),
      forks: number(data.forks_count),
      checked: at,
    });
  } catch {
    failures.push("GitHub repository");
  }
  if (due(stats.downloadsChecked, 15)) {
    try {
      Object.assign(stats, await releaseCounts(env, request), { downloadsChecked: at });
    } catch {
      failures.push("GitHub releases");
    }
  }
  if (due(stats.mirrorChecked, 60)) {
    try {
      const total = await env.COUNTS.prepare("SELECT coalesce(sum(total), 0) AS n FROM downloads").first("n");
      Object.assign(stats, { mirrorRequests: number(total), mirrorChecked: at });
    } catch {
      failures.push("Mirror counter");
    }
  }
  return { stats, failures };
}

// Never mark a notification as sent until the mail binding acknowledges it.
export async function transition(previous, issues, send) {
  const failures = issues.length ? (previous?.failures ?? 0) + 1 : 0;
  let notified = previous?.notified ?? false;
  if (failures >= 2 && !notified) {
    await send("Argus website check failed", issues.join("\n"));
    notified = true;
  } else if (!failures && notified) {
    await send("Argus website recovered", "All checks passed.");
    notified = false;
  }
  return { failures, notified };
}

const stateKey = "monitor/state.json";
export async function scheduled(event, env, request = fetch) {
  const now = event.scheduledTime;
  // A conditional write claims one tick even when Cron delivers it twice.
  const object = await env.FILES.get(stateKey);
  const prev = object ? await object.json() : {};
  if (prev.time >= now) return;
  const lease = await env.FILES.put(stateKey, JSON.stringify({ ...prev, time: now }), {
    onlyIf: object ? { etagMatches: object.etag } : { etagDoesNotMatch: "*" },
  });
  if (!lease) return;
  let result;
  try {
    result = await inspectSite(request);
  } catch {
    result = { issues: ["Download catalog"] };
  }
  const { catalog, issues } = result;
  const { stats, failures } = await refresh(env, prev.stats ?? env.BASELINE, now, request);
  if (catalog) Object.assign(stats, { version: catalog.stable, beta: catalog.beta });
  if (!issues.length) {
    try {
      await prunePackages(env.FILES, catalog, now);
    } catch {
      issues.push("Mirror cleanup");
    }
  }
  issues.push(...failures);
  try {
    if (await nearLimit(env.COUNTS)) issues.push("R2 daily read budget at 80% or higher");
  } catch {
    issues.push("R2 read budget unavailable");
  }
  const snapshot = { ...stats, health: { ok: !issues.length, checked: new Date(now).toISOString() } };
  try {
    await env.STATS.put("project", JSON.stringify(snapshot));
  } catch {
    issues.push("API snapshot");
  }
  const alert = await transition(prev, issues, async (subject, text) => {
    if (!env.ALERT_TO) throw Error("Missing mail destination");
    const safe = text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
    await env.MAIL.send({
      from: "monitor@argustask.com",
      to: env.ALERT_TO,
      subject,
      text,
      html: "<pre>" + safe + "</pre>",
    });
  });
  await env.FILES.put(stateKey, JSON.stringify({ time: now, stats, ...alert }), {
    onlyIf: { etagMatches: lease.etag },
  });
  if (issues.length) console.warn({ event: "website-check", issues });
}

export async function project(request, env) {
  if (new URL(request.url).pathname !== "/v1/project") return new Response(null, { status: 404 });
  if (!["GET", "HEAD"].includes(request.method))
    return new Response(null, { status: 405, headers: { Allow: "GET, HEAD" } });
  const limited = await throttle(request, env.REQUESTS);
  if (limited) return limited;
  const snapshot = await env.STATS.get("project", "json").catch(() => null);
  const data = { ...env.BASELINE, ...snapshot, version: env.BASELINE.version, beta: env.BASELINE.beta };
  return new Response(request.method === "HEAD" ? null : JSON.stringify(data), {
    headers: {
      "Content-Type": "application/json; charset=utf-8",
      "Access-Control-Allow-Origin": site,
      "Cache-Control": "public, max-age=60, stale-if-error=3600",
      "X-Content-Type-Options": "nosniff",
    },
  });
}

export default {
  fetch: project,
  scheduled(event, env) {
    return scheduled(event, env);
  },
};
