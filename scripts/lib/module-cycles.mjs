// Dependency cycles between the top-level modules of a Rust crate
// (scripts/module-cycles.mjs): which modules reach each other through
// `crate::` and `super::` paths, those through a name the crate root
// re-exports included, with test code left out. Read from the text with
// comments and literals blanked, not with a parser: enough to tell that
// `install` names `taskmgr` and `taskmgr` names `install`.
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";

/**
 * The crates whose module cycles are held to a baseline: source folder by
 * package folder. The tools are single-purpose programs and are left out
 * (the tests hold this list to Cargo.toml's members).
 */
export const CRATES = ["crates/argus-core", "crates/argus-service", "crates/argus-app", "crates/argus-view-logic", "crates/argus-gpui", "src-gpui", "crates/argus-update-signature", "crates/argus-plugin", "crates/argus-fuzz"];

const IDENT = /[A-Za-z0-9_]/;
const spaces = (text) => text.replace(/[^\n]/g, " ");

/**
 * `text` with comments and the contents of string and char literals replaced
 * by spaces, line breaks kept: what is left can be searched for braces and
 * paths, and an offset still gives the line.
 */
export function blank(text) {
  const out = [];
  let copied = 0;
  const drop = (from, to) => {
    out.push(text.slice(copied, from), spaces(text.slice(from, to)));
    copied = to;
  };
  const stop = /["'/]/g;
  let match;
  while ((match = stop.exec(text))) {
    const at = match.index;
    let next = at + 1;
    if (match[0] === "/") {
      if (text[at + 1] === "/") {
        next = text.indexOf("\n", at);
        if (next < 0) next = text.length;
        drop(at, next);
      } else if (text[at + 1] === "*") {
        // Block comments nest.
        let depth = 1;
        next = at + 2;
        while (next < text.length && depth) {
          if (text.startsWith("/*", next)) (depth++, (next += 2));
          else if (text.startsWith("*/", next)) (depth--, (next += 2));
          else next++;
        }
        drop(at, next);
      }
    } else if (match[0] === '"') {
      // r"…", r#"…"#, br"…": no escapes, closed by the quote and as many hashes.
      let hashes = 0;
      while (text[at - 1 - hashes] === "#") hashes++;
      const r = at - 1 - hashes;
      const prefixed = text[r] === "r" && (!IDENT.test(text[r - 1] ?? "") || (/[bc]/.test(text[r - 1]) && !IDENT.test(text[r - 2] ?? "")));
      let end;
      if (prefixed) {
        end = text.indexOf(`"${"#".repeat(hashes)}`, at + 1);
        if (end < 0) end = text.length;
      } else {
        end = at + 1;
        while (end < text.length && text[end] !== '"') end += text[end] === "\\" ? 2 : 1;
        end = Math.min(end, text.length);
      }
      drop(at + 1, end);
      next = end + 1;
    } else {
      // A char literal ('x', '\n', '\u{1F600}', an astral character) or a lifetime ('a).
      let end = -1;
      if (text[at + 1] === "\\") end = text.indexOf("'", at + 3);
      else if (text[at + 2] === "'") end = at + 2;
      else if (text[at + 3] === "'" && /[\uD800-\uDBFF]/.test(text[at + 1])) end = at + 3;
      if (end > 0) {
        drop(at + 1, end);
        next = end + 1;
      }
    }
    stop.lastIndex = next;
  }
  out.push(text.slice(copied));
  return out.join("");
}

/** The offset after the bracket closing the one at `open`, in blanked code. */
function closing(code, open) {
  const pairs = { "{": "}", "[": "]", "(": ")" };
  const close = pairs[code[open]];
  let depth = 0;
  for (let i = open; i < code.length; i++) {
    if (code[i] === code[open]) depth++;
    else if (code[i] === close && --depth === 0) return i + 1;
  }
  return code.length;
}

const ITEM = /^(?:pub(?:\([^)]*\))?\s+)?(?:(?:unsafe|async|const|extern(?:\s+"[^"]*")?)\s+)*(mod|fn|impl|use|const|static|struct|enum|union|type|trait|macro_rules!)\b/;

/** The parts of `list` between the commas outside its brackets. */
function members(list) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i <= list.length; i++) {
    if (list[i] === "(" || list[i] === "{") depth++;
    else if (list[i] === ")" || list[i] === "}") depth--;
    else if ((list[i] === "," && depth === 0) || i === list.length) {
      parts.push(list.slice(start, i).trim());
      start = i + 1;
    }
  }
  return parts.filter(Boolean);
}

/** Whether a `cfg` predicate holds in test builds only: `test`, or an `all(…)` with such a member. */
export function testOnly(predicate) {
  const text = predicate.trim();
  if (text === "test") return true;
  const all = /^all\s*\(([\s\S]*)\)$/.exec(text);
  return all ? members(all[1]).some(testOnly) : false;
}

