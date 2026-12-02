import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { Check, Send, X } from 'lucide-react';
import { api, canPush, errorText, PLAN_KINDS, type AiDayDiff, type AiItem, type AiProposalOutcome, type PlanKind } from '../../api';
import { useTranslation } from 'react-i18next';
import { aiErrors, fmtMeta } from './format';
import i18n from '../../i18n';
import { fmtWeekdayDayMonth } from '../../i18n/format';

const isPlanKind = (k: string): k is PlanKind => (PLAN_KINDS as readonly string[]).includes(k);

function kindLabel(kind: string): string {
  return isPlanKind(kind) ? i18n.t(`plan.kind.${kind}`) : kind;
}

function Day({ kind, workoutKey, names }: { kind: string; workoutKey: string | null; names: Map<string, string> }) {
  return (
    <span>
      <span className="badge">{kindLabel(kind)}</span>
      {workoutKey && <span className="ai-workout"> {names.get(workoutKey) ?? workoutKey}</span>}
    </span>
  );
}

/**
 * A saved pending proposal as a before → after table with Apply/Cancel; both are recorded
 * by the backend (apply re-validates) and `onSettled` gets the updated item.
 */
export function ProposalDiff({ messageId, outcome, onSettled }: {
  messageId: number;
  outcome: AiProposalOutcome;
  onSettled: (item: AiItem) => void;
}) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const plan = useQuery({ queryKey: ['plan'], queryFn: api.planGet });
  const names = new Map((plan.data?.workouts ?? []).map((w) => [w.key, w.name]));
  const apply = useMutation({
    mutationFn: () => api.aiApplyProposal(messageId),
    onSuccess: (item) => {
      qc.invalidateQueries({ queryKey: ['plan'] });
      qc.invalidateQueries({ queryKey: ['exerciseDashboard'] });
      onSettled(item);
    },
  });
  const cancel = useMutation({ mutationFn: () => api.aiProposalCancel(messageId), onSuccess: onSettled });
  const busy = apply.isPending || cancel.isPending;
  const changes = outcome.proposal.changes;
  const byDate = new Map<string | null, string[]>();
  for (const v of outcome.violations) byDate.set(v.date, [...(byDate.get(v.date) ?? []), v.message]);

  return (
    <div className={`ai-proposal ${outcome.valid ? '' : 'ai-proposal-invalid'}`}>
      <div className="ai-proposal-head">
        <span className="field-label">{t('ai.panel.proposalTitle')}</span>
        {!outcome.valid && <span className="status-bad">{t('ai.panel.proposalInvalid')}</span>}
      </div>
      {changes.length === 0 ? (
        <p className="muted">{t('ai.panel.proposalEmpty')}</p>
      ) : (
        <div className="table-wrap">
          <table className="data-table ai-diff">
            <thead>
              <tr>
                <th className="l">{t('ai.panel.colDate')}</th>
                <th className="l">{t('ai.panel.colFrom')}</th>
                <th className="l">{t('ai.panel.colTo')}</th>
                <th className="l">{t('ai.panel.colReason')}</th>
              </tr>
            </thead>
            <tbody>
              {changes.map((c, i) => {
                const current = plan.data?.days.find((d) => d.date === c.date);
                const problems = byDate.get(c.date);
                return (
                  <tr key={`${c.date}-${i}`} aria-invalid={problems ? true : undefined}>
                    <td className="l num">{fmtWeekdayDayMonth(c.date)}</td>
                    <td className="l"><Day kind={c.from_kind} workoutKey={current?.workout_key ?? null} names={names} /></td>
                    <td className="l"><Day kind={c.to_kind} workoutKey={c.workout_key} names={names} /></td>
                    <td className="l ai-reason">
                      {c.reason}
                      {problems?.map((m) => <div key={m} className="status-bad">{m}</div>)}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {(byDate.get(null) ?? []).map((m) => <p key={m} className="status-bad">{m}</p>)}
      <div className="ai-actions">
        <button
          type="button"
          className="btn-primary"
          disabled={!outcome.valid || busy}
          aria-busy={apply.isPending}
          onClick={() => apply.mutate()}
        >
          <Check size={16} aria-hidden />{apply.isPending ? t('ai.panel.applying') : t('ai.panel.confirm')}
        </button>
        <button type="button" className="btn-ghost" disabled={busy} aria-busy={cancel.isPending} onClick={() => cancel.mutate()}>
          <X size={16} aria-hidden />{t('ai.panel.cancel')}
        </button>
      </div>
      {(apply.isError || cancel.isError) && <p className="status-bad" role="alert">{errorText(apply.error ?? cancel.error, aiErrors())}</p>}
      <p className="ai-meta">{fmtMeta(outcome.model, outcome.cost_usd, outcome.tokens)}</p>
    </div>
  );
}

/** After apply: what changed, plus the existing Garmin push (never automatic). */
export function AppliedNotice({ diff }: { diff: AiDayDiff[] }) {
  const { t } = useTranslation();
  const { data: onboarding } = useQuery({ queryKey: ['onboarding'], queryFn: api.onboardingStatus });
  const push = useMutation({ mutationFn: api.planPushGarmin });
  const loggedIn = canPush(onboarding?.garmin);
  return (
    <div className="notice notice-good ai-applied" role="status">
      <p>{t('ai.panel.applied', { count: diff.length })}</p>
      <ul>
        {diff.map((d) => (
          <li key={d.date}>
            <span className="num">{fmtWeekdayDayMonth(d.date)}</span> {kindLabel(d.before.kind)} → {kindLabel(d.after.kind)}
            {d.after.title && ` · ${d.after.title}`}
          </li>
        ))}
      </ul>
      {loggedIn ? (
        <button type="button" className="btn" disabled={push.isPending || push.isSuccess} aria-busy={push.isPending} onClick={() => push.mutate()}>
          <Send size={16} aria-hidden />{push.isPending ? t('ai.panel.pushing') : t('ai.panel.push')}
        </button>
      ) : (
        <p className="muted">{t('ai.panel.pushNeedsLogin')}</p>
      )}
      {push.isSuccess && <p className="status-good">{t('ai.panel.pushed')}</p>}
      {push.isError && <p className="status-bad" role="alert">{errorText(push.error)}</p>}
    </div>
  );
}
