// Formatting shared by the server pages and the client islands that keep the
// repository's figures current; it imports nothing that carries site data.
import { dateLocale, type Language } from "./languages";

// Stars and forks, and when GitHub reported them (an ISO time).
export interface Figures {
  stars: number;
  forks: number;
  downloads?: number;
  downloadsChecked?: string;
  releases?: number;
  mirrorRequests?: number;
  checked: string;
}

export const compact = (n: number) => (n < 1000 ? String(n) : (n / 1000).toFixed(n < 10000 ? 1 : 0).replace(/\.0$/, "") + "k");

export const shortDate = (date: string, lang: Language) => {
  const [y, m, d] = date.split("-").map(Number);
  return new Date(Date.UTC(y, m - 1, d)).toLocaleDateString(dateLocale(lang), { month: "short", day: "numeric", timeZone: "UTC" });
};
