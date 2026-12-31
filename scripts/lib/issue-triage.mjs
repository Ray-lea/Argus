// Deterministic, rule-based issue and pull request triage logic (no AI, no I/O).
// Used by scripts/issue-triage.mjs, which runs from .github/workflows/issue-triage.yml
// and .github/workflows/nightly.yml.

export const ISSUE_REMIND_DAYS = 7;
export const ISSUE_CLOSE_DAYS = 7;
export const PR_REMIND_DAYS = 14;
export const PR_CLOSE_DAYS = 7;
export const REOPEN_DAYS = 30;
export const LOCK_DAYS = 90;
export const LOCK_LIMIT = 50;

export const DAY_MS = 86_400_000;

/** Repository roles that count as maintainers (CONTRIBUTOR does not). */
export const MAINTAINERS = ["OWNER", "MEMBER", "COLLABORATOR"];

export const LABELS = {
  NEEDS_TRIAGE: "needs-triage",
  NEEDS_INFO: "needs-info",
  CONFIRMED: "confirmed",
  PLANNED: "planned",
  OUT_OF_SCOPE: "out-of-scope",
  WAITING_FOR_AUTHOR: "waiting-for-author",
  NEEDS_SCREENSHOT: "needs-screenshot",
  DUPLICATE: "duplicate",
  WONTFIX: "wontfix",
  HARDWARE: "hardware-support",
};

/** Status labels on an issue that mean it does not need `needs-triage`. */
export const ISSUE_STATUS_LABELS = [
  LABELS.NEEDS_TRIAGE,
  LABELS.NEEDS_INFO,
  LABELS.CONFIRMED,
  LABELS.PLANNED,
];

/** Status labels on an open pull request that mean it already has a triage state. */
export const PR_STATUS_LABELS = [
  LABELS.NEEDS_TRIAGE,
  LABELS.WAITING_FOR_AUTHOR,
  LABELS.CONFIRMED,
  LABELS.PLANNED,
];

/** Labels checked when backfilling existing open pull requests. */
export const PR_BACKFILL_SKIP_LABELS = [
  LABELS.NEEDS_TRIAGE,
  LABELS.WAITING_FOR_AUTHOR,
];

/** Labels that clear `needs-triage` when added manually in the web UI. */
export const WEB_TRIAGE_LABELS = [
  LABELS.CONFIRMED,
  LABELS.PLANNED,
  LABELS.NEEDS_INFO,
  LABELS.OUT_OF_SCOPE,
  LABELS.WONTFIX,
  LABELS.DUPLICATE,
];

/** File path prefixes in a pull request that count as affecting the UI. */
export const UI_PATH_PREFIXES = [
  "src-gpui/",
  "crates/argus-view-logic/",
  "website/src/",
  "locales/",
];

export const DIGEST_CATEGORY = "General";
export const DIGEST_TITLE = "维护周报 / Weekly maintenance digest";

export const marker = (kind) => `<!-- issue-triage:${kind} -->`;

export const MARKERS = {
  INFO: marker("info"),
  REMINDER: marker("reminder"),
  CLOSE: marker("close"),
  PR_WAITING: marker("pr-waiting"),
  PR_REMINDER: marker("pr-reminder"),
  PR_CLOSE: marker("pr-close"),
  DUP: marker("dup"),
  DUP_PR: marker("dup-pr"),
  SCOPE: marker("scope"),
  WONTFIX: marker("wontfix"),
  SCREENSHOT: marker("screenshot"),
  DIGEST: marker("digest"),
  HARDWARE: marker("hardware"),
};

/** Marker for overlapping added files across open pull requests. */
export function dupFilesMarker(prNumbers) {
  const sorted = [...new Set(prNumbers.map(Number))].sort((a, b) => a - b);
  return `<!-- issue-triage:dup-files ${sorted.join(",")} -->`;
}

export const INFO_ITEMS = {
  logs: {
    zh: "诊断日志：在“关于”页单击“打开日志文件夹”，附上涵盖问题发生时间的 `argus.log` 与 `argus.1.log` 至 `argus.3.log`，并注明问题时间与时区。",
    en: 'Diagnostic logs: on the About page, click "Open log folder" and attach the `argus.log` and `argus.1.log` to `argus.3.log` files that cover the time of the problem. Give the time and the time zone.',
  },
  steps: {
    zh: "发生经过：当时所在的页面、所做的操作和发生频率。",
    en: "Steps: the page, the actions and how often it happens.",
  },
  diag: {
    zh: "诊断信息：在“关于”页单击“复制诊断信息”，粘贴到回复中。",
    en: 'Diagnostic information: on the About page, click "Copy diagnostic information" and paste it into a reply.',
  },
  shot: {
    zh: "截图或录屏：显示问题所在的画面。",
    en: "Screenshots or a recording that show the problem.",
  },
  perfmon: {
    zh: "可靠性监视器记录：按 Win+R 运行 `perfmon /rel`，附上问题发生时的记录，包括事件来源与 ID。",
    en: "Reliability Monitor records: press Win+R, run `perfmon /rel`, and attach the records from the time of the problem, with the event sources and IDs.",
  },
  report: {
    zh: "硬件适配报告：在“关于”页的“硬件适配”中单击“查看”，再单击“复制报告”，粘贴到回复中。",
    en: 'Hardware support report: on the About page, find "Hardware support", click "View", then click "Copy report" and paste it into a reply.',
  },
};

