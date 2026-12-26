// Tokens e custo estimado, escritos do mesmo jeito em todas as telas.
import { decimal, language, locale } from "./i18n";

export function formatUsd(value: number): string {
  const sign = language() === "en" ? "$" : "US$ ";
  const safe = Number.isFinite(value) ? Math.max(0, value) : 0;
  if (safe > 0 && safe < 0.01) {
    return `${sign}${decimal(safe, 4)}`;
  }
  return `${sign}${safe.toLocaleString(locale(), {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  })}`;
}

export function formatTokens(count: number): string {
  const n = Number.isFinite(count) ? Math.max(0, count) : 0;
  if (n >= 1_000_000_000) {
    return `${(n / 1_000_000_000).toLocaleString(locale(), { maximumFractionDigits: 1 })}B`;
  }
  if (n >= 1_000_000) {
    return `${(n / 1_000_000).toLocaleString(locale(), { maximumFractionDigits: 1 })}M`;
  }
  if (n >= 1_000) {
    return `${(n / 1_000).toLocaleString(locale(), { maximumFractionDigits: 1 })}k`;
  }
  return String(Math.round(n));
}
