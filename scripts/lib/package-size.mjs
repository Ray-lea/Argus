// The sizes of a packaged program and its installer against the committed
// budget (packaging/size-budget.json). A growth nobody meant once reached
// users unnoticed: 0.9.0 was 21 MB larger than 0.8.0.
import { t } from "./console-language.mjs";
import { peSections } from "./pe-imports.mjs";

/** How far over the budget a size may be before the build warns. */
export const TOLERANCE = 0.05;

const count = (bytes) => bytes.toLocaleString("en-US");

/**
 * `{ table, warnings }` for a program (its bytes) and an installer (its size)
 * with the budget `{ program, installer }` of the architecture: a Markdown
 * table of the sizes and of the program's sections, and a line for each size
 * over the budget by more than `TOLERANCE`.
 */
export function sizeReport(arch, program, installer, budget) {
  const rows = [];
  const warnings = [];
  for (const [name, bytes, limit] of [
    [t("程序", "Program"), program.length, budget.program],
    [t("安装包", "Installer"), installer, budget.installer],
  ]) {
    const over = bytes / limit - 1;
    const change = `${(over * 100).toFixed(1)}%`;
    rows.push(`| ${name} | ${count(bytes)} | ${count(limit)} | ${over < 0 ? "" : "+"}${change} |`);
    if (bytes > limit * (1 + TOLERANCE))
      warnings.push(
        t(
          `${name}（${arch}）为 ${count(bytes)} 字节，超出体积预算 ${change}。如属预期，更新 packaging/size-budget.json。`,
          `${name} (${arch}) is ${count(bytes)} bytes, ${change} over its size budget. If that is intended, update packaging/size-budget.json.`,
        ),
      );
  }
  for (const { name, size } of peSections(program)) rows.push(`| \`${name}\` | ${count(size)} | | |`);
  const table = [
    t(`| ${arch} | 字节 | 预算 | 相对预算 |`, `| ${arch} | Bytes | Budget | Against budget |`),
    "| --- | ---: | ---: | ---: |",
    ...rows,
  ].join("\n");
  return { table, warnings };
}
