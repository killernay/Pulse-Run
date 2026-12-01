import i18n from '../../i18n';
import type { AiTokens } from '../../api';
import { fmtNum, fmtNumMax } from '../../i18n/format';

/** Error-code overrides for `errorText` (AI codes, key file, network). */
export function aiErrors(): Record<string, string> {
  return i18n.t('ai.errors', { returnObjects: true }) as Record<string, string>;
}

/** Approximate cost of one answer, e.g. "≈ $0.0021". */
export function fmtCost(usd: number | null | undefined): string {
  if (usd == null || !isFinite(usd)) return i18n.t('ai.costUnknown');
  if (usd === 0) return i18n.t('ai.costFree');
  // Two significant digits below 10 cents ("0.0021"), cents above.
  return i18n.t('ai.costApprox', { usd: usd >= 0.1 ? fmtNum(usd, 2) : fmtNumMax(Number(usd.toPrecision(2)), 8) });
}

/**
 * "model · ≈ $cost" for OpenRouter; "model · N tokens in · M out" for a custom endpoint
 * (`tokens` set), or just the model when it reported no usage; the no-call note when the
 * guard answered.
 */
export function fmtMeta(model: string | null, usd: number | null, tokens: AiTokens | null): string {
  if (!model) return i18n.t('ai.noModel');
  if (!tokens) return i18n.t('ai.meta', { model, cost: fmtCost(usd) });
  if (tokens.prompt == null || tokens.completion == null) return model;
  return i18n.t('ai.metaTokens', { model, prompt: fmtNum(tokens.prompt, 0), completion: fmtNum(tokens.completion, 0) });
}

/** USD per million tokens, trimmed ("0.4", "1", "0.035"). */
export function fmtPerMtok(v: number): string {
  return fmtNumMax(Number(v.toPrecision(3)), 8);
}
