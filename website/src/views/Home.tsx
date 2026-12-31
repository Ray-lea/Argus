import { copyFor, localize } from "@/lib/site-i18n";
import { Fragment, type CSSProperties, type ReactNode } from "react";
import { demoDictionary } from "@/lib/demo";
import { languageInfo, languages } from "@/lib/languages";
import AccentPicker from "@/components/home/AccentPicker";
import AiSetup from "@/components/home/AiSetup";
import AskAi, { type AskChat } from "@/components/home/AskAi";
import { aiConfig, aiPromptIn } from "@/components/replica/ai";
import CurveCompare from "@/components/home/CurveCompare";
import DeskWindow from "@/components/home/DeskWindow";
import FeatureCards from "@/components/home/FeatureCards";
import FileDrop from "@/components/home/FileDrop";
import { HeroSponsors } from "@/components/home/HeroSponsors";
import HeroTour from "@/components/home/HeroTour";
import LatencyBoard from "@/components/home/LatencyBoard";
import { OpenSource, ProjectStats } from "@/components/home/OpenSource";
import Releases, { longDate } from "@/components/home/Releases";
import ShowPage from "@/components/home/ShowPage";
import Taskbar from "@/components/home/Taskbar";
import { DownloadButton } from "@/components/site/DownloadButton";
import { Icon, type IconName } from "@/components/site/Icon";
import { SiteFrame } from "@/components/site/SiteFrame";
import { SiteLink } from "@/components/site/SiteLink";
import { SourceNotice } from "@/components/site/SourceNotice";
import { differences, docs, docsEn, fastest, latency, latencySets, questions } from "@/lib/home-content";
import { pageMetadata } from "@/lib/page";
import { about, docsBaseFor, localized, mebibytes, origin, releases, site, softwareSchema, text, type Language } from "@/lib/site";

const r = site.release,
  installer = r.files.installer,
  installerArm64 = r.files.installerArm64?.url;
