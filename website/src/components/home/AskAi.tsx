"use client";
import { Fragment, useEffect, useRef, useState } from "react";
import { Icon } from "@/components/site/Icon";

// A sample conversation: the question, the Argus tools the client calls with
// their real argument names, and the answer. **Text** is the answer's bold part.
export interface AskChat {
  chip: string;
  question: string;
  tools: [name: string, args: string, result: string][];
  answer: string;
  figure: "curve" | "bars" | "rows";
}
export interface AskCopy {
  client: string;
  samples: string;
  enabled: string;
  disabled: string;
}

// CPU load 12:00–18:00 in five-minute buckets; 15:05–15:20 is buckets 37–40.
const CPU = (() => {
  let seed = 11;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  return Array.from({ length: 73 }, (_, i) => {
    let v = 13 + 6 * Math.sin(i / 4.3) + random() * 8 + (i >= 18 && i <= 21 ? 16 : 0);
    if (i >= 37 && i <= 40) v = 90 + random() * 8;
    if (i === 36 || i === 41) v = 52 + random() * 10;
    return Math.max(3, Math.min(99, v));
  });
})();
const line = CPU.map((v, i) => `${((i / 72) * 720).toFixed(1)},${(100 - v).toFixed(1)}`).join(" L");
const BARS: [string, number][] = [["msedge.exe", 2.67], ["Code.exe", 1.34], ["Photoshop.exe", 1.02], ["explorer.exe", 0.17]];
// The demo window's startup page has the same items.
const ROWS: [string, boolean][] = [["OneDrive", true], ["Discord", true], ["PowerToys", true], ["Steam", false]];
const barFormatters = new Map<string, Intl.NumberFormat>();

// A number keeps its unit on the same line: "92 °C", "2.67 GB", "94 %".
const keep = (text: string) => text.replace(/(\d) (?=°C|GB|%)/g, "$1 ");
const bold = (text: string) =>
  keep(text)
    .split(/\*\*(.+?)\*\*/)
    .map((part, i) => (i % 2 ? <b key={i}>{part}</b> : <Fragment key={i}>{part}</Fragment>));

