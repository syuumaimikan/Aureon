import React from "react";

import type { NewsBriefing } from "../../services/trading";

interface NewsPanelProps {
  briefing: NewsBriefing | null;
  loading: boolean;
  labels: {
    title: string;
    empty: string;
    loading: string;
    social: string;
    posts: string;
    sentiment: string;
    headlines: string;
    noSocial: string;
  };
  locale: string;
}

function relativeTime(timestamp: string, locale: string): string {
  const then = new Date(timestamp).getTime();
  const minutes = Math.round((then - Date.now()) / 60000);
  const formatter = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });

  if (Math.abs(minutes) < 60) {
    return formatter.format(minutes, "minute");
  }
  if (Math.abs(minutes) < 60 * 24) {
    return formatter.format(Math.round(minutes / 60), "hour");
  }
  return formatter.format(Math.round(minutes / (60 * 24)), "day");
}

export const NewsPanel: React.FC<NewsPanelProps> = ({
  briefing,
  loading,
  labels,
  locale,
}) => {
  if (loading && !briefing) {
    return (
      <section className="panel">
        <header className="panel__header">
          <h3>{labels.title}</h3>
        </header>
        <p className="muted">{labels.loading}</p>
      </section>
    );
  }

  if (!briefing || briefing.items.length === 0) {
    return (
      <section className="panel">
        <header className="panel__header">
          <h3>{labels.title}</h3>
        </header>
        <p className="muted">{labels.empty}</p>
      </section>
    );
  }

  const signal = briefing.signal;

  return (
    <section className="panel news-panel">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        <span className={`signal-pill signal-pill--${signal.label === "positive" ? "up" : signal.label === "negative" ? "down" : "flat"}`}>
          {(signal.bias >= 0 ? "+" : "") + signal.bias.toFixed(2)}
        </span>
      </header>

      <dl className="stat-list stat-list--compact">
        <div>
          <dt>{labels.headlines}</dt>
          <dd>{signal.headline_count}</dd>
        </div>
        <div>
          <dt>{labels.posts}</dt>
          <dd>{signal.social_post_count}</dd>
        </div>
        <div>
          <dt>{labels.sentiment}</dt>
          <dd className={signal.bias >= 0 ? "up" : "down"}>
            {(signal.bias * 100).toFixed(0)}
          </dd>
        </div>
      </dl>

      <ul className="news-list">
        {briefing.items.map((item) => (
          <li key={item.id} className={`news-item news-item--${item.sentiment}`}>
            {item.url ? (
              <a href={item.url} target="_blank" rel="noopener noreferrer">
                {item.headline}
              </a>
            ) : (
              <span>{item.headline}</span>
            )}
            <span className="news-item__meta">
              {item.source} · {relativeTime(item.published_at, locale)}
            </span>
          </li>
        ))}
      </ul>

      {briefing.social.posts.length > 0 ? (
        <>
          <h4>{labels.social}</h4>
          <ul className="news-list news-list--social">
            {briefing.social.posts.slice(0, 5).map((post) => (
              <li
                key={post.id}
                className={`news-item news-item--${post.sentiment}`}
              >
                <a href={post.url} target="_blank" rel="noopener noreferrer">
                  {post.title}
                </a>
                <span className="news-item__meta">
                  {post.platform} · ▲{post.score} · 💬{post.comment_count}
                </span>
              </li>
            ))}
          </ul>
        </>
      ) : (
        <p className="muted small">{labels.noSocial}</p>
      )}
    </section>
  );
};
