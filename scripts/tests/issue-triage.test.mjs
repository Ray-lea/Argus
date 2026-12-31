import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { createTriageClient, handleEvent, parseCliArgs, runBackfill, runNightly } from "../issue-triage.mjs";
import {
  DAY_MS,
  DIGEST_TITLE,
  ISSUE_CLOSE_DAYS,
  ISSUE_REMIND_DAYS,
  LOCK_DAYS,
  LOCK_LIMIT,
  MAINTAINERS,
  MARKERS,
  PR_CLOSE_DAYS,
  PR_REMIND_DAYS,
  REOPEN_DAYS,
  buildDigest,
  closeMessage,
  dupFilesMarker,
  dupFilesMessage,
  dupMessage,
  dupPrMessage,
  evaluateAuthorAction,
  evaluatePrScreenshot,
  evaluateTimeout,
  findDuplicateAddedFiles,
  findHardwareIssue,
  hadNeedsInfoRemoved,
  hardwareCode,
  hardwareMessage,
  hasBotMarker,
  hasMediaAttachment,
  hasUiExemption,
  infoMessage,
  isAuthor,
  isBot,
  isMaintainer,
  isMondayUtc,
  lockCutoffDate,
  parseCommands,
  parseIssueRef,
  planCommand,
  prCloseMessage,
  prReminderMessage,
  prWaitingMessage,
  reminderMessage,
  scopeMessage,
  screenshotMessage,
  selectForBackfill,
  shouldRemoveTriageOnLabeled,
  shouldTriageOpenedIssue,
  shouldTriageOpenedPr,
  touchesUiPaths,
  wontfixMessage,
} from "../lib/issue-triage.mjs";

const REPO = "Ray-lea/Argus";
const ROOT = fileURLToPath(new URL("../..", import.meta.url));

test("roles distinguish maintainers, contributors, authors, and bots", () => {
  assert.deepEqual(MAINTAINERS, ["OWNER", "MEMBER", "COLLABORATOR"]);
  for (const role of MAINTAINERS) {
    assert.ok(isMaintainer(role, { login: "alice", type: "User" }), role);
    assert.ok(!isMaintainer(role, { login: "app[bot]", type: "Bot" }), `${role} bot`);
  }
  assert.ok(!isMaintainer("CONTRIBUTOR", { login: "bob", type: "User" }));
  assert.ok(!isMaintainer("NONE", { login: "bob", type: "User" }));

  assert.ok(isBot({ login: "github-actions[bot]", type: "Bot" }));
  assert.ok(isBot({ login: "dependabot[bot]" }));
  assert.ok(!isBot({ login: "reporter", type: "User" }));

  assert.ok(isAuthor({ login: "reporter", type: "User" }, { login: "reporter" }));
  assert.ok(!isAuthor({ login: "other", type: "User" }, { login: "reporter" }));
  assert.ok(!isAuthor({ login: "reporter[bot]", type: "Bot" }, { login: "reporter[bot]" }));
});

test("parses maintainer commands across lines while ignoring code blocks, quotes, and unknown commands", () => {
  assert.equal(parseIssueRef("123", REPO), 123);
  assert.equal(parseIssueRef("#456", REPO), 456);
  assert.equal(parseIssueRef("https://github.com/Ray-lea/Argus/issues/789", REPO), 789);
  assert.equal(parseIssueRef("https://github.com/ray-lea/argus/pull/321#issuecomment-99", REPO), 321);
  assert.equal(parseIssueRef("https://github.com/other/repo/issues/789", REPO), null);
  assert.equal(parseIssueRef("0", REPO), null);
  assert.equal(parseIssueRef("abc", REPO), null);

  const comment = [
    "Thanks for reporting this!",
    "  /confirm  ",
    "/info log, repro version screenshot perfmon logs",
    "> /wontfix",
    "```text",
    "/scope",
    "```",
    "~~~",
    "/dup 999",
    "~~~",
    "<!--",
    "/dup 888",
    "-->",
    "/unknown-command something",
    "/plan",
    "/dup https://github.com/Ray-lea/Argus/issues/42",
  ].join("\n");

  const parsed = parseCommands(comment, { repo: REPO });
  assert.deepEqual(parsed, [
    { command: "confirm", ok: true, raw: "/confirm" },
    {
      command: "info",
      ok: true,
      raw: "/info log, repro version screenshot perfmon logs",
      items: ["logs", "steps", "diag", "shot", "perfmon"],
    },
    { command: "plan", ok: true, raw: "/plan" },
    {
      command: "dup",
      ok: true,
      raw: "/dup https://github.com/Ray-lea/Argus/issues/42",
      targetNumber: 42,
    },
  ]);

  // Bare `/info` produces empty items array (generic prompt).
  assert.deepEqual(parseCommands("/info", { repo: REPO }), [
    { command: "info", ok: true, raw: "/info", items: [] },
  ]);

  // Invalid known commands fail rather than silently vanishing.
  assert.equal(parseCommands("/dup https://github.com/other/repo/issues/1", { repo: REPO })[0].ok, false);
  assert.equal(parseCommands("/dup", { repo: REPO })[0].ok, false);
  assert.equal(parseCommands("/info bad_item", { repo: REPO })[0].ok, false);
  assert.equal(parseCommands("/scope unexpected", { repo: REPO })[0].ok, false);
});

