import { inspectSite } from "../workers/probe.mjs";
import { verifyApi } from "./edge.mjs";
const { issues, catalog } = await inspectSite();
if (issues.length) throw Error("Official site checks failed: " + issues.join(", "));
await verifyApi(
  { version: catalog.stable, beta: catalog.beta },
  { nightly: process.argv.includes("--nightly") },
);
console.log("Verified website and release channels", catalog.stable, catalog.beta);
