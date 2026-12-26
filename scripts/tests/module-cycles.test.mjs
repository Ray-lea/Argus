import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { CRATES, blank, cycles, difference, dropTests, moduleGraph, modulePath, repositoryCycles, rootImports, rootNames, testOnly, witnesses } from "../lib/module-cycles.mjs";

const root = join(import.meta.dirname, "..", "..");
const names = (code, depth) => rootNames(dropTests(blank(code)).code, depth).map(({ name }) => name);

test("comments and literals are blanked in place, code and line breaks kept", () => {
  const source = ['let a = "crate::x { // not a comment";', "// crate::y {", "let b = 1; /* crate::z /* nested */ } */ let c = 2;", "let d = '{'; let e: &'a str = \"\";"].join("\n");
  const code = blank(source);
  assert.equal(code.length, source.length);
  assert.equal(code.split("\n").length, 4);
  assert(!/crate::|[{}]/.test(code), code);
  for (const kept of ["let a =", "let b = 1;", "let c = 2;", "let d =", "let e: &'a str ="]) assert(code.includes(kept), kept);
});

test("raw strings end at their own closing hashes; escapes and astral chars do not open a literal", () => {
  assert(!blank('let s = r#"a "quoted" crate::x {"#; mod a;').includes("crate::"));
  assert(blank('let s = r#"a "quoted" {"#; mod a;').endsWith("mod a;"));
  assert(blank('let s = br"\\"; crate::kept();').includes("crate::kept"), "no escapes in a raw string");
  assert(blank('let s = "a\\"b"; crate::kept();').includes("crate::kept"));
  assert(blank("let q = '\\''; crate::kept();").includes("crate::kept"));
  assert(blank("let q = '😀'; let r = '\"'; crate::kept();").includes("crate::kept"));
  // A raw identifier is no raw string.
  assert(blank("let r#type = crate::kept();").includes("crate::kept"));
});

test("only predicates that hold in test builds alone mark test code", () => {
  for (const predicate of ["test", " test ", "all(test, windows)", "all(windows, all(test, target_arch = \"x86_64\"))"]) assert(testOnly(predicate), predicate);
  for (const predicate of ["windows", "any(windows, test)", "not(test)", "all(windows, not(test))", "all(any(windows, test), feature = \"x\")"]) assert(!testOnly(predicate), predicate);
});

test("items under a test-only attribute are dropped, with the modules they declare in other files", () => {
  const source = [
    "use crate::kept;",
    "#[cfg(test)]",
    "use crate::helper;",
    "#[cfg(all(test, windows))]",
    "#[allow(dead_code)]",
    "pub(crate) mod tests {",
    "    fn f(x: [u8; 4]) { crate::inner(); }",
    "}",
    "#[cfg(test)]",
    "mod fixtures;",
    "#[cfg(any(windows, test))]",
    "fn shared() { crate::shared(); }",
    "#[cfg(test)]",
    "fn probe(buffer: [u8; 4]) -> u8 { crate::probe() }",
    "fn after() { crate::after(); }",
  ].join("\n");
  const { code, external } = dropTests(blank(source));
  assert.deepEqual(external, ["fixtures"]);
  assert.deepEqual(names(source, 1), ["kept", "shared", "after"]);
  assert.equal(code.split("\n").length, source.split("\n").length);
  assert.deepEqual(dropTests(blank("#![cfg(test)]\nuse crate::x;")).code.trim(), "");
});

test("a file's module path counts folders, with mod.rs standing for its folder", () => {
  assert.deepEqual(modulePath("lib.rs"), []);
  assert.deepEqual(modulePath("main.rs"), []);
  assert.deepEqual(modulePath("install.rs"), ["install"]);
  assert.deepEqual(modulePath("install/mod.rs"), ["install"]);
  assert.deepEqual(modulePath("install/tx.rs"), ["install", "tx"]);
  assert.deepEqual(modulePath("hardware/gpu/power.rs"), ["hardware", "gpu", "power"]);
});

test("a path reaches the root through crate:: or as many super:: as it stands deep", () => {
  assert.deepEqual(names("use crate::{a::b, c::{d, e}, f};\nfn g() { crate::h::i(); $crate::j!(); }", 1), ["a", "c", "f", "h", "j"]);
  // In src/x.rs one `super` is the root; in src/x/y.rs it is `x` itself.
  assert.deepEqual(names("use super::a; use super::super::b;", 1), ["a"]);
  assert.deepEqual(names("use super::a; use super::super::b; use super::super::{c, d::e};", 2), ["b", "c", "d"]);
  // An inline module is one level deeper, until its brace closes.
  const inline = "mod native {\n    use super::own;\n    use super::super::a;\n    fn f() { if true { super::super::b::g() } }\n}\nuse super::c;";
  assert.deepEqual(names(inline, 1), ["a", "b", "c"]);
  assert.deepEqual(
    rootNames(blank(inline), 1).map(({ line }) => line),
    [3, 4, 6],
  );
});