/**
 * Blanked `code` without what only tests compile: every item under an
 * attribute such as `#[cfg(test)]` or `#[cfg(all(test, windows))]`.
 * `external` names the modules such an attribute declares in other files
 * (`#[cfg(test)] mod tests;`); a file that is test code throughout
 * (`#![cfg(test)]`) comes back empty.
 */
export function dropTests(code) {
  const external = [];
  const out = [];
  let copied = 0;
  const attribute = /#(!?)\[cfg\s*\(/g;
  let match;
  while ((match = attribute.exec(code))) {
    const open = match.index + match[0].length - 1;
    const close = closing(code, open);
    if (!testOnly(code.slice(open + 1, close - 1))) continue;
    if (match[1]) return { code: spaces(code), external: [] };
    // Past the attribute's `]` and the item's other attributes.
    let at = code.indexOf("]", close) + 1;
    for (;;) {
      while (/\s/.test(code[at] ?? "")) at++;
      if (!code.startsWith("#[", at)) break;
      at = closing(code, at + 1);
    }
    let end;
    const item = ITEM.exec(code.slice(at, at + 200));
    if (!item) {
      // A field, a variant, a statement: the rest of its line.
      end = code.indexOf("\n", at);
      if (end < 0) end = code.length;
    } else {
      // To the first `;` or through the first block, outside brackets
      // (`fn f(x: [u8; 4]) { … }`).
      end = code.length;
      for (let i = at; i < code.length; i++) {
        if (code[i] === "(" || code[i] === "[") i = closing(code, i) - 1;
        else if (code[i] === ";") {
          end = i + 1;
          break;
        } else if (code[i] === "{") {
          end = closing(code, i);
          break;
        }
      }
      const declared = /^(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z0-9_]+)\s*;/.exec(code.slice(at, end));
      if (declared) external.push(declared[1]);
    }
    out.push(code.slice(copied, match.index), spaces(code.slice(match.index, end)));
    copied = end;
    attribute.lastIndex = end;
  }
  out.push(code.slice(copied));
  return { code: out.join(""), external };
}

/** The module path of a source file: `a/b.rs` and `a/b/mod.rs` are `["a", "b"]`, the crate root is `[]`. */
export function modulePath(file) {
  const parts = file.replace(/\.rs$/, "").split("/");
  if (parts.length === 1 && (parts[0] === "lib" || parts[0] === "main")) return [];
  if (parts.at(-1) === "mod") parts.pop();
  return parts;
}

/** The first segments a path continues with after `at`: one name, or those of a `{a::b, c}` group. */
function firstSegments(code, at) {
  if (code[at] !== "{") return [/^[A-Za-z0-9_]+/.exec(code.slice(at, at + 80))?.[0]].filter(Boolean);
  return members(code.slice(at + 1, closing(code, at) - 1))
    .map((member) => /^[A-Za-z0-9_]+/.exec(member)?.[0])
    .filter(Boolean);
}

/** The `[name, path segments]` pairs a `use` tree brings in; those behind a glob are not known here. */
function imports(tree, prefix = []) {
  const group = /^((?:[A-Za-z0-9_]+\s*::\s*)*)\{([\s\S]*)\}$/.exec(tree);
  if (group) {
    const path = [...prefix, ...(group[1].match(/[A-Za-z0-9_]+/g) ?? [])];
    return members(group[2]).flatMap((member) => imports(member, path));
  }
  const single = /^([A-Za-z0-9_]+(?:\s*::\s*[A-Za-z0-9_]+)*)(?:\s+as\s+([A-Za-z0-9_]+))?$/.exec(tree);
  if (!single) return [];
  const path = [...prefix, ...single[1].match(/[A-Za-z0-9_]+/g)];
  if (path.at(-1) === "self") path.pop();
  return [[single[2] ?? path.at(-1), path]];
}

/**
 * The names the `use` items of a crate's root file bring in, from its blanked
 * code, each with the first segment of its path: `pub use tasks::{Error as
 * TaskError}` gives `TaskError` from `tasks`. Private ones count as well:
 * every module of the crate can name them.
 */
export function rootImports(code) {
  const found = new Map();
  let depth = 0;
  const token = /[{}]|\buse\s+([^;]+);/g;
  let match;
  while ((match = token.exec(code))) {
    if (match[0] === "{") depth++;
    else if (match[0] === "}") depth--;
    else if (depth === 0)
      for (const [name, path] of imports(match[1].trim())) {
        const from = path.find((segment) => segment !== "crate" && segment !== "self");
        if (from && name !== "_") found.set(name, from);
      }
  }
  return found;
}

/**
 * The names blanked `code` reaches at the crate's root, with the line of
 * each: after `crate::`, and after as many `super::` as lead from where the
 * path stands to the root, counting the file's own module path (`depth`
 * segments) and the inline modules around the path.
 */