// The changelog dates releases by the maintainer's day, GitHub by UTC.
const releasedOn = (lang: Language) => {
  const note = site.changelog[lang][0];
  return note?.version === r.version ? note.date : r.published.slice(0, 10);
};
const copy = {
  en: {
    h1: ["A fast, modern,", "information-rich Windows task manager"],
    pill: ["Released ", "What's new"],
    replace: ["Replaces Task Manager", "opens Argus"],
    download: "Download for Windows",
    other: "Portable and checksums",
    facts: ["Windows 10 / 11 · x64 · ARM64", "installer " + mebibytes(installer.size) + " MiB", "Open source · AGPL-3.0"],
    intro: ["Made for finding what is wrong.", " Pages appear within tens of milliseconds and curves move with the display; ports, file locks, per-process disk I/O, disk health and 30 days of history are available in one place."],
    fast: ["Fast", "From a click to the page on screen, Argus needs a fraction of Task Manager's time.", " {label}: {argus} ms against {native} ms."],
    note: "Median time from the mouse click (for a cold start, from launching the program) until the window shows the complete target content.",
    raw: "Raw data",
    modern: ["Modern", "A native window drawn by the GPU, in step with every frame of the display.", " Look, accent and theme follow Windows."],
    curves: ["Curves that flow", "The same recorded load drawn two ways: Argus moves the curve at the display's refresh rate, Task Manager jumps once per update."],
    keys: ["Show or hide it any time", "The global shortcut can be changed or turned off. Hidden in the tray, the window stops drawing while sampling, history and rules continue."],
    native: ["Native from end to end", "Rust and GPUI Kit power the interface. Process and hardware data come from NT and Win32 interfaces; Direct3D 11 draws the window and DirectComposition composes it."],
    pipe: [["Collect", "NT · Win32"], ["Draw", "Direct3D 11"], ["Compose", "DirectComposition"], ["Display", "Refresh rate"]],
    rich: ["Information-rich", "What Task Manager leaves to other tools, or does not show.", " Only the rows where the two differ."],
    head: ["When you need", "Argus", "Task Manager"],
    ai: ["AI access", "AI clients on this computer can read processes, performance, history, services and startup items through MCP.", " Off by default and without a network port; clients cannot end processes or change settings."],
    ask: ["Ask an AI client", "The client calls Argus's tools and answers from the latest sample and the saved history; queries do not make Argus sample more.", "Sample conversations and data are simulated."],
    askCopy: { client: "AI client", samples: "Sample questions", enabled: "Enabled", disabled: "Disabled" },
    // Chip, question, what each call found, answer; the calls are in `askCalls`.
    chats: [
      ["Why was it slow yesterday?", "Why did the PC suddenly slow down yesterday afternoon?", ["1 period: 15:05–15:20, CPU 94% on average, up to 92 °C"], "From 15:05 to 15:20 yesterday, CPU usage stayed above 90% and the temperature reached 92 °C, mostly from **HandBrakeCLI.exe** (71% on average), then Code.exe (9%). Right-click it in Argus to lower its priority or turn on efficiency mode, so encoding does not slow down other work."],
      ["What uses the most memory?", "Which program is using the most memory right now?", ["4 programs, by memory, highest first"], "Counted by program, **msedge.exe** uses the most: 2.67 GB across 14 processes, then Code.exe with 1.34 GB and Photoshop.exe with 1.02 GB. Closing browser tabs that are not in use frees memory."],
      ["What runs at startup?", "Which programs run automatically when Windows starts?", ["14 items, 8 of them enabled"], "There are 14 startup items and 8 of them are enabled, including OneDrive, Discord, PowerToys and Microsoft Teams. Through Argus they can only be read, not changed; to speed up startup, disable rarely used items on Argus's Startup page."],
    ],
    guard: {
      title: "Read-only, on this computer only",
      facts: [
        ["Read-only", "Processes, performance, history, services and startup items can be read; clients cannot end processes or change services, startup items or settings."],
        ["This computer only", "Clients reach Argus through a named pipe that answers only unsandboxed programs of the same Windows user; no network port is opened."],
        ["Off by default", "Turn it on in Settings → AI access; the status card shows the client and time of the latest query."],
        ["Left out", "Command lines, account names, network connections and addresses, serial numbers, disk details and SMART data. User folders in paths appear as environment variables."],
      ],
      privacy: "An AI client may send query results to the model service it uses; check its privacy terms before turning this on.",
    },
    setup: {
      title: "Add Argus to an AI client",
      text: "Turn on AI access in Settings, then send the instruction to an AI client that can run commands or edit files, or add the configuration by hand.",
      manual: "Add by hand",
      path: "The program path is the one shown on the settings card; for the portable version it is where the program is.",
    },
    setupCopy: { ways: "Ways to add Argus", copy: "Copy", copied: "Copied", failed: "Could not copy" },
    guide: "Guide",
    demo: "See it in the demo",
    changelog: [
      "Always improving",
      releases("en").length + " releases since the first on " + longDate(releases("en").at(-1)?.date ?? "", "en") + ".",
      " Every change is recorded in the changelog.",
    ],
    oss: ["Open source", "Argus is developed in the open on GitHub under AGPL-3.0.", " Code, issues and releases are public; feedback and contributions are welcome."],
    faq: "Questions",
    more: "Read more",
    moreChinese: "Read more (Chinese)",
    rotate: "Turn your phone sideways to see the full desktop",
    cta: ["Get Argus", "Free and open source. The installer downloads updates in the background and verifies each signature before installing."],
    install: "Download installer",
  },
  zh: {
    h1: ["快速、现代、信息丰富的", "Windows 任务管理器"],
    pill: ["发布于 ", "查看更新内容"],
    replace: ["可替换系统任务管理器", "即打开 Argus"],
    download: "下载 Windows 版",
    other: "免安装版与校验值",
    facts: ["Windows 10 / 11 · x64 · ARM64", "安装版 " + mebibytes(installer.size) + " MiB", "开源 · AGPL-3.0"],
    intro: ["为排查而生的任务管理器。", "从单击到画面出现只需几十毫秒，曲线随屏幕刷新率流动；端口、文件占用、每进程磁盘读写、磁盘健康和最近 30 天的历史，均可在同一窗口查看。"],
    fast: ["快速", "从单击到目标画面出现，Argus 只需要系统任务管理器的一小部分时间。", "{label}：{argus} 毫秒对 {native} 毫秒。"],
    note: "中位耗时：从鼠标单击（冷启动从启动程序）开始，到窗口完整显示目标内容为止。",
    raw: "原始数据",
    modern: ["现代", "原生界面由 GPU 绘制，跟上显示器的每一帧。", "外观、强调色与深浅主题跟随 Windows。"],
    curves: ["曲线连续流动", "同一段实测负载的两种画法：Argus 按显示器的刷新率平移曲线，任务管理器每次刷新跳一格。"],
    keys: ["随时呼出，随时隐藏", "全局快捷键可更改或停用。隐藏到托盘后窗口停止绘制，采样、历史记录与规则继续运行。"],
    native: ["从采集到绘制都是原生", "界面采用 Rust 与 GPUI Kit，进程与硬件数据直接来自 NT 与 Win32 接口，窗口由 Direct3D 11 绘制、DirectComposition 合成。"],
    pipe: [["采集", "NT · Win32"], ["绘制", "Direct3D 11"], ["合成", "DirectComposition"], ["显示", "随刷新率"]],
    rich: ["信息丰富", "任务管理器需要另开工具或无法查看的信息。", "下表只列出两者不同的地方。"],
    head: ["排查需求", "Argus", "任务管理器"],
    ai: ["AI 访问", "本机的 AI 客户端可通过 MCP 只读查询进程、性能、历史记录、服务与启动项。", "默认关闭，不开放网络端口，不能结束进程或更改设置。"],
    ask: ["向 AI 客户端提问", "AI 客户端调用 Argus 的工具，读取最近一次采样与已保存的历史记录作答，查询不会让 Argus 额外采样。", "示例对话与数据均为模拟。"],
    askCopy: { client: "AI 客户端", samples: "示例问题", enabled: "已启用", disabled: "已禁用" },
    chats: [
      ["昨天下午为什么卡", "昨天下午电脑突然变卡，是什么原因？", ["1 个时段：15:05–15:20，CPU 平均 94%，温度最高 92 °C"], "昨天 15:05–15:20，CPU 占用持续高于 90%，温度最高 92 °C，主要来自 **HandBrakeCLI.exe**（平均 71%），其次是 Code.exe（9%）。可在 Argus 中右键单击该进程，降低优先级或开启效率模式，避免转码拖慢其他操作。"],
      ["哪个程序最占内存", "现在哪个程序占用内存最多？", ["4 个程序，按内存从高到低"], "按程序合并后，**msedge.exe** 占用最多：14 个进程共 2.67 GB；其次是 Code.exe 1.34 GB、Photoshop.exe 1.02 GB。关闭暂不使用的浏览器标签页可释放内存。"],
      ["开机自动运行哪些程序", "开机时自动运行的程序有哪些？", ["14 项，其中 8 项已启用"], "共有 14 个启动项，其中 8 个已启用，包括 OneDrive、Discord、PowerToys 与 Microsoft Teams。通过 Argus 只能查询，无法更改；如需加快开机，可在 Argus 的启动页禁用不常用的项目。"],
    ],
    guard: {
      title: "只读，仅限本机",
      facts: [
        ["只读", "可查询进程、性能、历史记录、服务与启动项；不能结束进程，也不能更改服务、启动项或设置。"],
        ["仅限本机", "经命名管道通信，只回答同一 Windows 用户、未在沙盒中运行的程序；不开放网络端口。"],
        ["默认关闭", "在“设置 → AI 访问”中开启；访问状态卡片显示最近一次查询的客户端与时间。"],
        ["不提供", "命令行、账户名、网络连接与地址、序列号、磁盘详情与 SMART 数据。路径中的用户文件夹以环境变量代替。"],
      ],
      privacy: "AI 客户端可能把查询结果发送给其使用的模型服务，开启前请确认该客户端的隐私规则。",
    },
    setup: {
      title: "在 AI 客户端中添加 Argus",
      text: "在设置中开启 AI 访问后，把指令发给可执行命令或编辑文件的 AI 客户端，由其写入自身的 MCP 配置；也可手动添加配置。",
      manual: "手动添加",
      path: "程序路径以设置页卡片中显示的为准；免安装版为程序所在位置。",
    },
    setupCopy: { ways: "添加方式", copy: "复制", copied: "已复制", failed: "无法复制" },
    guide: "使用说明",
    demo: "在演示中查看",
    changelog: [
      "持续更新",
      "自 " + longDate(releases("zh").at(-1)?.date ?? "", "zh") + " 发布首个版本以来，已发布 " + releases("zh").length + " 个正式版本。",
      "每个版本的变更均记录在更新日志中。",
    ],
    oss: ["开源", "Argus 以 AGPL-3.0 许可在 GitHub 开源。", "代码、问题与发布记录全部公开，欢迎反馈与贡献。"],
    faq: "常见问题",
    more: "详细说明",
    rotate: "横屏查看完整的桌面预览",
    cta: ["下载 Argus", "免费开源。安装版在后台下载更新，安装前校验更新签名。"],
    install: "下载安装版",
  },
};

