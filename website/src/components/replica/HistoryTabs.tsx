/** @jsxImportSource @/components/replica/i18n */
"use client";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Icon, type UiIcon } from "./icons";
import { translate } from "./i18n";
import { byMetric, formatMetric, widest } from "./metrics";
import { store, type Presets } from "./store";
import {
  allTabs,
  arrange,
  canDrop,
  create,
  currentOf,
  dropTab,
  isChanged,
  isFull,
  layoutOf,
  makeDefault,
  rename,
  restorable,
  restore,
  showTab,
  shownTabs,
  type Tab,
} from "./historyPresets";
import { scaleOf, useIsoLayoutEffect } from "./widgets";
import type { MenuEntry } from "./Pages";

/** Says what was done, with a button that gives back the presets `before` it
 * and another one ahead of that; none (null) takes the last notice away. */
export type Tell = (text: string | null, before?: Presets, more?: { label: string; run: () => void }) => void;
/** A phrase of the page's own, in the page's language: finished, so that it is not translated again. */
export const say = (text: string) => translate(text, "history");
/** What a preset is called: its own name, or the built-in one's reading's. */
export const nameOf = (tab: Tab | undefined) => tab?.name ?? say(tab?.lead ? byMetric[tab.lead].name : "概览");
export const presetName = (p: Presets, id: string) => nameOf(allTabs(p).find((tab) => tab.id === id));
const set = (presets: Presets) => store.set({ presets });

// A preset's colours: its reading's, or those of its first four lanes.
function Swatch({ tab, presets }: { tab: Tab; presets: Presets }) {
  if (tab.lead) return <i className="h-dot" style={{ background: byMetric[tab.lead].color }} />;
  return (
    <span className="h-stripes">
      {layoutOf(presets, tab.id)
        .lanes.slice(0, 4)
        .map((lane) => (
          <i key={lane.id} style={{ background: byMetric[lane.key].color }} />
        ))}
    </span>
  );
}
/** Whether one's own presets begin here, after built-in ones. */
const isSplit = (tabs: Tab[], n: number) => tabs[n].own && n > 0 && !tabs[n - 1].own;
const Restore = () => (
  <>
    <Icon name="reset" size={16} />
    <span>还原默认</span>
  </>
);
const Add = () => (
  <>
    <Icon name="plus" size={13} />
    <span>添加读数</span>
  </>
);
// What the bar needs, measured out of sight: the tabs with their values as
// wide as they get, and the buttons beside them.
const Gauge = memo(function Gauge({ tabs, presets }: { tabs: Tab[]; presets: Presets }) {
  return (
    <div className="h-gauge" aria-hidden="true">
      <div>
        {tabs.map((tab, n) => (
          <span key={tab.id} className="h-tab" data-split={isSplit(tabs, n) || undefined}>
            <Swatch tab={tab} presets={presets} />
            <span translate="no">{nameOf(tab)}</span>
            {tab.lead && <b translate="no">{widest(byMetric[tab.lead].unit)}</b>}
          </span>
        ))}
      </div>
      <div>
        <span className="h-tool h-restore">
          <Restore />
        </span>
        <span className="h-tool">
          <Add />
        </span>
      </div>
    </div>
  );
});

// Names a preset in its tab: Enter or leaving keeps what was typed, Esc leaves it as it was.
function NameBox({ name, done }: { name: string; done: (typed: string | null) => void }) {
  const over = useRef(false);
  const end = (typed: string | null) => {
    if (over.current) return;
    over.current = true;
    done(typed);
  };
  return (
    <input
      className="a-input"
      aria-label="预设名称"
      defaultValue={name}
      maxLength={32}
      autoFocus
      onFocus={(e) => e.currentTarget.select()}
      onBlur={(e) => end(e.currentTarget.value)}
      onKeyDown={(e) => {
        if (e.key !== "Enter" && e.key !== "Escape") return;
        e.stopPropagation();
        end(e.key === "Enter" ? e.currentTarget.value : null);
      }}
    />
  );
}