test("plans label updates, messages, and closing methods for every command on issues and PRs", () => {
  // `/dup` on an open issue -> GraphQL closeIssue DUPLICATE.
  const dupIssue = planCommand(
    { command: "dup", ok: true, targetNumber: 10 },
    {
      isPr: false,
      currentNumber: 25,
      isOpen: true,
      repo: REPO,
      target: { number: 10, nodeId: "I_target10", isPr: false },
    },
  );
  assert.equal(dupIssue.ok, true);
  assert.deepEqual(dupIssue.addLabels, ["duplicate"]);
  assert.deepEqual(dupIssue.removeLabels, ["needs-triage", "needs-info"]);
  assert.deepEqual(dupIssue.close, { method: "graphql-duplicate", duplicateNodeId: "I_target10" });
  assert.ok(dupIssue.message.includes(MARKERS.DUP));

  // `/dup` on an already-closed issue posts message & updates labels without closing again.
  const dupClosed = planCommand(
    { command: "dup", ok: true, targetNumber: 10 },
    {
      isPr: false,
      currentNumber: 25,
      isOpen: false,
      repo: REPO,
      target: { number: 10, nodeId: "I_target10", isPr: false },
    },
  );
  assert.equal(dupClosed.close, null);

  // `/dup` validation errors: missing target, self, or PR target on an issue.
  assert.equal(
    planCommand(
      { command: "dup", ok: true, targetNumber: 99 },
      { isPr: false, currentNumber: 25, isOpen: true, repo: REPO, target: null },
    ).ok,
    false,
  );
  assert.equal(
    planCommand(
      { command: "dup", ok: true, targetNumber: 25 },
      {
        isPr: false,
        currentNumber: 25,
        isOpen: true,
        repo: REPO,
        target: { number: 25, nodeId: "I_25", isPr: false },
      },
    ).ok,
    false,
  );
  assert.equal(
    planCommand(
      { command: "dup", ok: true, targetNumber: 30 },
      {
        isPr: false,
        currentNumber: 25,
        isOpen: true,
        repo: REPO,
        target: { number: 30, nodeId: "PR_30", isPr: true },
      },
    ).ok,
    false,
  );

  // `/dup` on a PR accepts either an issue or a PR as target.
  const dupPr = planCommand(
    { command: "dup", ok: true, targetNumber: 30 },
    {
      isPr: true,
      currentNumber: 31,
      isOpen: true,
      repo: REPO,
      target: { number: 30, nodeId: "PR_30", isPr: true },
    },
  );
  assert.equal(dupPr.ok, true);
  assert.deepEqual(dupPr.addLabels, ["duplicate"]);
  assert.deepEqual(dupPr.removeLabels, ["needs-triage", "waiting-for-author"]);
  assert.deepEqual(dupPr.close, { method: "pr" });
  assert.ok(dupPr.message.includes(MARKERS.DUP_PR));

  // `/info` on issue vs PR.
  const infoIssue = planCommand(
    { command: "info", ok: true, items: ["logs", "diag"] },
    { isPr: false, currentNumber: 25, isOpen: true, repo: REPO },
  );
  assert.deepEqual(infoIssue.addLabels, ["needs-info"]);
  assert.deepEqual(infoIssue.removeLabels, ["needs-triage"]);
  assert.equal(infoIssue.close, null);
  assert.ok(infoIssue.message.includes("argus.log"));
  assert.ok(infoIssue.message.includes(MARKERS.INFO));

  const infoPr = planCommand(
    { command: "info", ok: true, items: ["logs"] },
    { isPr: true, currentNumber: 31, isOpen: true, repo: REPO },
  );
  assert.deepEqual(infoPr.addLabels, ["waiting-for-author"]);
  assert.deepEqual(infoPr.removeLabels, ["needs-triage"]);
  assert.ok(infoPr.message.includes(MARKERS.PR_WAITING));
  assert.ok(!infoPr.message.includes("argus.log"));

  // `/scope`, `/wontfix`, `/confirm`, `/plan`.
  const scopeIssue = planCommand(
    { command: "scope", ok: true },
    { isPr: false, currentNumber: 25, isOpen: true, repo: REPO },
  );
  assert.deepEqual(scopeIssue.addLabels, ["out-of-scope"]);
  assert.deepEqual(scopeIssue.removeLabels, ["needs-triage", "needs-info"]);
  assert.deepEqual(scopeIssue.close, { method: "issue-not-planned" });
  assert.ok(scopeIssue.message.includes(`https://github.com/${REPO}/discussions`));

  const wontfixPr = planCommand(
    { command: "wontfix", ok: true },
    { isPr: true, currentNumber: 31, isOpen: true, repo: REPO },
  );
  assert.deepEqual(wontfixPr.addLabels, ["wontfix"]);
  assert.deepEqual(wontfixPr.removeLabels, ["needs-triage", "needs-info"]);
  assert.deepEqual(wontfixPr.close, { method: "pr" });
  assert.ok(wontfixPr.message.includes(MARKERS.WONTFIX));

  for (const [cmd, expectedLabel] of [
    ["confirm", "confirmed"],
    ["plan", "planned"],
  ]) {
    const res = planCommand({ command: cmd, ok: true }, { isPr: false, currentNumber: 1, isOpen: true, repo: REPO });
    assert.equal(res.message, null);
    assert.equal(res.close, null);
    assert.deepEqual(res.addLabels, [expectedLabel]);
    assert.deepEqual(res.removeLabels, ["needs-triage", "needs-info"]);
  }
});

