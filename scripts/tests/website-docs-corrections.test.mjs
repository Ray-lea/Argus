import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";
import { correctedPages, documentPage } from "../../website/scripts/content.mjs";

test("both release guides use the current QQ invite without replacing other release details", () => {
  const { community } = JSON.parse(readFileSync(new URL("../../resources/app.json", import.meta.url), "utf8"));
  for (const [docsDir, title] of [["docs", "QQ 群"], ["docs-en", "QQ group (Chinese)"]]) {
    const row = `| ${title} | \`123456789\` | Feedback |\n| Other | \`123456789\` | Other |`;
    const source = "# Guide\n\n" + row;
    const page = documentPage(docsDir + "/guide/README.md", source, "stable", { docsDir });
    assert.ok(page.markdown.endsWith(row.replace("`123456789`", `[${community.group}](${community.url})`)));
  }
});

const table = { "v1.2.0": ["docs/guide/fix.md", "docs-en/guide/fix.md"] };
const names = ["docs/README.md", "docs/guide/fix.md"];

test("a correction replaces the page in the release it names, in its own language", () => {
  assert.deepEqual([...correctedPages("v1.2.0", names, "docs", table)], ["docs/guide/fix.md"]);
  assert.deepEqual([...correctedPages("v1.2.0", ["docs-en/guide/fix.md"], "docs-en", table)], ["docs-en/guide/fix.md"]);
});

test("the next release leaves the correction behind", () => {
  assert.equal(correctedPages("v1.2.1", names, "docs", table).size, 0);
});

test("a page the release does not have is refused", () => {
  assert.throws(() => correctedPages("v1.2.0", ["docs/README.md"], "docs", table), /docs\/guide\/fix\.md/);
});

test("the listed corrections name release tags and documents in the repository", () => {
  const listed = JSON.parse(readFileSync(new URL("../../website/docs-corrections.json", import.meta.url), "utf8"));
  for (const [tag, files] of Object.entries(listed)) {
    assert.match(tag, /^v\d+\.\d+\.\d+$/);
    for (const file of files) {
      assert.match(file, /^docs(-en)?\/.+\.md$/);
      assert(existsSync(new URL("../../" + file, import.meta.url)), file);
    }
  }
});