export const INFO_FALLBACK_ITEM = {
  zh: "请按 Issue 模板补充缺少的信息。",
  en: "The information that the issue template asks for.",
};

export const INFO_ALIASES = {
  log: "logs",
  repro: "steps",
  version: "diag",
  screenshot: "shot",
};

const KNOWN_COMMANDS = new Set(["dup", "info", "scope", "wontfix", "confirm", "plan"]);

/** Whether a GitHub user object represents a bot account. */
export function isBot(user) {
  return Boolean(user && (user.type === "Bot" || user.login?.endsWith("[bot]")));
}

/** Whether a GitHub user/actor object is `github-actions` (`github-actions[bot]`). */
export function isActionsBot(user) {
  return Boolean(user?.login && user.login.replace(/\[bot\]$/, "") === "github-actions");
}

/** Whether the actor has maintainer privileges in the repository. */
export function isMaintainer(association, user = null) {
  return !isBot(user) && MAINTAINERS.includes(association);
}

/** Whether `actor` is the creator of the issue or pull request (`owner`), and not a bot. */
export function isAuthor(actor, owner) {
  return !isBot(actor) && Boolean(actor?.login && owner?.login) && actor.login === owner.login;
}

/** Extracts label names from strings or GitHub `{ name }` label objects. */
export function labelNames(labels) {
  if (!Array.isArray(labels)) return [];
  return labels
    .map((label) => (typeof label === "string" ? label : label?.name))
    .filter((name) => typeof name === "string" && name.length > 0);
}

/** Whether `comments` already contain a `github-actions` comment with `markerText`. */
export function hasBotMarker(comments, markerText) {
  if (!Array.isArray(comments) || !markerText) return false;
  return comments.some((c) => isActionsBot(c?.user ?? c?.author ?? c?.actor) && Boolean(c?.body?.includes(markerText)));
}

function withMarker(zh, en, mark) {
  return `${zh}\n\n${en}\n\n${mark}`;
}

export function infoMessage(items = []) {
  const entries = items.length > 0 ? items.map((key) => INFO_ITEMS[key]) : [INFO_FALLBACK_ITEM];
  const zhList = entries.map((entry) => `- ${entry.zh}`).join("\n");
  const enList = entries.map((entry) => `- ${entry.en}`).join("\n");
  const zh = `处理此问题还需要以下信息，请在此回复：

${zhList}

回复后标签会自动更新。${ISSUE_REMIND_DAYS} 天后仍未补充时会提醒一次，再过 ${ISSUE_CLOSE_DAYS} 天自动关闭；关闭后 ${REOPEN_DAYS} 天内回复会自动重新打开。`;
  const en = `To look into this issue, we need the following. Reply here with:

${enList}

The labels update when you reply. If nothing is added in ${ISSUE_REMIND_DAYS} days, there will be one reminder, and the issue closes ${ISSUE_CLOSE_DAYS} days after that. A reply within ${REOPEN_DAYS} days of closing reopens it.`;
  return withMarker(zh, en, MARKERS.INFO);
}

export function reminderMessage(author) {
  return withMarker(
    `@${author} 此 Issue 仍在等待补充上方所需的信息，${ISSUE_CLOSE_DAYS} 天内仍未补充时将自动关闭。`,
    `@${author} This issue is still waiting for the information requested above. It closes automatically if nothing is added in ${ISSUE_CLOSE_DAYS} days.`,
    MARKERS.REMINDER,
  );
}

export function closeMessage() {
  const total = ISSUE_REMIND_DAYS + ISSUE_CLOSE_DAYS;
  return withMarker(
    `所需信息超过 ${total} 天未补充，此 Issue 已自动关闭。${REOPEN_DAYS} 天内在此回复补充即可自动重新打开；之后请新开 Issue 并附上信息。`,
    `This issue closed automatically because the requested information was not added in ${total} days. A reply with the information within ${REOPEN_DAYS} days reopens it. After that, open a new issue with the information.`,
    MARKERS.CLOSE,
  );
}

export function prWaitingMessage() {
  return withMarker(
    `请按上方的审查意见修改。${PR_REMIND_DAYS} 天内没有新的提交或回复时会提醒一次，再过 ${PR_CLOSE_DAYS} 天自动关闭；关闭后 ${REOPEN_DAYS} 天内回复会自动重新打开。`,
    `Please update the pull request as the review above asks. If there is no new commit or reply in ${PR_REMIND_DAYS} days, there will be one reminder, and the pull request closes ${PR_CLOSE_DAYS} days after that. A reply within ${REOPEN_DAYS} days of closing reopens it.`,
    MARKERS.PR_WAITING,
  );
}

export function prReminderMessage(author) {
  return withMarker(
    `@${author} 此拉取请求仍在等待按上方意见修改，${PR_CLOSE_DAYS} 天内没有新的提交或回复时将自动关闭。`,
    `@${author} This pull request is still waiting for the changes requested above. It closes automatically if there is no new commit or reply in ${PR_CLOSE_DAYS} days.`,
    MARKERS.PR_REMINDER,
  );
}

