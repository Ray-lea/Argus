export type Limits = { high: number; critical: number; highOn: boolean; criticalOn: boolean; hold: number };
export type Level = false | "high" | "critical";

// The simulated machine offers these readings (components/thresholds.rs).
const optional: Record<string, [number, number]> = {
  clock: [4.5, 5.2], power: [65, 85], gpuClock: [2.2, 2.6], gpuPower: [80, 100],
  gpuFan: [2500, 3200], disk: [50, 200], net: [5, 20],
};
export function defaults(id: string): Limits {
  const [high, critical] = optional[id] ?? (id === "battery" ? [20, 10] : [id === "diskTemp" ? 70 : 80, 95]);
  return { high, critical, highOn: !optional[id], criticalOn: false, hold: 0 };
}
export const units: Record<string, [string, number]> = {
  temp: ["°C", 150], gpuTemp: ["°C", 150], diskTemp: ["°C", 150],
  clock: ["GHz", 20], gpuClock: ["GHz", 20], power: ["W", 2000], gpuPower: ["W", 2000],
  gpuFan: ["RPM", 20000], disk: ["MB/s", 1000000], net: ["MB/s", 1000000],
};

// Evaluate the simulated sample history, so a paused demo keeps its level.
export function level(id: string, limit: Limits, tick: number, read: (tick: number) => number): Level {
  const past = (value: number, bound: number) => id === "battery" ? value <= bound : value >= bound;
  let high = limit.highOn, critical = limit.criticalOn;
  for (let i = 0; i <= limit.hold && (high || critical); i++) {
    const value = read(tick - i);
    high = high && past(value, limit.high);
    critical = critical && past(value, limit.critical);
  }
  return critical ? "critical" : high && "high";
}
