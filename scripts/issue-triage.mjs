// Deterministic issue and pull request triage runner (Layer 1, no AI).
//
// Subcommands:
//   node scripts/issue-triage.mjs event [--event <file>] [--event-name <name>] [--repo <owner/name>] [--dry-run]
//   node scripts/issue-triage.mjs nightly [--digest] [--repo <owner/name>] [--dry-run]
//   node scripts/issue-triage.mjs backfill [--repo <owner/name>] [--dry-run]
//
// Reads GH_TOKEN, GITHUB_REPOSITORY, GITHUB_EVENT_NAME, GITHUB_EVENT_PATH, and
// GITHUB_STEP_SUMMARY from the environment. Every write operation goes through
// a single interceptor so `--dry-run` never mutates GitHub state.
import { appendFileSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { pathToFileURL } from "node:url";
import { t } from "./lib/console-language.mjs";
import {
  DAY_MS,
  DIGEST_CATEGORY,
  DIGEST_TITLE,
  LABELS,
  LOCK_LIMIT,
  MARKERS,
  REOPEN_DAYS,
  buildDigest,
  evaluateAuthorAction,
  evaluatePrConflict,
  evaluatePrScreenshot,
  evaluateTimeout,
  findDuplicateAddedFiles,
  formatUtcDate,
  hadNeedsInfoRemoved,
  hasBotMarker,
  hasMediaAttachment,
  hasUiExemption,
  isActionsBot,
  isAuthor,
  isBot,
  isMaintainer,
  isMondayUtc,
  labelNames,
  lockCutoffDate,
  parseCommands,
  planCommand,
  selectForBackfill,
  shouldRemoveTriageOnLabeled,
  shouldTriageOpenedIssue,
  shouldTriageOpenedPr,
  touchesUiPaths,
} from "./lib/issue-triage.mjs";

const CLOSE_ISSUE_DUPLICATE = `mutation($issueId: ID!, $duplicateIssueId: ID!) {
  closeIssue(input: { issueId: $issueId, stateReason: DUPLICATE, duplicateIssueId: $duplicateIssueId }) {
    issue { id }
  }
}`;

const REPO_DISCUSSION_CATEGORIES = `query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    id
    discussionCategories(first: 50) {
      nodes {
        id
        name
        slug
      }
    }
  }
}`;

const DISCUSSIONS_IN_CATEGORY = `query($owner: String!, $name: String!, $categoryId: ID!) {
  repository(owner: $owner, name: $name) {
    discussions(first: 100, categoryId: $categoryId, orderBy: { field: UPDATED_AT, direction: DESC }) {
      nodes {
        id
        number
        url
        title
        body
        author {
          login
        }
      }
    }
  }
}`;

const CREATE_DISCUSSION = `mutation($repositoryId: ID!, $categoryId: ID!, $title: String!, $body: String!) {
  createDiscussion(input: { repositoryId: $repositoryId, categoryId: $categoryId, title: $title, body: $body }) {
    discussion {
      id
      number
      url
    }
  }
}`;

const UPDATE_DISCUSSION = `mutation($discussionId: ID!, $body: String!) {
  updateDiscussion(input: { discussionId: $discussionId, body: $body }) {
    discussion {
      id
      number
      url
    }
  }
}`;

const defaultSleep = (ms) => new Promise((r) => setTimeout(r, ms));

function splitRepo(repo) {
  const match = /^([^/\s]+)\/([^/\s]+)$/.exec(repo ?? "");
  if (!match) {
    throw new Error(
      t(
        `无效或缺失的仓库名“${repo ?? ""}”，请传入 --repo <owner/name> 或设置 GITHUB_REPOSITORY`,
        `Invalid or missing repository "${repo ?? ""}"; pass --repo <owner/name> or set GITHUB_REPOSITORY`,
      ),
    );
  }
  return { owner: match[1], name: match[2], full: `${match[1]}/${match[2]}` };
}

function nextPageUrl(linkHeader) {
  if (!linkHeader) return null;
  const match = /<([^>]+)>;\s*rel="next"/.exec(linkHeader);
  return match ? match[1] : null;
}

/**
 * Creates a GitHub API client where all mutations pass through `performWrite`.
 */
export function createTriageClient({
  repo,
  token = process.env.GH_TOKEN,
  dryRun = false,
  apiUrl = process.env.GITHUB_API_URL ?? "https://api.github.com",
  graphqlUrl = process.env.GITHUB_GRAPHQL_URL ?? "https://api.github.com/graphql",
  fetchImpl = fetch,
  log = console.log,
}) {
  const { owner, name, full } = splitRepo(repo);
  const actions = [];

  function headers(extra = {}) {
    const h = {
      accept: "application/vnd.github+json",
      "x-github-api-version": "2022-11-28",
      "user-agent": "argus-issue-triage",
      ...extra,
    };
    if (token) h.authorization = `Bearer ${token}`;
    return h;
  }

  function requireToken() {
    if (!token) {
      throw new Error(t("缺少环境变量 GH_TOKEN", "Missing environment variable GH_TOKEN"));
    }
  }

  async function requestJson(url, options = {}, { allow404 = false } = {}) {
    const fullUrl = url.startsWith("http://") || url.startsWith("https://") ? url : `${apiUrl}${url}`;
    const response = await fetchImpl(fullUrl, {
      ...options,
      headers: headers(options.headers),
    });
    if (allow404 && (response.status === 404 || response.status === 410)) {
      return null;
    }
    if (!response.ok) {
      const text = await response.text();
      throw new Error(`GitHub REST ${options.method ?? "GET"} ${fullUrl} -> ${response.status}: ${text}`);
    }
    if (response.status === 204) return null;
    return response.json();
  }

  async function paginate(path, maxItems = Number.POSITIVE_INFINITY) {
    const results = [];
    let url = path.startsWith("http") ? path : `${apiUrl}${path}`;
    while (url && results.length < maxItems) {
      const response = await fetchImpl(url, { headers: headers() });
      if (!response.ok) {
        const text = await response.text();
        throw new Error(`GitHub REST GET ${url} -> ${response.status}: ${text}`);
      }
      const page = await response.json();
      if (Array.isArray(page)) {
        results.push(...page);
      } else {
        break;
      }
      url = nextPageUrl(response.headers.get("link"));
    }
    return results.length > maxItems ? results.slice(0, maxItems) : results;
  }

  async function graphqlQuery(query, variables) {
    requireToken();
    const response = await fetchImpl(graphqlUrl, {
      method: "POST",
      headers: headers({ "content-type": "application/json" }),
      body: JSON.stringify({ query, variables }),
    });
    const payload = await response.json();
    if (!response.ok || payload.errors) {
      throw new Error(`GitHub GraphQL ${response.status}: ${JSON.stringify(payload.errors ?? payload)}`);
    }
    return payload.data;
  }

  /** Single funnel for every write operation so `--dry-run` intercepts all mutations. */
  async function performWrite(zhDesc, enDesc, execute) {
    const message = dryRun ? `[dry-run] ${t(zhDesc, enDesc)}` : t(zhDesc, enDesc);
    actions.push({ zh: zhDesc, en: enDesc, dryRun });
    log(message);
    if (dryRun) return { dryRun: true };
    requireToken();
    return execute();
  }

  return {
    owner,
    name,
    repo: full,
    dryRun,
    actions,

    // Read operations
    getIssue: (number, { allow404 = false } = {}) =>
      requestJson(`/repos/${owner}/${name}/issues/${number}`, {}, { allow404 }),
    getPr: (number) => requestJson(`/repos/${owner}/${name}/pulls/${number}`),
    listOpenItems: () => paginate(`/repos/${owner}/${name}/issues?state=open&per_page=100`),
    listIssuesByLabel: (label) =>
      paginate(`/repos/${owner}/${name}/issues?state=open&labels=${encodeURIComponent(label)}&per_page=100`),
    listOpenPrs: (limit = 100) => paginate(`/repos/${owner}/${name}/pulls?state=open&per_page=100`, limit),
    listAllOpenPrs: () => paginate(`/repos/${owner}/${name}/pulls?state=open&per_page=100`),
    listPrFiles: (number) => paginate(`/repos/${owner}/${name}/pulls/${number}/files?per_page=100`),
    listPrCommits: (number) => paginate(`/repos/${owner}/${name}/pulls/${number}/commits?per_page=100`),
    listPrReviewComments: (number, sinceIso) =>
      paginate(
        `/repos/${owner}/${name}/pulls/${number}/comments?per_page=100${sinceIso ? `&since=${encodeURIComponent(sinceIso)}` : ""}`,
      ),
    listIssueComments: (number) => paginate(`/repos/${owner}/${name}/issues/${number}/comments?per_page=100`),
    listTimeline: (number) => paginate(`/repos/${owner}/${name}/issues/${number}/timeline?per_page=100`),
    searchIssues: (q, perPage = LOCK_LIMIT) =>
      requestJson(`/search/issues?q=${encodeURIComponent(q)}&sort=updated&order=asc&per_page=${perPage}`),
    searchCount: async (q) => {
      const data = await requestJson(`/search/issues?q=${encodeURIComponent(q)}&per_page=1`);
      return data?.total_count ?? 0;
    },
    getDiscussionSetup: async () => {
      const data = await graphqlQuery(REPO_DISCUSSION_CATEGORIES, { owner, name });
      const repository = data?.repository;
      const categories = repository?.discussionCategories?.nodes ?? [];
      const category =
        categories.find((c) => c.name === DIGEST_CATEGORY) ??
        categories.find((c) => c.slug?.toLowerCase() === DIGEST_CATEGORY.toLowerCase());
      if (!repository?.id || !category?.id) {
        throw new Error(
          t(
            `未找到讨论区分类“${DIGEST_CATEGORY}”`,
            `Discussion category "${DIGEST_CATEGORY}" was not found`,
          ),
        );
      }
      const listData = await graphqlQuery(DISCUSSIONS_IN_CATEGORY, {
        owner,
        name,
        categoryId: category.id,
      });
      const discussions = listData?.repository?.discussions?.nodes ?? [];
      const existing = discussions.find(
        (d) => isActionsBot(d?.author) && Boolean(d?.body?.includes(MARKERS.DIGEST)),
      );
      return { repositoryId: repository.id, categoryId: category.id, existing };
    },

    // Write operations (every one of them routed through performWrite)
    addLabels: (number, labels) =>
      performWrite(
        `#${number} 添加标签：${labels.join(", ")}`,
        `#${number} add labels: ${labels.join(", ")}`,
        () =>
          requestJson(`/repos/${owner}/${name}/issues/${number}/labels`, {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ labels }),
          }),
      ),

    removeLabel: (number, label) =>
      performWrite(
        `#${number} 移除标签：${label}`,
        `#${number} remove label: ${label}`,
        () =>
          requestJson(
            `/repos/${owner}/${name}/issues/${number}/labels/${encodeURIComponent(label)}`,
            { method: "DELETE" },
            { allow404: true },
          ),
      ),

    addComment: (number, body) =>
      performWrite(
        `#${number} 发表评论（${extractMarkerLabel(body)}）`,
        `#${number} post comment (${extractMarkerLabel(body)})`,
        () =>
          requestJson(`/repos/${owner}/${name}/issues/${number}/comments`, {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ body }),
          }),
      ),

    addCommentReaction: (commentId, content) =>
      performWrite(
        `评论 ${commentId} 添加反应：${content}`,
        `comment ${commentId} add reaction: ${content}`,
        () =>
          requestJson(`/repos/${owner}/${name}/issues/comments/${commentId}/reactions`, {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ content }),
          }),
      ),

    closeIssueDuplicate: (issueId, duplicateIssueId, number, targetNumber) =>
      performWrite(
        `#${number} 作为 #${targetNumber} 的重复项关闭`,
        `#${number} close as duplicate of #${targetNumber}`,
        () => graphqlQuery(CLOSE_ISSUE_DUPLICATE, { issueId, duplicateIssueId }),
      ),

    closeIssueNotPlanned: (number) =>
      performWrite(
        `#${number} 以 NOT_PLANNED 关闭`,
        `#${number} close issue as NOT_PLANNED`,
        () =>
          requestJson(`/repos/${owner}/${name}/issues/${number}`, {
            method: "PATCH",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ state: "closed", state_reason: "not_planned" }),
          }),
      ),

    closePr: (number) =>
      performWrite(
        `关闭 PR #${number}`,
        `close PR #${number}`,
        () =>
          requestJson(`/repos/${owner}/${name}/pulls/${number}`, {
            method: "PATCH",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ state: "closed" }),
          }),
      ),

    reopenIssue: (number) =>
      performWrite(
        `重新打开 Issue #${number}`,
        `reopen issue #${number}`,
        () =>
          requestJson(`/repos/${owner}/${name}/issues/${number}`, {
            method: "PATCH",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ state: "open" }),
          }),
      ),

    reopenPr: (number) =>
      performWrite(
        `重新打开 PR #${number}`,
        `reopen PR #${number}`,
        () =>
          requestJson(`/repos/${owner}/${name}/pulls/${number}`, {
            method: "PATCH",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ state: "open" }),
          }),
      ),

    lockIssue: (number, lockReason = "resolved") =>
      performWrite(
        `#${number} 锁定（${lockReason}）`,
        `#${number} lock (${lockReason})`,
        () =>
          requestJson(`/repos/${owner}/${name}/issues/${number}/lock`, {
            method: "PUT",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({ lock_reason: lockReason }),
          }),
      ),

    createDigestDiscussion: (repositoryId, categoryId, title, body) =>
      performWrite(
        `新建讨论“${title}”`,
        `create discussion "${title}"`,
        () => graphqlQuery(CREATE_DISCUSSION, { repositoryId, categoryId, title, body }),
      ),

    updateDigestDiscussion: (discussionId, number, body) =>
      performWrite(
        `更新周报讨论 #${number}`,
        `update digest discussion #${number}`,
        () => graphqlQuery(UPDATE_DISCUSSION, { discussionId, body }),
      ),
  };
}

