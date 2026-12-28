// The build loop of the development script (scripts/desktop.mjs): one build
// at a time, and one running instance, replaced once a build has succeeded.
// What builds, starts and reports is passed in, so that the order of the
// steps can be tested without a compiler or a window.

const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Whether `child` still runs. */
const running = (child) => child !== null && child.exitCode === null;

/**
 * - `compile()`: resolves to whether there is a build to start.
 * - `fingerprint()`: resolves to what tells one build from another.
 * - `prepare(hash)`: prepares a changed build before retiring the running one.
 * - `start()`: starts the build and returns its process.
 * - `ask(child)`: asks an instance to exit; `patience` waits of 50 ms follow.
 * - `changed()`: takes a change that arrived during a build, as the watcher
 *   does: through the hold (`holdGate`), not past it.
 * - `kept()`: the instance did not exit, so the new build was not started.
 * - `failed(error)`: a step threw, as when another cargo holds the program.
 */
export function buildLoop({ compile, fingerprint, prepare, start, ask, changed, kept, failed, sleep = pause, patience = 160 }) {
  let application = null,
    building = false,
    queued = false,
    closed = false,
    lastHash = "";
  async function stop() {
    // The instance running now: one started meanwhile was not asked to exit.
    const child = application;
    if (!running(child)) return true;
    ask(child);
    for (let n = 0; n < patience && running(child); n++) await sleep(50);
    return !running(child);
  }
  async function build() {
    if (closed) return;
    if (building) {
      queued = true;
      return;
    }
    building = true;
    try {
      if (!(await compile()) || closed) return;
      const hash = await fingerprint();
      if (closed || (hash === lastHash && running(application))) return;
      if (prepare) await prepare(hash);
      if (closed) return;
      if (!(await stop())) {
        if (!closed) kept();
        return;
      }
      // Closed while the instance exited: nothing would end a new one in order.
      if (closed) return;
      application = start();
      lastHash = hash;
    } catch (error) {
      failed(error);
    } finally {
      building = false;
      if (queued && !closed) {
        queued = false;
        changed();
      }
    }
  }
  return {
    build,
    /** Starts nothing more and ends the instance; whether it has exited. */
    close() {
      closed = true;
      return stop();
    },
  };
}
