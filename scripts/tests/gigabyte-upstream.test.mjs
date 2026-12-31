import assert from "node:assert/strict";
import test from "node:test";
import { boardGroups, differences } from "../lib/gigabyte-upstream.mjs";

const identity = (product, key) =>
  `case var _ when name.Equals("${product}", StringComparison.OrdinalIgnoreCase):\nreturn Model.${key};`;
const names = [identity("Test 1", "A"), identity("Test 2", "B"), identity("B450M S2H", "C")].join("\n");
const hardware = (rows) => `void GetIteConfigurationsB() {
    case Manufacturer.Gigabyte:
    switch (model) {
    ${rows}
    default:
    case Model.B: // IT8688E
    }
}`;
const rails = `v.Add(new Voltage("+3.3V", 1, 6.49f, 10));
v.Add(new Voltage("+12V", 2, 5f, 1));
v.Add(new Voltage("+5V", 3, 1.5F, 1));
v.Add(new Voltage("+3V Standby", 7, 10, 10));
t.Add(new Temperature("System #1", 0));
t.Add(new Temperature("VRM MOS", 4));
t.Add(new Temperature("Chipset", 5));
break;`;
const first = "case Model.A: // ITE IT8689E\n";
const second = "case Model.B: // IT8688E\n";

test("model aliases share the bus chip only with their own explicitly identified case", () => {
  const aliases = 'case var _ when name.Equals("Test 1 V2", StringComparison.OrdinalIgnoreCase):\n';
  const table = boardGroups(aliases + names, hardware(first + "case Model.B:\ncase Model.C:\n" + rails));
  assert.deepEqual(table, [
    { chip: "IT8686E", divider: "6.49/10", vrm: 4, chipset: 5, models: ["B450M S2H"] },
    { chip: "IT8689E", divider: "6.49/10", vrm: 4, chipset: 5, models: ["Test 1", "Test 1 V2"] },
  ]);
});

test("unknown, conditional and overlapping layouts never inherit a nearby mapping", () => {
  for (const unsupported of [
    rails.replace("5f, 1", "4f, 1"),
    rails.replace("5f, 1", "5f, 1, 0.1f"),
    rails.replace("VRM MOS", "VSoC MOS"),
    rails.replace("Chipset", "External"),
    rails.replace("Chipset\", 5", "Chipset\", 4"),
    "if (revision)\n" + rails,
  ]) {
    const result = boardGroups(names, hardware(first + rails + second + unsupported));
    assert.deepEqual(result.map((g) => g.models), [["Test 1"]]);
  }
});

test("broken formats, duplicates and conflicting observations are errors", () => {
  assert.throws(() => boardGroups(names, ""));
  assert.throws(() => boardGroups("", hardware(first + rails)));
  assert.throws(() => boardGroups(names, hardware(first + rails + first + rails)));
  assert.throws(() => boardGroups(names, hardware("case Model.C: // IT8689E\n" + rails)));
  assert.throws(() => boardGroups(names, hardware(first + rails.replace("6.49", "7.9"))));
});

test("report additions, deletions and rewired models independently of group order", () => {
  const old = boardGroups(names, hardware(first + rails));
  const both = boardGroups(names, hardware(first + second + rails));
  assert.deepEqual(differences(both, [...both].reverse()), []);
  assert.deepEqual(differences(old, both), [["Test 2", "-", "IT8688E 6.49/10 4 5"]]);
  const changed = boardGroups(names, hardware(first + rails.replace("6.49", "6.5")));
  assert.deepEqual(differences(both, changed), [
    ["Test 1", "IT8689E 6.49/10 4 5", "IT8689E 6.5/10 4 5"],
    ["Test 2", "IT8688E 6.49/10 4 5", "-"],
  ]);
});