// The calls behind each sample conversation, with the tools' own argument
// names (argus-app automation/tools.rs). A result written here reads the same
// in every language; the others come from the copy's `chats`.
const askCalls: [string, string, string?][][] = [
  [
    ["find_history_events", '{ "from": "2026-12-03T12:00", "to": "2026-12-03T18:00" }'],
    ["get_history_processes", '{ "from": "2026-12-03T15:05", "to": "2026-12-03T15:20", "sortBy": "cpu" }', "HandBrakeCLI.exe 71% · Code.exe 9% · msedge.exe 4%"],
  ],
  [["list_processes", '{ "sortBy": "memory", "byName": true, "limit": 4 }']],
  [["list_startup_items", "{}"]],
];
const askFigures: AskChat["figure"][] = ["curve", "bars", "rows"];
const guardIcons: IconName[] = ["lock", "monitor", "toggle", "hidden"];

export const homeMetadata = (lang: Language) =>
  pageMetadata({ lang, path: "/", title: about[lang].title, description: about[lang].description });

// The site, the application with what it adds to Task Manager, and the questions below.
const homeSchema = (lang: Language) => [
  {
    "@context": "https://schema.org",
    "@type": "WebSite",
    "@id": origin + "/#website",
    name: "Argus",
    url: origin + "/",
    description: about[lang].description,
    inLanguage: languages.map(item => item.tag),
    about: { "@id": origin + "/#software" },
  },
  softwareSchema(
    lang,
    differences(lang).map(([need, argus]) => need + (localize(lang, lang !== "zh" ? ": " : "：")) + argus),
  ),
  {
    "@context": "https://schema.org",
    "@type": "FAQPage",
    "@id": origin + localized(lang) + "#faq",
    inLanguage: languageInfo(lang).tag,
    mainEntity: questions(lang).map(([id, question, answer]) => ({
      "@type": "Question",
      "@id": origin + localized(lang) + "#" + id,
      name: question,
      acceptedAnswer: { "@type": "Answer", text: answer },
    })),
  },
];