test("evaluates author actions for open, bot-closed within 30 days, expired, and human-closed items", () => {
  const now = Date.parse("2026-12-10T12:00:00Z");
  const botCloseComment = [{ user: { login: "github-actions[bot]", type: "Bot" }, body: closeMessage() }];
  const botPrCloseComment = [{ user: { login: "github-actions[bot]", type: "Bot" }, body: prCloseMessage() }];

  // Open issue with `needs-info` -> swap to `needs-triage`.
  assert.deepEqual(
    evaluateAuthorAction({ isPr: false, state: "open", labels: ["bug", "needs-info"], now }),
    { action: "requeue", addLabels: ["needs-triage"], removeLabels: ["needs-info"] },
  );

  // Open PR with `waiting-for-author` -> swap to `needs-triage`.
  assert.deepEqual(
    evaluateAuthorAction({ isPr: true, state: "open", labels: ["waiting-for-author"], now }),
    { action: "requeue", addLabels: ["needs-triage"], removeLabels: ["waiting-for-author"] },
  );

  // Open issue without `needs-info` -> nothing.
  assert.deepEqual(
    evaluateAuthorAction({ isPr: false, state: "open", labels: ["bug", "confirmed"], now }),
    { action: "none" },
  );

  // Closed by timeout bot < 30 days ago -> reopen and swap labels.
  assert.deepEqual(
    evaluateAuthorAction({
      isPr: false,
      state: "closed",
      labels: ["needs-info"],
      closedAt: new Date(now - 29 * DAY_MS).toISOString(),
      closedBy: { login: "github-actions[bot]", type: "Bot" },
      comments: botCloseComment,
      now,
    }),
    { action: "reopen", addLabels: ["needs-triage"], removeLabels: ["needs-info"] },
  );

  assert.deepEqual(
    evaluateAuthorAction({
      isPr: true,
      state: "closed",
      labels: ["waiting-for-author"],
      closedAt: new Date(now - 5 * DAY_MS).toISOString(),
      closedBy: { login: "github-actions" },
      comments: botPrCloseComment,
      now,
    }),
    { action: "reopen", addLabels: ["needs-triage"], removeLabels: ["waiting-for-author"] },
  );

  // Closed >= 30 days ago -> do not reopen.
  assert.deepEqual(
    evaluateAuthorAction({
      isPr: false,
      state: "closed",
      labels: ["needs-info"],
      closedAt: new Date(now - REOPEN_DAYS * DAY_MS).toISOString(),
      closedBy: { login: "github-actions[bot]" },
      comments: botCloseComment,
      now,
    }),
    { action: "none" },
  );

  // Closed by a maintainer rather than `github-actions[bot]` -> do not reopen.
  assert.deepEqual(
    evaluateAuthorAction({
      isPr: false,
      state: "closed",
      labels: ["needs-info"],
      closedAt: new Date(now - 2 * DAY_MS).toISOString(),
      closedBy: { login: "Ray-lea", type: "User" },
      comments: botCloseComment,
      now,
    }),
    { action: "none" },
  );

  // Closed by bot without CLOSE marker (e.g. different workflow) -> do not reopen.
  assert.deepEqual(
    evaluateAuthorAction({
      isPr: false,
      state: "closed",
      labels: ["needs-info"],
      closedAt: new Date(now - 2 * DAY_MS).toISOString(),
      closedBy: { login: "github-actions[bot]" },
      comments: [{ user: { login: "github-actions[bot]" }, body: wontfixMessage() }],
      now,
    }),
    { action: "none" },
  );
});

test("evaluates nightly timeouts: not due, remind, wait after reminder, close, outage safety, confirmed skip, and author activity", () => {
  const t0 = Date.parse("2026-12-01T00:00:00Z");
  const labeledIssue = {
    event: "labeled",
    label: { name: "needs-info" },
    created_at: new Date(t0).toISOString(),
  };

  // Not yet 7 days -> none.
  assert.equal(
    evaluateTimeout({
      isPr: false,
      authorLogin: "alice",
      labels: ["needs-info"],
      timeline: [labeledIssue],
      now: t0 + 6 * DAY_MS,
    }).action,
    "none",
  );

  // 7 days elapsed without reminder -> remind (never immediate close even if nightly was down for 20 days!).
  const outageRemind = evaluateTimeout({
    isPr: false,
    authorLogin: "alice",
    labels: ["needs-info"],
    timeline: [labeledIssue],
    now: t0 + 20 * DAY_MS,
  });
  assert.equal(outageRemind.action, "remind");
  assert.ok(outageRemind.message.includes("@alice"));
  assert.ok(outageRemind.message.includes(MARKERS.REMINDER));

  // Reminded 3 days ago (< 7 days) -> wait, reporting expectedCloseAtMs.
  const remindedAt = t0 + 8 * DAY_MS;
  const reminderComment = {
    event: "commented",
    user: { login: "github-actions[bot]", type: "Bot" },
    created_at: new Date(remindedAt).toISOString(),
    body: reminderMessage("alice"),
  };
  const waitingClose = evaluateTimeout({
    isPr: false,
    authorLogin: "alice",
    labels: ["needs-info"],
    timeline: [labeledIssue, reminderComment],
    now: remindedAt + 3 * DAY_MS,
  });
  assert.equal(waitingClose.action, "none");
  assert.equal(waitingClose.reminded, true);
  assert.equal(waitingClose.expectedCloseAtMs, remindedAt + ISSUE_CLOSE_DAYS * DAY_MS);

  // 7 days after reminder -> close as NOT_PLANNED.
  const dueClose = evaluateTimeout({
    isPr: false,
    authorLogin: "alice",
    labels: ["needs-info"],
    timeline: [labeledIssue, reminderComment],
    now: remindedAt + ISSUE_CLOSE_DAYS * DAY_MS,
  });
  assert.equal(dueClose.action, "close");
  assert.equal(dueClose.closeMethod, "issue-not-planned");
  assert.ok(dueClose.message.includes(MARKERS.CLOSE));

  // `confirmed` or `planned` skips timeout.
  assert.equal(
    evaluateTimeout({
      isPr: false,
      authorLogin: "alice",
      labels: ["needs-info", "confirmed"],
      timeline: [labeledIssue],
      now: t0 + 30 * DAY_MS,
    }).action,
    "skip",
  );

  // Author activity after T self-heals labels back to `needs-triage`.
  assert.deepEqual(
    evaluateTimeout({
      isPr: false,
      authorLogin: "alice",
      labels: ["needs-info"],
      timeline: [
        labeledIssue,
        {
          event: "commented",
          user: { login: "alice", type: "User" },
          created_at: new Date(t0 + DAY_MS).toISOString(),
          body: "Attached logs.",
        },
      ],
      now: t0 + 10 * DAY_MS,
    }),
    { action: "requeue", addLabels: ["needs-triage"], removeLabels: ["needs-info"] },
  );

  // PR timeout uses 14d remind, and detects commits, force-pushes, and review replies after T.
  const labeledPr = {
    event: "labeled",
    label: { name: "waiting-for-author" },
    created_at: new Date(t0).toISOString(),
  };
  assert.equal(
    evaluateTimeout({
      isPr: true,
      authorLogin: "bob",
      labels: ["waiting-for-author"],
      timeline: [labeledPr],
      now: t0 + 13 * DAY_MS,
    }).action,
    "none",
  );
  const prRemind = evaluateTimeout({
    isPr: true,
    authorLogin: "bob",
    labels: ["waiting-for-author"],
    timeline: [labeledPr],
    now: t0 + PR_REMIND_DAYS * DAY_MS,
  });
  assert.equal(prRemind.action, "remind");
  assert.ok(prRemind.message.includes(MARKERS.PR_REMINDER));

  for (const activity of [
    { event: "committed", actor: { login: "bob", type: "User" }, committer: { date: new Date(t0 + 2 * DAY_MS).toISOString() } },
    { event: "head_ref_force_pushed", actor: { login: "bob", type: "User" }, created_at: new Date(t0 + 2 * DAY_MS).toISOString() },
    { event: "reviewed", user: { login: "bob", type: "User" }, submitted_at: new Date(t0 + 2 * DAY_MS).toISOString() },
  ]) {
    assert.equal(
      evaluateTimeout({
        isPr: true,
        authorLogin: "bob",
        labels: ["waiting-for-author"],
        timeline: [labeledPr, activity],
        now: t0 + 20 * DAY_MS,
      }).action,
      "requeue",
      activity.event,
    );
  }
});

