// A phase ends at its original deadline even when a control needs an acknowledgement.
export async function repeatUntil(controls, until, dispatch, sleep, now = () => performance.now()) {
  for (let index = 0; now() < until; index++) {
    const control = controls[index % controls.length];
    const next = Math.min(until, now() + (control.waitMs ?? 100));
    await dispatch(control);
    const remaining = next - now();
    if (remaining > 0) await sleep(Math.ceil(remaining));
    // A timer can resume just before the deadline. Never start another
    // operation when this wait was scheduled to cover the rest of the phase.
    if (next === until) break;
  }
}

export async function waitForLayout(events, cursor, label, exited, sleep) {
  const deadline = performance.now() + 10000;
  while (true) {
    while (cursor < events.length) {
      const event = events[cursor++];
      if (event.event === "ui-layout" && event.label === label) return true;
    }
    if (exited() || performance.now() >= deadline) return false;
    await sleep(25);
  }
}