function Figure({ kind, tag, copy }: { kind: AskChat["figure"]; tag: string; copy: AskCopy }) {
  if (kind === "curve")
    return (
      // The answer says what the curve shows; the band spans 15:05–15:20 of 12:00–18:00.
      <div className="ask-curve" aria-hidden="true" translate="no">
        <span className="ask-band-label">15:05–15:20</span>
        <div className="ask-plot">
          <i className="ask-band" />
          <svg viewBox="0 0 720 100" preserveAspectRatio="none">
            <path className="ask-area" d={`M0,100 L${line} L720,100 Z`} />
            <path className="ask-line" d={`M${line}`} vectorEffect="non-scaling-stroke" />
          </svg>
        </div>
        <span className="ask-axis">
          <span>12:00</span>
          <span>15:00</span>
          <span>18:00</span>
        </span>
      </div>
    );
  if (kind === "bars") {
    let format = barFormatters.get(tag);
    if (!format) {
      format = new Intl.NumberFormat(tag, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
      barFormatters.set(tag, format);
    }
    return BARS.map(([name, value]) => (
      <div className="ask-bar" key={name} translate="no">
        <span>{name}</span>
        <i style={{ transform: `scaleX(${value / BARS[0][1]})` }} />
        <span>{format.format(value)} GB</span>
      </div>
    ));
  }
  return ROWS.map(([name, on]) => (
    <div className="ask-row" key={name}>
      <span translate="no">{name}</span>
      <em className={on ? "" : "is-off"}>{on ? copy.enabled : copy.disabled}</em>
    </div>
  ));
}

// Steps of one conversation: the question, each call and its result, the
// answer, then the figure; data-at holds the step each part appears on.
function Conversation({ chat, step, tag, copy }: { chat: AskChat; step: number; tag: string; copy: AskCopy }) {
  const on = (at: number) => (at <= step ? " on" : "");
  let at = 1;
  const q = at++;
  const tools = chat.tools.map((tool) => {
    const call = at;
    at += 2;
    return [tool, call] as const;
  });
  const answer = at++,
    figure = at;
  return (
    <>
      <p className={"ask-msg is-me" + on(q)}>{chat.question}</p>
      {tools.map(([[name, args, result], call]) => (
        <div className={"ask-tool" + on(call)} key={name}>
          <div className="ask-tool-head">
            {step > call ? <Icon name="check" size={14} /> : <i className="ask-spin" aria-hidden="true" />}
            <code translate="no">argus · {name}</code>
            <code className="ask-args" translate="no">{args}</code>
          </div>
          <p className={"ask-result" + on(call + 1)}>{keep(result)}</p>
        </div>
      ))}
      <p className={"ask-msg is-ai" + on(answer)}>{bold(chat.answer)}</p>
      <div className={"ask-figure" + on(figure)}>
        <Figure kind={chat.figure} tag={tag} copy={copy} />
      </div>
    </>
  );
}

const steps = (chat: AskChat) => 2 + chat.tools.length * 2 + 1;

// Plays the conversations in turn while on screen; a chip shows its own.
// With reduced motion each conversation is shown complete.
export default function AskAi({ chats, copy, tag }: { chats: AskChat[]; copy: AskCopy; tag: string }) {
  const root = useRef<HTMLDivElement>(null);
  const [current, setCurrent] = useState(0);
  // The server renders the finished conversation; playing starts on screen.
  const [step, setStep] = useState(() => steps(chats[0]));
  const [playing, setPlaying] = useState(false);
  const [still, setStill] = useState(false);
  const [round, setRound] = useState(0);

  useEffect(() => {
    const query = matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setStill(query.matches);
    update();
    query.addEventListener("change", update);
    // Only the viewport decides: resuming replays the conversation from the
    // start, so a background tab or an unfocused window must not pause it.
    const seen = new IntersectionObserver(([entry]) => setPlaying(entry.isIntersecting));
    seen.observe(root.current!);
    return () => {
      query.removeEventListener("change", update);
      seen.disconnect();
    };
  }, []);

  useEffect(() => {
    const last = steps(chats[current]);
    if (still || !playing) {
      if (still) setStep(last);
      return;
    }
    let timer = 0,
      s = 0;
    setStep(0);
    const tick = () => {
      setStep(++s);
      if (s < last) timer = window.setTimeout(tick, s === 1 ? 1300 : 750);
      else
        timer = window.setTimeout(() => {
          setStep(0);
          timer = window.setTimeout(() => setCurrent((current + 1) % chats.length), 600);
        }, 7500);
    };
    timer = window.setTimeout(tick, 450);
    return () => clearTimeout(timer);
  }, [current, round, playing, still, chats]);

  return (
    <div className="ask" ref={root}>
      <div className="ask-window">
        <div className="ask-top">
          <Icon name="chat" size={16} />
          {copy.client}
          <span className="ask-server" translate="no">argus</span>
        </div>
        {/* All conversations share one cell, so switching does not move the page. */}
        <div className="ask-body">
          {chats.map((chat, i) => (
            <div className="ask-chat" key={chat.chip} data-current={i === current ? "" : undefined} aria-hidden={i !== current}>
              <Conversation chat={chat} step={i === current ? step : steps(chat)} tag={tag} copy={copy} />
            </div>
          ))}
        </div>
      </div>
      <div className="ask-chips" role="group" aria-label={copy.samples}>
        {chats.map((chat, i) => (
          <button
            type="button"
            key={chat.chip}
            aria-pressed={i === current}
            onClick={() => {
              // Played from the start even when already shown.
              setCurrent(i);
              setRound((n) => n + 1);
            }}
          >
            {chat.chip}
          </button>
        ))}
      </div>
    </div>
  );
}
