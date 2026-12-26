// Finds comments that tell people to run a command which downloads code and runs it at once. Bots
// post these as "fixes" under new issues within a minute of their opening, mostly as
// `iex (irm ("…{0}….{1}…" -f …))` in a code block, with the address split up so that searching for it
// fails. Used by scripts/comment-guard.mjs, which the comment-guard workflow runs.
//
// Made to miss rather than to hide a real comment:
// - only people with no role in the repository, under somebody else's issue or discussion;
// - only a whole command: a download whose result is run, a downloaded program that is started, or a
//   program that runs a web address itself. Naming `iex` or `irm`, or a command whose address is left
//   out (`irm ... | iex`), is fine, and so are quoted lines and the installers in TRUSTED;
// - outside code blocks, a comment that tells people not to run the command is a warning, not a lure.
// A hit is folded, which one click undoes; nothing is deleted and nobody is blocked.

/** Installers whose documented one-liner downloads and runs a script from these hosts. */
export const TRUSTED = ["get.scoop.sh", "astral.sh", "community.chocolatey.org"];

/** Marks the guard's own warning, so that it is posted once per thread. */
export const MARKER = "<!-- comment-guard -->";

/** Roles in the repository whose comments are not looked at; the workflow's condition names them too. */
export const MEMBERS = ["OWNER", "MEMBER", "COLLABORATOR", "CONTRIBUTOR"];

const GET_CMD = String.raw`(?<![\w$.-])(?:irm|iwr|curl|wget|invoke-restmethod|invoke-webrequest|start-bitstransfer)(?:\.exe)?(?![\w-])`;
const GET = String.raw`(?:${GET_CMD}|\.(?:download(?:string|data)(?:taskasync|async)?|get(?:string|bytearray)async)\b)`;
// `iex`, and `& (gcm i*x)`, which finds it without naming it.
const RUN = String.raw`(?:(?<![\w$.-])(?:iex|invoke-expression)(?![\w-])|&\s*\(\s*(?:gcm|gal|get-command|get-alias)\b[^)\n]*\))`;
const SHELL = String.raw`(?<![\w$.-])(?:powershell|pwsh|cmd)(?:\.exe)?(?![\w-])`;
// Quoted text may hold `;` and `|` without ending the statement.
const ARG = String.raw`(?:"[^"\n]*"|'[^'\n]*'|[^\n;"'])`;

/** `irm https://… | iex`, `iwr … | % { iex $_ }`, `curl.exe … | powershell -`. */
const PIPE = new RegExp(
  String.raw`(${GET})(${ARG}*?)\|\s*(?:(?:%|foreach-object|foreach)\s*\{\s*)?(?:&\s*)?["'(]*(?:${RUN}|${SHELL})`,
  "g",
);
/** `iex (irm …)`, `iex "$(irm …)"`, `& ([scriptblock]::Create((irm …)))`: something that runs the
 * expression after it, which holds a download. */
