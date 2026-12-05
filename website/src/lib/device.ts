// What the visitor's device runs, for the download buttons: Argus is built for
// Windows on x64 and ARM64. Chromium browsers report the architecture; other
// browsers on Windows get the x64 build, which Windows on ARM also runs.
export type Device = "x64" | "arm64" | "other";

type AgentData = {
  platform: string;
  getHighEntropyValues(hints: string[]): Promise<{ architecture?: string; bitness?: string }>;
};

let found: Promise<Device> | undefined;

export function detectDevice(): Promise<Device> {
  found ??= (async (): Promise<Device> => {
    const data = (navigator as Navigator & { userAgentData?: AgentData }).userAgentData;
    const windows = data?.platform ? data.platform === "Windows" : /Windows NT/.test(navigator.userAgent);
    if (!windows) return "other";
    if (!data) return "x64";
    try {
      const { architecture, bitness } = await data.getHighEntropyValues(["architecture", "bitness"]);
      return architecture === "arm" && bitness === "64" ? "arm64" : "x64";
    } catch {
      return "x64";
    }
  })();
  return found;
}
