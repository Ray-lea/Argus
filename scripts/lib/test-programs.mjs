// The test programs `cargo test --no-run` built, for the scripts that run them
// without cargo: scripts/live-tests.mjs and scripts/fuzz.mjs.
import { dirname } from "node:path";

/** The test programs in cargo's messages: package, target, executable, and the package's folder. */
export function builtPrograms(messages) {
  const programs = [];
  for (const line of messages.split(/\r?\n/)) {
    if (!line.startsWith("{")) continue;
    const message = JSON.parse(line);
    if (message.reason !== "compiler-artifact" || !message.executable || !message.profile.test) continue;
    // path+file:///D:/argus/crates/argus-core#0.9.2, or …/src-gpui#argus@0.9.2 when the folder has another name.
    const [, folder, name] = /([^/#]+)#(?:(.+)@)?[^@]*$/.exec(message.package_id);
    programs.push({
      package: name ?? folder,
      target: message.target.kind.includes("test") ? message.target.name : "lib",
      executable: message.executable,
      folder: dirname(message.manifest_path),
    });
  }
  return programs;
}