function extractMarkerLabel(body) {
  const match = /<!--\s*issue-triage:([a-z0-9-]+(?:\s+[0-9,]+)?)\s*-->/i.exec(body ?? "");
  return match ? match[1] : "comment";
}

async function applyAuthorAction(client, { isPr, number, item, now = Date.now(), log = console.log }) {
  const waitingLabel = isPr ? LABELS.WAITING_FOR_AUTHOR : LABELS.NEEDS_INFO;
  const current = new Set(labelNames(item.labels));
  if (!current.has(waitingLabel)) return;

  if (item.state === "open") {
    await client.removeLabel(number, waitingLabel);
    if (!current.has(LABELS.NEEDS_TRIAGE)) {
      await client.addLabels(number, [LABELS.NEEDS_TRIAGE]);
    }
    return;
  }

  if (item.state === "closed") {
    const nowMs = typeof now === "number" ? now : Date.parse(now);
    const prelimClosedMs = item.closed_at ? Date.parse(item.closed_at) : Number.NaN;
    if (Number.isFinite(prelimClosedMs) && (nowMs < prelimClosedMs || nowMs - prelimClosedMs >= REOPEN_DAYS * DAY_MS)) {
      return;
    }

    const fullIssue = item.closed_by ? item : await client.getIssue(number);
    let closedBy = fullIssue?.closed_by ?? null;
    if (!closedBy) {
      const timeline = await client.listTimeline(number);
      for (const ev of timeline) {
        if (ev?.event === "closed" && ev.actor) closedBy = ev.actor;
      }
    }
    const comments = await client.listIssueComments(number);
    const decision = evaluateAuthorAction({
      isPr,
      state: "closed",
      labels: fullIssue?.labels ?? item.labels,
      closedAt: fullIssue?.closed_at ?? item.closed_at,
      closedBy,
      comments,
      now,
    });

    if (decision.action !== "reopen") return;

    if (isPr) {
      try {
        await client.reopenPr(number);
      } catch (err) {
        log(
          t(
            `重新打开 PR #${number} 失败（可能分支已删除）：${err.message}`,
            `Failed to reopen PR #${number} (branch may have been deleted): ${err.message}`,
          ),
        );
        return;
      }
    } else {
      await client.reopenIssue(number);
    }

    await client.removeLabel(number, waitingLabel);
    const refreshed = new Set(labelNames(fullIssue?.labels ?? item.labels));
    if (!refreshed.has(LABELS.NEEDS_TRIAGE)) {
      await client.addLabels(number, [LABELS.NEEDS_TRIAGE]);
    }
  }
}