test("detects UI paths, media attachments, and exemptions without being fooled by PR template HTML comments", () => {
  assert.ok(touchesUiPaths([{ filename: "src-gpui/src/frontend/state.rs" }]));
  assert.ok(touchesUiPaths(["crates/argus-view-logic/src/model.rs"]));
  assert.ok(touchesUiPaths(["website/src/app/page.tsx"]));
  assert.ok(touchesUiPaths(["locales/zh-CN/app.json"]));
  assert.ok(!touchesUiPaths([{ filename: "crates/argus-core/src/cpu.rs" }, { filename: "docs/guide/README.md" }]));
  // Generated from docs/ and ignored by Git, so a pull request never changes it.
  assert.ok(!touchesUiPaths(["website/content/docs/index.mdx"]));

  for (const sample of [
    "![after](https://example.com/ui.png)",
    '<img width="600" alt="shot" src="https://github.com/user-attachments/assets/1234-abcd">',
    '<video src="https://example.com/demo.mp4"></video>',
    "https://github.com/user-attachments/assets/8f9e0a1b-2c3d-4e5f-8901-abcdef123456",
    "Recording: https://example.com/captures/scroll.webm?raw=1",
    "[preview](https://example.com/a.webp)",
  ]) {
    assert.ok(hasMediaAttachment(sample), sample);
  }
  assert.ok(!hasMediaAttachment("Changed logic only; see https://example.com/notes.txt"));

  assert.ok(hasUiExemption("改动后界面截图：不涉及 UI"));
  assert.ok(hasUiExemption("## UI screenshots\nno ui changes"));

  // Real `.github/pull_request_template.md` holds "不涉及 UI / No UI changes" inside an HTML comment.
  const prTemplate = readFileSync(join(ROOT, ".github/pull_request_template.md"), "utf8");
  assert.ok(!hasUiExemption(prTemplate), "HTML comment in PR template must not trigger exemption");
  assert.ok(!hasMediaAttachment(prTemplate));

  const flagged = evaluatePrScreenshot({
    draft: false,
    files: [{ filename: "src-gpui/src/shell.rs" }],
    body: prTemplate,
    labels: ["needs-triage"],
    comments: [],
  });
  assert.equal(flagged.action, "flag");
  assert.equal(flagged.addLabel, true);
  assert.equal(flagged.postMessage, true);

  // Already commented once -> still adds label if missing, but does not post again.
  const alreadyCommented = evaluatePrScreenshot({
    draft: false,
    files: [{ filename: "locales/en-US/app.json" }],
    body: prTemplate,
    labels: [],
    comments: [{ user: { login: "github-actions[bot]" }, body: screenshotMessage() }],
  });
  assert.equal(alreadyCommented.addLabel, true);
  assert.equal(alreadyCommented.postMessage, false);

  // Draft PRs are skipped; adding a screenshot removes `needs-screenshot`.
  assert.equal(
    evaluatePrScreenshot({
      draft: true,
      files: [{ filename: "src-gpui/src/shell.rs" }],
      body: prTemplate,
      labels: [],
    }).action,
    "skip",
  );
  assert.deepEqual(
    evaluatePrScreenshot({
      draft: false,
      files: [{ filename: "src-gpui/src/shell.rs" }],
      body: `${prTemplate}\n![after](https://github.com/user-attachments/assets/abc-123)`,
      labels: ["needs-screenshot"],
    }),
    { action: "unflag", removeLabel: true },
  );
});

test("detects duplicate added files across open pull requests and tracks combination markers", () => {
  const myFiles = [
    { filename: "src-gpui/src/new_panel.rs", status: "added" },
    { filename: "src-gpui/src/existing.rs", status: "modified" },
    { filename: "locales/ja-JP/new.json", status: "added" },
  ];
  const others = [
    {
      number: 278,
      files: [
        { filename: "src-gpui/src/new_panel.rs", status: "added" },
        { filename: "src-gpui/src/existing.rs", status: "added" },
      ],
    },
    {
      number: 277,
      files: [
        { filename: "src-gpui/src/new_panel.rs", status: "added" },
        { filename: "locales/ja-JP/new.json", status: "modified" },
      ],
    },
  ];

  const dup = findDuplicateAddedFiles(myFiles, others);
  assert.deepEqual(dup.overlaps, [{ path: "src-gpui/src/new_panel.rs", prs: [277, 278] }]);
  assert.deepEqual(dup.involvedPrs, [277, 278]);
  assert.equal(dup.marker, "<!-- issue-triage:dup-files 277,278 -->");
  assert.ok(dup.message.includes("- `src-gpui/src/new_panel.rs`：#277、#278"));
  assert.ok(dup.message.includes("- `src-gpui/src/new_panel.rs`: #277, #278"));
  assert.ok(dup.message.endsWith("<!-- issue-triage:dup-files 277,278 -->"));
  assert.ok(hasBotMarker([{ user: { login: "github-actions[bot]" }, body: dup.message }], dup.marker));
  assert.ok(!hasBotMarker([{ user: { login: "github-actions[bot]" }, body: dup.message }], dupFilesMarker([277, 278, 280])));
});