export function rootNames(code, depth) {
  const names = [];
  const line = (offset) => code.slice(0, offset).split("\n").length;
  const inline = []; // brace depth at which each enclosing `mod name {` opened
  let braces = 0;
  const token = /\bmod\s+[A-Za-z0-9_]+\s*\{|[{}]|\bcrate::|(?:\bsuper::)+/g;
  let match;
  while ((match = token.exec(code))) {
    const text = match[0];
    if (text === "{") braces++;
    else if (text === "}") {
      braces--;
      if (inline.at(-1) === braces) inline.pop();
    } else if (text.startsWith("mod")) inline.push(braces++);
    else if (text === "crate::" || text.length / "super::".length === depth + inline.length) {
      for (const name of firstSegments(code, token.lastIndex)) names.push({ name, line: line(match.index) });
    }
  }
  return names;
}

/**
 * The modules of a crate and which of them each names: `sources` are
 * `{ path, text }` with paths relative to the crate's src folder, forward
 * slashes. A module is a file or folder directly under src; `bin` holds
 * other programs and the root file is no module, but a name it imports or
 * re-exports (`pub use b::Item`) leads to the module it comes from, so that
 * `crate::Item` counts as naming `b`. `edges` maps a module to the modules
 * it names, each with the first place that does (`path:line`).
 */
export function moduleGraph(sources) {
  const read = sources
    .filter(({ path }) => path.endsWith(".rs") && !path.startsWith("bin/"))
    .map(({ path, text }) => ({ path, own: modulePath(path), ...dropTests(blank(text)) }));
  // Files that only tests compile: declared `#[cfg(test)] mod name;` by their parent.
  const testOnly = read.flatMap(({ own, external }) => external.map((name) => [...own, name].join("/")));
  const isTest = (path) => testOnly.some((prefix) => path === `${prefix}.rs` || path.startsWith(`${prefix}/`));
  const files = read.filter(({ path, own }) => own.length && !isTest(path));
  const modules = [...new Set(files.map(({ own }) => own[0]))].sort();
  const edges = new Map(modules.map((name) => [name, new Map()]));
  // With both, main.rs is a crate of its own that uses the library.
  const root = rootImports((read.find(({ path }) => path === "lib.rs") ?? read.find(({ path }) => path === "main.rs"))?.code ?? "");
  for (const { path, own, code } of files)
    for (const { name: named, line } of rootNames(code, own.length)) {
      const name = edges.has(named) ? named : root.get(named);
      if (name !== own[0] && edges.has(name) && !edges.get(own[0]).has(name)) edges.get(own[0]).set(name, `${path}:${line}`);
    }
  return { modules, edges };
}

/** The groups of modules that all reach one another (strongly connected, more than one member), each sorted. */
export function cycles({ modules, edges }) {
  const index = new Map();
  const low = new Map();
  const stack = [];
  const onStack = new Set();
  const groups = [];
  const visit = (v) => {
    index.set(v, index.size);
    low.set(v, index.get(v));
    stack.push(v);
    onStack.add(v);
    for (const w of edges.get(v)?.keys() ?? []) {
      if (!index.has(w)) {
        visit(w);
        low.set(v, Math.min(low.get(v), low.get(w)));
      } else if (onStack.has(w)) low.set(v, Math.min(low.get(v), index.get(w)));
    }
    if (low.get(v) !== index.get(v)) return;
    const group = [];
    let w;
    do {
      w = stack.pop();
      onStack.delete(w);
      group.push(w);
    } while (w !== v);
    if (group.length > 1) groups.push(group.sort());
  };
  for (const name of modules) if (!index.has(name)) visit(name);
  return groups.sort((a, b) => (a[0] < b[0] ? -1 : 1));
}

/** What holds `group` together: for each member, the members it names and where. */
export function witnesses({ edges }, group) {
  return group.flatMap((from) => [...edges.get(from)].filter(([to]) => group.includes(to)).map(([to, where]) => `${from} -> ${to} (${where})`));
}

/** The `{ path, text }` of every Rust file under `folder`. */
export function readSources(folder) {
  return readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(".rs"))
    .map((entry) => {
      const full = join(entry.parentPath, entry.name);
      return { path: relative(folder, full).replaceAll("\\", "/"), text: readFileSync(full, "utf8") };
    });
}

/** The cycles of every crate in `CRATES` under `root`, by `<crate>/src`, with the graphs they were read from. */
export function repositoryCycles(root) {
  const found = {};
  const graphs = {};
  for (const crate of CRATES) {
    const key = `${crate}/src`;
    graphs[key] = moduleGraph(readSources(join(root, crate, "src")));
    found[key] = cycles(graphs[key]);
  }
  return { found, graphs };
}

/**
 * How `found` differs from `baseline` for one crate: the modules that are in
 * a cycle now and were in none (`added`), and those the baseline lists that
 * are in none now (`removed`). Members moving between groups without
 * leaving or joining a cycle count as neither, but make the lists unequal.
 */
export function difference(found, baseline) {
  const now = new Set(found.flat());
  const before = new Set(baseline.flat());
  return { added: [...now].filter((m) => !before.has(m)).sort(), removed: [...before].filter((m) => !now.has(m)).sort() };
}
