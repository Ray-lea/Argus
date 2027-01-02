// Refuses a recursive grep that would walk archives.local, target or node_modules, and names the
// search to use instead. A PreToolUse hook of .claude/settings.json: reads the tool call from
// standard input and answers in JSON, or not at all when the call may run. Its `if` filters start it
// for recursive greps only, since starting Node.js for every command would cost more than it saves.
import { text } from "node:stream/consumers";
import { findBulkSearch, refusal } from "./lib/search-guard.mjs";

const call = JSON.parse(await text(process.stdin));
const found = findBulkSearch(call.tool_input?.command ?? "", call.cwd ?? process.cwd());
if (found)
  console.log(
    JSON.stringify({
      hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: refusal(found) },
    }),
  );