/** Handles a single GitHub webhook event (`issue_comment`, `issues`, `pull_request_target`). */
export async function handleEvent(
  client,
  { eventName, event, now = Date.now(), sleep = defaultSleep, log = console.log, errorLog = console.error },
) {
  if (!event || isBot(event.sender)) {
    log(t("忽略机器人或空事件", "Ignoring bot or empty event"));
    return { ok: true };
  }

  if (eventName === "issue_comment") {
    if (event.action !== "created") return { ok: true };
    const { comment, issue } = event;
    if (!comment || !issue || isBot(comment.user)) return { ok: true };
    const isPr = Boolean(issue.pull_request);

    if (isMaintainer(comment.author_association, comment.user)) {
      const commands = parseCommands(comment.body, { repo: client.repo });
      if (commands.length > 0) {
        const currentLabels = new Set(labelNames(issue.labels));
        let isOpen = issue.state === "open";
        let failure = null;

        for (const cmd of commands) {
          if (!cmd.ok) {
            failure = cmd.error;
            break;
          }
          try {
            let target = null;
            if (cmd.command === "dup") {
              const found = await client.getIssue(cmd.targetNumber, { allow404: true });
              if (found) {
                target = {
                  number: found.number,
                  nodeId: found.node_id,
                  isPr: Boolean(found.pull_request),
                };
              }
            }
            const plan = planCommand(cmd, {
              isPr,
              currentNumber: issue.number,
              isOpen,
              repo: client.repo,
              target,
            });
            if (!plan.ok) {
              failure = plan.error;
              break;
            }
            if (plan.message) {
              await client.addComment(issue.number, plan.message);
            }
            const toAdd = plan.addLabels.filter((label) => !currentLabels.has(label));
            if (toAdd.length > 0) {
              await client.addLabels(issue.number, toAdd);
              for (const label of toAdd) currentLabels.add(label);
            }
            const toRemove = plan.removeLabels.filter((label) => currentLabels.has(label));
            for (const label of toRemove) {
              await client.removeLabel(issue.number, label);
              currentLabels.delete(label);
            }
            if (plan.close) {
              if (plan.close.method === "graphql-duplicate") {
                await client.closeIssueDuplicate(
                  issue.node_id,
                  plan.close.duplicateNodeId,
                  issue.number,
                  target.number,
                );
              } else if (plan.close.method === "issue-not-planned") {
                await client.closeIssueNotPlanned(issue.number);
              } else if (plan.close.method === "pr") {
                await client.closePr(issue.number);
              }
              isOpen = false;
            }
          } catch (err) {
            failure = err.message;
            break;
          }
        }

        if (failure) {
          errorLog(
            t(
              `指令执行失败（#${issue.number}）：${failure}`,
              `Command failed on #${issue.number}: ${failure}`,
            ),
          );
          try {
            await client.addCommentReaction(comment.id, "confused");
          } catch (reactionErr) {
            errorLog(reactionErr.message);
          }
          return { ok: false, error: failure };
        }

        await client.addCommentReaction(comment.id, "+1");
        return { ok: true };
      }
    }

    if (isAuthor(comment.user, issue.user)) {
      await applyAuthorAction(client, { isPr, number: issue.number, item: issue, now, log });
    }
    return { ok: true };
  }

  if (eventName === "issues") {
    const { issue, action } = event;
    if (!issue) return { ok: true };

    if (action === "opened") {
      if (
        shouldTriageOpenedIssue({
          authorAssociation: issue.author_association,
          user: issue.user,
          labels: issue.labels,
        })
      ) {
        await client.addLabels(issue.number, [LABELS.NEEDS_TRIAGE]);
      }
      return { ok: true };
    }

    if (action === "labeled") {
      if (
        shouldRemoveTriageOnLabeled({
          sender: event.sender,
          addedLabel: event.label?.name,
          currentLabels: issue.labels,
        })
      ) {
        await client.removeLabel(issue.number, LABELS.NEEDS_TRIAGE);
      }
      return { ok: true };
    }

    if (action === "closed") {
      if (labelNames(issue.labels).includes(LABELS.NEEDS_TRIAGE)) {
        await client.removeLabel(issue.number, LABELS.NEEDS_TRIAGE);
      }
      return { ok: true };
    }

    if (action === "edited") {
      const bodyEdited =
        Boolean(event.changes) &&
        Object.hasOwn(event.changes, "body") &&
        event.changes.body?.from !== issue.body;
      if (bodyEdited && isAuthor(event.sender, issue.user)) {
        await applyAuthorAction(client, { isPr: false, number: issue.number, item: issue, now, log });
      }
      return { ok: true };
    }

    return { ok: true };
  }

  if (eventName === "pull_request_target") {
    const { pull_request: pr, action } = event;
    if (!pr || isBot(pr.user)) return { ok: true };

    const currentLabels = new Set(labelNames(pr.labels));
    let filesCache = null;
    let commentsCache = null;
    const getFiles = async () => (filesCache ??= await client.listPrFiles(pr.number));
    const getComments = async () => (commentsCache ??= await client.listIssueComments(pr.number));

    if (action === "opened" || action === "reopened") {
      if (
        shouldTriageOpenedPr({
          authorAssociation: pr.author_association,
          user: pr.user,
          labels: [...currentLabels],
        })
      ) {
        await client.addLabels(pr.number, [LABELS.NEEDS_TRIAGE]);
        currentLabels.add(LABELS.NEEDS_TRIAGE);
      }
    }

    if (action === "synchronize" && isAuthor(event.sender, pr.user)) {
      const decision = evaluateAuthorAction({
        isPr: true,
        state: pr.state,
        labels: [...currentLabels],
        now,
      });
      if (decision.action === "requeue") {
        for (const label of decision.removeLabels) {
          if (currentLabels.has(label)) {
            await client.removeLabel(pr.number, label);
            currentLabels.delete(label);
          }
        }
        const toAdd = decision.addLabels.filter((label) => !currentLabels.has(label));
        if (toAdd.length > 0) {
          await client.addLabels(pr.number, toAdd);
          for (const label of toAdd) currentLabels.add(label);
        }
      }
    }

    // Screenshot check (skip draft PRs).
    if (!pr.draft) {
      const files = await getFiles();
      const missingShot = touchesUiPaths(files) && !hasMediaAttachment(pr.body) && !hasUiExemption(pr.body);
      const comments = missingShot ? await getComments() : [];
      const shotPlan = evaluatePrScreenshot({
        draft: false,
        files,
        body: pr.body,
        labels: [...currentLabels],
        comments,
      });
      if (shotPlan.action === "flag") {
        if (shotPlan.addLabel) {
          await client.addLabels(pr.number, [LABELS.NEEDS_SCREENSHOT]);
          currentLabels.add(LABELS.NEEDS_SCREENSHOT);
        }
        if (shotPlan.postMessage && shotPlan.message) {
          await client.addComment(pr.number, shotPlan.message);
        }
      } else if (shotPlan.action === "unflag" && currentLabels.has(LABELS.NEEDS_SCREENSHOT)) {
        await client.removeLabel(pr.number, LABELS.NEEDS_SCREENSHOT);
        currentLabels.delete(LABELS.NEEDS_SCREENSHOT);
      }
    }

    // Duplicate added files across open PRs.
    if (action === "opened" || action === "reopened" || action === "ready_for_review") {
      const files = await getFiles();
      if (files.some((file) => file?.status === "added")) {
        const openPrs = (await client.listOpenPrs(101))
          .filter((other) => other.number !== pr.number)
          .slice(0, 100);
        const otherPrsFiles = [];
        for (const other of openPrs) {
          otherPrsFiles.push({
            number: other.number,
            files: await client.listPrFiles(other.number),
          });
        }
        const dup = findDuplicateAddedFiles(files, otherPrsFiles);
        if (dup.marker && dup.message) {
          const comments = await getComments();
          if (!hasBotMarker(comments, dup.marker)) {
            await client.addComment(pr.number, dup.message);
          }
        }
      }
    }

    // Conflict check on push (`synchronize`).
    if (action === "synchronize" && (!pr.draft || currentLabels.has(LABELS.NEEDS_REBASE))) {
      let detail = await client.getPr(pr.number);
      for (let retry = 0; detail.mergeable === null && retry < 5; retry++) {
        await sleep(3000);
        detail = await client.getPr(pr.number);
      }
      const comments =
        detail.mergeable === false && !currentLabels.has(LABELS.NEEDS_REBASE) ? await getComments() : [];
      const conflictPlan = evaluatePrConflict({
        draft: pr.draft,
        mergeable: detail.mergeable,
        labels: [...currentLabels],
        comments,
      });
      if (conflictPlan.action === "flag") {
        if (conflictPlan.addLabel) {
          await client.addLabels(pr.number, [LABELS.NEEDS_REBASE]);
          currentLabels.add(LABELS.NEEDS_REBASE);
        }
        if (conflictPlan.postMessage && conflictPlan.message) {
          await client.addComment(pr.number, conflictPlan.message);
        }
      } else if (conflictPlan.action === "unflag") {
        await client.removeLabel(pr.number, LABELS.NEEDS_REBASE);
        currentLabels.delete(LABELS.NEEDS_REBASE);
      }
    }

    return { ok: true };
  }

  log(t(`忽略未处理的事件：${eventName}`, `Ignoring unhandled event: ${eventName}`));
  return { ok: true };
}

