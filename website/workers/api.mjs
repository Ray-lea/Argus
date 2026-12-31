import { prunePackages, site } from "./catalog.mjs";
import { inspectSite, readBounded } from "./probe.mjs";
import { nearLimit, throttle } from "./limits.mjs";
import { parsePolicy } from "./policy.mjs";

const repo = "https://api.github.com/repos/Ray-lea/Argus";
const number = (n) => {
  if (!Number.isSafeInteger(n) || n < 0) throw Error("Invalid counter");
  return n;
};

function numeric(headers, name) {
  const value = headers.get(name);
  return /^\d{1,12}$/.test(value ?? "") ? Number(value) : null;
}

// Both endpoints share GitHub's core quota. Keep the reset time and validators
// in the private monitor object only. A new auth mode has its own quota.
function github(env, request, now, previous) {
  const token = env.GITHUB_READ_TOKEN?.trim();
  const authenticated = !!token;
  const state = { authenticated };
  if (previous?.authenticated === authenticated) {
    if (previous.retryAt > now) state.retryAt = previous.retryAt;
    if (previous.etag) state.etag = previous.etag;
  }
  async function get(page = 0) {
    const resource = page ? "releases" : "repository";
    if (state.retryAt > now) throw Error("GitHub rate limit");
    const headers = { Accept: "application/vnd.github+json", "User-Agent": "Argus release monitor" };
    if (token) headers.Authorization = "Bearer " + token;
    if (!page && state.etag) headers["If-None-Match"] = state.etag;
    const path = page ? "/releases?per_page=20&page=" + page : "";
    let response;
    try {
      response = await request(repo + path, {
        headers,
        redirect: "manual",
        signal: AbortSignal.timeout(15000),
      });
    } catch (error) {
      const reason = error?.name === "TimeoutError" ? "timeout" : "network";
      console.warn({ event: "github-refresh", resource, authenticated, reason });
      throw Error("GitHub request failed");
    }
    const { status, headers: h } = response;
    const remaining = numeric(h, "x-ratelimit-remaining");
    const reset = numeric(h, "x-ratelimit-reset");
    const retryAfter = numeric(h, "retry-after");
    if (remaining === 0 || status === 429 || (status === 403 && retryAfter !== null)) {
      state.retryAt = Math.max(
        now + 60000,
        remaining === 0 && reset ? reset * 1000 : 0,
        now + (retryAfter ?? 0) * 1000,
      );
    }
    const log = {
      event: "github-refresh",
      resource,
      authenticated,
      status,
      limit: numeric(h, "x-ratelimit-limit"),
      remaining,
      reset,
      retryAfter,
    };
    if (status === 304 && headers["If-None-Match"]) {
      console.log(log);
      return { unchanged: true };
    }
    if (status !== 200) {
      console.warn(log);
      await response.body?.cancel();
      throw Error("GitHub HTTP " + status);
    }
    try {
      const data = JSON.parse(await readBounded(response, 8 * 1024 * 1024));
      console.log(log);
      return { data, more: /rel="next"/.test(h.get("link") ?? ""), etag: h.get("etag") };
    } catch {
      console.warn({ ...log, reason: "body" });
      throw Error("Invalid GitHub response");
    }
  }
  return { get, state };
}

async function releaseCounts(client) {
  let downloads = 0,
    releases = 0;
  for (let page = 1; page <= 50; page++) {
    const { data, more } = await client.get(page);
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

// A deployment has its own authenticated GitHub snapshot. Prefer newer
// observations independently, without advancing the scheduled health check.
function newest(previous, baseline) {
  const stats = { ...previous };
  const time = Date.parse(baseline?.checked);
  for (const [key, first, second] of [
    ["checked", "stars", "forks"],
    ["downloadsChecked", "downloads", "releases"],
  ]) {
    if (
      time > (Date.parse(stats[key]) || 0) &&
      [first, second].every((k) => Number.isSafeInteger(baseline[k]) && baseline[k] >= 0)
    ) {
      stats[first] = baseline[first];
      stats[second] = baseline[second];
      stats[key] = baseline.checked;
    }
  }
  return stats;
}

export async function refresh(env, previous, now, request = fetch, quota) {
  const stats = newest(previous, env.BASELINE);
  const client = github(env, request, now, quota);
  if (
    stats.checked !== previous?.checked ||
    !Number.isSafeInteger(stats.stars) ||
    !Number.isSafeInteger(stats.forks)
  )
    delete client.state.etag;
  const failures = [];
  const due = (at, minutes) => !at || now - Date.parse(at) >= minutes * 60000;
  const at = new Date(now).toISOString();
  try {
    const { data, unchanged, etag } = await client.get();
    if (!unchanged) {
      Object.assign(stats, { stars: number(data.stargazers_count), forks: number(data.forks_count) });
      client.state.etag = etag;
    }
    stats.checked = at;
  } catch {
    failures.push("GitHub repository");
  }
  if (due(stats.downloadsChecked, 15) || (client.state.authenticated && !quota?.authenticated)) {
    try {
      Object.assign(stats, await releaseCounts(client), { downloadsChecked: at });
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
  return { stats, failures, quota: client.state };
}

// Never mark a notification as sent until the mail binding acknowledges it.
export async function transition(previous, issues, alertFailures, send) {
  const failures = issues.length ? (previous?.failures ?? 0) + 1 : 0;
  let notified = previous?.notified ?? false;
  if (failures >= alertFailures && !notified) {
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
  const { stats, failures, quota } = await refresh(env, prev.stats, now, request, prev.quota);
  if (catalog) Object.assign(stats, { version: catalog.stable, beta: catalog.beta });
  if (!issues.length) {
    try {
      await prunePackages(env.FILES, catalog, now);
    } catch {
      issues.push("Mirror cleanup");
    }
  }
  issues.push(...failures);
  const policy = parsePolicy(env.EDGE_LIMITS, "api");
  try {
    if (!policy) issues.push("Invalid edge policy");
    else if (await nearLimit(env.COUNTS, policy)) issues.push("R2 daily read warning threshold reached");
  } catch {
    issues.push("R2 read budget unavailable");
  }
  const snapshot = { ...stats, health: { ok: !issues.length, checked: new Date(now).toISOString() } };
  try {
    await env.STATS.put("project", JSON.stringify(snapshot));
  } catch {
    issues.push("API snapshot");
  }
  const alert = await transition(prev, issues, policy?.alertFailures ?? 1, async (subject, text) => {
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
  await env.FILES.put(stateKey, JSON.stringify({ time: now, stats, quota, ...alert }), {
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
  const data = {
    ...env.BASELINE,
    ...newest(snapshot, env.BASELINE),
    version: env.BASELINE.version,
    beta: env.BASELINE.beta,
  };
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
