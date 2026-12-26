const blank = (text) => text.replace(/[^\n]/g, " ");

// Read comments and code spans in source order. Consume escapes and unmatched
// backtick runs whole so a suffix cannot open a code span.
const INLINE = /\\[\\`<]|<!--[\s\S]*?-->|(`+)(?!`)[^\n]*?(?<!`)\1(?!`)|`+/g;

/**
 * Markdown with fenced code, inline code and HTML comments blanked out
 * (lengths and line breaks kept), so that examples of links in code are not
 * taken for links.
 */
export function maskCode(markdown) {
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
  return lines.join("\n").replace(INLINE, (text, ticks) => (ticks || text.startsWith("<!--") ? blank(text) : text));
}