export function prCloseMessage() {
  const total = PR_REMIND_DAYS + PR_CLOSE_DAYS;
  return withMarker(
    `超过 ${total} 天没有新的提交或回复，此拉取请求已自动关闭。${REOPEN_DAYS} 天内在此回复即可自动重新打开。`,
    `This pull request closed automatically because there was no new commit or reply in ${total} days. A reply within ${REOPEN_DAYS} days reopens it.`,
    MARKERS.PR_CLOSE,
  );
}

export function dupMessage(number) {
  return withMarker(
    `此问题与 #${number} 重复，已关闭，后续进展请在 #${number} 查看。如情况不同，请在此说明区别。`,
    `Closed as a duplicate of #${number}. Follow #${number} for progress. If your case is different, explain the difference here.`,
    MARKERS.DUP,
  );
}

export function dupPrMessage(number) {
  return withMarker(
    `此拉取请求与 #${number} 重复，已关闭。`,
    `Closed as a duplicate of #${number}.`,
    MARKERS.DUP_PR,
  );
}

export function scopeMessage(repo) {
  const discussions = `https://github.com/${repo}/discussions`;
  return withMarker(
    `此需求超出 Argus 的范围，暂不考虑，已关闭。欢迎在[讨论区](${discussions})继续交流。`,
    `This is outside the scope of Argus, so it is closed. You are welcome to continue in [Discussions](${discussions}).`,
    MARKERS.SCOPE,
  );
}

export function wontfixMessage() {
  return withMarker(
    "经评估，暂不处理此问题，已关闭。",
    "After review, this will not be worked on, so it is closed.",
    MARKERS.WONTFIX,
  );
}

export function screenshotMessage() {
  return withMarker(
    "此拉取请求改动了界面相关的文件，但正文中没有截图。请按模板在“改动后界面截图”一节附上改动后的实际界面；不涉及界面变化时，在该节写明“不涉及 UI / No UI changes”。补充后标签会自动移除。",
    'This pull request changes files that affect the interface, but its description has no screenshots. Add screenshots of the resulting UI under "UI screenshots" as the template asks. If nothing visible changes, write "No UI changes" in that section. The label is removed once that is done.',
    MARKERS.SCREENSHOT,
  );
}

/**
 * The hardware code of an issue, such as `amd-smu:004C0007`: what Argus puts
 * in the title and in the form's field. Only an explicit, unambiguous primary
 * in a report can replace those fields. Other items are for the search index.
 */
export function hardwareCode({ title, body } = {}) {
  const code = /(?<![\w-])(?:amd-smu|cpu|superio|memory|disk|usb-bridge|gpu|reading):[0-9a-z][0-9a-z.:-]{1,95}/i;
  const text = stripHtmlComments(body).replace(/\r/g, "");
  const field = /^###[^\n]*\bHardware code\s*\n+([^\n]*)/im.exec(text);
  const found = code.exec(title ?? "") ?? code.exec(field?.[1] ?? "");
  if (found) return found[0].replace(/[.:-]+$/, "").toLowerCase();
  const primary = new Set();
  for (const [, value] of text.matchAll(/^\*\*Argus hardware support report\*\*\n+- Primary: `([^`\n]+)` *$/gm)) {
    if (code.exec(value)?.[0] === value) primary.add(value.toLowerCase());
  }
  return primary.size === 1 ? [...primary][0] : null;
}

/** The issue that already collects data for `code`: the oldest open one, else the newest closed one. */
export function findHardwareIssue(code, number, issues) {
  const same = issues
    .filter((item) => !item.pull_request && item.number !== number && hardwareCode(item) === code)
    .sort((a, b) => a.number - b.number);
  return same.find((item) => item.state === "open") ?? same.at(-1) ?? null;
}

export function hardwareMessage({ number, state }) {
  if (state === "open") {
    return withMarker(
      `#${number} 正在收集同一硬件的数据。请把报告也回复到 #${number}，多份数据有助于核对读数，后续进展在该 Issue 中更新。`,
      `#${number} already collects data for the same hardware. Please also post your report in #${number}: more data helps to check the values, and progress is posted there.`,
      MARKERS.HARDWARE,
    );
  }
  return withMarker(
    `同一硬件此前已在 #${number} 中处理。请先更新 Argus 与特权服务到最新版本；更新后仍提示未适配时，在此说明当前版本。`,
    `The same hardware was handled in #${number}. Update Argus and the privileged service to the latest version first. If Argus still says that it is not supported, give the version here.`,
    MARKERS.HARDWARE,
  );
}

/**
 * Formats the duplicate added files warning.
 * `overlaps` is an array of `{ path, prs: number[] }`.
 */
