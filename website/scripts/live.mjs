import { setTimeout as delay } from "node:timers/promises";

/**
 * Runs `check` until it passes. A deployment takes effect a while after
 * Wrangler reports it, usually within seconds but at times after more than
 * 20, and until then the public address answers with the version before it.
 * Gives up with the last error once `patience` is used up, or at once with
 * one that `final` says waiting cannot change.
 */
export async function untilLive(
  check,
  { patience = 180000, final = () => false, wait = delay, now = Date.now, report = console.log } = {},
) {
  const end = now() + patience;
  for (let attempt = 1; ; attempt++) {
    try {
      return await check();
    } catch (error) {
      const pause = Math.min(10000, 2000 * attempt);
      if (final(error) || now() + pause > end) throw error;
      report(`Not live yet, checking again in ${pause / 1000} s: ${error.message.replace(/\s+/g, " ").slice(0, 200)}`);
      await wait(pause);
    }
  }
}