test("builds weekly digest without any @ mentions, truncates after 50 pending issues, and formats sections", () => {
  const now = Date.parse("2026-12-14T18:23:00Z"); // Monday UTC
  assert.ok(isMondayUtc(now));
  assert.ok(!isMondayUtc(Date.parse("2026-12-15T18:23:00Z")));

  const pendingIssues = Array.from({ length: 53 }, (_, i) => ({
    number: 100 + i,
    title: i === 0 ? "Bump @biomejs/biome & notify @Ray-lea" : `Issue title ${i}`,
    created_at: new Date(now - (53 - i) * DAY_MS).toISOString(),
  }));

  const digest = buildDigest({
    now,
    pendingIssues,
    repliedIssues: [
      {
        number: 105,
        title: "Crash when opening @settings",
        created_at: new Date(now - 5 * DAY_MS).toISOString(),
        user: { login: "@contributor" },
      },
    ],
    closingSoon: [
      {
        number: 88,
        title: "Missing sensor value",
        isPr: false,
        expectedCloseAtMs: Date.parse("2026-12-18T18:23:00Z"),
      },
    ],
    reviewablePrs: [
      {
        number: 210,
        title: "Add column filter",
        created_at: new Date(now - 2 * DAY_MS).toISOString(),
        user: { login: "alice" },
        labels: [{ name: "needs-screenshot" }],
      },
    ],
    stats: { issuesOpened: 118, issuesClosed: 74, prsOpened: 32, prsClosed: 25 },
  });

  assert.equal(digest.includes("@"), false, "digest must never contain @");
  assert.ok(digest.includes("#100 Bump ＠biomejs/biome & notify ＠Ray-lea（已等待 53 天）"));
  assert.ok(digest.includes("- 另有 3 条"));
  assert.ok(digest.includes("#105 Crash when opening ＠settings（作者：contributor）"));
  assert.ok(digest.includes("#88 Missing sensor value（Issue，预计 2026-12-18 关闭）"));
  assert.ok(digest.includes("#210 Add column filter（作者：alice；`needs-screenshot`）"));
  assert.ok(digest.includes("Issue：新开 118 个，关闭 74 个"));
  assert.ok(digest.includes("PR：新开 32 个，关闭 25 个"));
  assert.ok(digest.includes("生成时间：2026-12-14 18:23 UTC"));
  assert.ok(digest.endsWith(MARKERS.DIGEST));
});

test("filters backfill and single-event status transitions accurately", () => {
  const items = [
    { number: 1, state: "open", author_association: "NONE", user: { login: "u1", type: "User" }, labels: ["bug"] },
    { number: 2, state: "open", author_association: "OWNER", user: { login: "m1", type: "User" }, labels: ["bug"] },
    { number: 3, state: "open", author_association: "CONTRIBUTOR", user: { login: "c1", type: "User" }, labels: [] },
    { number: 4, state: "open", author_association: "NONE", user: { login: "u2", type: "User" }, labels: ["confirmed"] },
    {
      number: 5,
      state: "open",
      pull_request: {},
      author_association: "NONE",
      user: { login: "p1", type: "User" },
      labels: ["needs-screenshot"],
    },
    {
      number: 6,
      state: "open",
      pull_request: {},
      author_association: "NONE",
      user: { login: "p2", type: "User" },
      labels: ["waiting-for-author"],
    },
    {
      number: 7,
      state: "open",
      pull_request: {},
      author_association: "NONE",
      user: { login: "dependabot[bot]", type: "Bot" },
      labels: [],
    },
  ];
  assert.deepEqual(
    selectForBackfill(items).map((item) => item.number),
    [1, 3, 5],
  );

  assert.ok(shouldTriageOpenedIssue({ authorAssociation: "CONTRIBUTOR", user: { login: "c1" }, labels: ["bug"] }));
  assert.ok(!shouldTriageOpenedIssue({ authorAssociation: "MEMBER", user: { login: "m1" }, labels: ["bug"] }));
  assert.ok(!shouldTriageOpenedIssue({ authorAssociation: "NONE", user: { login: "u1" }, labels: ["needs-triage"] }));

  assert.ok(shouldTriageOpenedPr({ authorAssociation: "NONE", user: { login: "p1" }, labels: ["enhancement"] }));
  assert.ok(!shouldTriageOpenedPr({ authorAssociation: "COLLABORATOR", user: { login: "m2" }, labels: [] }));

  assert.ok(
    shouldRemoveTriageOnLabeled({
      sender: { login: "Ray-lea", type: "User" },
      addedLabel: "confirmed",
      currentLabels: ["bug", "needs-triage"],
    }),
  );
  assert.ok(
    !shouldRemoveTriageOnLabeled({
      sender: { login: "github-actions[bot]", type: "Bot" },
      addedLabel: "needs-info",
      currentLabels: ["needs-triage"],
    }),
  );

  assert.ok(hadNeedsInfoRemoved([{ event: "unlabeled", label: { name: "needs-info" } }]));
  assert.ok(!hadNeedsInfoRemoved([{ event: "labeled", label: { name: "needs-info" } }]));
  assert.equal(lockCutoffDate("2026-12-10T18:23:00Z"), "2026-09-11");
  assert.equal(LOCK_DAYS, 90);
  assert.equal(LOCK_LIMIT, 50);
});