export function dupFilesMessage(overlaps) {
  const normalized = [...overlaps]
    .map(({ path, prs }) => ({
      path,
      prs: [...new Set(prs.map(Number))].sort((a, b) => a - b),
    }))
    .filter((entry) => entry.prs.length > 0)
    .sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  const allPrs = normalized.flatMap((entry) => entry.prs);
  const zhLines = normalized.map(({ path, prs }) => `- \`${path}\`：${prs.map((n) => `#${n}`).join("、")}`).join("\n");
  const enLines = normalized.map(({ path, prs }) => `- \`${path}\`: ${prs.map((n) => `#${n}`).join(", ")}`).join("\n");
  return withMarker(
    `以下文件也由其他打开的拉取请求新增，可能是重复的工作，请先协调：\n\n${zhLines}`,
    `These files are also added by other open pull requests, which may be duplicate work. Please coordinate first:\n\n${enLines}`,
    dupFilesMarker(allPrs),
  );
}

/** Removes HTML comments while preserving line breaks around them. */
export function stripHtmlComments(text) {
  return (text ?? "").replace(/<!--[\s\S]*?(?:-->|$)/g, (comment) => (comment.includes("\n") ? "\n" : ""));
}

/** Non-code, non-quoted lines of a comment body. */
function plainCommentLines(body) {
  const lines = [];
  let fence = null;
  for (const line of stripHtmlComments(body).split(/\r?\n/)) {
    if (fence) {
      const closeChar = fence[0] === "`" ? "`" : "~";
      if (new RegExp(String.raw`^\s*${closeChar}{${fence.length},}\s*$`).test(line)) {
        fence = null;
      }
      continue;
    }
    if (/^\s*>/.test(line)) continue;
    const open = /^\s*(`{3,}|~{3,})(.*)$/.exec(line);
    if (open && !(open[1][0] === "`" && open[2].includes("`"))) {
      fence = open[1];
      continue;
    }
    lines.push(line);
  }
  return lines;
}

/**
 * Parses `123`, `#123`, or a full GitHub Issue/PR URL of `repo` (`owner/name`)
 * into a positive issue/PR number, or returns null.
 */
export function parseIssueRef(raw, repo) {
  const token = (raw ?? "").trim();
  if (!token) return null;
  const bare = /^#?([1-9]\d*)$/.exec(token);
  if (bare) return Number(bare[1]);
  const url = /^https:\/\/github\.com\/([^/\s]+)\/([^/\s]+)\/(?:issues|pull)\/([1-9]\d*)(?:[/?#]\S*)?$/i.exec(token);
  if (!url) return null;
  const fullRepo = `${url[1]}/${url[2]}`;
  if (repo && fullRepo.toLowerCase() !== repo.toLowerCase()) return null;
  return Number(url[3]);
}

/** Resolves a single `/info` item name or alias into its canonical key, or null. */
export function resolveInfoItem(name) {
  const key = (name ?? "").trim().toLowerCase();
  if (!key) return null;
  if (Object.hasOwn(INFO_ITEMS, key)) return key;
  if (Object.hasOwn(INFO_ALIASES, key)) return INFO_ALIASES[key];
  return null;
}

/**
 * Parses maintainer slash commands from a comment body line by line.
 * Unknown `/xxx` commands, fenced code blocks, and `>` blockquotes are ignored.
 * Known commands with invalid arguments return `{ command, ok: false, error, raw }`.
 */
export function parseCommands(body, { repo } = {}) {
  const commands = [];
  for (const rawLine of plainCommentLines(body)) {
    const trimmed = rawLine.trim();
    if (!trimmed.startsWith("/")) continue;
    const match = /^\/([a-z0-9_-]+)(?:\s+(.*))?$/i.exec(trimmed);
    if (!match) continue;
    const command = match[1].toLowerCase();
    if (!KNOWN_COMMANDS.has(command)) continue;
    const rest = (match[2] ?? "").trim();

    if (command === "dup") {
      const targetNumber = parseIssueRef(rest, repo);
      if (!targetNumber) {
        commands.push({
          command: "dup",
          ok: false,
          raw: trimmed,
          error: `Invalid /dup target: ${rest || "(empty)"}`,
        });
      } else {
        commands.push({ command: "dup", ok: true, raw: trimmed, targetNumber });
      }
      continue;
    }

    if (command === "info") {
      const tokens = rest ? rest.split(/[\s,]+/).filter(Boolean) : [];
      const items = [];
      const unknown = [];
      for (const token of tokens) {
        const resolved = resolveInfoItem(token);
        if (!resolved) unknown.push(token);
        else if (!items.includes(resolved)) items.push(resolved);
      }
      if (unknown.length > 0) {
        commands.push({
          command: "info",
          ok: false,
          raw: trimmed,
          error: `Unknown /info item(s): ${unknown.join(", ")}`,
        });
      } else {
        commands.push({ command: "info", ok: true, raw: trimmed, items });
      }
      continue;
    }

    // Commands that take no arguments: /scope, /wontfix, /confirm, /plan.
    if (rest) {
      commands.push({
        command,
        ok: false,
        raw: trimmed,
        error: `Unexpected argument(s) for /${command}: ${rest}`,
      });
    } else {
      commands.push({ command, ok: true, raw: trimmed });
    }
  }
  return commands;
}

/**
 * Produces the label, message, and close plan for one parsed command.
 * For `dup`, `context.target` is `{ number, nodeId, isPr }` or null if missing.
 */
export function planCommand(cmd, { isPr, currentNumber, isOpen = true, repo, target = null }) {
  if (!cmd.ok) return { ok: false, error: cmd.error };

  switch (cmd.command) {
    case "dup": {
      if (!target) {
        return { ok: false, error: `Target #${cmd.targetNumber} does not exist` };
      }
      if (target.number === currentNumber) {
        return { ok: false, error: `Cannot mark #${currentNumber} as a duplicate of itself` };
      }
      if (!isPr && target.isPr) {
        return { ok: false, error: `Issue #${currentNumber} cannot be a duplicate of pull request #${target.number}` };
      }
      if (isPr) {
        return {
          ok: true,
          message: dupPrMessage(target.number),
          addLabels: [LABELS.DUPLICATE],
          removeLabels: [LABELS.NEEDS_TRIAGE, LABELS.WAITING_FOR_AUTHOR],
          close: isOpen ? { method: "pr" } : null,
        };
      }
      return {
        ok: true,
        message: dupMessage(target.number),
        addLabels: [LABELS.DUPLICATE],
        removeLabels: [LABELS.NEEDS_TRIAGE, LABELS.NEEDS_INFO],
        close: isOpen ? { method: "graphql-duplicate", duplicateNodeId: target.nodeId } : null,
      };
    }

    case "info": {
      if (isPr) {
        return {
          ok: true,
          message: prWaitingMessage(),
          addLabels: [LABELS.WAITING_FOR_AUTHOR],
          removeLabels: [LABELS.NEEDS_TRIAGE],
          close: null,
        };
      }
      return {
        ok: true,
        message: infoMessage(cmd.items),
        addLabels: [LABELS.NEEDS_INFO],
        removeLabels: [LABELS.NEEDS_TRIAGE],
        close: null,
      };
    }

    case "scope":
      return {
        ok: true,
        message: scopeMessage(repo),
        addLabels: [LABELS.OUT_OF_SCOPE],
        removeLabels: [LABELS.NEEDS_TRIAGE, LABELS.NEEDS_INFO],
        close: isOpen ? (isPr ? { method: "pr" } : { method: "issue-not-planned" }) : null,
      };

    case "wontfix":
      return {
        ok: true,
        message: wontfixMessage(),
        addLabels: [LABELS.WONTFIX],
        removeLabels: [LABELS.NEEDS_TRIAGE, LABELS.NEEDS_INFO],
        close: isOpen ? (isPr ? { method: "pr" } : { method: "issue-not-planned" }) : null,
      };

    case "confirm":
      return {
        ok: true,
        message: null,
        addLabels: [LABELS.CONFIRMED],
        removeLabels: [LABELS.NEEDS_TRIAGE, LABELS.NEEDS_INFO],
        close: null,
      };

    case "plan":
      return {
        ok: true,
        message: null,
        addLabels: [LABELS.PLANNED],
        removeLabels: [LABELS.NEEDS_TRIAGE, LABELS.NEEDS_INFO],
        close: null,
      };

    default:
      return { ok: false, error: `Unsupported command: ${cmd.command}` };
  }
}

/**
 * Evaluates what to do when the author of an issue or pull request acts
 * (comments, edits the issue body, or pushes new commits to the PR).
 */
export function evaluateAuthorAction({
  isPr,
  state,
  labels,
  closedAt = null,
  closedBy = null,
  comments = [],
  now = Date.now(),
}) {
  const waitingLabel = isPr ? LABELS.WAITING_FOR_AUTHOR : LABELS.NEEDS_INFO;
  const current = new Set(labelNames(labels));
  if (!current.has(waitingLabel)) return { action: "none" };

  if (state === "open") {
    return {
      action: "requeue",
      addLabels: [LABELS.NEEDS_TRIAGE],
      removeLabels: [waitingLabel],
    };
  }

  if (state === "closed") {
    if (!isActionsBot(closedBy)) return { action: "none" };
    const closeMarker = isPr ? MARKERS.PR_CLOSE : MARKERS.CLOSE;
    if (!hasBotMarker(comments, closeMarker)) return { action: "none" };
    const closedMs = closedAt ? Date.parse(closedAt) : Number.NaN;
    const nowMs = typeof now === "number" ? now : Date.parse(now);
    if (!Number.isFinite(closedMs) || nowMs < closedMs || nowMs - closedMs >= REOPEN_DAYS * DAY_MS) {
      return { action: "none" };
    }
    return {
      action: "reopen",
      addLabels: [LABELS.NEEDS_TRIAGE],
      removeLabels: [waitingLabel],
    };
  }

  return { action: "none" };
}

/** Whether a newly opened issue needs `needs-triage`. */
export function shouldTriageOpenedIssue({ authorAssociation, user, labels }) {
  if (isBot(user) || isMaintainer(authorAssociation, user)) return false;
  const current = labelNames(labels);
  return !current.some((label) => ISSUE_STATUS_LABELS.includes(label));
}

/** Whether adding `addedLabel` manually should clear `needs-triage`. */
export function shouldRemoveTriageOnLabeled({ sender, addedLabel, currentLabels }) {
  if (isBot(sender)) return false;
  if (!WEB_TRIAGE_LABELS.includes(addedLabel)) return false;
  return labelNames(currentLabels).includes(LABELS.NEEDS_TRIAGE);
}

/** Whether an opened or reopened pull request needs `needs-triage`. */
export function shouldTriageOpenedPr({ authorAssociation, user, labels }) {
  if (isBot(user) || isMaintainer(authorAssociation, user)) return false;
  const current = labelNames(labels);
  return !current.some((label) => PR_STATUS_LABELS.includes(label));
}

/** Whether any changed file in a pull request touches UI-related directories. */
export function touchesUiPaths(files) {
  if (!Array.isArray(files)) return false;
  return files.some((entry) => {
    const filename = typeof entry === "string" ? entry : entry?.filename;
    return typeof filename === "string" && UI_PATH_PREFIXES.some((prefix) => filename.startsWith(prefix));
  });
}

/** Whether a pull request body embeds or links to an image or screen recording. */
export function hasMediaAttachment(body) {
  const clean = stripHtmlComments(body);
  if (!clean) return false;
  if (/!\[[^\]\n]*\]\(\s*[^)\s]+[^)\n]*\)/.test(clean)) return true;
  if (/<img\b/i.test(clean) || /<video\b/i.test(clean)) return true;
  if (/github\.com\/user-attachments\/assets\/\S+/i.test(clean)) return true;
  if (/(?:https?:\/\/[^\s)>\]"']+|\]\(\s*[^\s)]+)\.(?:png|jpe?g|gif|webp|mp4|webm)(?:[?#][^\s)>\]"']*)?(?![a-z0-9_-])/i.test(clean)) {
    return true;
  }
  return false;
}

/** Whether a pull request body explicitly declares no visible UI changes. */
export function hasUiExemption(body) {
  return /(?:不涉及\s*UI|no\s+ui\s+changes)/i.test(stripHtmlComments(body));
}

/** Decides whether a pull request should gain or lose `needs-screenshot`. */
export function evaluatePrScreenshot({ draft, files, body, labels, comments = [] }) {
  if (draft) return { action: "skip" };
  const needsScreenshot = touchesUiPaths(files) && !hasMediaAttachment(body) && !hasUiExemption(body);
  const hasLabel = labelNames(labels).includes(LABELS.NEEDS_SCREENSHOT);

  if (needsScreenshot) {
    const alreadyWarned = hasBotMarker(comments, MARKERS.SCREENSHOT);
    return {
      action: "flag",
      addLabel: !hasLabel,
      postMessage: !alreadyWarned,
      message: alreadyWarned ? null : screenshotMessage(),
    };
  }

  if (hasLabel) {
    return { action: "unflag", removeLabel: true };
  }
  return { action: "none" };
}

/**
 * Finds files with `status === "added"` in `prFiles` that are also `added` in
 * `otherPrsFiles` (`Array<{ number, files: Array<{ filename, status }> }>`).
 */
export function findDuplicateAddedFiles(prFiles, otherPrsFiles) {
  const addedHere = new Set(
    (prFiles ?? [])
      .filter((file) => file?.status === "added" && typeof file.filename === "string")
      .map((file) => file.filename),
  );
  if (addedHere.size === 0) {
    return { overlaps: [], involvedPrs: [], marker: null, message: null };
  }

  const byPath = new Map();
  for (const other of (otherPrsFiles ?? []).slice(0, 100)) {
    for (const file of other?.files ?? []) {
      if (file?.status !== "added" || !addedHere.has(file.filename)) continue;
      const list = byPath.get(file.filename) ?? [];
      if (!list.includes(other.number)) list.push(other.number);
      byPath.set(file.filename, list);
    }
  }

  if (byPath.size === 0) {
    return { overlaps: [], involvedPrs: [], marker: null, message: null };
  }

  const overlaps = [...byPath.entries()]
    .map(([path, prs]) => ({ path, prs: prs.sort((a, b) => a - b) }))
    .sort((a, b) => (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  const involvedPrs = [...new Set(overlaps.flatMap((entry) => entry.prs))].sort((a, b) => a - b);
  return {
    overlaps,
    involvedPrs,
    marker: dupFilesMarker(involvedPrs),
    message: dupFilesMessage(overlaps),
  };
}

function isCommittedByAuthor(ev, authorLogin) {
  const actorObj = ev.actor ?? ev.user ?? (ev.author?.login ? ev.author : null);
  if (actorObj?.login) {
    return !isBot(actorObj) && actorObj.login === authorLogin;
  }
  // Git commit metadata when no GitHub account is linked to the commit email.
  const email = (ev.author?.email ?? "").toLowerCase();
  const name = (ev.author?.name ?? "").toLowerCase();
  const committerEmail = (ev.committer?.email ?? "").toLowerCase();
  if (email.includes("[bot]") || name.endsWith("[bot]") || committerEmail.includes("[bot]")) {
    return false;
  }
  if (!email && !name) return false;
  const loginLower = authorLogin.toLowerCase();
  if (name === loginLower) return true;
  if (email === `${loginLower}@users.noreply.github.com` || email.endsWith(`+${loginLower}@users.noreply.github.com`)) {
    return true;
  }
  // Unlinked contributor commit email (not GitHub web merge by someone else).
  return committerEmail !== "noreply@github.com";
}

function isTimelineAuthorActivity(ev, authorLogin, isPr, afterMs) {
  if (!ev || !authorLogin) return false;
  if (ev.event === "commented") {
    const actor = ev.user ?? ev.actor;
    const at = Date.parse(ev.created_at);
    return Number.isFinite(at) && at > afterMs && !isBot(actor) && actor?.login === authorLogin;
  }
  if (!isPr) return false;

  if (ev.event === "committed") {
    const at = Date.parse(ev.created_at ?? ev.committer?.date ?? ev.author?.date);
    return Number.isFinite(at) && at > afterMs && isCommittedByAuthor(ev, authorLogin);
  }
  if (ev.event === "head_ref_force_pushed") {
    const at = Date.parse(ev.created_at);
    return Number.isFinite(at) && at > afterMs && !isBot(ev.actor) && ev.actor?.login === authorLogin;
  }
  if (ev.event === "reviewed") {
    const actor = ev.user ?? ev.actor;
    const at = Date.parse(ev.submitted_at ?? ev.created_at);
    return Number.isFinite(at) && at > afterMs && !isBot(actor) && actor?.login === authorLogin;
  }
  if (ev.event === "line-commented" || ev.event === "review_commented") {
    if (Array.isArray(ev.comments)) {
      return ev.comments.some((c) => {
        const actor = c?.user ?? c?.actor;
        const at = Date.parse(c?.created_at);
        return Number.isFinite(at) && at > afterMs && !isBot(actor) && actor?.login === authorLogin;
      });
    }
    const actor = ev.user ?? ev.actor;
    const at = Date.parse(ev.created_at);
    return Number.isFinite(at) && at > afterMs && !isBot(actor) && actor?.login === authorLogin;
  }
  return false;
}

/**
 * Evaluates nightly timeout state for an open `needs-info` issue or open
 * `waiting-for-author` pull request from its timeline events.
 */
export function evaluateTimeout({ isPr, authorLogin, labels, timeline = [], now = Date.now() }) {
  const current = new Set(labelNames(labels));
  if (current.has(LABELS.CONFIRMED) || current.has(LABELS.PLANNED)) {
    return { action: "skip", reason: "confirmed-or-planned" };
  }
  const waitingLabel = isPr ? LABELS.WAITING_FOR_AUTHOR : LABELS.NEEDS_INFO;
  if (!current.has(waitingLabel)) {
    return { action: "skip", reason: "missing-waiting-label" };
  }

  let labeledAtMs = Number.NaN;
  for (const ev of timeline) {
    if (ev?.event === "labeled" && ev.label?.name === waitingLabel) {
      const at = Date.parse(ev.created_at);
      if (Number.isFinite(at) && (!Number.isFinite(labeledAtMs) || at >= labeledAtMs)) {
        labeledAtMs = at;
      }
    }
  }
  if (!Number.isFinite(labeledAtMs)) {
    return { action: "skip", reason: "no-labeled-event" };
  }

  for (const ev of timeline) {
    if (isTimelineAuthorActivity(ev, authorLogin, isPr, labeledAtMs)) {
      return {
        action: "requeue",
        addLabels: [LABELS.NEEDS_TRIAGE],
        removeLabels: [waitingLabel],
      };
    }
  }

  const reminderMarkers = isPr ? [MARKERS.PR_REMINDER, MARKERS.REMINDER] : [MARKERS.REMINDER];
  let reminderAtMs = Number.NaN;
  for (const ev of timeline) {
    if (ev?.event !== "commented") continue;
    const at = Date.parse(ev.created_at);
    if (!Number.isFinite(at) || at <= labeledAtMs) continue;
    if (!isActionsBot(ev.user ?? ev.actor)) continue;
    if (reminderMarkers.some((mark) => ev.body?.includes(mark))) {
      if (!Number.isFinite(reminderAtMs) || at < reminderAtMs) reminderAtMs = at;
    }
  }

  const nowMs = typeof now === "number" ? now : Date.parse(now);
  const remindDays = isPr ? PR_REMIND_DAYS : ISSUE_REMIND_DAYS;
  const closeDays = isPr ? PR_CLOSE_DAYS : ISSUE_CLOSE_DAYS;

  if (!Number.isFinite(reminderAtMs)) {
    if (nowMs - labeledAtMs >= remindDays * DAY_MS) {
      return {
        action: "remind",
        message: isPr ? prReminderMessage(authorLogin) : reminderMessage(authorLogin),
        expectedCloseAtMs: nowMs + closeDays * DAY_MS,
      };
    }
    return { action: "none" };
  }

  if (nowMs - reminderAtMs >= closeDays * DAY_MS) {
    return {
      action: "close",
      message: isPr ? prCloseMessage() : closeMessage(),
      closeMethod: isPr ? "pr" : "issue-not-planned",
    };
  }

  return {
    action: "none",
    reminded: true,
    reminderAtMs,
    expectedCloseAtMs: reminderAtMs + closeDays * DAY_MS,
  };
}

/** UTC `YYYY-MM-DD` cutoff date (`today - LOCK_DAYS`) for locking inactive closed items. */
export function lockCutoffDate(now = Date.now()) {
  const d = new Date(now);
  const cutoff = new Date(Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate() - LOCK_DAYS));
  return cutoff.toISOString().slice(0, 10);
}

/** Whether `now` falls on Monday in UTC. */
export function isMondayUtc(now = Date.now()) {
  return new Date(now).getUTCDay() === 1;
}

/** Whether an issue's timeline shows `needs-info` was previously removed (`unlabeled`). */
export function hadNeedsInfoRemoved(timeline = []) {
  return timeline.some((ev) => ev?.event === "unlabeled" && ev.label?.name === LABELS.NEEDS_INFO);
}

export function formatUtcDate(time) {
  return new Date(time).toISOString().slice(0, 10);
}

export function formatUtcTimestamp(time) {
  return `${new Date(time).toISOString().slice(0, 16).replace("T", " ")} UTC`;
}

function sanitizeNoAt(text) {
  return String(text ?? "")
    .replace(/\r?\n+/g, " ")
    .replaceAll("@", "＠")
    .trim();
}

function sanitizeLogin(login) {
  return String(login ?? "")
    .replaceAll("@", "")
    .trim();
}

/** Whether the digest discussion got its digest on the UTC day of `now`: as its first post or as a comment. */
export function digestPostedOn(discussion, now = Date.now()) {
  const posts = [discussion, ...(discussion.comments?.nodes ?? [])];
  return posts.some((post) => isActionsBot(post.author) && Boolean(post.body?.includes(MARKERS.DIGEST)) && Boolean(post.createdAt) && formatUtcDate(post.createdAt) === formatUtcDate(now));
}

/**
 * Builds the weekly maintenance digest in Chinese Markdown.
 * Never outputs `@` (preventing mentions), and links items solely as `#number`.
 */
export function buildDigest({
  now = Date.now(),
  pendingIssues = [],
  repliedIssues = [],
  closingSoon = [],
  reviewablePrs = [],
  stats = { issuesOpened: 0, issuesClosed: 0, prsOpened: 0, prsClosed: 0 },
}) {
  const nowMs = typeof now === "number" ? now : Date.parse(now);

  const sortedPending = [...pendingIssues].sort((a, b) => Date.parse(a.created_at) - Date.parse(b.created_at));
  const shownPending = sortedPending.slice(0, 50);
  const pendingLines =
    shownPending.length > 0
      ? shownPending.map((issue) => {
          const days = Math.max(0, Math.floor((nowMs - Date.parse(issue.created_at)) / DAY_MS));
          return `- #${issue.number} ${sanitizeNoAt(issue.title)}（已等待 ${days} 天）`;
        })
      : ["暂无。"];
  if (sortedPending.length > 50) {
    pendingLines.push(`- 另有 ${sortedPending.length - 50} 条`);
  }

  const sortedReplied = [...repliedIssues].sort((a, b) => Date.parse(a.created_at) - Date.parse(b.created_at));
  const repliedLines =
    sortedReplied.length > 0
      ? sortedReplied.map((issue) => {
          const author = sanitizeLogin(issue.user?.login);
          const suffix = author ? `（作者：${author}）` : "";
          return `- #${issue.number} ${sanitizeNoAt(issue.title)}${suffix}`;
        })
      : ["暂无。"];

  const sortedClosing = [...closingSoon].sort((a, b) => a.expectedCloseAtMs - b.expectedCloseAtMs);
  const closingLines =
    sortedClosing.length > 0
      ? sortedClosing.map((item) => {
          const kind = item.isPr ? "PR" : "Issue";
          return `- #${item.number} ${sanitizeNoAt(item.title)}（${kind}，预计 ${formatUtcDate(item.expectedCloseAtMs)} 关闭）`;
        })
      : ["暂无。"];

  const sortedPrs = [...reviewablePrs].sort((a, b) => Date.parse(a.created_at) - Date.parse(b.created_at));
  const prLines =
    sortedPrs.length > 0
      ? sortedPrs.map((pr) => {
          const names = labelNames(pr.labels);
          const flags = [LABELS.NEEDS_SCREENSHOT]
            .filter((flag) => names.includes(flag))
            .map((flag) => `\`${flag}\``);
          const author = sanitizeLogin(pr.user?.login);
          const meta = [author ? `作者：${author}` : "", flags.join("、")].filter(Boolean).join("；");
          return `- #${pr.number} ${sanitizeNoAt(pr.title)}${meta ? `（${meta}）` : ""}`;
        })
      : ["暂无。"];

  return [
    "## 待处理的 Issue",
    "",
    ...pendingLines,
    "",
    "## 作者已补充、待复查",
    "",
    ...repliedLines,
    "",
    "## 即将超时关闭",
    "",
    ...closingLines,
    "",
    "## 待审查的 PR",
    "",
    ...prLines,
    "",
    "## 过去 7 天统计",
    "",
    `- Issue：新开 ${stats.issuesOpened ?? 0} 个，关闭 ${stats.issuesClosed ?? 0} 个`,
    `- PR：新开 ${stats.prsOpened ?? 0} 个，关闭 ${stats.prsClosed ?? 0} 个`,
    "",
    `生成时间：${formatUtcTimestamp(nowMs)}`,
    "",
    MARKERS.DIGEST,
  ].join("\n");
}

/** Whether an open issue or pull request from the list endpoint needs `needs-triage` during backfill. */
export function shouldBackfillItem(item) {
  if (!item) return false;
  if (item.state && item.state !== "open") return false;
  if (isBot(item.user) || isMaintainer(item.author_association, item.user)) return false;
  const names = labelNames(item.labels);
  const skip = item.pull_request ? PR_BACKFILL_SKIP_LABELS : ISSUE_STATUS_LABELS;
  return !names.some((label) => skip.includes(label));
}

/** Filters a mixed list of open issues and pull requests down to those needing `needs-triage`. */
export function selectForBackfill(items) {
  return (items ?? []).filter(shouldBackfillItem);
}
