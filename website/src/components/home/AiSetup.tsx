"use client";
import { useEffect, useRef, useState } from "react";
import { Icon } from "@/components/site/Icon";

export interface SetupWay {
  label: string;
  text: string;
  // The configuration keeps its lines; the instruction wraps.
  code?: boolean;
}
export interface SetupCopy {
  ways: string;
  copy: string;
  copied: string;
  failed: string;
}

// The two ways the settings page offers: an instruction for the client, or the configuration.
export default function AiSetup({ ways, copy }: { ways: SetupWay[]; copy: SetupCopy }) {
  const [current, setCurrent] = useState(0);
  const [state, setState] = useState<"" | "copied" | "failed">("");
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  const way = ways[current];
  const write = async () => {
    clearTimeout(timer.current);
    try {
      await navigator.clipboard.writeText(way.text);
      setState("copied");
    } catch {
      setState("failed");
    }
    timer.current = window.setTimeout(() => setState(""), 1800);
  };
  return (
    <div className="ai-setup">
      <div className="ai-ways" role="group" aria-label={copy.ways}>
        {ways.map((item, i) => (
          <button
            type="button"
            key={item.label}
            aria-pressed={i === current}
            onClick={() => {
              setCurrent(i);
              setState("");
            }}
          >
            {item.label}
          </button>
        ))}
      </div>
      <div className="ai-code">
        {/* Both ways share one cell, so switching does not move the page. */}
        <div className="ai-code-body">
          {ways.map((item, i) => {
            const shown = i === current;
            return item.code ? (
              <pre translate="no" key={item.label} data-current={shown ? "" : undefined} aria-hidden={!shown}>
                {item.text}
              </pre>
            ) : (
              <p key={item.label} data-current={shown ? "" : undefined} aria-hidden={!shown}>
                {item.text}
              </p>
            );
          })}
        </div>
        <button type="button" className="ai-copy" onClick={write}>
          <Icon name={state === "copied" ? "check" : "copy"} size={15} />
          <span aria-live="polite">{state === "copied" ? copy.copied : state === "failed" ? copy.failed : copy.copy}</span>
        </button>
      </div>
    </div>
  );
}