test("all message templates interpolate day constants and end with the expected HTML comment marker", () => {
  const checks = [
    [infoMessage(["logs", "perfmon"]), MARKERS.INFO, [`${ISSUE_REMIND_DAYS} 天`, `${ISSUE_CLOSE_DAYS} days`, `${REOPEN_DAYS} days`]],
    [infoMessage([]), MARKERS.INFO, ["请按 Issue 模板补充缺少的信息。", "The information that the issue template asks for."]],
    [reminderMessage("alice"), MARKERS.REMINDER, ["@alice", `${ISSUE_CLOSE_DAYS} 天`, `${ISSUE_CLOSE_DAYS} days`]],
    [closeMessage(), MARKERS.CLOSE, [`${ISSUE_REMIND_DAYS + ISSUE_CLOSE_DAYS} 天`, `${REOPEN_DAYS} days`]],
    [prWaitingMessage(), MARKERS.PR_WAITING, [`${PR_REMIND_DAYS} 天`, `${PR_CLOSE_DAYS} days`, `${REOPEN_DAYS} days`]],
    [prReminderMessage("bob"), MARKERS.PR_REMINDER, ["@bob", `${PR_CLOSE_DAYS} 天`, `${PR_CLOSE_DAYS} days`]],
    [prCloseMessage(), MARKERS.PR_CLOSE, [`${PR_REMIND_DAYS + PR_CLOSE_DAYS} 天`, `${REOPEN_DAYS} days`]],
    [dupMessage(42), MARKERS.DUP, ["#42"]],
    [dupPrMessage(42), MARKERS.DUP_PR, ["#42"]],
    [hardwareMessage({ number: 42, state: "open" }), MARKERS.HARDWARE, ["#42"]],
    [hardwareMessage({ number: 42, state: "closed" }), MARKERS.HARDWARE, ["#42"]],
    [scopeMessage(REPO), MARKERS.SCOPE, [`https://github.com/${REPO}/discussions`]],
    [wontfixMessage(), MARKERS.WONTFIX, ["暂不处理"]],
    [screenshotMessage(), MARKERS.SCREENSHOT, ["No UI changes"]],
    [dupFilesMessage([{ path: "a.rs", prs: [2, 1] }]), "<!-- issue-triage:dup-files 1,2 -->", ["#1、#2", "#1, #2"]],
  ];

  for (const [text, expectedMarker, fragments] of checks) {
    const lines = text.split("\n");
    assert.equal(lines.at(-1), expectedMarker);
    assert.equal(text.includes("你"), false, `second-person pronoun in ${expectedMarker}`);
    for (const fragment of fragments) {
      assert.ok(text.includes(fragment), `missing "${fragment}" in ${expectedMarker}`);
    }
  }
});

