// Which recursive greps would walk the ignored bulk directories (scripts/search-guard.mjs).
// Reads just enough shell to find the directories a command searches; whatever it cannot
// tell, such as a path held in a variable, passes.
import { existsSync } from "node:fs";
import { posix } from "node:path";

/** Directories Git ignores that hold gigabytes, among them dozens of copies of the sources. */
export const BULK = ["archives.local", "target", "node_modules"];

/** `D:\a` and `D:/a` as Git Bash writes them, so that paths compare on any platform. */
const shellPath = (path) => path.replace(/\\/g, "/").replace(/^([A-Za-z]):(?=\/|$)/, (_, drive) => `/${drive.toLowerCase()}`);
const nativePath = (path) => (process.platform === "win32" ? path.replace(/^\/([a-z])(?=\/|$)/, "$1:/") : path);

/**
 * The simple commands of a shell command as lists of words, with "(" and ")"
 * around those of a subshell. Quoted text stays one word, so a script handed
 * to ssh or `bash -c` is not read, and the bodies of heredocs are left out. A
 * command substitution comes before the command it is part of, where a "$"
 * stands for its output.
 */
export function parseCommands(source) {
  const commands = [];
  const heredocs = [];
  // The commands a parenthesis or backtick interrupted; null for a subshell.
  const open = [];
  let words = [];
  let word = null;
  const endWord = () => {
    if (word !== null) words.push(word);
    word = null;
  };
  const end = () => {
    endWord();
    if (words.length) commands.push(words);
    words = [];
  };
  const enter = (resumed, by) => {
    open.push({ resumed, by });
    commands.push(["("]);
    words = [];
    word = null;
  };
  const leave = () => {
    end();
    commands.push([")"]);
    const { resumed } = open.pop() ?? {};
    if (resumed) ({ words, word } = resumed);
  };
  for (let i = 0; i < source.length; i++) {
    const c = source[i];
    const rest = () => source.slice(i);
    if (c === "\\") {
      i++;
      if (source[i] !== "\n") word = (word ?? "") + (source[i] ?? "");
    } else if (c === "'" || c === '"') {
      word ??= "";
      for (i++; i < source.length && source[i] !== c; i++) {
        if (c === '"' && source[i] === "\\") i++;
        word += source[i] ?? "";
      }
    } else if (c === "#" && word === null) {
      while (i + 1 < source.length && source[i + 1] !== "\n") i++;
    } else if (/^(?:[$<>]\(|`)/.test(rest())) {
      if (c === "`" && open.at(-1)?.by === "`") leave();
      else {
        enter({ words, word: `${word ?? ""}$` }, c);
        if (c !== "`") i++;
      }
    } else if (c === "<" || c === ">") {
      // The number before a redirection is a file descriptor, not an argument.
      if (/^\d+$/.test(word ?? "")) word = null;
      endWord();
      const heredoc = /^<<-?[ \t]*(['"]?)([\w.-]+)\1/.exec(rest());
      if (heredoc) heredocs.push(heredoc[2]);
      const redirection = heredoc ?? /^(?:<<<|[<>]{1,2}&?)[ \t]*(?:[^\s;|&<>()'"]*)/.exec(rest());
      i += redirection[0].length - 1;
    } else if (c === "\n") {
      end();
      for (const tag of heredocs.splice(0)) {
        const close = new RegExp(`^\\t*${tag.replace(/[.-]/g, "\\$&")}\\r?$`, "m").exec(source.slice(i + 1));
        i = close ? i + close.index + close[0].length : source.length;
      }
    } else if (c === "(") {
      end();
      enter(null, c);
    } else if (c === ")") {
      leave();
    } else if (";|&".includes(c)) {
      end();
    } else if (" \t\r".includes(c)) {
      endWord();
    } else {
      word = (word ?? "") + c;
    }
  }
  end();
  return commands;
}

/** A command without the keywords, assignments and wrappers before its program. */
function bare(words) {
  let rest = words;
  for (;;) {
    if (/^(?:if|then|else|elif|do|while|until|time|!|\{|command|exec|nohup|[A-Za-z_]\w*=.*)$/s.test(rest[0] ?? "")) rest = rest.slice(1);
    else if (rest[0] === "timeout") rest = rest.slice(rest.findIndex((word, i) => i > 0 && !word.startsWith("-")) + 1 || rest.length);
    else return rest;
  }
}

/** The paths a grep searches recursively and the directory names it leaves out, or null. */
function recursiveSearch(args) {
  const operands = [];
  const excluded = [];
  let recursive = false;
  let patternGiven = false;
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (arg === "--") {
      operands.push(...args.slice(i + 1));
      break;
    }
    const long = /^--([\w-]+)(=?)(.*)$/s.exec(arg);
    if (long) {
      const [, name, inline, value] = long;
      if (/^(dereference-)?recursive$/.test(name)) recursive = true;
      if (/^(regexp|file)$/.test(name)) patternGiven = true;
      if (name === "exclude-dir") excluded.push(inline ? value : (args[i + 1] ?? ""));
      if (!inline && /^(regexp|file|exclude-dir|include|exclude|exclude-from|max-count|context|after-context|before-context)$/.test(name)) i++;
    } else if (/^-./.test(arg)) {
      for (let j = 1; j < arg.length; j++) {
        if (/[rR]/.test(arg[j])) recursive = true;
        if (/[ef]/.test(arg[j])) patternGiven = true;
        // These take the rest of the word, or the next one, as their value.
        if (/[efmABCdD]/.test(arg[j])) {
          if (j === arg.length - 1) i++;
          break;
        }
      }
    } else operands.push(arg);
  }
  if (!recursive) return null;
  const paths = patternGiven ? operands : operands.slice(1);
  return { paths: paths.length ? paths : ["."], excluded: excluded.flatMap(expandBraces) };
}

/** `{a,b}.local` as the shell expands it before grep sees it. */
function expandBraces(text) {
  const braces = /^(.*?)\{([^{}]*)\}(.*)$/s.exec(text);
  return braces ? braces[2].split(",").map((part) => braces[1] + part + braces[3]) : [text];
}

const matches = (glob, name) =>
  new RegExp(`^${glob.replace(/\/+$/, "").replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*").replace(/\?/g, ".")}$`).test(name);

/**
 * The first search in `command`, run in `cwd`, that would walk bulk
 * directories: the path it names and those directories. Null when there is
 * none. A search inside a bulk directory is meant, and passes.
 */
export function findBulkSearch(command, cwd, exists = (path) => existsSync(nativePath(path))) {
  let here = shellPath(cwd);
  const outer = [];
  for (const words of parseCommands(command)) {
    if (words[0] === "(") outer.push(here);
    if (words[0] === ")") here = outer.pop() ?? here;
    const [program, ...args] = bare(words);
    if (program === "cd") {
      const to = args.find((arg) => !arg.startsWith("-"));
      // Null: somewhere that cannot be told, until the next absolute path.
      if (!to || /[$~*?]/.test(to)) here = null;
      else if (here || posix.isAbsolute(shellPath(to))) here = posix.resolve(here ?? "/", shellPath(to));
    }
    if (!/^(?:.*\/)?[ef]?grep(?:\.exe)?$/.test(program ?? "")) continue;
    const search = recursiveSearch(args);
    for (const path of search?.paths ?? []) {
      if (/[$~*?]/.test(path) || !(here || posix.isAbsolute(shellPath(path)))) continue;
      const directory = posix.resolve(here ?? "/", shellPath(path));
      const bulk = BULK.filter((name) => !search.excluded.some((glob) => matches(glob, name)) && exists(posix.join(directory, name)));
      if (bulk.length) return { path, bulk };
    }
  }
  return null;
}

/** What the agent is told in place of the search's output. */
export const refusal = ({ path, bulk }) =>
  `This recursive grep of "${path}" would also read ${bulk.join(", ")}: ignored by Git, gigabytes, with copies of the sources. ` +
  "Nothing was run. Use `git grep -n --untracked <pattern> -- <paths or '*.rs'>` (grep's -E, -i, -l and -w work the same) or the Grep tool. " +
  "To search an ignored directory on purpose, name it as the path.";
