const blank = (text) => text.replace(/[^\n]/g, " ");

// Consume a complete opening tag before a backtick or <!-- in an attribute
// can start a code span or comment. Keep the tag for the anchor and link checks.
export const ATTRIBUTE = /\s+([A-Za-z_:][\w.:-]*)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?/g;
const OPEN_TAG = `<[A-Za-z][A-Za-z0-9-]*(?:${ATTRIBUTE.source})*\\s*/?>`;
// Read tokens in source order. Consume escapes and unmatched backtick runs whole.
const DELIMITERS = /\\[\\`<]|<!--[\s\S]*?-->|(`+)(?!`)[^\n]*?(?<!`)\1(?!`)|`+/;

/**
 * Markdown with fenced code, inline code and HTML comments blanked out
 * (lengths and line breaks kept), so that examples of links in code are not
 * taken for links. Visit opening tags in this pass while escapes are known.
 */
export function maskCode(markdown, visitTag) {
  const lines = markdown.split("\n");
  let fence = null;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const opening = /^ {0,3}(`{3,}|~{3,})/.exec(line);
    if (fence) {
      if (opening && opening[1][0] === fence[0] && opening[1].length >= fence.length && /^[ \t]*\r?$/.test(line.slice(opening[0].length))) fence = null;
      lines[i] = blank(line);
    } else if (opening) {
      fence = opening[1];
      lines[i] = blank(line);
    }
  }
  const source = lines.join("\n");
  const inline = new RegExp(`${DELIMITERS.source}|${OPEN_TAG}`, "g");
  let result = "";
  let start = 0;
  for (let match; (match = inline.exec(source)); ) {
    const [text, ticks] = match;
    if (ticks || text.startsWith("<!--")) {
      result += source.slice(start, match.index) + blank(text);
      start = inline.lastIndex;
    } else if (text.startsWith("<")) {
      // A tag may wrap within a paragraph. Across a blank line the opening
      // '<' was literal, so resume there to see any real tags or code inside.
      if (/\n[ \t]*\r?\n/.test(text)) inline.lastIndex = match.index + 1;
      else visitTag?.(text);
    }
  }
  return result + source.slice(start);
}
