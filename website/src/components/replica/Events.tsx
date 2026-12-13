/** @jsxImportSource @/components/replica/i18n */
"use client";
import { useMemo, useRef, useState, type KeyboardEvent, type MouseEvent } from "react";
import { dateLocale } from "@/lib/languages";
import { exampleEvents, filterEvents, levels, logs, type EventRecord, type EventView } from "./eventLog";
import { language, translate } from "./i18n";
import { ColumnFilter, Header, sorted, type AnchorMenu, type MenuEntry } from "./Pages";
import { DetailsPane } from "./Processes";
import { listCopy } from "./tableActions";
import { Button, useIsoLayoutEffect } from "./widgets";
import "./events.css";

type Column = "source" | "level" | "time" | "id" | "log" | "description";
type Copy = (value: string, what: string) => void;
const levelOptions: [EventView["level"], string][] = [
  ["all", "全部级别"],
  ...Object.entries(levels) as [EventRecord["level"], string][],
];
const logOptions: [EventView["log"], string][] = [["all", "全部"], ["application", logs.application], ["system", logs.system]];
const levelOrder = Object.keys(levels);
const valueOf = (record: EventRecord, key: Column) => {
  if (key === "time") return -record.age;
  if (key === "level") return levelOrder.indexOf(record.level);
  if (key === "log") return logs[record.log];
  if (key === "description") return record.message;
  return record[key];
};

// The dialog and the table use the same instant, even if opened minutes apart.
const latest = Date.UTC(2026, 4, 29, 7, 35);
function formatTime(record: EventRecord) {
  return new Date(latest - record.age * 60000).toLocaleString(dateLocale(language()), {
    year: "numeric", month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23",
  });
}
function Level({ level }: { level: EventRecord["level"] }) {
  return <span className="a-event-level"><i className="a-dot" data-level={level} />{levels[level]}</span>;
}
function Facts({ record }: { record: EventRecord }) {
  return (
    <>
      <dl className="a-facts">
        <div><dt>级别</dt><dd><Level level={record.level} /></dd></div>
        <div><dt>日期和时间</dt><dd>{formatTime(record)}</dd></div>
        <div><dt>提供程序</dt><dd>{record.provider}</dd></div>
        <div><dt>事件 ID</dt><dd>{record.id}</dd></div>
        <div><dt>日志</dt><dd>{logs[record.log]}</dd></div>
      </dl>
      <h4>描述</h4>
      <p className="a-event-description">{record.message}</p>
    </>
  );
}
export function EventDialog({ record, onCopy, onClose }: { record: EventRecord; onCopy: Copy; onClose: () => void }) {
  return (
    <div className="a-dialog is-event" role="dialog" aria-modal="true" aria-labelledby="a-dialog-title" tabIndex={-1}>
      <div className="a-dialog-body a-scroll">
        <h3 id="a-dialog-title">{record.source}</h3>
        <Facts record={record} />
      </div>
      <div className="a-dialog-foot">
        <Button icon="copy" onClick={() => onCopy(translate(record.message), "描述")}>复制描述</Button>
        <Button tone="accent" onClick={onClose}>关闭</Button>
      </div>
    </div>
  );
}

