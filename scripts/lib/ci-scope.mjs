// Whether a change needs the Rust jobs of check.yml. Pure, for the tests.

/** Folders and files that neither the Rust jobs nor the programs read: the documents, the website and the issue forms. */
const NO_RUST = /^(?:(?:docs|docs-en|website|readme|\.github\/(?:ISSUE_TEMPLATE|contributing))\/|(?:\.github\/)?[^/]+\.md$)/;
/** Documents a Rust test reads (scripts/tests/ci-scope.test.mjs holds this list to the sources). */
const READ_BY_RUST = new Set(["docs/guide/troubleshooting.md", "docs-en/guide/troubleshooting.md"]);

export const readByRust = (path) => !NO_RUST.test(path) || READ_BY_RUST.has(path);

/** A change whose files are not known needs them too. */
export const needsRust = (files) => files.length === 0 || files.some(readByRust);