async function enrichPrTimeline(client, prNumber, timeline, waitingLabel) {
  let labeledAtMs = Number.NaN;
  for (const ev of timeline) {
    if (ev?.event === "labeled" && ev.label?.name === waitingLabel) {
      const at = Date.parse(ev.created_at);
      if (Number.isFinite(at) && (!Number.isFinite(labeledAtMs) || at >= labeledAtMs)) {
        labeledAtMs = at;
      }
    }
  }
  if (!Number.isFinite(labeledAtMs)) return timeline;

  const enriched = [...timeline];
  const needsCommitAuthors = enriched.some((ev) => {
    if (ev?.event !== "committed") return false;
    const at = Date.parse(ev.created_at ?? ev.committer?.date ?? ev.author?.date);
    return Number.isFinite(at) && at > labeledAtMs && !ev.actor?.login && !ev.user?.login && !ev.author?.login;
  });

  if (needsCommitAuthors) {
    const commits = await client.listPrCommits(prNumber);
    const bySha = new Map(commits.map((c) => [c.sha, c.author ?? c.committer]));
    for (let i = 0; i < enriched.length; i++) {
      const ev = enriched[i];
      if (ev?.event === "committed" && ev.sha && bySha.get(ev.sha)?.login) {
        enriched[i] = { ...ev, actor: bySha.get(ev.sha) };
      }
    }
  }

  const reviewComments = await client.listPrReviewComments(prNumber, new Date(labeledAtMs).toISOString());
  for (const rc of reviewComments) {
    if (rc?.created_at && Date.parse(rc.created_at) > labeledAtMs) {
      enriched.push({ event: "review_commented", user: rc.user, created_at: rc.created_at });
    }
  }
  return enriched;
}

