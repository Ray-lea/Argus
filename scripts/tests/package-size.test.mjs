import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { sizeReport } from "../lib/package-size.mjs";
import { WINDOWS_TARGETS } from "../lib/windows-target.mjs";

/** A PE32+ header with two sections in a file of `size` bytes. */
function program(size) {
  const pe = Buffer.alloc(size);
  pe.writeUInt16LE(0x5a4d, 0);
  pe.writeUInt32LE(0x80, 0x3c);
  pe.writeUInt32LE(0x4550, 0x80);
  pe.writeUInt16LE(2, 0x86);
  pe.writeUInt16LE(0xf0, 0x94);
  pe.writeUInt16LE(0x20b, 0x98);
  for (const [i, [name, stored]] of [[".text", 0x1200], [".rdata", 0x400]].entries()) {
    const at = 0x98 + 0xf0 + i * 40;
    pe.write(name, at, "latin1");
    pe.writeUInt32LE(stored, at + 16);
  }
  return pe;
}

test("sizes are listed with the program's sections and warned about over 5 %", () => {
  const within = sizeReport("x64", program(10_500), 2_000, { program: 10_000, installer: 2_100 });
  assert.deepEqual(within.warnings, []);
  assert.match(within.table, /\| 10,500 \| 10,000 \| \+5\.0% \|/);
  assert.match(within.table, /\| 2,000 \| 2,100 \| -4\.8% \|/);
  assert.match(within.table, /\| `\.text` \| 4,608 \|/);
  assert.match(within.table, /\| `\.rdata` \| 1,024 \|/);

  const over = sizeReport("arm64", program(10_501), 3_000, { program: 10_000, installer: 2_000 });
  assert.equal(over.warnings.length, 2);
  assert.match(over.warnings[0], /arm64.*10,501/);
  assert.match(over.warnings[1], / 50\.0%/);
});

test("the budget covers every architecture that is packaged", () => {
  const budget = JSON.parse(readFileSync(new URL("../../packaging/size-budget.json", import.meta.url), "utf8"));
  assert.deepEqual(Object.keys(budget).sort(), Object.keys(WINDOWS_TARGETS).sort());
  for (const { program, installer } of Object.values(budget)) assert.ok(program > installer && installer > 0);
});
