import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";
import { featureDemos, stillFrame } from "../../website/scripts/content.mjs";

const root = join(import.meta.dirname, "../..");
const cell = (name, alt, title, separator, text) =>
  `<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/${name}-dark.svg">` +
  `<img src="docs/images/features/${name}-light.svg" width="390" alt="${alt}"></picture><br><b>${title}</b>${separator}${text}</td>`;

test("the feature table gives each narrow demo with its description and caption, in order", () => {
  const readme = [
    "<table>",
    "<tr>",
    cell("processes-en", "Search &quot;code&quot; &amp; end it", "Processes", ": ", "Browse by app &amp; tree"),
    cell("history-fr", "Choisir 3 jours", "Historique", " : ", "Cliquer sur l&#39;instant"),
    "</tr>",
    "<tr>",
    // The wide demo spans both columns and stays out.
    '<td colspan="2"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/ai-en-dark.svg"><img src="docs/images/features/ai-en-light.svg" width="800" alt="AI"></picture><br><b>AI</b>: ask</td>',
    "</tr>",
    "</table>",
  ].join("\n");
  assert.deepEqual(featureDemos(readme, "README.md"), [
    { light: "processes-en-light.svg", dark: "processes-en-dark.svg", alt: 'Search "code" & end it', title: "Processes", separator: ": ", text: "Browse by app & tree" },
    { light: "history-fr-light.svg", dark: "history-fr-dark.svg", alt: "Choisir 3 jours", title: "Historique", separator: " : ", text: "Cliquer sur l'instant" },
  ]);
  assert.equal(featureDemos(cell("p-zh", "进程页", "进程", "：", "按应用查看"), "README.md")[0].separator, "：");
});

test("a README without the feature table stops the build rather than leaving the cards empty", () => {
  assert.throws(() => featureDemos("# Argus\n\nNo table here.", "README.xx.md"), /README\.xx\.md/);
});

test("every README's feature table names demos that exist", () => {
  const readmes = [
    "README.md",
    ...readdirSync(join(root, "readme"))
      .filter((name) => /^README\.[\w-]+\.md$/.test(name))
      .map((name) => "readme/" + name),
  ];
  assert.ok(readmes.length > 1);
  for (const name of readmes) {
    const demos = featureDemos(readFileSync(join(root, name), "utf8"), name);
    assert.ok(demos.length >= 4, name);
    for (const { light, dark, title, text } of demos) {
      assert.ok(title && text, name);
      for (const file of [light, dark]) assert.ok(readdirSync(join(root, "docs/images/features")).includes(file), `${name}: ${file}`);
    }
  }
});

test("a still frame keeps the drawing and drops every animation", () => {
  const svg =
    '<svg xmlns="http://www.w3.org/2000/svg"><style>.t{fill:#000}' +
    "@keyframes a1{0%{opacity:0}50%,100%{opacity:1}}@keyframes a2-b{from{transform:translateX(0)}to{transform:translateX(9px)}}" +
    ".a1{animation:a1 12s linear infinite;transform-box:fill-box}.a2{animation:a2-b 12s steps(1) infinite}" +
    "@media (prefers-reduced-motion:reduce){*{animation:none!important}}</style>" +
    '<rect class="a1 t" width="4" height="4"/><g class="a2"><text class="t">x</text></g></svg>';
  const still = stillFrame(svg, "demo.svg");
  assert.equal(still, '<svg xmlns="http://www.w3.org/2000/svg"><style>.t{fill:#000}*{animation:none!important}</style><rect class="a1 t" width="4" height="4"/><g class="a2"><text class="t">x</text></g></svg>');
  assert.throws(() => stillFrame("<svg><style>.a1{animation:a1 1s}</style></svg>", "plain.svg"), /plain\.svg/);
});

test("the generated demos hold still once their animations are dropped", () => {
  const dir = join(root, "docs/images/features");
  const files = readdirSync(dir).filter((name) => name.endsWith(".svg") && !name.startsWith("ai-"));
  assert.ok(files.length > 0);
  for (const name of files) {
    const still = stillFrame(readFileSync(join(dir, name), "utf8"), name);
    assert.doesNotMatch(still, /@keyframes|animation:(?!none!important)/, name);
  }
});