test("the weekly digest is a new comment in its discussion, once a day, and a failure to post it fails the run", async () => {
  const MONDAY = "2026-12-28T18:23:00Z";
  const bot = { login: "github-actions" };
  const digestAt = (createdAt, author = bot) => ({ createdAt, body: `digest ${MARKERS.DIGEST}`, author });
  const nightly = async ({ now = MONDAY, comments = [], errors } = {}) => {
    const mutations = [];
    const fetchImpl = async (url, options = {}) => {
      if (url.endsWith("/graphql")) {
        const { query, variables } = JSON.parse(options.body);
        const category = { id: "DIC_general", name: "General", slug: "general" };
        const discussion = { id: "D_557", number: 557, ...digestAt("2026-12-14T18:36:36Z"), comments: { nodes: comments } };
        if (query.includes("discussionCategories")) return Response.json({ data: { repository: { id: "R_1", discussionCategories: { nodes: [category] } } } });
        if (query.includes("discussions(first: 100")) return Response.json({ data: { repository: { discussions: { nodes: [discussion] } } } });
        mutations.push([/\b(\w+)\(input:/.exec(query)[1], variables]);
        return Response.json(errors ? { data: { addDiscussionComment: null }, errors } : { data: { addDiscussionComment: { comment: { id: "DC_1" } } } });
      }
      if (url.includes("/search/issues")) return Response.json({ total_count: 1, items: [{ number: 5 }] });
      return Response.json([]);
    };
    const client = createTriageClient({ repo: REPO, token: "test-token", dryRun: false, fetchImpl, log: () => {} });
    const { counts, summary } = await runNightly(client, { now: Date.parse(now), stepSummaryPath: null, log: () => {} });
    return { outcome: counts.digest, summary, mutations };
  };

  const posted = await nightly({ comments: [digestAt("2026-12-21T18:23:00Z")] });
  assert.equal(posted.outcome, "posted");
  assert.match(posted.summary, /Weekly digest: posted/);
  assert.deepEqual(posted.mutations.map(([name, { discussionId }]) => [name, discussionId]), [["addDiscussionComment", "D_557"]]);
  assert(posted.mutations[0][1].body.endsWith(MARKERS.DIGEST));

  // A second nightly of the day finds what the first one posted; what someone else wrote is none.
  assert.deepEqual((await nightly({ comments: [digestAt("2026-12-28T03:00:00Z")] })).mutations, []);
  assert.equal((await nightly({ comments: [digestAt("2026-12-28T03:00:00Z", { login: "someone" })] })).outcome, "posted");
  assert.equal((await nightly({ comments: [{ ...digestAt("2026-12-28T03:00:00Z"), body: "a reply" }] })).outcome, "posted");
  // Not on other days.
  const tuesday = await nightly({ now: "2026-12-29T18:23:00Z" });
  assert.deepEqual([tuesday.outcome, tuesday.mutations], ["not due", []]);

  await assert.rejects(nightly({ errors: [{ type: "FORBIDDEN", message: "Resource not accessible by integration" }] }), /FORBIDDEN/);
});

test("workflows follow security rules, pin actions to 40-char SHAs, and wire nightly triage into summary", () => {
  const triageWf = readFileSync(join(ROOT, ".github/workflows/issue-triage.yml"), "utf8");
  const nightlyWf = readFileSync(join(ROOT, ".github/workflows/nightly.yml"), "utf8");

  assert.match(triageWf, /^permissions:\s*\{\}$/m);
  assert.equal(triageWf.includes("pull_request.head"), false, "issue-triage.yml must never reference pull_request.head");

  // Extract `run:` lines/blocks and assert none reference untrusted body fields.
  for (const forbidden of [
    "github.event.comment.body",
    "github.event.issue.body",
    "github.event.pull_request.body",
  ]) {
    const runSection = triageWf.slice(triageWf.indexOf("steps:"));
    assert.equal(runSection.includes(forbidden), false, `steps must not interpolate ${forbidden}`);
  }

  const triageUses = [...triageWf.matchAll(/\buses:\s*([^\s#]+)/g)].map((m) => m[1]);
  assert.ok(triageUses.length >= 1);
  for (const ref of triageUses) {
    assert.match(ref, /@[0-9a-f]{40}$/, `unpinned action in issue-triage.yml: ${ref}`);
  }

  // `nightly.yml` has `triage:` job without `needs: changes`, pinned actions, and `summary` depends on `triage`.
  assert.match(nightlyWf, /^  triage:\r?\n/m);
  const triageJobBlock = /^  triage:\r?\n(?:    .*\r?\n)+/m.exec(nightlyWf)?.[0] ?? "";
  assert.ok(triageJobBlock.includes("node scripts/issue-triage.mjs nightly"));
  assert.ok(triageJobBlock.includes("discussions: write"));
  assert.equal(/\bneeds:/.test(triageJobBlock), false, "nightly triage job must run every night regardless of changes");

  const summaryNeeds = /^  summary:\r?\n(?:    .*\r?\n)*?    needs:\s*\[([^\]]+)\]/m.exec(nightlyWf)?.[1] ?? "";
  const neededJobs = summaryNeeds.split(",").map((s) => s.trim());
  assert.ok(neededJobs.includes("triage"), `summary.needs must include triage: ${summaryNeeds}`);

  for (const [, ref] of nightlyWf.matchAll(/\buses:\s*([^\s#]+)/g)) {
    if (!ref.startsWith("./")) {
      assert.match(ref, /@[0-9a-f]{40}$/, `unpinned action in nightly.yml: ${ref}`);
    }
  }
});

test("issue templates add needs-triage and set issue types as specified", () => {
  const cases = [
    ["bug_report.yml", ["bug", "needs-triage"], "Bug"],
    ["data_reading.yml", ["bug", "needs-triage"], "Bug"],
    ["feature_request.yml", ["enhancement", "needs-triage"], "Feature"],
    ["translation.yml", ["translation", "needs-triage"], null],
    ["hardware_support.yml", ["hardware-support", "area:hardware", "needs-triage"], "Feature"],
  ];
  for (const [file, expectedLabels, expectedType] of cases) {
    const content = readFileSync(join(ROOT, ".github/ISSUE_TEMPLATE", file), "utf8");
    const labelsMatch = /^labels:\s*(\[[^\n]+\])/m.exec(content);
    assert.ok(labelsMatch, `${file} labels`);
    assert.deepEqual(JSON.parse(labelsMatch[1]), expectedLabels, file);
    const typeMatch = /^type:\s*(\S+)$/m.exec(content);
    assert.equal(typeMatch?.[1] ?? null, expectedType, `${file} top-level type`);
  }
});

test("reports of the same hardware are linked by the code in the title or the form's field", async () => {
  const form = (code) => `### 硬件类别 / Hardware category\n\n处理器 / Processor\n\n### 特征码 / Hardware code\n\n${code}\n\n### 硬件适配报告 / Hardware support report\n\n- superio:8689`;
  assert.equal(hardwareCode({ title: "[硬件适配] AMD amd-smu:004C0007", body: "" }), "amd-smu:004c0007");
  assert.equal(hardwareCode({ title: "[硬件适配] 7940HS", body: form("amd-smu:004C0007").replaceAll("\n", "\r\n") }), "amd-smu:004c0007");
  assert.equal(hardwareCode({ title: "[硬件适配]", body: form("_No response_") }), null, "codes in the report itself do not count");
  assert.equal(hardwareCode({ title: "gpu: temperature is missing", body: null }), null);
  assert.equal(hardwareCode({ title: "[读数异常] reading:cpu:06-3F:packageCelsius" }), "reading:cpu:06-3f:packagecelsius");
  assert.equal(hardwareCode({ title: "[硬件适配] memory:GenuineIntel:06-3F:DDR4", body: form("superio:D592") }), "memory:genuineintel:06-3f:ddr4");
  const summary = "**Argus hardware support report**\n\n- Primary: `memory:GenuineIntel:06-3F:DDR4`\n- Not supported: `superio:D592`\n";
  assert.equal(hardwareCode({ body: summary + summary }), "memory:genuineintel:06-3f:ddr4");
  assert.equal(hardwareCode({ body: summary + summary.replace("06-3F", "06-55") }), null);
  assert.equal(hardwareCode({ body: form("superio:D592") + "\n" + summary }), "superio:d592");

  const issue = (number, code, state = "open") => ({ number, state, title: `[硬件适配] ${code}`, body: "" });
  const issues = [issue(9, "amd-smu:004C0007"), issue(4, "amd-smu:004C0007", "closed"), issue(7, "amd-smu:004C0007"), issue(3, "amd-smu:00540208", "closed"), issue(5, "amd-smu:00540208", "closed")];
  assert.equal(findHardwareIssue("amd-smu:004c0007", 9, issues).number, 7);
  assert.equal(findHardwareIssue("amd-smu:00540208", 9, issues).number, 5);
  assert.equal(findHardwareIssue("amd-smu:00540104", 9, issues), null);

  const comments = [];
  const client = {
    repo: REPO,
    addLabels: async () => {},
    listHardwareIssues: async () => issues,
    addComment: async (number, body) => comments.push([number, body]),
  };
  const open = (number, code, labels) => handleEvent(client, {
    eventName: "issues",
    event: {
      action: "opened",
      sender: { login: "reporter", type: "User" },
      issue: { ...issue(number, code), author_association: "NONE", user: { login: "reporter", type: "User" }, labels },
    },
    log: () => {},
  });
  await open(20, "amd-smu:004C0007", ["hardware-support", "needs-triage"]);
  await open(21, "amd-smu:00999999", ["hardware-support", "needs-triage"]);
  await open(22, "amd-smu:004C0007", ["bug", "needs-triage"]);
  assert.deepEqual(comments, [[20, hardwareMessage({ number: 7, state: "open" })]]);
});

test("the hardware form keeps the field IDs that Argus fills in through the address", () => {
  const form = readFileSync(join(ROOT, ".github/ISSUE_TEMPLATE/hardware_support.yml"), "utf8");
  const ids = [...form.matchAll(/^    id: (\S+)$/gm)].map((m) => m[1]);
  assert.deepEqual(ids, ["category", "code", "report", "model", "reference", "testing"]);
});

test("orchestration handles dry-run interception, multi-command reactions, nightly digest, and local CLI event files", async () => {
  const calls = [];
  const mockFetch = async (url, options = {}) => {
    const method = options.method ?? "GET";
    calls.push({ method, url, body: options.body ? JSON.parse(options.body) : null });

    if (url.endsWith("/graphql")) {
      const { query } = JSON.parse(options.body);
      if (query.includes("discussionCategories")) {
        return Response.json({
          data: {
            repository: {
              id: "R_1",
              discussionCategories: { nodes: [{ id: "DIC_general", name: "General", slug: "general" }] },
            },
          },
        });
      }
      if (query.includes("discussions(first: 100")) {
        return Response.json({ data: { repository: { discussions: { nodes: [] } } } });
      }
      return Response.json({
        data: {
          closeIssue: { issue: { id: "I_1" } },
          createDiscussion: { discussion: { id: "D_1", number: 500, url: "https://example.com" } },
        },
      });
    }

    if (method === "GET" && url.includes("/issues/10")) {
      return Response.json({ number: 10, node_id: "I_10" });
    }
    if (method === "GET" && url.includes("/issues/999")) {
      return new Response("Not Found", { status: 404 });
    }
    if (method === "GET" && url.includes("/search/issues")) {
      return Response.json({ total_count: 2, items: [{ number: 5 }, { number: 6 }] });
    }
    if (method === "GET" && url.includes("/pulls?")) {
      return Response.json([
        {
          number: 77,
          draft: false,
          title: "Open PR",
          created_at: "2026-12-10T00:00:00Z",
          user: { login: "alice" },
          labels: [{ name: "needs-triage" }],
        },
      ]);
    }
    if (method === "GET") {
      return Response.json([]);
    }
    return Response.json({});
  };

  // 1. `--dry-run` performs GETs (validating `/dup 10`) but zero mutating HTTP calls.
  const dryClient = createTriageClient({
    repo: REPO,
    token: "test-token",
    dryRun: true,
    fetchImpl: mockFetch,
    log: () => {},
  });
  const okRes = await handleEvent(dryClient, {
    eventName: "issue_comment",
    event: {
      action: "created",
      sender: { login: "Ray-lea", type: "User" },
      issue: {
        number: 20,
        node_id: "I_20",
        state: "open",
        user: { login: "reporter", type: "User" },
        labels: [{ name: "needs-triage" }],
      },
      comment: {
        id: 301,
        author_association: "OWNER",
        user: { login: "Ray-lea", type: "User" },
        body: "/confirm\n/dup #10",
      },
    },
    log: () => {},
    errorLog: () => {},
  });
  assert.equal(okRes.ok, true);
  assert.ok(calls.every((c) => c.method === "GET"), "dry-run must never issue POST/PATCH/PUT/DELETE");
  assert.ok(dryClient.actions.some((a) => a.en.includes("add reaction: +1")));
  assert.ok(dryClient.actions.some((a) => a.en.includes("close as duplicate of #10")));

  // 2. Failing command (`/dup 999`) reacts with `confused` and returns `ok: false`.
  calls.length = 0;
  const liveClient = createTriageClient({
    repo: REPO,
    token: "test-token",
    dryRun: false,
    fetchImpl: mockFetch,
    log: () => {},
  });
  const failRes = await handleEvent(liveClient, {
    eventName: "issue_comment",
    event: {
      action: "created",
      sender: { login: "Ray-lea", type: "User" },
      issue: {
        number: 20,
        node_id: "I_20",
        state: "open",
        user: { login: "reporter", type: "User" },
        labels: [],
      },
      comment: {
        id: 302,
        author_association: "OWNER",
        user: { login: "Ray-lea", type: "User" },
        body: "/dup 999",
      },
    },
    log: () => {},
    errorLog: () => {},
  });
  assert.equal(failRes.ok, false);
  assert.ok(
    calls.some((c) => c.method === "POST" && c.url.endsWith("/comments/302/reactions") && c.body.content === "confused"),
  );

  // 3. Nightly run with `--digest` writes summary file and creates digest discussion.
  const tempDir = mkdtempSync(join(tmpdir(), "argus-issue-triage-test-"));
  try {
    const summaryFile = join(tempDir, "summary.md");
    const nightlyClient = createTriageClient({
      repo: REPO,
      token: "test-token",
      dryRun: false,
      fetchImpl: mockFetch,
      log: () => {},
    });
    const nightly = await runNightly(nightlyClient, {
      digest: true,
      now: Date.parse("2026-12-10T18:23:00Z"),
      stepSummaryPath: summaryFile,
      log: () => {},
    });
    assert.equal(nightly.counts.locked, 2);
    assert.ok(
      calls.some((c) => c.url.endsWith("/graphql") && JSON.stringify(c.body).includes("#77 Open PR")),
      "digest lists the open pull request",
    );
    assert.ok(!calls.some((c) => c.url.includes("/pulls/77")), "nightly no longer reads each pull request");
    assert.equal(nightly.counts.digest, "started");
    assert.ok(readFileSync(summaryFile, "utf8").includes("Weekly digest: started"));
    assert.ok(nightlyClient.actions.some((a) => a.en.includes(DIGEST_TITLE)));

    // 4. Backfill labels only non-maintainer items without status labels.
    const backfillRes = await runBackfill(nightlyClient, { log: () => {} });
    assert.equal(backfillRes.checked, 0);

    // 5. Local CLI invocation (`node scripts/issue-triage.mjs event --event <file> --event-name issues --dry-run`).
    const eventFile = join(tempDir, "opened.json");
    writeFileSync(
      eventFile,
      JSON.stringify({
        action: "opened",
        repository: { full_name: REPO },
        sender: { login: "newcomer", type: "User" },
        issue: {
          number: 512,
          state: "open",
          author_association: "NONE",
          user: { login: "newcomer", type: "User" },
          labels: [{ name: "bug" }],
        },
      }),
      "utf8",
    );
    const cli = spawnSync(
      process.execPath,
      [join(ROOT, "scripts/issue-triage.mjs"), "event", "--event", eventFile, "--event-name", "issues", "--dry-run"],
      { encoding: "utf8" },
    );
    assert.equal(cli.status, 0, cli.stderr);
    assert.match(cli.stdout, /\[dry-run\].*#512.*needs-triage/);
  } finally {
    rmSync(tempDir, { recursive: true, force: true });
  }

  assert.deepEqual(parseCliArgs(["nightly", "--digest", "--dry-run", "--repo", REPO]), {
    subcommand: "nightly",
    dryRun: true,
    digest: true,
    repo: REPO,
    eventPath: null,
    eventName: null,
  });
});