const WRAP = new RegExp(
  String.raw`(?:${RUN})\s*(?:-c(?:ommand)?\s+)?(?=[("'$@{])|\[?scriptblock\]\s*::\s*create\s*(?=\()|\.(?:invokescript|newscriptblock)\s*(?=\()`,
  "g",
);
/** `$a = irm …`, run later as `iex $a`. */
const ASSIGN = new RegExp(String.raw`\$([\w:]+)\s*=\s*[^\n;=]*?(${GET})`, "g");
/** Programs that fetch and run what an address names. */
const DIRECT = [
  /(?<![\w-])mshta(?:\.exe)?\s+["']?(?:https?:|javascript:|vbscript:|\\\\|\/\/)/,
  /(?<![\w-])msiexec(?:\.exe)?\b[^\n]*?\s["']?(?:https?:\/\/|\\\\)/,
  /(?<![\w-])regsvr32(?:\.exe)?\b[^\n]*?[-/]i:\s*["']?(?:https?:|\\\\)/,
  /(?<![\w-])rundll32(?:\.exe)?\b[^\n]*?javascript:/,
  // An encoded command hides what it does.
  /(?<![\w-])(?:powershell|pwsh)(?:\.exe)?\s[^\n]*?[-/]e[a-z]*\s+["']?[a-z0-9+/=]{40,}/,
];
/** The name of a program file at the end of a path. */
const PROGRAM = /(?<![\w.-])([\w.-]+\.(?:exe|msi|bat|cmd|ps1|vbs|vbe|js|jse|wsf|hta|scr|com|pif|cpl))$/;
const PATH = String.raw`["']?([^\s"';|)]+)`;
/** Downloads to a file: `iwr … -OutFile a.exe`, `curl -o a.bat …`, `certutil -urlcache …`, `.DownloadFile(…, …)`. */
const SAVE = [
  new RegExp(String.raw`${GET_CMD}${ARG}*?\s(?:-o\w*|--output)\s+${PATH}`, "g"),
  new RegExp(String.raw`(?:certutil|bitsadmin)(?:\.exe)?\b${ARG}*?\shttps?:\/\/\S+\s+${PATH}`, "g"),
  new RegExp(String.raw`\.downloadfile(?:async|taskasync)?\s*\([^,\n]*,\s*${PATH}`, "g"),
];

// Not RegExp.escape: comment-guard.yml runs this with the runner's own Node, which may be older than ours.
const escape = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Whether a download's operand names something: not left out (`...`), not a placeholder (`URL`). */
function names(operand) {
  const rest = operand.replace(/\.{2,}/g, "").replace(/[\s"'()]/g, "");
  return /[a-z0-9]/.test(rest) && /[./\\${}+[\]:]/.test(rest);
}

/** Whether a download's operand is just the address of a trusted installer. */
function trusted(operand) {
  const words = operand
    .replace(/[()"']/g, " ")
    .split(/\s+/)
    .filter((word) => word && !word.startsWith("-"));
  const host = words.length === 1 && /^(?:https:\/\/)?([^/\s?#]+)(?:[/?#]\S*)?$/.exec(words[0])?.[1];
  return Boolean(host) && TRUSTED.includes(host);
}

/** The operand of a download that starts at `at`: up to the end of its parentheses or statement. */
function operandAt(text, at) {
  let depth = 0;
  let end = at;
  for (; end < text.length; end++) {
    const c = text[end];
    if (c === "(") depth++;
    else if (c === ")" && --depth < 0) break;
    else if (depth === 0 && (c === "|" || c === ";" || c === "\n")) break;
  }
  return text.slice(at, end);
}

/** The end of the expression that starts at `at` on its line: a quoted string, or a group in
 * parentheses or braces with the member calls after it, as in `(New-Object Net.WebClient).DownloadString(…)`. */
function expressionEnd(text, at) {
  const line = text.indexOf("\n", at);
  const stop = line < 0 ? text.length : line;
  // The end of the string or group that opens at i; `"…$(…)…"` holds code that may quote again.
  const group = (i) => {
    if (text[i] === "'") {
      const end = text.indexOf("'", i + 1);
      return end < 0 || end >= stop ? stop : end + 1;
    }
    if (text[i] === '"') {
      for (let j = i + 1; j < stop; j++) {
        if (text[j] === '"') return j + 1;
        if (text[j] === "$" && text[j + 1] === "(") j = group(j + 1) - 1;
      }
      return stop;
    }
    let depth = 0;
    for (let j = i; j < stop; j++) {
      const c = text[j];
      if (c === '"' || c === "'") j = group(j) - 1;
      else if (c === "(" || c === "{") depth++;
      else if ((c === ")" || c === "}") && --depth === 0) return j + 1;
    }
    return stop;
  };
  let i = at;
  if (text[i] === "$" || text[i] === "@") i++;
  // `iex $a`: a variable, which ASSIGN follows.
  if (!["'", '"', "(", "{"].includes(text[i])) return i;
  i = group(i);
  for (let member; (member = /^\.\w+/.exec(text.slice(i, stop))); ) {
    i += member[0].length;
    if (text[i] === "(") i = group(i);
  }
  return i;
}

// HTML numeric references use the replacement character for null, surrogates and out-of-range values.
function numericCharacter(code) {
  if (code === 0 || (code >= 0xd800 && code <= 0xdfff) || code > 0x10ffff) return "\uFFFD";
  return String.fromCodePoint(code);
}

/** The text as PowerShell and cmd read it: look-alike and invisible characters, `` i`ex `` and `i^ex`. */
export function plain(text) {
  return text
    .replace(/&#x([0-9a-f]+);?/gi, (_, hex) => numericCharacter(Number.parseInt(hex, 16)))
    .replace(/&#(\d+);?/g, (_, dec) => numericCharacter(Number(dec)))
    .replace(/&(?:vert|verbar);/gi, "|")
    .replace(/&lpar;/gi, "(")
    .replace(/&rpar;/gi, ")")
    .replace(/&quot;/gi, '"')
    .replace(/&apos;/gi, "'")
    .replace(/&lt;/gi, "<")
    .replace(/&gt;/gi, ">")
    .replace(/&amp;/gi, "&")
    .replace(/<\/?[a-z][^>\n]*>/gi, "")
    .normalize("NFKC")
    .replace(/[\u00ad\u034f\u061c\u115f\u1160\u17b4\u17b5\u180e\u200b-\u200f\u202a-\u202e\u2060-\u206f\u3164\ufeff\uffa0]/g, "")
    .replace(/[\u2018\u2019\u201a\u201b]/g, "'")
    .replace(/[\u201c\u201d\u201e\u201f]/g, '"')
    .replace(/[\u2010-\u2015]/g, "-")
    .replace(/[`^]/g, "")
    .toLowerCase();
}

/** The first command in `text` (plain) that downloads code and runs it, or null. */
export function commandIn(text) {
  for (const match of text.matchAll(PIPE)) {
    if (names(match[2]) && !trusted(match[2])) return match[0];
  }
  for (const match of text.matchAll(WRAP)) {
    const at = match.index + match[0].length;
    const wrapped = text.slice(at, expressionEnd(text, at));
    const get = new RegExp(GET).exec(wrapped);
    const operand = get && operandAt(wrapped, get.index + get[0].length);
    if (operand && names(operand) && !trusted(operand)) return match[0] + wrapped;
  }
  for (const match of text.matchAll(ASSIGN)) {
    const operand = operandAt(text, match.index + match[0].length);
    if (!names(operand) || trusted(operand)) continue;
    const name = escape(match[1]);
    const later = text.slice(match.index + match[0].length + operand.length);
    const run = new RegExp(
      String.raw`(?:${RUN})\s*(?:-c(?:ommand)?\s+)?[("'\s]*\$${name}\b|\$${name}\s*\|\s*(?:${RUN}|${SHELL})|(?:create|invokescript|newscriptblock)\s*\(\s*\$${name}\b`,
    );
    if (run.test(later)) return match[0];
  }
  for (const pattern of DIRECT) {
    const match = pattern.exec(text);
    if (match) return match[0];
  }
  for (const pattern of SAVE) {
    for (const match of text.matchAll(pattern)) {
      const program = PROGRAM.exec(match[1])?.[1];
      if (!program) continue;
      // Started in a statement of its own after the download, not named by the download's own arguments.
      const later = text.slice(match.index + match[0].length);
      const start = new RegExp(
        String.raw`[;&|\n({]\s*(?:(?:start(?:-process)?|saps|ii|invoke-item|call|cmd(?:\.exe)?\s+\/[ck]|&|\.|msiexec(?:\.exe)?\s[^\n;|]*?|rundll32(?:\.exe)?|regsvr32(?:\.exe)?\s[^\n;|]*?|[cw]script(?:\.exe)?|mshta(?:\.exe)?|(?:powershell|pwsh)(?:\.exe)?\s[^\n;|]*?-f(?:ile)?|(?:${RUN})\s*\(?\s*(?:gc|get-content|cat|type))\s+)?(?:-(?:filepath|path|literalpath)\s+)?["']?[^\s"';|&]*?(?<![\w.-])${escape(program)}(?![\w.])`,
      );
      if (start.test(later)) return match[0];
    }
  }
  return null;
}

/** A comment that says not to run the command it shows, or calls it malicious, is warning about it.
 * Only words a lure would not say about itself: "antivirus may call it malware" is not among them. */
const WARNS =
  /\b(?:do\s+not|don'?t|never)\s+(?:run|execute|paste|copy|type|enter|use)\b|\b(?:malicious|malware)\s+(?:comment|reply|script|command|link|bot|lure)|\bphishing\b|请勿|切勿|不要(?:运行|执行|复制|粘贴|输入|使用)|别(?:运行|执行)|恶意(?:评论|留言|脚本|命令|链接)|钓鱼/i;

/** The parts of a comment as people see them: code blocks whole, other lines one by one. Quoted
 * lines and HTML comments are left out: they repeat somebody else or show nothing. */
function parts(body) {
  const out = [];
  let fence = null;
  let block = [];
  for (const line of body.replace(/<!--[\s\S]*?(?:-->|$)/g, "").split(/\r?\n/)) {
    if (fence) {
      if (new RegExp(String.raw`^\s*${fence[0] === "`" ? "`" : "~"}{${fence.length},}\s*$`).test(line)) {
        out.push({ code: true, text: block.join("\n") });
        fence = null;
        block = [];
      } else block.push(line);
      continue;
    }
    if (/^\s*>/.test(line)) continue;
    const open = /^\s*(`{3,}|~{3,})(.*)$/.exec(line);
    if (open && !(open[1][0] === "`" && open[2].includes("`"))) {
      fence = open[1];
      continue;
    }
    out.push({ code: false, text: line });
  }
  if (fence) out.push({ code: true, text: block.join("\n") });
  return out;
}

/** Joins a statement that goes on over several lines: `` ` `` at a line's end, or `|` at either side. */
const joined = (text) => text.replace(/`[ \t]*\r?\n/g, " ").replace(/\|[ \t]*\r?\n/g, "| ").replace(/\r?\n[ \t]*\|/g, " |");

/** The command in `body` that downloads code and runs it, as PowerShell reads it, or null. */
export function findDownloadAndRun(body) {
  const all = parts(body ?? "");
  const lines = [];
  for (const { code, text } of all) {
    if (code) {
      const found = commandIn(plain(joined(text)));
      if (found) return found;
    } else lines.push(plain(text));
  }
  // A warning is told apart only outside code blocks, where a lure has no reason to say "don't run".
  if (lines.some((line) => WARNS.test(line))) return null;
  for (const line of lines) {
    const found = commandIn(line);
    if (found) return found;
  }
  return commandIn(lines.join("\n"));
}

/** Whether the comment of a webhook event is one to look at: not from the repository's own people or
 * a bot GitHub knows, and not under the writer's own issue or discussion. */
export function isFromStranger(event) {
  const { comment } = event;
  const thread = event.issue ?? event.discussion;
  return (
    Boolean(comment && thread) &&
    comment.user?.type !== "Bot" &&
    !MEMBERS.includes(comment.author_association) &&
    comment.user?.login !== thread.user?.login
  );
}

/** Whether the guard has already warned in a thread, given its comments as GraphQL lists them. */
export function hasWarned(comments) {
  return comments.some(
    (c) => c?.author?.login?.replace(/\[bot\]$/, "") === "github-actions" && c.body?.includes(MARKER),
  );
}

/** The warning posted under a thread whose comment was hidden. */
export function warning(alert) {
  return `⚠️ 此处有一条评论已被自动折叠：它要求运行一条从网络下载并直接执行代码的命令，这是传播恶意软件的常见手法，**请勿运行**。如已运行，请立即断开该电脑的网络并全盘查杀，再用另一台设备修改重要账户的密码。详见[安全提示](${alert})。如属误判，维护者会恢复显示。

⚠️ A comment here was hidden automatically: it asks you to run a command that downloads code and runs it at once, a common way to spread malware. **Do not run it.** If you already did, disconnect that computer from the network, run a full scan, and change your important passwords from another device. See [the security alert](${alert}). If this was a mistake, a maintainer will show the comment again.

${MARKER}`;
}
