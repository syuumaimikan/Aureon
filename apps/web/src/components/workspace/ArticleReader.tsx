import React, { useEffect, useState } from "react";

import { readArticle, type Article } from "../../services/news";

export interface ArticleReaderLabels {
  loading: string;
  close: string;
  openOriginal: string;
  excerptNote: string;
  truncatedNote: string;
  failed: string;
}

interface Props {
  url: string;
  source: string;
  headline: string;
  locale: string;
  labels: ArticleReaderLabels;
  onClose: () => void;
}

/**
 * An article, read in place.
 *
 * # It is an excerpt, and it says so
 *
 * Publishers own what they write. This shows enough to judge a story and
 * sends anyone who wants the rest to the source — with the attribution and
 * the canonical link always on screen, not tucked behind a menu. A reader
 * that quietly republished whole pages would be taking something that is not
 * Aureon's to give away.
 */
export const ArticleReader: React.FC<Props> = ({
  url,
  source,
  headline,
  locale,
  labels,
  onClose,
}) => {
  const [article, setArticle] = useState<Article | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setArticle(null);
    setError(null);

    readArticle(url, source)
      .then((result) => {
        if (!cancelled) setArticle(result);
      })
      .catch((caught) => {
        if (!cancelled) {
          setError(caught instanceof Error ? caught.message : String(caught));
        }
      });

    return () => {
      cancelled = true;
    };
  }, [url, source]);

  // Escape closes, because this covers the panel it opened from.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  return (
    <div className="article-reader">
      <header className="article-reader__head">
        <button type="button" className="chip" onClick={onClose}>
          ← {labels.close}
        </button>
        <span className="muted small">{source}</span>
      </header>

      <h3 className="article-reader__title">{article?.title ?? headline}</h3>

      {!article && !error && <p className="muted">{labels.loading}</p>}
      {error && (
        <p className="feedback feedback--error small">
          {labels.failed} {error}
        </p>
      )}

      {article && (
        <>
          {/* Paragraphs are preserved: the extractor joins them with blank
              lines, and running them together would make a wall of text. */}
          {article.excerpt.split("\n\n").map((paragraph, index) => (
            <p key={index} className="article-reader__paragraph">
              {paragraph}
            </p>
          ))}

          <p className="muted small">
            {article.truncated ? labels.truncatedNote : labels.excerptNote}
          </p>

          <p className="muted small">
            {new Date(article.fetched_at).toLocaleString(locale)}
          </p>
        </>
      )}

      {/* Always present, even while loading and even on failure: if the
          excerpt cannot be shown, the link is the whole of what is useful. */}
      <a
        className="button button--ghost"
        href={url}
        target="_blank"
        rel="noreferrer noopener"
      >
        {labels.openOriginal} ↗
      </a>
    </div>
  );
};
