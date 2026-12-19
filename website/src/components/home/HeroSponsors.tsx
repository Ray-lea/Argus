import { localize } from "@/lib/site-i18n";
import { repo, site, type Language } from "@/lib/site";
import { scopeSvgIds, sponsorName, sponsors, sponsorTagline } from "@/lib/sponsors";

const MAX_HERO_SPONSORS = 3;

// Scheme 2: compact horizontal sponsor cards placed between the hero actions
// and the desktop demo. Capped at one row (3 cards) so the first screen never
// wraps into a second row; additional sponsors remain visible in the footer.
export function HeroSponsors({ lang }: { lang: Language }) {
  if (!sponsors.length) return null;

  const en = lang !== "zh";
  const heading = localize(lang, en ? "Sponsors" : "赞助商");
  const become = localize(lang, en ? "Become a sponsor" : "成为赞助商");
  const contactHref = site.contact ? "mailto:contact@argustask.com" : repo + "/issues";
  const shown = sponsors.slice(0, MAX_HERO_SPONSORS);
  const allLabel =
    sponsors.length > MAX_HERO_SPONSORS
      ? (lang === "zh" ? "全部 {count} 家" : localize(lang, "All {count} sponsors")).replace(
          "{count}",
          String(sponsors.length),
        )
      : null;

  return (
    <div className="site-wrap hero-sponsors" aria-label={heading}>
      <div className="hero-sponsors-head">
        <span>{heading}</span>
        <span aria-hidden="true">·</span>
        <a href={contactHref}>{become} →</a>
        {allLabel ? (
          <>
            <span aria-hidden="true">·</span>
            <a href="#sponsors-footer">{allLabel} ↓</a>
          </>
        ) : null}
      </div>
      <div className="hero-sponsors-row">
        {shown.map((s) => {
          const name = sponsorName(s, lang);
          const say = sponsorTagline(s, lang);
          return (
            <a
              key={s.id}
              className="hero-sponsor-card"
              href={s.url}
              target="_blank"
              rel="sponsored noopener"
              aria-label={`${heading}: ${name} — ${say}`}
            >
              <span
                className="sponsor-logo sponsor-logo-light"
                aria-hidden="true"
                dangerouslySetInnerHTML={{ __html: scopeSvgIds(s.light, `hero-l-${s.id}`) }}
              />
              <span
                className="sponsor-logo sponsor-logo-dark"
                aria-hidden="true"
                dangerouslySetInnerHTML={{ __html: scopeSvgIds(s.dark, `hero-d-${s.id}`) }}
              />
              <p>{say}</p>
              <svg className="hero-sponsor-go" viewBox="0 0 16 16" aria-hidden="true">
                <path d="M4.5 11.5l7-7M6 4.5h5.5V10" />
              </svg>
            </a>
          );
        })}
      </div>
    </div>
  );
}
