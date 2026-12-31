/** @jsxImportSource @/components/replica/i18n */
"use client";
import SectionPage from "./SectionPage";
import Thresholds from "./Thresholds";
import { translate } from "./i18n";
import { useState, type ReactNode } from "react";
import { Segments, Select, Switch } from "./widgets";
import { Icon, type UiIcon } from "./icons";
import { Readings, Styles } from "./MonitorReadings";
import { setWidgets, setMonitor, trayMetrics, useShared, type MonitorKind } from "./store";
import "./monitors-layer.css";
const sections: [string, string, UiIcon][] = [
  ["托盘", "托盘", "tray"],
  ["桌面监控", "桌面监控", "computer"],
  ["任务栏监控", "任务栏监控", "gauge"],
  ["阈值", "阈值", "pulse"],
  ["更多组件", "更多组件", "blocks"],
];
const rowIcons: Record<string, UiIcon> = {
  托盘图标: "tray",
  悬停卡片: "pointer",
  悬停卡片提示: "pointer",
  右键单击托盘图标: "dashboard",
  显示方式: "panel",
  分组: "apps",
  鼠标穿透: "pointer",
  置顶显示: "pin",
  锁定位置: "lock",
  不透明度: "eye",
  行数: "columns",
  数值颜色: "theme",
  字号: "fontSize",
  位置: "fitWidth",
  显示器: "monitorCheck",
  样式: "pulse",
  后台常驻时的刷新间隔: "timer",
  从托盘打开: "genericApp",
  关闭窗口后继续在后台运行: "dismiss",
  桌面监控: "computer",
  任务栏监控: "gauge",
  显示的读数: "list",
  瞭望台: "navTop",
};
const descriptions: Record<string, string> = {
  托盘图标: "应用图标保持静态，其他样式实时显示下方选择的指标。",
  悬停卡片: "指针停留在托盘图标上时显示 CPU、内存、GPU、NPU 与网络的实时读数；关闭后显示系统提示。",
  悬停卡片提示: "在悬停卡片底部显示单击与右键单击的作用。",
  右键单击托盘图标: "快捷面板显示实时读数、占用最高的进程与常用操作；菜单仅列出常用操作。",
  显示方式: "面板按设备分组竖排；横条横向排列，宽度不足时在组之间换行。",
  分组: "列表与曲线样式中区分各设备读数的方式。",
  鼠标穿透: "单击和拖动作用于下方的窗口。开启后仅可在此页关闭。",
  行数: "水平任务栏上标签样式排成两行或一行；任务栏较矮时固定为一行。",
  数值颜色: "正常状态的数值颜色，超限时按阈值变色。",
  位置: "“任务栏左侧”在垂直任务栏上为顶部；Windows 11 原生任务栏的按钮靠左排列时，仍显示在托盘旁。",
  显示器: "所选显示器未连接或未显示任务栏时，显示在主显示器上。",
  后台常驻时的刷新间隔: "窗口关闭到后台或隐藏到托盘时生效，最小化时不生效。间隔越长，后台开销越低，但新进程规则与历史采样会相应延后。",
  从托盘打开: "窗口隐藏到托盘后，通过托盘图标、任务栏监控或快捷键重新打开时生效。恢复最小化的窗口时保留当前页面。",
  显示的读数: "拖动类别或读数可调整顺序。有多块显卡、磁盘或多个网卡时，可为每个设备单独选择。",
};
function Row({
  title,
  desc,
  children,
  wide = false,
  icon,
  i18n,
}: {
  title: string;
  desc?: string;
  children?: ReactNode;
  wide?: boolean;
  icon?: UiIcon;
  i18n?: string;
}) {
  const description = desc ?? descriptions[title];
  return (
    <div className={"a-setting w-setting" + (wide ? " is-wide" : "")}>
      <Icon name={icon ?? rowIcons[title] ?? "apps"} size={20} />
      <div className="a-setting-text">
        <div data-i18n={i18n}>{title}</div>
        {description && <span>{description}</span>}
      </div>
      <div className="a-setting-controls">{children}</div>
    </div>
  );
}
export default function Components({ tick }: { tick: number }) {
  const { widgets: w, request } = useShared(),
    { section } = w;
  const opts = (list: string[]) => list.map((value) => ({ value, label: value }));
  const [display, setDisplay] = useState("primary");

  return (
    <SectionPage
      key={request?.page === "components" ? request.at : "components"}
      entries={sections}
      title="组件"
      target={section}
    >
      {sections.map(([key]) => {
        const section = key;
        const kind: MonitorKind = key === "桌面监控" ? "desktop" : "taskbar";
        return (
          <section
            key={key}
            data-component-section={
              key === "桌面监控" ? "desktop" : key === "任务栏监控" ? "taskbar" : key === "托盘" ? "tray" : key === "阈值" ? "thresholds" : "planned"
            }
          >
            <h2>{section === "阈值" ? translate(section, "limit") : section}</h2>
            {section === "托盘" ? (
              <>
                <Row
                  title="托盘图标"
                  desc="应用图标保持静态，其他样式实时显示下方选择的指标。"
                >
                  <Select
                    label="托盘图标"
                    value={w.icon}
                    onChange={(icon) => setWidgets({ icon })}
                    options={opts(["应用图标", "走势", "占比", "数字", "奔跑"])}
                  />
                </Row>
                <Row title="显示指标" icon="gauge">
                  <Select label="显示指标" value={w.trayMetric} onChange={(trayMetric) => setWidgets({ trayMetric })} options={trayMetrics} />
                </Row>
                <Row
                  title="悬停卡片"
                  desc="指针停留在托盘图标上时显示 CPU、内存、GPU、NPU 与网络的实时读数；关闭后显示系统提示。"
                >
                  <Switch state label="悬停卡片" checked={w.card} onChange={(card) => setWidgets({ card })} />
                </Row>
                {w.card && (
                  <Row
                    title="悬停卡片提示"
                    desc="在悬停卡片底部显示单击与右键单击的作用。"
                  >
                    <Switch state label="悬停卡片提示" checked={w.cardHints} onChange={(cardHints) => setWidgets({ cardHints })} />
                  </Row>
                )}
                <Row title="右键单击托盘图标">
                  <Segments
                    label="右键单击托盘图标"
                    value={w.trayMenu}
                    onChange={(trayMenu) => setWidgets({ trayMenu })}
                    items={opts(["快捷面板", "菜单"])}
                  />
                </Row>
                {/* The description says what closing the window does as set: off, it exits. */}
                <Row
                  title="关闭窗口后继续在后台运行"
                  desc={
                    w.closeToTray
                      ? "关闭窗口后 Argus 留在后台，任务栏监控、桌面监控、历史记录与规则照常运行。"
                      : "关闭窗口即退出 Argus，任务栏监控、桌面监控、历史记录与规则随之停止。"
                  }
                >
                  <Switch
                    state
                    label="关闭窗口后继续在后台运行"
                    checked={w.closeToTray}
                    onChange={(closeToTray) => setWidgets({ closeToTray })}
                  />
                </Row>
                <Row title="从托盘打开">
                  <Select
                    label="从托盘打开"
                    value={w.restore}
                    onChange={(restore) => setWidgets({ restore })}
                    options={opts(["保留当前页面", "打开默认页面"])}
                  />
                </Row>
                <Row title="后台常驻时的刷新间隔">
                  <Select
                    label="后台常驻时的刷新间隔"
                    value={w.slow}
                    onChange={(slow) => setWidgets({ slow })}
                    options={[500, 1000, 2000, 5000, 10000, 30000].map((value) => ({
                      value,
                      label: "每 " + value / 1000 + " 秒",
                    }))}
                  />
                </Row>
              </>
            ) : section === "阈值" ? (
              <Thresholds tick={tick} />
            ) : section === "更多组件" ? (
              <Row title="瞭望台" desc="在屏幕顶部以胶囊形式显示实时读数与通知。">
                <span className="a-pill">规划中</span>
              </Row>
            ) : (
              <>
                <Row
                  title={section}
                  desc={
                    kind === "desktop"
                      ? "在桌面上以小窗口显示所选读数。双击打开 Argus，右键单击打开菜单。"
                      : "在任务栏上显示所选读数。单击显示或隐藏窗口，右键单击打开面板，可调整样式与显示的读数。"
                  }
                >
                  <Switch
                    state
                    label={section}
                    checked={w[kind].enabled}
                    onChange={(enabled) => setMonitor(kind, { enabled })}
                  />
                </Row>
                <Row title="显示的读数" wide>
                  <Readings kind={kind} />
                </Row>
                {kind === "desktop" && (
                  <Row title="显示方式">
                    <Segments
                      label="显示方式"
                      items={opts(["面板", "横条"])}
                      value={w.desktop.layout}
                      onChange={(layout) => setMonitor("desktop", { layout })}
                    />
                  </Row>
                )}
                {(kind === "taskbar" || w.desktop.layout === "面板") && (
                  <Row title="样式" wide icon={kind === "desktop" ? "theme" : "pulse"} desc={kind === "taskbar" ? "曲线、双排曲线、胶囊与大数字需要两行文字的高度，任务栏较矮时显示为标签。" : undefined}>
                    <Styles kind={kind} />
                  </Row>
                )}
                {kind === "desktop" && w.desktop.layout === "面板" && w.desktop.style !== "仪表" && (
                  <Row title="分组">
                    <Segments
                      label="分组"
                      items={opts(["卡片", "色条", "分隔线"])}
                      value={w.desktop.grouping}
                      onChange={(grouping) => setMonitor("desktop", { grouping })}
                    />
                  </Row>
                )}

                {kind === "desktop" ? (
                  <>
                    {(
                      [
                        ["topmost", "置顶显示"],
                        ["locked", "锁定位置"],
                        ["through", "鼠标穿透"],
                      ] as const
                    ).map(([key, label]) => (
                      <Row key={key} title={label}>
                        <Switch
                          state
                          label={label}
                          checked={w.desktop[key]}
                          onChange={(on) => setMonitor("desktop", { [key]: on })}
                        />
                      </Row>
                    ))}
                    <Row title="不透明度">
                      <Select
                        label="不透明度"
                        value={w.desktop.opacity}
                        onChange={(opacity) => setMonitor("desktop", { opacity })}
                        options={[100, 90, 80, 70, 60].map((value) => ({ value, label: value + "%" }))}
                      />
                    </Row>
                  </>
                ) : (
                  <>
                    {w.taskbar.style === "标签" && (
                      <Row title="行数">
                        <Segments
                          label="行数"
                          value={w.taskbar.rows}
                          onChange={(rows) => setMonitor("taskbar", { rows })}
                          items={opts(["两行", "一行"])}
                        />
                      </Row>
                    )}
                    <Row title="间距" icon="columns">
                      <Segments
                        label="间距"
                        i18n="spacing"
                        value={w.taskbar.density}
                        onChange={(density) => setMonitor("taskbar", { density })}
                        items={opts(["紧凑", "标准", "宽松"])}
                      />
                    </Row>
                    {(w.taskbar.style === "标签" || w.taskbar.style === "双排曲线") && (
                      <Row title="数值颜色">
                        <Segments
                          label="数值颜色"
                          value={w.taskbar.color}
                          onChange={(color) => setMonitor("taskbar", { color })}
                          items={opts(["单色", "彩色"])}
                        />
                      </Row>
                    )}
                    <Row title="字号" i18n="taskbar">
                      <Segments
                        label="字号"
                        i18n="taskbar"
                        value={w.taskbar.size}
                        onChange={(size) => setMonitor("taskbar", { size })}
                        items={opts(["小", "中", "大"])}
                      />
                    </Row>
                    <Row title="不透明度" desc="任务栏监控文字与卡片的不透明度；窗口不绘制底板，任务栏底色始终透出。">
                      <Select
                        label="不透明度"
                        value={w.taskbar.opacity}
                        onChange={(opacity) => setMonitor("taskbar", { opacity })}
                        options={[100, 90, 80, 70, 60].map((value) => ({ value, label: value + "%" }))}
                      />
                    </Row>
                    <Row title="位置">
                      <Segments
                        label="位置"
                        value={w.taskbar.place}
                        onChange={(place) => setMonitor("taskbar", { place })}
                        items={opts(["托盘旁", "任务栏左侧"])}
                      />
                    </Row>
                    <Row title="显示器">
                      <Select
                        label="显示器"
                        value={display}
                        onChange={setDisplay}
                        options={[
                          { value: "primary", label: "主显示器" },
                          { value: "contoso", label: "Contoso 27（1920 × 1080）" },
                        ]}
                      />
                    </Row>
                  </>
                )}
              </>
            )}
          </section>
        );
      })}
    </SectionPage>
  );
}