/** Runs nightly maintenance: timeouts, locking old closed items, conflicts, and weekly digest. */
export async function runNightly(
  client,
  {
    digest = false,
    now = Date.now(),
    sleep = defaultSleep,
    stepSummaryPath = process.env.GITHUB_STEP_SUMMARY,
    log = console.log,
  } = {},
) {
  const nowMs = typeof now === "number" ? now : Date.parse(now);
  const closingSoon = [];
  const requeuedIssuesTonight = new Map();
  const requeuedPrNumbers = new Set();
  const closedPrNumbersTonight = new Set();
  const counts = {
    requeued: 0,
    reminded: 0,
    closed: 0,
    locked: 0,
    rebaseAdded: 0,
    rebaseRemoved: 0,
    digestPublished: false,
  };

  // 1. Timeouts on open `needs-info` issues and open `waiting-for-author` PRs.
  const waitingIssues = (await client.listIssuesByLabel(LABELS.NEEDS_INFO)).filter((item) => !item.pull_request);
  const waitingPrs = (await client.listIssuesByLabel(LABELS.WAITING_FOR_AUTHOR)).filter((item) =>
    Boolean(item.pull_request),
  );

  for (const [isPr, items] of [
    [false, waitingIssues],
    [true, waitingPrs],
  ]) {
    const waitingLabel = isPr ? LABELS.WAITING_FOR_AUTHOR : LABELS.NEEDS_INFO;
    for (const item of items) {
      const names = labelNames(item.labels);
      if (names.includes(LABELS.CONFIRMED) || names.includes(LABELS.PLANNED)) continue;
      let timeline = await client.listTimeline(item.number);
      if (isPr) {
        timeline = await enrichPrTimeline(client, item.number, timeline, waitingLabel);
      }
      const decision = evaluateTimeout({
        isPr,
        authorLogin: item.user?.login,
        labels: names,
        timeline,
        now: nowMs,
      });

      if (decision.action === "requeue") {
        await client.removeLabel(item.number, waitingLabel);
        if (!names.includes(LABELS.NEEDS_TRIAGE)) {
          await client.addLabels(item.number, [LABELS.NEEDS_TRIAGE]);
        }
        counts.requeued++;
        if (!isPr) {
          requeuedIssuesTonight.set(item.number, {
            ...item,
            labels: [...names.filter((l) => l !== waitingLabel), LABELS.NEEDS_TRIAGE],
          });
        } else {
          requeuedPrNumbers.add(item.number);
        }
      } else if (decision.action === "remind") {
        await client.addComment(item.number, decision.message);
        counts.reminded++;
        closingSoon.push({
          number: item.number,
          title: item.title,
          isPr,
          expectedCloseAtMs: decision.expectedCloseAtMs,
        });
      } else if (decision.action === "close") {
        await client.addComment(item.number, decision.message);
        if (isPr) {
          await client.closePr(item.number);
          closedPrNumbersTonight.add(item.number);
        } else {
          await client.closeIssueNotPlanned(item.number);
        }
        counts.closed++;
      } else if (decision.reminded) {
        closingSoon.push({
          number: item.number,
          title: item.title,
          isPr,
          expectedCloseAtMs: decision.expectedCloseAtMs,
        });
      }
    }
  }

  // 2. Lock closed items with no activity for `LOCK_DAYS` (up to `LOCK_LIMIT` per night).
  const cutoff = lockCutoffDate(nowMs);
  const search = await client.searchIssues(
    `repo:${client.repo} is:closed is:unlocked updated:<${cutoff}`,
    LOCK_LIMIT,
  );
  for (const item of (search?.items ?? []).slice(0, LOCK_LIMIT)) {
    await client.lockIssue(item.number, "resolved");
    counts.locked++;
  }

  // 3. Two-pass conflict check on open non-draft PRs.
  const openPrs = (await client.listAllOpenPrs()).filter(
    (pr) => !pr.draft && !closedPrNumbersTonight.has(pr.number),
  );
  const refreshedPrs = [];
  if (openPrs.length > 0) {
    for (const pr of openPrs) {
      await client.getPr(pr.number);
    }
    await sleep(10_000);
    for (const pr of openPrs) {
      const detail = await client.getPr(pr.number);
      const current = new Set(labelNames(detail.labels));
      if (requeuedPrNumbers.has(pr.number)) {
        current.delete(LABELS.WAITING_FOR_AUTHOR);
        current.add(LABELS.NEEDS_TRIAGE);
      }
      const comments =
        detail.mergeable === false && !current.has(LABELS.NEEDS_REBASE)
          ? await client.listIssueComments(pr.number)
          : [];
      const plan = evaluatePrConflict({
        draft: false,
        mergeable: detail.mergeable,
        labels: [...current],
        comments,
      });
      if (plan.action === "flag") {
        if (plan.addLabel) {
          await client.addLabels(pr.number, [LABELS.NEEDS_REBASE]);
          current.add(LABELS.NEEDS_REBASE);
          counts.rebaseAdded++;
        }
        if (plan.postMessage && plan.message) {
          await client.addComment(pr.number, plan.message);
        }
      } else if (plan.action === "unflag") {
        await client.removeLabel(pr.number, LABELS.NEEDS_REBASE);
        current.delete(LABELS.NEEDS_REBASE);
        counts.rebaseRemoved++;
      }
      refreshedPrs.push({ ...detail, labels: [...current] });
    }
  }

  // 4. Weekly maintenance digest on Mondays (UTC) or when `--digest` is passed.
  if (digest || isMondayUtc(nowMs)) {
    const triageItems = (await client.listIssuesByLabel(LABELS.NEEDS_TRIAGE)).filter((item) => !item.pull_request);
    const byNumber = new Map(triageItems.map((item) => [item.number, item]));
    for (const [num, item] of requeuedIssuesTonight) {
      if (!byNumber.has(num)) byNumber.set(num, item);
    }
    const pendingIssues = [...byNumber.values()];

    const repliedIssues = [];
    for (const issue of pendingIssues) {
      if (requeuedIssuesTonight.has(issue.number)) {
        repliedIssues.push(issue);
        continue;
      }
      const timeline = await client.listTimeline(issue.number);
      if (hadNeedsInfoRemoved(timeline)) {
        repliedIssues.push(issue);
      }
    }

    const reviewablePrs = refreshedPrs.filter(
      (pr) => !labelNames(pr.labels).includes(LABELS.WAITING_FOR_AUTHOR),
    );

    // Search takes whole UTC days; a timestamp with milliseconds is not a date it accepts.
    const since = formatUtcDate(nowMs - 7 * DAY_MS);
    const [issuesOpened, issuesClosed, prsOpened, prsClosed] = await Promise.all([
      client.searchCount(`repo:${client.repo} is:issue created:>=${since}`),
      client.searchCount(`repo:${client.repo} is:issue is:closed closed:>=${since}`),
      client.searchCount(`repo:${client.repo} is:pr created:>=${since}`),
      client.searchCount(`repo:${client.repo} is:pr is:closed closed:>=${since}`),
    ]);

    const digestBody = buildDigest({
      now: nowMs,
      pendingIssues,
      repliedIssues,
      closingSoon,
      reviewablePrs,
      stats: { issuesOpened, issuesClosed, prsOpened, prsClosed },
    });

    const { repositoryId, categoryId, existing } = await client.getDiscussionSetup();
    if (existing) {
      await client.updateDigestDiscussion(existing.id, existing.number, digestBody);
    } else {
      await client.createDigestDiscussion(repositoryId, categoryId, DIGEST_TITLE, digestBody);
    }
    counts.digestPublished = true;
  }

  // 5. Console & GITHUB_STEP_SUMMARY output.
  const heading = client.dryRun
    ? "### Issue triage nightly (dry-run)"
    : "### Issue triage nightly";
  const summaryLines = [
    heading,
    "",
    `- Requeued after author activity: ${counts.requeued}`,
    `- Timeout reminders sent: ${counts.reminded}`,
    `- Closed after timeout: ${counts.closed}`,
    `- Locked (>90d closed): ${counts.locked}`,
    `- Conflict labels added / removed: +${counts.rebaseAdded} / -${counts.rebaseRemoved}`,
    `- Weekly digest updated: ${counts.digestPublished ? "yes" : "no"}`,
  ];
  if (client.actions.length > 0) {
    summaryLines.push("", "#### Actions", "");
    for (const act of client.actions) {
      summaryLines.push(`- ${act.dryRun ? "[dry-run] " : ""}${act.en}`);
    }
  }
  const summaryText = summaryLines.join("\n");
  log(
    t(
      `每晚整理完成${client.dryRun ? "（演练）" : ""}：恢复待审 ${counts.requeued}，提醒 ${counts.reminded}，超时关闭 ${counts.closed}，锁定 ${counts.locked}，冲突 +${counts.rebaseAdded}/-${counts.rebaseRemoved}，周报 ${counts.digestPublished ? "已更新" : "跳过"}`,
      `Nightly triage complete${client.dryRun ? " (dry-run)" : ""}: requeued ${counts.requeued}, reminded ${counts.reminded}, closed ${counts.closed}, locked ${counts.locked}, rebase +${counts.rebaseAdded}/-${counts.rebaseRemoved}, digest ${counts.digestPublished ? "updated" : "skipped"}`,
    ),
  );
  if (stepSummaryPath) {
    appendFileSync(stepSummaryPath, `${summaryText}\n`, "utf8");
  }

  return { counts, summary: summaryText };
}