// The presets' tabs, what makes another and, while the one on screen is not
// as it was made, what gives its default back (presets.rs `history_preset_bar`).
// The tabs stay on one line: where they do not fit, they first leave their
// values to the lanes' titles; what still does not fit scrolls between an
// arrow at either end, and a list beside them names every one.
export function PresetBar({
  presets: kept,
  at,
  animate,
  tell,
  onMenu,
  onAdd,
}: {
  presets: Presets;
  /** The moment the tabs' values are of. */
  at: number;
  animate: boolean;
  tell: Tell;
  onMenu: (event: React.MouseEvent, items: MenuEntry[]) => void;
  onAdd: (button: HTMLElement) => void;
}) {
  const bar = useRef<HTMLDivElement>(null),
    strip = useRef<HTMLDivElement>(null);
  const [fit, setFit] = useState({ values: true, overflow: false, wide: true });
  const [edge, setEdge] = useState({ back: false, on: false });
  // A tab being dragged, and the order of its kind it would leave.
  const [moving, setMoving] = useState<{ id: string; order: string[] } | null>(null);
  // The one being named; one just made, with the presets before it and what it was made of.
  const [naming, setNaming] = useState<{ id: string; fresh?: { before: Presets; source: string } } | null>(null);
  const dragged = useRef(false);
  const presets = useMemo(() => (moving ? arrange(kept, moving.order) : kept), [kept, moving]);
  const tabs = useMemo(() => shownTabs(presets), [presets]);
  const shown = currentOf(presets);

  useIsoLayoutEffect(() => {
    const el = bar.current!,
      [all, tools] = el.querySelector(".h-gauge")!.children as unknown as HTMLElement[];
    const update = () => {
      const room = el.clientWidth,
        values = [...all.querySelectorAll("b")].reduce((n, value) => n + value.offsetWidth + 7, 0),
        // The button that makes another one, and the gaps.
        free = room - tools.offsetWidth - 32 - 12;
      const next = { values: all.offsetWidth <= free, overflow: all.offsetWidth - values > free, wide: room >= 860 };
      setFit((was) => (was.values === next.values && was.overflow === next.overflow && was.wide === next.wide ? was : next));
    };
    update();
    const observer = new ResizeObserver(update);
    for (const part of [el, all, tools]) observer.observe(part);
    return () => observer.disconnect();
  }, []);
  const edges = () => {
    const el = strip.current!,
      next = { back: el.scrollLeft > 0.5, on: el.scrollLeft < el.scrollWidth - el.clientWidth - 1 };
    setEdge((was) => (was.back === next.back && was.on === next.on ? was : next));
  };
  // The tab on screen is brought wholly into view when chosen or named, and when the room changes.
  useIsoLayoutEffect(() => {
    const el = strip.current!,
      tab = el.querySelector<HTMLElement>(`[data-preset="${shown}"]`);
    if (tab) {
      const left = tab.offsetLeft,
        right = left + tab.offsetWidth - el.clientWidth;
      if (left < el.scrollLeft) el.scrollTo({ left, behavior: animate ? "smooth" : "instant" });
      else if (right > el.scrollLeft) el.scrollTo({ left: right, behavior: animate ? "smooth" : "instant" });
    }
    edges();
  }, [shown, fit, tabs.length, naming]);
  // An upright wheel moves the tabs along.
  useEffect(() => {
    const el = strip.current!;
    const wheel = (e: WheelEvent) => {
      if (el.scrollWidth <= el.clientWidth || !e.deltaY || e.deltaX) return;
      e.preventDefault();
      el.scrollLeft += e.deltaY;
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, []);
  const turn = (by: number) =>
    strip.current!.scrollBy({ left: by * strip.current!.clientWidth * 0.8, behavior: animate ? "smooth" : "instant" });

  const pick = (id: string) => {
    if (id === shown) return;
    tell(null);
    set({ ...kept, current: id });
  };
  const add = (source: string) => {
    if (isFull(kept)) return tell(say("自定义预设最多 60 个，请先删除不再使用的预设"));
    tell(null);
    const next = create(kept, source, (n) => say(`预设 ${n}`));
    set(next);
    setNaming({ id: next.current, fresh: { before: kept, source } });
  };
  const change = (next: Presets, text: string) => {
    set(next);
    tell(say(text), kept);
  };
  // The box is done with: its name kept, or with Esc left as it was, and a preset just made taken back.
  const named = (typed: string | null) => {
    if (!naming) return;
    const { id, fresh } = naming;
    setNaming(null);
    const now = store.get().presets;
    if (typed === null) {
      if (fresh) set(fresh.before);
      return;
    }
    const next = rename(now, id, typed);
    set(next);
    if (!fresh) return;
    const name = presetName(next, id),
      source = presetName(next, fresh.source);
    if (!isChanged(next, fresh.source)) return tell(say(`已新建预设“${name}”`));
    // What the new preset was made of was arranged for it, as like as not: its own layout is one click away.
    tell(say(`已新建预设“${name}”，“${source}”仍保留修改`), undefined, {
      label: say(`还原“${source}”`),
      run: () => {
        const before = store.get().presets;
        set(restore(before, fresh.source));
        tell(say(`已还原“${source}”的默认布局`), before);
      },
    });
  };
  // Every built-in preset there is, checked while it has a tab; the last one with a tab stays.
  const choices = (menu: () => MenuEntry[]): MenuEntry => {
    const now = store.get().presets;
    return {
      label: "显示的预设",
      icon: "list",
      children: allTabs(now)
        .filter((tab) => !tab.own)
        .map((tab) => ({
          label: nameOf(tab),
          checked: !tab.hidden,
          disabled: !tab.hidden && !canDrop(now, tab.id),
          updateOnToggle: () => {
            tell(null);
            set(tab.hidden ? showTab(now, tab.id) : dropTab(now, tab.id));
            return menu();
          },
        })),
    };
  };
  const tabMenu = (id: string): MenuEntry[] => {
    const now = store.get().presets,
      tab = allTabs(now).find((tab) => tab.id === id)!,
      name = nameOf(tab);
    const edited = restorable(now, id);
    const back: MenuEntry = {
      label: "还原默认布局",
      icon: "reset",
      disabled: !edited,
      run: () => change(restore(now, id), `已还原“${name}”的默认布局`),
    };
    const save: MenuEntry = { label: "另存为新预设…", icon: "copyPlus", disabled: isFull(now), run: () => add(id) };
    const list = choices(() => tabMenu(id));
    if (!tab.own)
      return [
        back,
        save,
        "-",
        {
          label: say(`隐藏“${name}”`),
          icon: "eyeOff",
          disabled: !canDrop(now, id),
          run: () => change(dropTab(now, id), `已隐藏“${name}”，其布局保留`),
        },
        list,
      ];
    return [
      back,
      {
        label: "将当前布局设为默认",
        icon: "save",
        disabled: !edited,
        run: () => change(makeDefault(now, id), `已将当前布局设为“${name}”的默认布局`),
      },
      save,
      "-",
      { label: "重命名…", icon: "pencil", hint: "F2", run: () => edit(id) },
      { label: "删除预设", icon: "trash", disabled: !canDrop(now, id), run: () => change(dropTab(now, id), `已删除预设“${name}”`) },
      list,
    ];
  };
  const edit = (id: string) => {
    pick(id);
    setNaming({ id });
  };
  const listMenu = (): MenuEntry[] => {
    const now = store.get().presets,
      all = shownTabs(now),
      own = all.findIndex((tab) => tab.own);
    const items: MenuEntry[] = all.map((tab) => ({ label: nameOf(tab), checked: tab.id === currentOf(now), run: () => pick(tab.id) }));
    if (own > 0) items.splice(own, 0, "-");
    return [...items, "-", choices(listMenu)];
  };
  // Takes a tab along its own kind; the others make room as its pointer passes their middles.
  const take = (e: React.PointerEvent, tab: Tab) => {
    if (e.button) return;
    const from = e.clientX,
      k = scaleOf(e.currentTarget);
    const others = [...strip.current!.querySelectorAll<HTMLElement>(`[data-preset][data-own="${tab.own}"]`)]
      .filter((el) => el.dataset.preset !== tab.id)
      .map((el) => {
        const { left, width } = el.getBoundingClientRect();
        return { id: el.dataset.preset!, middle: left + width / 2 };
      });
    let next: string[] | null = null;
    const move = (p: PointerEvent) => {
      if (!next && Math.abs(p.clientX - from) <= 6 * k) return;
      dragged.current = true;
      next = others.map((other) => other.id);
      next.splice(others.filter((other) => p.clientX > other.middle).length, 0, tab.id);
      setMoving({ id: tab.id, order: next });
    };
    const done = (p: PointerEvent) => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", done);
      window.removeEventListener("pointercancel", done);
      if (next && p.type === "pointerup") set(arrange(store.get().presets, next));
      setMoving(null);
      // The click that ends a drag chooses nothing.
      setTimeout(() => (dragged.current = false));
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", done);
    window.addEventListener("pointercancel", done);
  };
  const long = (key: string) => translate(byMetric[key].long);
  const tip = (tab: Tab) =>
    [
      ...layoutOf(presets, tab.id).lanes.map((lane) => long(lane.key) + (lane.overlay ? " + " + long(lane.overlay) : "")),
      ...(tab.changed ? [say("布局已修改，右键单击可还原默认")] : []),
    ].join("\n");
  const arrow = (by: number, icon: UiIcon, title: string, there: boolean) => (
    <button className="h-tool is-icon" title={title} aria-label={title} disabled={!there} onClick={() => turn(by)}>
      <Icon name={icon} />
    </button>
  );
  return (
    <div className="h-tabs" ref={bar} data-narrow={!fit.wide || undefined}>
      <Gauge tabs={tabs} presets={presets} />
      {fit.overflow && arrow(-1, "chevronLeft", "显示前面的预设", edge.back)}
      <div className="h-strip" ref={strip} role="tablist" aria-label="全部预设" onScroll={edges}>
        {tabs.map((tab, n) => {
          const m = tab.lead ? byMetric[tab.lead] : null;
          const split = isSplit(tabs, n);
          if (naming?.id === tab.id)
            return (
              <div key={tab.id} className="h-tab is-named" data-preset={tab.id} data-split={split || undefined}>
                <Swatch tab={tab} presets={presets} />
                <NameBox name={tab.name!} done={named} />
              </div>
            );
          return (
            <button
              key={tab.id}
              className="h-tab"
              role="tab"
              translate="no"
              aria-selected={tab.id === shown}
              data-preset={tab.id}
              data-own={tab.own}
              data-split={split || undefined}
              data-dragged={moving?.id === tab.id || undefined}
              title={tip(tab)}
              onPointerDown={(e) => take(e, tab)}
              onClick={() => !dragged.current && pick(tab.id)}
              onDoubleClick={() => tab.own && edit(tab.id)}
              onKeyDown={(e) => {
                if (e.key !== "F2" || !tab.own) return;
                e.preventDefault();
                edit(tab.id);
              }}
              onContextMenu={(e) => {
                e.preventDefault();
                onMenu(e, tabMenu(tab.id));
              }}
            >
              <Swatch tab={tab} presets={presets} />
              <span translate="no">{nameOf(tab)}</span>
              {m && fit.values && (
                <b className="h-slot" translate="no">
                  <span>{formatMetric(m.unit, m.read(at) + (m.second?.(at) ?? 0))}</span>
                  <span aria-hidden="true">{widest(m.unit)}</span>
                </b>
              )}
              {tab.changed && <i className="h-changed" />}
            </button>
          );
        })}
      </div>
      {fit.overflow && arrow(1, "chevronRight", "显示后面的预设", edge.on)}
      {fit.overflow && (
        <button
          className="h-tool is-icon"
          title="全部预设"
          aria-label="全部预设"
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            onMenu({ clientX: r.left, clientY: r.bottom + 4 } as React.MouseEvent, listMenu());
          }}
        >
          <Icon name="list" />
        </button>
      )}
      <button className="h-tool is-icon" title="以当前布局新建预设" aria-label="以当前布局新建预设" onClick={() => add(shown)}>
        <Icon name="plus" />
      </button>
      <span className="h-tools">
        {isChanged(kept, shown) && (
          <button
            className="h-tool h-restore"
            title={say(`还原“${presetName(kept, shown)}”的默认布局`)}
            onClick={() => change(restore(kept, shown), `已还原“${presetName(kept, shown)}”的默认布局`)}
          >
            <Restore />
          </button>
        )}
        <button className="h-tool" title="单击添加或移除轨道；拖到图表上可叠加或指定位置" onClick={(e) => onAdd(e.currentTarget)}>
          <Add />
        </button>
      </span>
    </div>
  );
}
