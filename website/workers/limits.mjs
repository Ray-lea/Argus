// Each miss must reserve capacity before any R2 read (including HEAD and cache fill).
export async function reserveReads(db, units, dailyReads) {
  if (!Number.isSafeInteger(dailyReads) || !Number.isSafeInteger(units) || units < 1 || units > dailyReads)
    return false;
  try {
    const row = await db
      .prepare(
        "INSERT INTO r2_reads (day, used) VALUES (date('now'), ?) " +
          "ON CONFLICT(day) DO UPDATE SET used = used + excluded.used " +
          "WHERE used + excluded.used <= ? RETURNING used",
      )
      .bind(units, dailyReads)
      .first();
    return !!row && row.used > 0 && row.used <= dailyReads;
  } catch {
    // Keep the published upstream reachable when the budget database is unavailable.
    return false;
  }
}

export async function nearLimit(db, { dailyReads, warningPercent }) {
  const row = await db.prepare("SELECT used FROM r2_reads WHERE day = date('now')").first();
  return (row?.used ?? 0) * 100 >= dailyReads * warningPercent;
}

// Cloudflare supplies this header. Never persist addresses or use a caller-selected key.
export function clientKey(request) {
  const ip = request.headers.get("CF-Connecting-IP") || "unknown";
  if (!ip.includes(":")) return ip;
  const [head, tail] = ip.split("::");
  const left = head ? head.split(":") : [];
  const right = tail ? tail.split(":") : [];
  return [...left, ...Array(Math.max(0, 8 - left.length - right.length)).fill("0"), ...right]
    .slice(0, 4)
    .map((part) => parseInt(part, 16).toString(16))
    .join(":");
}

export async function throttle(request, limiter) {
  const result = await limiter.limit({ key: clientKey(request) });
  if (!result.success)
    return new Response(null, {
      status: 429,
      headers: { "Retry-After": "60", "Cache-Control": "no-store" },
    });
}