/** One-time backfill adding `needs-triage` to existing open issues and PRs without status labels. */
export async function runBackfill(client, { log = console.log } = {}) {
  const openItems = await client.listOpenItems();
  const targets = selectForBackfill(openItems);
  for (const item of targets) {
    await client.addLabels(item.number, [LABELS.NEEDS_TRIAGE]);
  }
  log(
    t(
      `回填完成${client.dryRun ? "（演练）" : ""}：共检查 ${openItems.length} 项，补充标签 ${targets.length} 项`,
      `Backfill complete${client.dryRun ? " (dry-run)" : ""}: checked ${openItems.length} items, labeled ${targets.length}`,
    ),
  );
  return { checked: openItems.length, labeled: targets.map((item) => item.number) };
}

export function parseCliArgs(argv) {
  const { values, positionals } = parseArgs({
    args: argv,
    allowPositionals: true,
    options: {
      "dry-run": { type: "boolean", default: false },
      digest: { type: "boolean", default: false },
      repo: { type: "string" },
      event: { type: "string" },
      "event-name": { type: "string" },
    },
  });
  return {
    subcommand: positionals[0] ?? null,
    dryRun: Boolean(values["dry-run"]),
    digest: Boolean(values.digest),
    repo: values.repo ?? null,
    eventPath: values.event ?? null,
    eventName: values["event-name"] ?? null,
  };
}