interface Props {
  view: EventView;
  onChange: (patch: Partial<EventView>) => void;
  query: string;
  onClearQuery: () => void;
  onFilterMenu: AnchorMenu;
  onMenu: (event: MouseEvent, items: MenuEntry[]) => void;
  onOpen: (record: EventRecord) => void;
  onCopy: Copy;
}
export function Events({ view, onChange, query, onClearQuery, onFilterMenu, onMenu, onOpen, onCopy }: Props) {
  const [records] = useState(exampleEvents);
  const [sort, setSort] = useState<{ key: Column; desc: boolean }>({ key: "time", desc: true });
  const lang = language();
  // Search reads the descriptions in the visitor's language.
  const { total, errors, warnings, matches, rows } = useMemo(() => filterEvents(records, view, query), [records, view, query, lang]);
  const ordered = useMemo(() => sorted(rows, (r) => valueOf(r, sort.key), sort.desc), [rows, sort]);
  const selected = rows.find((r) => r.age === view.selected);
  const body = useRef<HTMLDivElement>(null);
  const showPane = view.mode === "open" || (view.mode === "auto" && !!selected);
  const summary = rows.length < total
    ? `已显示 ${rows.length} / ${total} 条 · 错误 ${errors} · 警告 ${warnings}`
    : `错误 ${errors} · 警告 ${warnings} · 共 ${total} 条`;
  useIsoLayoutEffect(() => {
    if (body.current) body.current.scrollTop = 0;
  }, [query, view.span, view.level, view.log, view.crashes, view.errorsOnly, sort]);
  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== body.current) return;
    if (event.key === "Enter" && selected) {
      event.preventDefault();
      onOpen(selected);
      return;
    }
    const index = ordered.findIndex((r) => r === selected);
    const last = ordered.length - 1;
    const next = event.key === "Home" ? 0 : event.key === "End" ? last
      : event.key === "ArrowDown" ? Math.min(index + 1, last)
      : event.key === "ArrowUp" ? Math.max(0, index - 1) : -1;
    if (!ordered[next]) return;
    event.preventDefault();
    onChange({ selected: ordered[next].age });
    const list = event.currentTarget;
    const row = list.children[next] as HTMLElement;
    const top = row.offsetTop;
    if (top < list.scrollTop) list.scrollTop = top;
    else if (top + row.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = top + row.offsetHeight - list.clientHeight;
  };
  return (
    <div className="a-page">
      <div className={"a-work a-events" + (query.trim() ? " is-filtered" : "")}>
        <div className="a-work-clip">
          <div className="a-event-scroll a-scroll">
            <div className="a-table" role="grid" aria-label="事件">
              <Header<Column>
                sort={sort}
                onSort={(key) => setSort({ key, desc: sort.key === key ? !sort.desc : key === "time" })}
                cols={[
                  { key: "source", label: "来源" },
                  { key: "level", label: "级别", filter: (
                    <ColumnFilter column="级别" anchor="event-level" value={view.level} choices={levelOptions}
                      onChange={(level) => onChange({ level })} onMenu={onFilterMenu}
                      extra={[{ label: "崩溃与蓝屏", checked: view.crashes, run: () => onChange({ crashes: !view.crashes }) }]} />
                  ) },
                  { key: "time", label: "日期和时间" },
                  { key: "id", label: "事件 ID", end: true },
                  { key: "log", label: "日志", filter: (
                    <ColumnFilter column="日志" anchor="event-log" value={view.log} choices={logOptions}
                      onChange={(log) => onChange({ log })} onMenu={onFilterMenu} />
                  ) },
                  { key: "description", label: "描述", fixed: true },
                ]}
              />
              <div className="a-tbody a-scroll" ref={body} role="rowgroup" tabIndex={0} onKeyDown={keys}>
                {ordered.map((r) => (
                  <div key={r.age} className={"a-tr" + (selected === r ? " is-selected" : "")} role="row" aria-selected={selected === r}
                    data-tour={r.source === "BugCheck" ? "event-bugcheck" : undefined}
                    onClick={() => {
                      body.current?.focus({ preventScroll: true });
                      onChange({ selected: selected === r ? null : r.age });
                    }}
                    onDoubleClick={() => { onChange({ selected: r.age }); onOpen(r); }}
                    onContextMenu={(event) => {
                      event.preventDefault();
                      onChange({ selected: r.age });
                      onMenu(event, [
                        { label: "查看详细信息", icon: "info", hint: "Enter", run: () => onOpen(r) },
                        ...listCopy(event.target as Element, [{ label: "复制描述", run: () => onCopy(translate(r.message), "描述") }], onCopy),
                      ]);
                    }}>
                    <span className="a-td" role="gridcell" title={r.source}><span className="a-cell-text">{r.source}</span></span>
                    <span className="a-td" role="gridcell"><Level level={r.level} /></span>
                    <span className="a-td" role="gridcell">{formatTime(r)}</span>
                    <span className="a-td is-end" role="gridcell">{r.id}</span>
                    <span className="a-td is-faint" role="gridcell"><span className="a-cell-text">{logs[r.log]}</span></span>
                    <span className="a-td is-faint" role="gridcell" title={r.message} data-copy={translate(r.message)}>
                      <span className="a-cell-text">{r.message.split("\n", 1)[0]}</span>
                    </span>
                  </div>
                ))}
              </div>
            </div>
            {!rows.length && (
            <div className="a-empty">
              <span>没有匹配的事件</span>
              <Button onClick={() => {
                onChange({ level: "all", log: "all", crashes: false, errorsOnly: false });
                onClearQuery();
              }}>清除筛选</Button>
            </div>
            )}
          </div>
          {showPane && (
            <DetailsPane page="events" entering>
              <div key={selected?.age ?? "overview"} className="a-details-scroll a-scroll">
                {selected ? (
                  <>
                    <div className="a-details-head is-center">
                      <div className="a-details-title"><h3 title={selected.source}>{selected.source}</h3></div>
                      <div className="a-details-tools">
                        <Button icon="external" title="查看详细信息" onClick={() => onOpen(selected)} />
                        <Button icon="copy" title="复制描述" onClick={() => onCopy(translate(selected.message), "描述")} />
                        <Button icon="dismiss" title="取消选中" onClick={() => onChange({ selected: null })} />
                      </div>
                    </div>
                    <Facts record={selected} />
                  </>
                ) : (
                  <div className="a-event-overview">
                    <p>选择一条事件记录，查看详细信息和完整描述。</p>
                    <h4>级别</h4>
                    {levelOptions.map(([level, label]) => (
                      <button type="button" key={level} aria-pressed={view.level === level} onClick={() => onChange({ level })}>
                        {level === "all" ? label : <Level level={level} />}
                        <span>{level === "all" ? matches.length : matches.filter((r) => r.level === level).length}</span>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            </DetailsPane>
          )}
        </div>
        <footer className="a-list-foot">
          <span title={summary}>{summary}</span>
          <span title="只读，读取应用程序和系统日志">只读，读取应用程序和系统日志</span>
        </footer>
      </div>
    </div>
  );
}
