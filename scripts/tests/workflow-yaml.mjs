// Reads the workflows for the tests that hold them to a shape. Node has no
// YAML parser and the script tests use no npm package: these read what the
// workflows of this repository use of it.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";

const directory = new URL("../../.github/workflows/", import.meta.url);

/** The text of every workflow, by file name. */
export const workflows = new Map(
  readdirSync(directory)
    .filter((name) => /\.ya?ml$/.test(name))
    .sort()
    .map((name) => [name, readFileSync(new URL(name, directory), "utf8")]),
);

/**
 * A job's steps in `yamlText`, read by how deep YAML nests each line rather than
 * at fixed columns: each step's name, its text without comments, whether it runs
 * an action, and the lines of its `run` script.
 */
export function stepsOf(yamlText, job) {
  const lines = yamlText.split(/\r?\n/);
  const depth = (i) => lines[i].length - lines[i].trimStart().length;
  const text = (i) => lines[i].trim();
  const block = (at, inside) => {
    const found = [];
    for (let i = at + 1; i < lines.length; i++) {
      if (!text(i) || text(i).startsWith("#")) continue;
      if (!inside(i)) break;
      found.push(i);
    }
    return found;
  };
  const child = (at, name) => {
    const nested = block(at, (i) => depth(i) > depth(at));
    const level = Math.min(...nested.map(depth));
    const found = nested.find((i) => depth(i) === level && new RegExp(`^${name}:(\\s|$)`).test(text(i)));
    assert(found !== undefined, `workflow has no ${name}`);
    return found;
  };
  const list = child(child(lines.findIndex((line) => /^jobs:(\s|$)/.test(line)), job), "steps");
  const level = depth(block(list, () => true)[0]);
  const items = block(list, (i) => depth(i) > level || (depth(i) === level && text(i).startsWith("-")));
  const starts = items.filter((i) => depth(i) === level);
  return starts.map((start, n) => {
    const own = items.filter((i) => i >= start && (n + 1 === starts.length || i < starts[n + 1]));
    const dash = /^-\s*/.exec(text(start))[0];
    const keyed = level + dash.length;
    const entries = own.map((i) => (i === start ? [keyed, text(i).slice(dash.length)] : [depth(i), text(i)]));
    const field = (name) => entries.find(([at, line]) => at === keyed && line.startsWith(`${name}:`));
    const value = (entry) => entry[1].replace(/^[\w-]+:\s*/, "");
    let run = [];
    const script = field("run");
    if (script && /^[|>][-+\d]*(\s+#.*)?$/.test(value(script))) {
      const rest = entries.slice(entries.indexOf(script) + 1);
      const end = rest.findIndex(([at]) => at <= keyed);
      run = (end < 0 ? rest : rest.slice(0, end)).map(([, line]) => line);
    } else if (script) {
      run = [value(script).replace(/^(['"])(.*)\1$/, "$2")];
    }
    return {
      name: field("name") ? value(field("name")) : "",
      text: own.map((i) => lines[i]).join("\n"),
      action: Boolean(field("uses")),
      run,
    };
  });
}

export function jobsOf(yamlText) {
  const lines = yamlText.split(/\r?\n/);
  const depth = (i) => lines[i].length - lines[i].trimStart().length;
  const text = (i) => lines[i].trim();
  const jobsAt = lines.findIndex((line) => /^jobs:(\s|$)/.test(line));
  assert(jobsAt >= 0, "workflow has no jobs:");
  const nested = [];
  for (let i = jobsAt + 1; i < lines.length; i++) {
    if (!text(i) || text(i).startsWith("#")) continue;
    if (depth(i) <= depth(jobsAt)) break;
    nested.push(i);
  }
  const jobDepth = Math.min(...nested.map(depth));
  return nested
    .filter((i) => depth(i) === jobDepth && /^[\w-]+:(\s|$)/.test(text(i)))
    .map((i) => ({ name: text(i).replace(/:.*$/, ""), line: i }));
}

export function triggersOf(yamlText) {
  const lines = yamlText.split(/\r?\n/);
  const depth = (i) => lines[i].length - lines[i].trimStart().length;
  const text = (i) => lines[i].trim();
  const onAt = lines.findIndex((line) => /^on:(\s|$)/.test(line));
  assert(onAt >= 0, "workflow has no on:");
  const inline = text(onAt).replace(/^on:\s*/, "");
  if (inline) {
    return inline
      .replace(/^\[|\]$/g, "")
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
  }
  const nested = [];
  for (let i = onAt + 1; i < lines.length; i++) {
    if (!text(i) || text(i).startsWith("#")) continue;
    if (depth(i) <= depth(onAt)) break;
    nested.push(i);
  }
  const triggerDepth = Math.min(...nested.map(depth));
  return nested
    .filter((i) => depth(i) === triggerDepth && /^[\w-]+:(\s|$)/.test(text(i)))
    .map((i) => text(i).replace(/:.*$/, ""));
}
