/** @jsxImportSource @/components/replica/i18n */
import { translate } from "./i18n";
import { Icon } from "./icons";
import { sessionOf, type Process } from "./model";
import type { MarkPrefs } from "./store";

export interface Marks {
  hung: string | undefined;
  invalid: string | undefined;
  elevated: string | undefined;
  x86: string | undefined;
  unsigned: string | undefined;
}

export function nameMarks(members: Process[], prefs: MarkPrefs, history = false): Marks | undefined {
  let hung = 0, seconds = 0, elevated = 0, invalid = 0, unsigned = 0, x86 = 0;
  let name = "";
  for (const p of members) {
    if (!history && prefs.hung && p.hungSeconds && !p.suspended) {
      hung++;
      seconds = Math.max(seconds, p.hungSeconds);
      name = p.exe;
    }
    if (!history && prefs.elevated && p.exe === "argus.exe" && sessionOf(p) !== 0 && p.group !== "windows") elevated++;
    if (prefs.x86 && p.x86) x86++;
    if (prefs.signature && p.signature === "invalid") invalid++;
    if (prefs.signature && p.signature === "unsigned") unsigned++;
  }
  if (!(hung || invalid || elevated || x86 || unsigned)) return;
  const group = !history && members.length > 1;
  const span = seconds + " 秒";
  return {
    hung: !hung ? undefined : !group ? `窗口未响应，已持续约 ${span}` : hung === 1
      ? `${name} 的窗口未响应，已持续约 ${span}` : `${hung} 个进程的窗口未响应，最长已持续约 ${span}`,
    invalid: !invalid ? undefined : group ? `${invalid} 个进程的数字签名未通过验证` : "数字签名未通过验证：文件在签名后被修改",
    elevated: !elevated ? undefined : group ? `${elevated} 个进程以管理员身份运行` : translate("以管理员身份运行", "mark"),
    x86: !x86 ? undefined : group ? `${x86} 个进程为 32 位程序` : "32 位程序",
    unsigned: !unsigned ? undefined : group ? `${unsigned} 个进程的程序文件没有数字签名` : "程序文件没有数字签名，无法确认发布者",
  };
}

export function Alerts({ marks }: { marks: Marks }) {
  return <>
    {marks.hung && <span className="a-tag is-warn" title={marks.hung}>未响应</span>}
    {marks.invalid && <span className="a-tag is-warn" title={marks.invalid}>签名无效</span>}
  </>;
}
export function Traits({ marks }: { marks: Marks }) {
  return <>
    {marks.elevated && <span className="a-shield" title={marks.elevated} aria-label={marks.elevated}><Icon name="shield" size={12} /></span>}
    {marks.x86 && <span className="a-tag is-chip" title={marks.x86}>32 位</span>}
    {marks.unsigned && <span className="a-tag is-chip" title={marks.unsigned}>未签名</span>}
  </>;
}
export function HistoryMarks({ members, prefs }: { members: Process[]; prefs: MarkPrefs }) {
  const marks = nameMarks(members, prefs, true);
  return marks ? <><Alerts marks={marks} /><Traits marks={marks} /></> : null;
}
