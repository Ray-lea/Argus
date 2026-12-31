// Read only exact SMBIOS aliases and unconditional, known wiring patterns.
// A case sharing another case's wiring does not inherit its chip ID.
import { t } from "./console-language.mjs";

function aliases(source) {
  const result = new Map();
  const cases = /((?:[ \t]*case var _ when name\.Equals\("[^"]+", StringComparison\.OrdinalIgnoreCase\):\s*)+)return Model\.(\w+);/g;
  for (const [, names, key] of source.matchAll(cases)) {
    const list = result.get(key) ?? [];
    for (const [, name] of names.matchAll(/name\.Equals\("([^"]+)"/g)) list.push(name);
    result.set(key, list);
  }
  return result;
}

// The two reports identify an exact product, not every alias of its enum.
const reported = new Map([
  ["B450M S2H", "IT8686E"], // Ray-lea/Argus#1128
  ["B550M AORUS ELITE", "IT8689E"], // Ray-lea/Argus#1145
]);

function layout(body) {
  const rails = new Map();
  const sensors = new Map();
  for (const line of body.split(/\r?\n/)) {
    const entry = line.trim();
    if (!entry || entry.startsWith("//")) continue;
    // Only the leading voltage and temperature declarations are used.
    // Reject a condition before them, even if one branch happens to match.
    if (/^[fc]\.Add\(/.test(entry)) break;
    const voltage = /^v\.Add\(new Voltage\("([^"]+)", (\d+)(.*?)\)\);$/.exec(entry);
    const temp = /^t\.Add\(new Temperature\("([^"]+)", (\d+)\)\);$/.exec(entry);
    if (voltage) {
      const [, name, input, args] = voltage;
      if (rails.has(input)) return;
      rails.set(input, [name, ...args.replace(/[fF]/g, "").split(",").slice(1).map((x) => x.trim())].join("/"));
    } else if (temp) {
      if (sensors.has(temp[2])) return;
      sensors.set(temp[2], temp[1]);
    } else {
      return;
    }
  }
  if (!["+12V/5/1", "+12V/10/2"].includes(rails.get("2"))) return;
  if (!["+5V/1.5/1", "+5V/15/10"].includes(rails.get("3"))) return;
  if (!["+3V Standby/1/1", "+3V Standby/10/10"].includes(rails.get("7"))) return;
  const divider = new Map([
    ["+3.3V/6.49/10", "6.49/10"],
    ["+3.3V/6.5/10", "6.5/10"],
    ["+3.3V/0.65/1", "6.5/10"],
    ["+3.3V/29.4/45.3", "29.4/45.3"],
  ]).get(rails.get("1"));
  if (!divider || !["System", "System #1"].includes(sensors.get("0"))) return;
  for (const [vrm, chipset] of [[4, 1], [4, 5], [1, 4]]) {
    if (sensors.get(String(vrm)) === "VRM MOS" && ["PCH", "Chipset"].includes(sensors.get(String(chipset)))) {
      return { divider, vrm, chipset };
    }
  }
}

export function boardGroups(identification, hardware) {
  const products = aliases(identification);
  const section = /void GetIteConfigurationsB\([\s\S]*?case Manufacturer\.Gigabyte:\s*switch \(model\)\s*\{([\s\S]*?)\bdefault:/.exec(hardware)?.[1];
  if (!section) throw new Error(t("找不到技嘉 ITE 接线表", "Gigabyte ITE table not found"));
  const profiles = new Map();
  const seen = new Set();
  for (const block of section.split(/\bbreak;/)) {
    const rows = block.trim().split(/\r?\n/);
    const boards = [];
    while (rows[0]?.trim().startsWith("case Model.")) {
      const match = /^case Model\.(\w+):(?:\s*\/\/\s*(?:ITE )?(IT(?:8686|8688|8689|8696)E))?$/.exec(rows.shift().trim());
      if (match) boards.push(match.slice(1));
    }
    const wiring = layout(rows.join("\n"));
    if (!wiring) continue;
    for (const [key, annotated] of boards) {
      const names = products.get(key);
      if (!names && annotated) throw new Error(t("缺少主板型号", "Missing model name") + " " + key);
      for (const model of names ?? []) {
        const observed = reported.get(model);
        if (observed && annotated && observed !== annotated) throw new Error(t("芯片 ID 不一致", "Chip ID mismatch") + " " + model);
        const chip = annotated ?? observed;
        if (!chip) continue;
        if (seen.has(model.toUpperCase())) throw new Error(t("主板型号重复", "Duplicate board") + " " + model);
        seen.add(model.toUpperCase());
        const id = JSON.stringify([chip, wiring]);
        if (!profiles.has(id)) profiles.set(id, { chip, ...wiring, models: [] });
        profiles.get(id).models.push(model);
      }
    }
  }
  if (!profiles.size) throw new Error(t("未识别出已知接线", "No known wiring found"));
  return [...profiles.keys()].sort().map((key) => {
    const profile = profiles.get(key);
    profile.models.sort();
    return profile;
  });
}

export function differences(before, after) {
  const index = (groups) => new Map(groups.flatMap(({ models, chip, divider, vrm, chipset }) =>
    models.map((name) => [name, [chip, divider, vrm, chipset].join(" ")])));
  const a = index(before);
  const b = index(after);
  return [...new Set([...a.keys(), ...b.keys()])].sort().filter((name) => a.get(name) !== b.get(name))
    .map((name) => [name, a.get(name) ?? "-", b.get(name) ?? "-"]);
}
