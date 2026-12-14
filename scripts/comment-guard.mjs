// Folds a comment that tells people to run a command which downloads code and runs it, and warns
// under its thread once. Run by .github/workflows/comment-guard.yml on new and edited comments; what
// counts is in scripts/lib/comment-guard.mjs. The comment is read from the event file as text.
//
// node scripts/comment-guard.mjs <file>   shows what would be folded in a comment saved to a file
import { readFileSync } from "node:fs";
import { findDownloadAndRun, hasWarned, isFromStranger, warning } from "./lib/comment-guard.mjs";
import { t } from "./lib/console-language.mjs";

/** The issue that tells readers about these comments. */
const ALERT_ISSUE = 297;

const THREAD = `query($comment: ID!, $thread: ID!) {
  comment: node(id: $comment) { ... on Minimizable { isMinimized } }
  thread: node(id: $thread) {
    ... on Issue { comments(last: 100) { nodes { author { login } body } } }
    ... on PullRequest { comments(last: 100) { nodes { author { login } body } } }
    ... on Discussion { comments(last: 100) { nodes { author { login } body } } }
  }
}`;
const MINIMIZE = "mutation($id: ID!) { minimizeComment(input: { subjectId: $id, classifier: SPAM }) { clientMutationId } }";
const COMMENT = "mutation($on: ID!, $body: String!) { addComment(input: { subjectId: $on, body: $body }) { clientMutationId } }";
const DISCUSSION_COMMENT =
  "mutation($on: ID!, $body: String!) { addDiscussionComment(input: { discussionId: $on, body: $body }) { clientMutationId } }";

async function graphql(query, variables) {
  const response = await fetch(process.env.GITHUB_GRAPHQL_URL ?? "https://api.github.com/graphql", {
    method: "POST",
    headers: { authorization: `bearer ${process.env.GH_TOKEN}`, "content-type": "application/json" },
    body: JSON.stringify({ query, variables }),
  });
  const { data, errors } = await response.json();
  if (!response.ok || errors) throw new Error(`GitHub GraphQL ${response.status}: ${JSON.stringify(errors)}`);
  return data;
}

async function guard(event) {
  if (!isFromStranger(event)) return console.log(t("评论者不在检查范围内", "the comment's author is not checked"));
  const found = findDownloadAndRun(event.comment.body);
  if (!found) return console.log(t("没有需要折叠的内容", "nothing to fold"));
  const thread = event.issue ?? event.discussion;
  const state = await graphql(THREAD, { comment: event.comment.node_id, thread: thread.node_id });
  if (!state.comment || state.comment.isMinimized)
    return console.log(t("评论已删除或已折叠", "the comment is gone or already folded"));
  await graphql(MINIMIZE, { id: event.comment.node_id });
  console.log(t(`已折叠 ${event.comment.html_url}：${found}`, `folded ${event.comment.html_url}: ${found}`));
  if (hasWarned(state.thread?.comments?.nodes ?? []))
    return console.log(t("此前已在该处发出警告", "a warning is already there"));
  const body = warning(`${event.repository.html_url}/issues/${ALERT_ISSUE}`);
  await graphql(event.discussion ? DISCUSSION_COMMENT : COMMENT, { on: thread.node_id, body });
  console.log(t("已发出警告", "warned"));
}

const file = process.argv[2];
if (file) {
  const found = findDownloadAndRun(readFileSync(file, "utf8"));
  console.log(found ? t(`会被折叠：${found}`, `would be folded: ${found}`) : t("不会被折叠", "would not be folded"));
} else {
  await guard(JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, "utf8")));
}