async function main() {
  const opts = parseCliArgs(process.argv.slice(2));
  if (!opts.subcommand || !["event", "nightly", "backfill"].includes(opts.subcommand)) {
    console.error(
      t(
        "用法：node scripts/issue-triage.mjs <event|nightly|backfill> [--dry-run] [--repo <owner/name>] [--digest] [--event <文件> --event-name <名称>]",
        "Usage: node scripts/issue-triage.mjs <event|nightly|backfill> [--dry-run] [--repo <owner/name>] [--digest] [--event <file> --event-name <name>]",
      ),
    );
    process.exitCode = 1;
    return;
  }

  if (opts.subcommand === "event") {
    const eventName = opts.eventName ?? process.env.GITHUB_EVENT_NAME;
    const eventPath = opts.eventPath ?? process.env.GITHUB_EVENT_PATH;
    if (!eventName || !eventPath) {
      throw new Error(
        t(
          "event 子命令需要 GITHUB_EVENT_NAME 与 GITHUB_EVENT_PATH，或传入 --event 与 --event-name",
          "The event subcommand requires GITHUB_EVENT_NAME and GITHUB_EVENT_PATH, or --event and --event-name",
        ),
      );
    }
    const event = JSON.parse(readFileSync(eventPath, "utf8"));
    const repo = opts.repo ?? process.env.GITHUB_REPOSITORY ?? event?.repository?.full_name;
    const client = createTriageClient({ repo, dryRun: opts.dryRun });
    const result = await handleEvent(client, { eventName, event });
    if (!result.ok) process.exitCode = 1;
    return;
  }

  const repo = opts.repo ?? process.env.GITHUB_REPOSITORY;
  const client = createTriageClient({ repo, dryRun: opts.dryRun });

  if (opts.subcommand === "nightly") {
    await runNightly(client, { digest: opts.digest });
    return;
  }

  if (opts.subcommand === "backfill") {
    await runBackfill(client);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  await main();
}
