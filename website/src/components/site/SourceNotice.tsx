import { demoDictionary } from "@/lib/demo";
import { origin, type Language } from "@/lib/site";
import { Icon } from "./Icon";

const domain = new URL(origin).hostname;
const notice = "{site} 是唯一官网，没有其他域名，也未与任何第三方网站合作分发。";

export function SourceNotice({ lang }: { lang: Language }) {
  // Reuse the welcome screen's catalog, including languages that put the domain mid-sentence.
  const [before, after] = (demoDictionary(lang).exact[notice] ?? notice).split("{site}");
  // Keep Chinese clauses together when the notice wraps below the buttons.
  const [first, ...rest] = after.split(/(?<=，)/);
  return (
    <p className="source-notice">
      <span>
        <Icon name="shield" size={16} />
        {before}<strong>{domain}</strong>{first}
      </span>
      {rest.map((clause) => <span key={clause}>{clause}</span>)}
    </p>
  );
}
