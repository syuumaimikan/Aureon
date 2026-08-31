/**
 * The research assistant.
 *
 * Answers are assembled on the server from figures the platform already
 * computed — indicator series, the news pipeline, the risk engine — so every
 * sentence is a rendering of a number rather than generated prose about
 * markets. The client's job is to display them, and to keep the disclaimer
 * attached to the answer it belongs to.
 */

import { apiBaseUrl } from "./endpoint";
import type { AssetClass, Timeframe } from "./trading";

export type Intent =
  | "price_action"
  | "news"
  | "risk"
  | "forecast"
  | "portfolio"
  | "trading_advice"
  | "unknown";

export interface AnswerSection {
  heading: string;
  points: string[];
}

export interface Answer {
  intent: Intent;
  summary: string;
  sections: AnswerSection[];
  /** What the answer was computed from. */
  sources: string[];
  /** Travels with the answer, and is shown with it. */
  disclaimer: string;
}

export interface AskResponse {
  question: string;
  symbol: string;
  answer: Answer;
}

export function askAssistant(request: {
  question: string;
  symbol: string;
  assetClass: AssetClass;
  exchange?: string | null;
  timeframe: Timeframe;
  language: string;
}): Promise<AskResponse> {
  return apiBaseUrl().then(async (base) => {
    const response = await fetch(`${base}/api/v1/assistant/ask`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        question: request.question,
        symbol: request.symbol,
        asset_class: request.assetClass,
        exchange: request.exchange ?? undefined,
        timeframe: request.timeframe,
        language: request.language,
      }),
    });

    if (!response.ok) {
      let message = `Request failed with ${response.status}`;
      try {
        const body = (await response.json()) as { message?: string };
        if (body.message) message = body.message;
      } catch {
        // Keep the status-derived message.
      }
      throw new Error(message);
    }

    return (await response.json()) as AskResponse;
  });
}
