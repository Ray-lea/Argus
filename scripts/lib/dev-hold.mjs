// A hold on the development script's rebuilds (scripts/desktop.mjs): while an
// edit spans several files, the sources in between may not compile or may
// show half a change, and each save would otherwise restart the running
// development instance. The hold is a small file with an expiry, so one that
// is forgotten ends by itself.
import { mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

/** Where the hold of a checkout lives, relative to its root. */
export const HOLD = "target/native-dev/hold.json";
export const DEFAULT_MINUTES = 20;
export const MAX_MINUTES = 120;

/** The hold in force at `now`, as `{ until, reason }`, or null: no file, an expired or an unreadable one. */
export function readHold(path, now = Date.now()) {
  let hold;
  try {
    hold = JSON.parse(readFileSync(path, "utf8"));
  } catch {
    return null;
  }
  if (!Number.isFinite(hold?.until) || hold.until <= now || hold.until > now + MAX_MINUTES * 60000) return null;
  return { until: hold.until, reason: typeof hold.reason === "string" ? hold.reason : "" };
}

/** Puts `from` in place of `to`, which Windows refuses for the moment that the development script has `to` open. */
function replace(from, to) {
  for (let left = 100; ; left--) {
    try {
      return renameSync(from, to);
    } catch (error) {
      if (left === 0 || !["EPERM", "EACCES", "EBUSY"].includes(error.code)) throw error;
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 10);
    }
  }
}

/**
 * Starts or extends the hold for `minutes` from `now`; returns it. The file is
 * replaced as a whole: the development script reads it every second, and one
 * half written would say that the hold had ended.
 */
export function writeHold(path, minutes = DEFAULT_MINUTES, reason = "", now = Date.now()) {
  if (!Number.isFinite(minutes) || minutes <= 0 || minutes > MAX_MINUTES) throw new Error(`a hold lasts up to ${MAX_MINUTES} minutes`);
  const hold = { until: Math.round(now + minutes * 60000), reason };
  mkdirSync(dirname(path), { recursive: true });
  const staged = `${path}.${process.pid}.tmp`;
  writeFileSync(staged, `${JSON.stringify(hold)}\n`);
  try {
    replace(staged, path);
  } catch (error) {
    rmSync(staged, { force: true });
    throw error;
  }
  return hold;
}

/** Ends the hold; true when there was one in force. */
export function clearHold(path, now = Date.now()) {
  const held = readHold(path, now) !== null;
  rmSync(path, { force: true });
  return held;
}

/**
 * What the watcher does with a source change: `changed()` builds at once
 * unless a hold is in force (`active()` returns it); then it reports the hold
 * once (`report(hold)`), looks every `poll` ms whether it has ended, and
 * builds a single time for everything that changed meanwhile
 * (`report(null)` first). `stop()` ends the waiting.
 */
export function holdGate({ active, build, report, poll = 1000 }) {
  let waiting = null;
  return {
    changed() {
      if (waiting) return;
      const hold = active();
      if (!hold) return void build();
      report(hold);
      waiting = setInterval(() => {
        if (active()) return;
        clearInterval(waiting);
        waiting = null;
        report(null);
        build();
      }, poll);
    },
    stop() {
      clearInterval(waiting);
      waiting = null;
    },
  };
}
