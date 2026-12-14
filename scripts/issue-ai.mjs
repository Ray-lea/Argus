// Layer 2 entry points. Only judge and a paid backtest need an OpenAI key.
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import { t } from "./lib/console-language.mjs";
import {
  IssueAIError,
  applyResult,
  backtest,
  backtestSummary,
  createGitHubClient,
  issueNumber,
  judge,
  runSummary,
} from "./lib/issue-ai.mjs";

const string = { type: "string" };
const options = {
  judge: { issue: string, out: string, effort: string },
  apply: { in: string },
  backtest: { issues: string, sample: string, out: string, cache: string, effort: string, "dry-run": { type: "boolean" } },
};
const readJson = (path) => JSON.parse(readFileSync(path, "utf8"));

export function parseCliArgs([command, ...args], env = process.env) {
  if (!Object.hasOwn(options, command)) throw new IssueAIError("invalid_command");
  const { values, positionals } = parseArgs({
    args, allowPositionals: true, options: { repo: string, ...options[command] },
  });
  const repo = values.repo ?? env.GITHUB_REPOSITORY;
  const effort = values.effort ?? "medium";
  if (!["low", "medium"].includes(effort)) throw new IssueAIError("invalid_effort");
  if (positionals.length > 1 || (positionals.length && (values.issue || values.in || command === "backtest"))) {
    throw new IssueAIError("invalid_arguments");
  }
  if (command === "apply") {
    const input = values.in ?? positionals[0];
    if (!input) throw new IssueAIError("missing_input");
    return { command, repo, input };
  }
  if (command === "judge") {
    let n = values.issue ?? positionals[0];
    if (n === undefined && env.GITHUB_EVENT_PATH) {
      const event = readJson(env.GITHUB_EVENT_PATH);
      n = event.issue?.number ?? event.inputs?.issue;
    }
    if (!values.out) throw new IssueAIError("missing_output");
    return { command, repo, effort, number: issueNumber(n), out: values.out };
  }
  const opts = {
    command, repo, effort, dryRun: Boolean(values["dry-run"]),
    cache: values.cache ?? "target/issue-ai-cache",
    out: values.out ?? "target/issue-ai-backtest",
  };
  if (Boolean(values.issues) === Boolean(values.sample)) throw new IssueAIError("choose_issues_or_sample");
  if (values.issues) {
    opts.issues = [...new Set(values.issues.split(",").map((n) => issueNumber(n.trim())))];
  } else {
    const match = /^dup:(\d+),other:(\d+)$/.exec(values.sample);
    if (!match || !Number.isSafeInteger(+match[1] + +match[2]) || !(+match[1] + +match[2])) {
      throw new IssueAIError("invalid_sample");
    }
    opts.sample = { dup: Number(match[1]), other: Number(match[2]) };
  }
  return opts;
}

function saveJson(file, data) {
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, `${JSON.stringify(data, null, 2)}\n`);
}

function printResult(result, log) {
  if (result.status === "credits_exhausted") {
    log(`::warning::${t("OpenAI 余额已用尽，已停止调用。", "OpenAI credits exhausted. Stopping model calls.")}`);
  }
  if (result.estimates) {
    const sizes = result.estimates.map(({ chars, tokens }, i) =>
      t(`第 ${i + 1} 轮 ${chars} 字符，约 ${tokens} token`, `Pass ${i + 1} · ${chars} characters, ~${tokens} tokens`));
    log(`#${result.number} · ${sizes.join(" / ")}`);
  } else {
    log(`#${result.number} · ${result.reason ?? result.status} · ${result.candidates.length}/${result.pool_size} ${t("候选", "candidates")} · USD ${result.cost_usd.toFixed(7)}`);
  }
}

export async function main(argv, { env = process.env, fetchImpl = fetch, log = console.log } = {}) {
  const mode = env.ISSUE_AI_MODE;
  if (argv[0] === "apply" && mode !== "dry" && mode !== "live") return 0;
  const opts = parseCliArgs(argv, env);
  const github = () => createGitHubClient({ repo: opts.repo, token: env.GH_TOKEN, cache: opts.cache, fetchImpl });
  const summary = (result) => {
    if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, runSummary(result));
    else log(runSummary(result));
  };

  if (opts.command === "apply") {
    const result = readJson(opts.input);
    summary(result);
    if (mode === "live" && result.status === "ok") {
      if (!env.GH_TOKEN) throw new IssueAIError("missing_gh_token");
      await applyResult(github(), result, mode);
    }
    return 0;
  }

  if (!env.GH_TOKEN && !opts.dryRun) throw new IssueAIError("missing_gh_token");
  const client = github();
  const config = { ...opts, apiKey: opts.dryRun ? undefined : env.OPENAI_API_KEY, fetchImpl };
  if (opts.command === "judge") {
    const issue = await client.getIssue(opts.number);
    const result = await judge(client, issue, config);
    saveJson(opts.out, result);
    printResult(result, log);
    if (result.status === "failed") {
      summary(result);
      return 1;
    }
    return 0;
  }

  if (!opts.dryRun && !config.apiKey) throw new IssueAIError("missing_openai_api_key");
  const completed = [];
  try {
    await backtest(client, { ...config, onResult(result) {
      completed.push(result);
      printResult(result, log);
    } });
  } finally {
    if (completed.length) {
      saveJson(join(opts.out, "results.json"), completed);
      writeFileSync(join(opts.out, "summary.md"), backtestSummary(completed, opts));
    }
  }
  return completed.some((r) => r.status === "failed" || r.status === "credits_exhausted") ? 1 : 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    process.exitCode = await main(process.argv.slice(2));
  } catch (error) {
    const reason = error instanceof IssueAIError ? error.message : error.code ?? "invalid_data";
    console.error(t(`Issue AI 运行失败（${reason}）`, `Issue AI failed (${reason})`));
    process.exitCode = 1;
  }
}