test("modules are the files and folders under src; test files, bin and the root file are left out", () => {
  const graph = moduleGraph([
    { path: "lib.rs", text: "pub mod a; pub mod b; use crate::a::A;" },
    { path: "a.rs", text: "use crate::b::B;\n#[cfg(test)]\nmod tests;" },
    { path: "a/tests.rs", text: "use crate::c::C;" },
    { path: "a/tests/more.rs", text: "use crate::c::C;" },
    { path: "b/mod.rs", text: "// crate::a in a comment\nuse super::c;" },
    { path: "b/inner.rs", text: "fn f() { super::super::a::g(); crate::b::own(); crate::tr!(\"x\"); }" },
    { path: "c.rs", text: "pub struct C;" },
    { path: "bin/tool.rs", text: "use crate::a;" },
    { path: "notes.md", text: "crate::a" },
  ]);
  assert.deepEqual(graph.modules, ["a", "b", "c"]);
  assert.deepEqual([...graph.edges.get("a")], [["b", "a.rs:1"]]);
  assert.deepEqual([...graph.edges.get("b")], [["c", "b/mod.rs:2"], ["a", "b/inner.rs:1"]]);
  assert.deepEqual([...graph.edges.get("c")], []);
  assert.deepEqual(cycles(graph), [["a", "b"]]);
  assert.deepEqual(witnesses(graph, ["a", "b"]), ["a -> b (a.rs:1)", "b -> a (b/inner.rs:1)"]);
});

test("the root file's imports lead from a name to the module it comes from", () => {
  const source = [
    "pub mod a;",
    "pub use a::Plain;",
    "pub(crate) use b::{First, inner::{Second, Third as Renamed}, deep::{self}, other::{self as alias}};",
    "#[cfg(windows)]",
    "use crate::c::{",
    "    Private,",
    "    self as whole,",
    "};",
    "pub use self::d::Local;",
    "pub use e::*;",
    "use f::Trait as _;",
    "#[cfg(test)]",
    "use g::Fixture;",
    "fn run() { use h::InBody; }",
    "mod inline { pub use super::i::Item; }",
    "pub use a::After;",
  ].join("\n");
  assert.deepEqual([...rootImports(dropTests(blank(source)).code)], [
    ["Plain", "a"],
    ["First", "b"],
    ["Second", "b"],
    ["Renamed", "b"],
    ["deep", "b"],
    ["alias", "b"],
    ["Private", "c"],
    ["whole", "c"],
    ["Local", "d"],
    ["After", "a"],
  ]);
});

test("a name re-exported at the root counts as naming its module, so a cycle through it is found", () => {
  const sources = (root) => [
    { path: "lib.rs", text: root },
    { path: "low.rs", text: "pub struct Issue {\n    damage: crate::Loss,\n}" },
    { path: "high/mod.rs", text: "mod health;\npub use health::Damage;" },
    { path: "high/health.rs", text: "use crate::low::Issue;\nfn f() { crate::flow(); }" },
  ];
  const graph = moduleGraph(sources("mod low; mod high;\npub use high::{Damage as Loss};\nfn flow() { low::g(); high::h(); }"));
  assert.deepEqual(cycles(graph), [["high", "low"]]);
  assert.deepEqual(witnesses(graph, ["high", "low"]), ["high -> low (high/health.rs:1)", "low -> high (low.rs:2)"]);
  // Defined in the root file itself, the same name belongs to no module.
  assert.deepEqual(cycles(moduleGraph(sources("mod low; mod high;\npub enum Loss {}\nfn flow() { low::g(); high::h(); }"))), []);
  // Neither does another crate's, and a module goes before an item of its name.
  assert.deepEqual([...moduleGraph([{ path: "lib.rs", text: "pub use other::Item; pub use a::b;" }, { path: "a.rs", text: "" }, { path: "b.rs", text: "" }, { path: "c.rs", text: "use crate::{Item, b::X};" }]).edges.get("c")], [["b", "c.rs:1"]]);
});

test("a cycle is every module that reaches the others, however long the way round", () => {
  const graph = (pairs) => {
    const modules = [...new Set(pairs.flat())].sort();
    const edges = new Map(modules.map((m) => [m, new Map()]));
    for (const [from, to] of pairs) edges.get(from).set(to, "x.rs:1");
    return { modules, edges };
  };
  assert.deepEqual(cycles(graph([["a", "b"], ["b", "c"], ["c", "d"]])), []);
  assert.deepEqual(cycles(graph([["a", "b"], ["b", "c"], ["c", "a"], ["c", "d"], ["e", "f"], ["f", "e"]])), [["a", "b", "c"], ["e", "f"]]);
});

test("a difference names the modules that joined a cycle and those that left", () => {
  assert.deepEqual(difference([["a", "b", "c"]], [["a", "b"], ["d", "e"]]), { added: ["c"], removed: ["d", "e"] });
  assert.deepEqual(difference([], []), { added: [], removed: [] });
});

test("the crates held to the baseline are the workspace's members outside tools/", () => {
  const manifest = readFileSync(join(root, "Cargo.toml"), "utf8");
  const members = JSON.parse(/^members\s*=\s*(\[[^\]]*\])/m.exec(manifest)[1]);
  assert.deepEqual([...CRATES].sort(), members.filter((member) => !member.startsWith("tools/")).sort());
});

test("no module has joined a dependency cycle, and the baseline records the cycles that are left", () => {
  const baseline = JSON.parse(readFileSync(join(root, "scripts/module-cycles.json"), "utf8"));
  const { found, graphs } = repositoryCycles(root);
  assert.deepEqual(Object.keys(baseline), Object.keys(found));
  for (const [crate, groups] of Object.entries(found)) {
    const { added } = difference(groups, baseline[crate]);
    const held = groups.filter((group) => group.some((member) => added.includes(member))).flatMap((group) => witnesses(graphs[crate], group).filter((line) => added.some((member) => line.startsWith(`${member} ->`) || line.includes(`-> ${member} `))));
    assert.deepEqual(added, [], `${crate}: ${added.join(", ")} joined a dependency cycle; undo one direction of:\n  ${held.join("\n  ")}\n`);
    assert.deepEqual(groups, baseline[crate], `${crate}: the cycles shrank or regrouped; record it with node scripts/module-cycles.mjs --update`);
  }
});
