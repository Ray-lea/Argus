import { inspectSite } from "../workers/probe.mjs";
import { deploymentPolicy, verifyApi } from "./edge.mjs";
const nightly = process.argv.includes("--nightly");
const staleMinutes = nightly && (process.env.GITHUB_ACTIONS || process.env.ARGUS_EDGE_POLICY)
  ? deploymentPolicy().staleMinutes
  : undefined;
const { issues, catalog } = await inspectSite();
if (issues.length) throw Error("Official site checks failed: " + issues.join(", "));
await verifyApi(
  { version: catalog.stable, beta: catalog.beta },
  { nightly, staleMinutes },
);
console.log("Verified website and release channels", catalog.stable, catalog.beta);
