import { useEffect, useState } from 'react';
import type { AgentInteraction } from '@bridge/core';
import { LockKeyhole, X } from 'lucide-react';
import { useBridge } from '../lib/store';
function RequestCard({ request }: { request: AgentInteraction }) {
  const profile = useBridge((s) => s.profile);
  const provider = useBridge((s) => s.provider),
    connected = useBridge((s) => s.status === 'connected');
  const [answers, setAnswers] = useState<Record<string, string | null>>(
    (request.params.answers ?? {}) as Record<string, string | null>,
  );
  const [secret, setSecret] = useState(''),
    [busy, setBusy] = useState(false),
    [error, setError] = useState('');
  const questions = Array.isArray(request.params.questions)
    ? (request.params.questions as {
        qid: string;
        question: string;
        choices?: string[];
        multi_select?: boolean;
      }[])
    : [];
  const sensitive = request.method !== 'clarify';
  async function submit(skip = false) {
    if (!provider?.answerInteraction || busy) return;
    setBusy(true);
    setError('');
    const value = sensitive
      ? skip
        ? ''
        : secret
      : skip
        ? Object.fromEntries(questions.map((q) => [q.qid, null]))
        : answers;
    setSecret(''); // Never retain a credential after an attempt or add it to chat history.
    try {
      await provider.answerInteraction(request, value, profile);
    } catch {
      setError('Could not deliver your response. Check the connection and try again.');
    } finally {
      setBusy(false);
    }
  }
  return (
    <form
      className="question-card"
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
    >
      <button
        type="button"
        className="icon-button question-dismiss"
        aria-label="Skip request"
        disabled={busy || !connected}
        onClick={() => void submit(true)}
      >
        <X size={18} />
      </button>
      {sensitive ? (
        <>
          <h3>
            <LockKeyhole size={19} />{' '}
            {request.method === 'sudo'
              ? 'Administrator password requested'
              : 'Secure input requested'}
          </h3>
          <p>
            {String(
              request.params.prompt ??
                request.params.command ??
                request.params.display_name ??
                'Enter the requested credential.',
            )}
          </p>
          {request.params.env_var ? <small>{String(request.params.env_var)}</small> : null}
          <input
            aria-label="Secure value"
            type="password"
            autoComplete="off"
            value={secret}
            onChange={(e) => setSecret(e.target.value)}
            required
            maxLength={16384}
          />
          <small>
            Sent to your connected Hermes host. Bridge does not save this value in chat or device
            storage.
          </small>
        </>
      ) : (
        questions.map((q) => (
          <fieldset key={q.qid}>
            <legend>{q.question}</legend>
            <div className="question-choices">
              {q.choices?.map((choice, i) => (
                <button
                  type="button"
                  key={choice}
                  aria-pressed={
                    q.multi_select
                      ? (answers[q.qid] ?? '').split('\n').includes(choice)
                      : answers[q.qid] === choice
                  }
                  onClick={() =>
                    setAnswers((old) => {
                      const previous = (old[q.qid] ?? '').split('\n').filter(Boolean);
                      return {
                        ...old,
                        [q.qid]: q.multi_select
                          ? (previous.includes(choice)
                              ? previous.filter((v) => v !== choice)
                              : [...previous, choice]
                            ).join('\n')
                          : choice,
                      };
                    })
                  }
                >
                  <span>{String.fromCharCode(65 + i)}</span>
                  {choice}
                </button>
              ))}
            </div>
            <textarea
              aria-label={`Answer: ${q.question}`}
              placeholder="Or write your answer…"
              value={answers[q.qid] ?? ''}
              onChange={(e) => setAnswers({ ...answers, [q.qid]: e.target.value })}
              maxLength={16384}
            />
          </fieldset>
        ))
      )}
      {error && <p role="alert">{error}</p>}
      <footer>
        <button
          className="button button-primary"
          disabled={
            busy || !connected || (!sensitive && questions.some((q) => !answers[q.qid]?.trim()))
          }
        >
          {' '}
          {busy ? 'Sending…' : sensitive ? 'Send securely' : 'Submit answer'}
        </button>
      </footer>
    </form>
  );
}
export function Interactions() {
  const provider = useBridge((s) => s.provider),
    activeId = useBridge((s) => s.activeId);
  const [, refresh] = useState(0);
  useEffect(
    () =>
      provider?.subscribe((e) => {
        if (
          ['interaction.changed', 'clarify.request', 'clarify.settled', 'request.cancel'].includes(
            e.type,
          )
        )
          refresh((v) => v + 1);
      }),
    [provider],
  );
  return (
    <div className="interaction-list">
      {provider
        ?.interactions?.()
        .filter((r) => r.sessionId === activeId)
        .map((r) => (
          <RequestCard key={`${r.id}:${r.generation ?? ''}`} request={r} />
        ))}
    </div>
  );
}
