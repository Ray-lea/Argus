/** @jsxImportSource @/components/replica/i18n */
"use client";
import { translate } from "./i18n";
import { defaults, units, type Limits } from "./limits";
import { gauge } from "./MonitorReadings";
import { monitorGroups, setWidgets, useShared } from "./store";
import { Button, Select } from "./widgets";

const readings = monitorGroups.flatMap(group => group.keys
  .filter(id => !id.includes("@") && id !== "mem" && id !== "uptime")
  .map(id => ({ id, device: id === "battery" ? "电池" : group.name })));
const delays = [0, 3, 5, 10].map(value => ({ value, label: value ? value + " 秒" : "立即" }));

function LimitRow({ id, device, tick }: { id: string; device: string; tick: number }) {
  const { limits } = useShared().widgets;
  const initial = defaults(id);
  const value = limits[id] ?? initial;
  const [unit, max] = units[id] ?? ["%", 100];
  const reading = gauge(id, tick, false, limits);
  const save = (patch: Partial<Limits> | null) => {
    const next = { ...limits };
    const row = patch && { ...value, ...patch };
    if (!row || (Object.keys(initial) as (keyof Limits)[]).every(key => row[key] === initial[key])) delete next[id];
    else next[id] = row;
    setWidgets({ limits: next });
  };
  function field(edge: "high" | "critical") {
    const flag = edge === "high" ? "highOn" : "criticalOn";
    const label = edge === "high" ? "偏高" : "严重";
    const enabled = value[flag];
    const auto = edge === "high" && id === "diskTemp" && value.high === initial.high;
    return (
      <div className="a-limit-field" data-off={!enabled || undefined}>
        <span>
          {(edge === "critical" || !initial.highOn) && (
            <input type="checkbox" aria-label={label} checked={enabled} onChange={e => save({ [flag]: e.target.checked })} />
          )}
          {id === "battery" && "≤"}
        </span>
        <input key={String(value[edge])} className="a-number" type="text" inputMode="decimal" aria-label={label}
          defaultValue={auto ? "" : value[edge]} placeholder={auto ? translate("自动", "limit") : undefined}
          disabled={!enabled}
          onKeyDown={e => { if (e.key === "Enter") e.currentTarget.blur(); }}
          onBlur={e => {
            const input = e.currentTarget;
            const raw = input.value.trim().replace(",", ".");
            const number = Number(raw);
            if (!raw && id === "diskTemp" && edge === "high") save({ high: initial.high });
            else if (raw && Number.isFinite(number) && number >= 0 && number <= max) save({ [edge]: number });
            else input.value = auto ? "" : String(value[edge]);
          }} />
        <small>{unit}</small>
      </div>
    );
  }
  return (
    <div className="a-limit-row" data-limit={id}>
      <div className="a-limit-name">
        <i style={{ background: "var(--a-" + ["cpu", "mem", "gpu", "io", "net", "bat"][reading.family] + ")" }} />
        <span>{device}</span><small>{reading.option}</small>
        <b data-level={reading.high || undefined}>{reading.parts.map(p => p.text).join(" / ")}</b>
      </div>
      <div className="a-limit-values">
        {field("high")}
        {field("critical")}
        <Select label="持续" value={value.hold} options={delays} onChange={hold => save({ hold })} />
        <span>{limits[id] && <Button small icon="reset" title="恢复默认值" onClick={() => save(null)} />}</span>
      </div>
    </div>
  );
}

export default function Thresholds({ tick }: { tick: number }) {
  return (
    <div className="a-setting a-setting-card a-limits">
      <div className="a-setting-text">
        <div>偏高与严重</div>
        <span>桌面监控与任务栏监控共用；托盘图标按 CPU 利用率一行变色（奔跑除外）。达到“偏高”变琥珀色，“严重”变红色；“持续”表示超限多久后变色。</span>
      </div>
      <div className="a-limit-row a-limit-legend">
        <div className="a-limit-name"><span>读数</span><b data-i18n="limit">当前</b></div>
        <div className="a-limit-values"><span>偏高</span><span>严重</span><span>持续</span><span /></div>
      </div>
      {readings.map(reading => <LimitRow key={reading.id} {...reading} tick={tick} />)}
      <div className="a-setting-head">
        <div className="a-setting-text"><span>磁盘温度默认取硬件警告温度（未报告时 70 °C）；电量仅在使用电池时判断。</span></div>
        <Button small onClick={() => setWidgets({ limits: {} })}>恢复全部默认值</Button>
      </div>
    </div>
  );
}
