import assert from "node:assert/strict";
import { posix } from "node:path";
import test from "node:test";
import { contentFile, imagesOf } from "../../website/scripts/content.mjs";

const page = [
  "# 历史",
  "",
  "<picture>",
  '<source media="(prefers-color-scheme: dark)" srcset="../images/guide/history-dark.png">',
  '<img src="../images/guide/history-light.png" alt="历史页">',
  "</picture>",
  "",
  "![连接页](../images/guide/connections%20light.png) and [a page](settings.md)",
  "![logo](https://example.com/logo.png)",
  "",
  "````markdown",
  "```html",
  '<img src="../images/guide/example.png" alt="">',
  "```",
  "````",
].join("\n");

test("a document shows the images of its pictures and Markdown images, not those in code or elsewhere", () => {
  assert.deepEqual(imagesOf(page), [
    "../images/guide/history-dark.png",
    "../images/guide/history-light.png",
    "../images/guide/connections light.png",
  ]);
});

test("an image is copied where its path leads from the page's place in the website", () => {
  const at = (file, opensFolder) => posix.join(posix.dirname(contentFile(file, "dev", opensFolder)), "../images/guide/history-light.png");
  assert.equal(at("docs/guide/history.md", false), "docs/dev/images/guide/history-light.png");
  // A page that opens a folder lives a level down, and so does its copy.
  assert.equal(at("docs/guide/settings.md", true), "docs/dev/guide/images/guide/history-light.png");
});
