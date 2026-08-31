import React, { useCallback, useEffect, useRef, useState } from "react";

import { askAssistant, type Answer } from "../../services/assistant";
import type { AssetClass, Timeframe } from "../../services/trading";

export interface AssistantPanelLabels {
  title: string;
  placeholder: string;
  ask: string;
  asking: string;
  intro: string;
  sources: string;
  suggestions: string[];
}

interface AssistantPanelProps {
  labels: AssistantPanelLabels;
  symbol: string;
  assetClass: AssetClass;
  exchange: string | null;
  timeframe: Timeframe;
  /** Content language for the server, not the UI language. */
  language: string;
}

interface Turn {
  id: number;
  question: string;
  answer: Answer | null;
  error: string | null;
}

/**
 * The assistant, as a transcript.
 *
 * A transcript rather than a single answer box, because the useful pattern is
 * asking two related questions and comparing what came back — and an answer
 * that vanished when the next question was typed would make that impossible.
 *
 * Each turn keeps its own disclaimer. Hoisting one to the bottom of the panel
 * would separate it from the figures it qualifies, and a reader scrolled to a
 * particular answer would not see it.
 */
export const AssistantPanel: React.FC<AssistantPanelProps> = ({
  labels,
  symbol,
  assetClass,
  exchange,
  timeframe,
  language,
}) => {
  const [question, setQuestion] = useState("");
  const [turns, setTurns] = useState<Turn[]>([]);
  const [busy, setBusy] = useState(false);
  const nextId = useRef(0);
  const endRef = useRef<HTMLDivElement>(null);

  // The transcript is per instrument: an answer about Toyota sitting above a
  // question about Apple reads as though it were about Apple.
  useEffect(() => {
    setTurns([]);
  }, [symbol, exchange]);

  useEffect(() => {
    endRef.current?.scrollIntoView({ block: "nearest" });
  }, [turns]);

  const submit = useCallback(
    async (text: string) => {
      const trimmed = text.trim();
      if (trimmed === "" || busy) return;

      const id = nextId.current;
      nextId.current += 1;
      setTurns((current) => [
        ...current,
        { id, question: trimmed, answer: null, error: null },
      ]);
      setQuestion("");
      setBusy(true);

      try {
        const response = await askAssistant({
          question: trimmed,
          symbol,
          assetClass,
          exchange,
          timeframe,
          language,
        });
        setTurns((current) =>
          current.map((turn) =>
            turn.id === id ? { ...turn, answer: response.answer } : turn,
          ),
        );
      } catch (cause) {
        setTurns((current) =>
          current.map((turn) =>
            turn.id === id
              ? {
                  ...turn,
                  error: cause instanceof Error ? cause.message : String(cause),
                }
              : turn,
          ),
        );
      } finally {
        setBusy(false);
      }
    },
    [busy, symbol, assetClass, exchange, timeframe, language],
  );

  return (
    <section className="panel assistant">
      <header className="panel__header">
        <h3>{labels.title}</h3>
      </header>

      {turns.length === 0 && (
        <>
          <p className="muted small">{labels.intro}</p>
          <div className="chip-row">
            {labels.suggestions.map((suggestion) => (
              <button
                key={suggestion}
                type="button"
                className="chip"
                onClick={() => submit(suggestion)}
              >
                {suggestion}
              </button>
            ))}
          </div>
        </>
      )}

      <ol className="assistant__transcript">
        {turns.map((turn) => (
          <li key={turn.id}>
            <p className="assistant__question">{turn.question}</p>

            {turn.error && (
              <p className="feedback feedback--error">{turn.error}</p>
            )}

            {!turn.answer && !turn.error && (
              <p className="muted small">{labels.asking}</p>
            )}

            {turn.answer && (
              <div className="assistant__answer">
                <p className="assistant__summary">{turn.answer.summary}</p>

                {turn.answer.sections.map((section) => (
                  <div key={section.heading} className="assistant__section">
                    <h4>{section.heading}</h4>
                    <ul>
                      {section.points.map((point) => (
                        <li key={point}>{point}</li>
                      ))}
                    </ul>
                  </div>
                ))}

                {turn.answer.sources.length > 0 && (
                  <p className="muted small">
                    {labels.sources}: {turn.answer.sources.join(" · ")}
                  </p>
                )}

                {/* Kept on the turn rather than hoisted to the panel: a
                    reader scrolled to one answer must see the caveat that
                    belongs to it. */}
                <p className="assistant__disclaimer">{turn.answer.disclaimer}</p>
              </div>
            )}
          </li>
        ))}
        <div ref={endRef} />
      </ol>

      <form
        className="assistant__form"
        onSubmit={(event) => {
          event.preventDefault();
          submit(question);
        }}
      >
        <input
          value={question}
          placeholder={labels.placeholder}
          onChange={(event) => setQuestion(event.target.value)}
          aria-label={labels.placeholder}
        />
        <button type="submit" className="button" disabled={busy}>
          {busy ? labels.asking : labels.ask}
        </button>
      </form>
    </section>
  );
};