// The route loads the shared window and only the selected language's dictionary.
export function Home({ lang, demo }: { lang: Language; demo: ReactNode }) {
  const en = lang !== "zh",
    t = copyFor(lang, copy),
    features = site.translations[lang].features ?? [];
  // On a phone the comparison's cells stack, and Task Manager's is labelled
  // with its column's heading and the language's colon.
  const nativeLabel = t.head[2] + (["zh", "zh-TW", "ja"].includes(lang) ? "：" : lang === "fr" ? "\u202f: " : ": ");
  // The translated sentence keeps its placeholders; the operation is named in the page's language.
  const lead = latency(lang).find((row) => row.id === fastest.id)!;
  const fastLead = t.fast[2].replace("{label}", lead.label).replace("{argus}", String(lead.argus)).replace("{native}", String(lead.native));
  const releaseSummary = lang === "zh" ? t.changelog[1] : localize(lang, `${releases(lang).length} releases since the first on ${longDate(releases(lang).at(-1)?.date ?? "", lang)}.`);
  const chats: AskChat[] = (t.chats as [string, string, string[], string][]).map(([chip, question, found, answer], i) => ({
    chip,
    question,
    answer,
    figure: askFigures[i],
    tools: askCalls[i].map(([name, args, result], k): [string, string, string] => [name, args, found[k] ?? result ?? ""]),
  }));
  // The settings card's title and instruction as the application words them in this language.
  const dictionary = demoDictionary(lang);
  const setupWays = [
    { label: lang === "zh" ? "交给 AI 配置" : (dictionary.exact["交给 AI 配置"] ?? "交给 AI 配置"), text: aiPromptIn(dictionary.patterns) },
    { label: t.setup.manual, text: aiConfig, code: true },
  ];
  return (
    <SiteFrame
      lang={lang}
      path="/"
      title={about[lang].title}
      schema={homeSchema(lang)}
    >
      <section className="hero" aria-labelledby="hero-title">
        <div className="site-wrap hero-copy">
          {/* The two parts are inline blocks: the title takes one line where it
              fits and breaks between them where it does not. */}
          <h1 id="hero-title">
            <span>{t.h1[0]}</span> <span>{t.h1[1]}</span>
          </h1>
          <p className="hero-replace">
            <span className="hero-replace-what">
              <Icon name="replace" size={18} />
              {t.replace[0]}
            </span>
            <span className="hero-replace-keys">
              <kbd>Ctrl</kbd>
              <kbd>Shift</kbd>
              <kbd>Esc</kbd>
              {t.replace[1]}
            </span>
          </p>
          <p className="lead">{about[lang].lead}</p>
          <div className="button-row">
            <DownloadButton primary href={installer.url} arm64={installerArm64} page={localized(lang, "/download/")} started={text[lang].started}>
              {t.download}
            </DownloadButton>
            <SiteLink lang={lang} className="btn" href={localized(lang, "/download/")}>
              {t.other}
            </SiteLink>
            {/* The latest release and what it needs, beside the buttons (under
                them on a narrow screen). A separator never starts a line. */}
            <div className="hero-meta">
              <a href={localized(lang, "/changelog/") + "#v" + r.version}>
                <b className="figures">{r.tag}</b>
                <span>
                  {t.pill[0]}
                  {longDate(releasedOn(lang), lang)}
                </span>
                {" · "}
                <span className="hero-meta-more">
                  {t.pill[1]}
                  <Icon name="arrow" size={12} />
                </span>
              </a>
              <p>
                {t.facts.map((fact, i) => (
                  <Fragment key={fact}>
                    {i ? " · " : null}
                    <span>{fact}</span>
                  </Fragment>
                ))}
              </p>
            </div>
          </div>
          <SourceNotice lang={lang} />
        </div>
        <HeroSponsors lang={lang} />
        {/* A Windows desktop at the width of the page, drawn at the scale a
            1920 × 1080 one has on a wide screen (home.css, .stage); the window
            can be moved, resized and maximized, and the desktop shown full
            screen. The window's own headings (h3) sit under this one, so the
            outline does not jump from the page's h1 to them. */}
        <h2 className="sr-only">{localize(lang, en ? "Interface demo" : "界面演示")}</h2>
        <div className="stage" id="demo" data-motion="" data-markdown="skip">
          <div className="desk">
            <div className="wallpaper" aria-hidden="true">
              <i className="petal p1"></i>
              <i className="petal p2"></i>
              <i className="petal p3"></i>
              <i className="petal p4"></i>
            </div>
            <DeskWindow>
              {demo}
            </DeskWindow>
            <Taskbar lang={lang} />
          </div>
          <HeroTour lang={lang} />
        </div>
        {/* On a phone held upright the desktop is too small to read: the
            README's feature demos stand in for it, and turning the phone
            brings the desktop back. */}
        {features.length ? (
          <FeatureCards demos={features}>
            <p className="fc-hint">
              <Icon name="rotate" size={16} />
              {t.rotate}
            </p>
          </FeatureCards>
        ) : null}
      </section>

      <section className="site-wrap stats" aria-label={localize(lang, en ? "Project figures" : "项目数据")}>
        <ProjectStats lang={lang} />
      </section>

      <section className="site-wrap intro">
        <p data-rise="">
          {t.intro[0]}
          <span>{t.intro[1]}</span>
        </p>
      </section>

      <section className="site-wrap section" id="fast" aria-labelledby="fast-title">
        <header className="section-head">
          <h2 id="fast-title" data-rise="">
            {t.fast[0]}
          </h2>
          <p data-rise="2">
            {t.fast[1]}
            <span>{fastLead}</span>
          </p>
        </header>
        <div data-rise="3">
          <LatencyBoard sets={latencySets(lang)} lang={lang} />
        </div>
        <p className="note">
          {t.note}
          <a className="text-link" href="/benchmarks/windows-interaction.json">
            {t.raw}
          </a>
        </p>
      </section>

      <section className="site-wrap section" id="modern" aria-labelledby="modern-title">
        <header className="section-head">
          <h2 id="modern-title" data-rise="">
            {t.modern[0]}
          </h2>
          <p data-rise="2">
            {t.modern[1]}
            <span>{t.modern[2]}</span>
          </p>
        </header>
        <div className="feature-grid">
          <article className="cell cell-curves" data-spotlight="" data-rise="">
            <h3>{t.curves[0]}</h3>
            <p>{t.curves[1]}</p>
            <CurveCompare lang={lang} />
          </article>
          {(
            <article className="cell cell-accent" data-spotlight="" data-rise="2">
              <h3>{localize(lang, en ? "Follow the system accent" : "跟随系统强调色")}</h3>
              <p>{localize(lang, en ? "Mica on Windows 11. Choose an accent to change the window above." : "Windows 11 上使用云母材质。选择一种强调色，上方窗口随之改变。")}</p>
              <AccentPicker />
            </article>
          )}
          <article className="cell cell-keys" data-spotlight="" data-rise="2" data-motion="" data-still="">
            <div className="keys" aria-hidden="true">
              <kbd>
                <span>Ctrl</span>
              </kbd>
              <kbd>
                <span>Alt</span>
              </kbd>
              <kbd>
                <span>Esc</span>
              </kbd>
              <span className="mini-window">
                <img src="/assets/argus.svg" width="18" height="18" alt="" />
              </span>
            </div>
            <h3>{t.keys[0]}</h3>
            <p>{t.keys[1]}</p>
          </article>
          <article className="cell cell-native" data-spotlight="" data-rise="3" data-motion="" data-still="">
            <h3>{t.native[0]}</h3>
            <p>{t.native[1]}</p>
            <ol className="pipeline" aria-hidden="true">
              {t.pipe.map(([name, detail], i) => (
                <li key={name} style={{ "--i": i } as CSSProperties}>
                  {i > 0 && (
                    <i className="pipe-line">
                      <i />
                    </i>
                  )}
                  <span className="pipe-node">
                    <b>{name}</b>
                    <small>{detail}</small>
                  </span>
                </li>
              ))}
            </ol>
          </article>
        </div>
      </section>

      <section className="site-wrap section" id="rich" aria-labelledby="rich-title">
        <header className="section-head">
          <h2 id="rich-title" data-rise="">
            {t.rich[0]}
          </h2>
          <p data-rise="2">
            {t.rich[1]}
            <span>{t.rich[2]}</span>
          </p>
        </header>
        <div className="rich">
          <table className="diff-table" data-rise="">
            <caption className="sr-only">{t.rich[0]}</caption>
            <thead>
              <tr>
                {t.head.map((h) => (
                  <th scope="col" key={h}>
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {differences(lang).map(([need, argus, native, page], i) => (
                <tr key={need} style={{ "--i": i } as CSSProperties}>
                  <th scope="row">{need}</th>
                  <td className="yes">
                    {argus}
                    {page && <ShowPage page={page}>{localize(lang, en ? "See it in the demo" : "在演示中查看")}</ShowPage>}
                  </td>
                  <td className="no" data-label={nativeLabel}>{native}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {(
            <aside className="cell drop" data-spotlight="" data-motion="" data-still="" data-markdown="skip">
              <h3>{localize(lang, en ? "Drop a file here" : "把文件拖到这里")}</h3>
              <p>{localize(lang, en ? "Only file names are read. Results are simulated in the browser; files stay on the device." : "只读取文件名，在浏览器内演示查询结果，不会上传。")}</p>
              <FileDrop />
            </aside>
          )}
        </div>
      </section>

      <section className="site-wrap section" id="ai" aria-labelledby="ai-title">
        <header className="section-head">
          <h2 id="ai-title" data-rise="">
            {t.ai[0]}
          </h2>
          <p data-rise="2">
            {t.ai[1]}
            <span>{t.ai[2]}</span>
          </p>
        </header>
        <div className="feature-grid">
          <article className="cell cell-ask" data-spotlight="" data-rise="" data-motion="" data-still="" data-markdown="skip">
            <h3>{t.ask[0]}</h3>
            <p>{t.ask[1]}</p>
            <AskAi chats={chats} copy={t.askCopy} tag={languageInfo(lang).tag} />
            <p className="note">{t.ask[2]}</p>
          </article>
          <article className="cell cell-guard" data-spotlight="" data-rise="2">
            <h3>{t.guard.title}</h3>
            <ul className="ai-facts">
              {t.guard.facts.map(([title, text], i) => (
                <li key={title}>
                  <Icon name={guardIcons[i]} size={20} />
                  <b>{title}</b>
                  <p>{text}</p>
                </li>
              ))}
            </ul>
            <p className="note">
              {t.guard.privacy}
              <SiteLink lang={lang} className="text-link" href={lang === "zh" || lang === "zh-TW" ? docs("docs/guide/settings/ai-access.md") : docsEn("docs-en/guide/settings/ai-access.md")}>
                {t.guide} <Icon name="arrow" size={14} />
              </SiteLink>
            </p>
          </article>
          <article className="cell cell-setup" data-spotlight="" data-rise="3">
            <h3>{t.setup.title}</h3>
            <p>{t.setup.text}</p>
            <AiSetup ways={setupWays} copy={t.setupCopy} />
            <p className="note">
              {t.setup.path}
              <ShowPage page="ai">{t.demo}</ShowPage>
            </p>
          </article>
        </div>
      </section>

      <section className="site-wrap section" id="changelog" aria-labelledby="changelog-title">
        <header className="section-head">
          <h2 id="changelog-title" data-rise="">
            {t.changelog[0]}
          </h2>
          <p data-rise="2">
            {releaseSummary}
            <span>{t.changelog[2]}</span>
          </p>
        </header>
        <Releases notes={site.changelog[lang]} lang={lang} count={3} />
      </section>

      <section className="site-wrap section" id="open-source" aria-labelledby="oss-title">
        <header className="section-head">
          <h2 id="oss-title" data-rise="">
            {t.oss[0]}
          </h2>
          <p data-rise="2">
            {t.oss[1]}
            <span>{t.oss[2]}</span>
          </p>
        </header>
        <OpenSource lang={lang} guide={lang === "zh" || lang === "zh-TW" ? docs("docs/development/README.md") : docsEn("docs-en/development/README.md")} />
      </section>

      <section className="site-wrap section faq" id="faq" aria-labelledby="faq-title">
        <header className="section-head">
          <h2 id="faq-title" data-rise="">
            {t.faq}
          </h2>
        </header>
        <div className="faq-list" data-rise="2">
          {questions(lang).map(([id, question, answer, link], i) => (
            <details id={id} key={id} open={i === 0} data-disclose="">
              <summary>
                {question}
                <Icon name="plus" size={18} />
              </summary>
              <div className="faq-answer">
                <p>{answer}</p>
                <SiteLink lang={lang} className="text-link" href={link}>
                  {en && link.startsWith("/docs/") ? copy.en.moreChinese : t.more} <Icon name="arrow" size={14} />
                </SiteLink>
              </div>
            </details>
          ))}
        </div>
      </section>

      <section className="site-wrap cta" aria-labelledby="cta-title">
        <div className="cta-inner" data-spotlight="" data-rise="" data-motion="" data-still="">
          <div className="cta-mark" aria-hidden="true">
            <img src="/assets/argus.svg" width="64" height="64" alt="" />
          </div>
          <h2 id="cta-title">{t.cta[0]}</h2>
          <p>{t.cta[1]}</p>
          <div className="button-row">
            <DownloadButton primary href={installer.url} arm64={installerArm64} page={localized(lang, "/download/")} started={text[lang].started}>
              {t.install}
            </DownloadButton>
            <SiteLink lang={lang} className="btn" href={localized(lang, "/download/")}>
              {t.other}
            </SiteLink>
          </div>
          <p className="fine">
            {/* "Windows 11" stays on one line. */}
            {r.tag} · {site.translations[lang].operatingSystem.replace(/Windows (\d)/g, "Windows $1")} ·{" "}
            <SiteLink lang={lang} href={docsBaseFor(lang)}>
              {localize(lang, en ? "Documentation" : "使用文档")}
            </SiteLink>
          </p>
        </div>
      </section>
    </SiteFrame>
  );
}
