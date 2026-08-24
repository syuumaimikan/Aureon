import { useEffect, useRef, useState } from "react";

import { marketStreamUrl, type AssetClass } from "../services/trading";

export interface LiveQuote {
  symbol: string;
  price: number;
  bid: number;
  ask: number;
  timestamp: string;
  source: string;
}

export interface Subscription {
  symbol: string;
  assetClass: AssetClass;
  exchange?: string | null;
}

interface ServerMessage {
  type: "subscribed" | "quotes" | "pong" | "error";
  quotes?: Array<{
    symbol: string;
    price: number;
    bid: number;
    ask: number;
    timestamp: string;
    source: string;
  }>;
  message?: string;
}

/**
 * Live quotes over the market websocket.
 *
 * Reconnects with exponential backoff so a server restart or a laptop waking
 * from sleep recovers on its own rather than leaving a permanently dead chart.
 * The subscription set is re-sent on every reconnect, since the server holds
 * it per-connection.
 */
export function useLiveQuotes(subscriptions: Subscription[]) {
  const [quotes, setQuotes] = useState<Record<string, LiveQuote>>({});
  const [connected, setConnected] = useState(false);
  const socketRef = useRef<WebSocket | null>(null);
  const retryRef = useRef(0);
  const closedByUsRef = useRef(false);

  // A stable key means the socket is only rebuilt when the watchlist actually
  // changes, not on every parent render.
  const key = subscriptions
    .map((item) => `${item.symbol}:${item.assetClass}:${item.exchange ?? ""}`)
    .join(",");

  useEffect(() => {
    if (subscriptions.length === 0) {
      return;
    }

    closedByUsRef.current = false;
    let reconnectTimer: number | undefined;

    // The endpoint is resolved asynchronously (the native apps ask their
    // embedded server which port it bound), so connecting is async too.
    let cancelled = false;

    const connect = async () => {
      const url = await marketStreamUrl(subscriptions);
      if (cancelled) {
        return;
      }

      const socket = new WebSocket(url);
      socketRef.current = socket;

      socket.onopen = () => {
        setConnected(true);
        retryRef.current = 0;
        socket.send(
          JSON.stringify({
            action: "subscribe",
            symbols: subscriptions.map((item) => ({
              symbol: item.symbol,
              asset_class: item.assetClass,
              exchange: item.exchange ?? null,
            })),
          }),
        );
      };

      socket.onmessage = (event) => {
        try {
          const message = JSON.parse(event.data as string) as ServerMessage;
          if (message.type !== "quotes" || !message.quotes) {
            return;
          }
          setQuotes((previous) => {
            const next = { ...previous };
            message.quotes?.forEach((quote) => {
              next[quote.symbol.toUpperCase()] = {
                symbol: quote.symbol,
                price: quote.price,
                bid: quote.bid,
                ask: quote.ask,
                timestamp: quote.timestamp,
                source: quote.source,
              };
            });
            return next;
          });
        } catch {
          // A malformed frame is not worth tearing the connection down for.
        }
      };

      socket.onclose = () => {
        setConnected(false);
        if (closedByUsRef.current || cancelled) {
          return;
        }
        // Back off to at most 30s so a long outage does not hammer the server.
        const delay = Math.min(30_000, 1_000 * 2 ** retryRef.current);
        retryRef.current += 1;
        reconnectTimer = window.setTimeout(() => void connect(), delay);
      };

      socket.onerror = () => {
        socket.close();
      };
    };

    void connect();

    return () => {
      cancelled = true;
      closedByUsRef.current = true;
      if (reconnectTimer) {
        window.clearTimeout(reconnectTimer);
      }

      const socket = socketRef.current;
      socketRef.current = null;
      if (!socket) {
        return;
      }

      // Closing a socket that is still CONNECTING is a no-op that leaves the
      // handshake in flight and logs "closed before the connection is
      // established" -- which React StrictMode triggers on every mount. Wait
      // for the open event and close then.
      if (socket.readyState === WebSocket.CONNECTING) {
        socket.onopen = () => socket.close();
        socket.onmessage = null;
        socket.onclose = null;
        socket.onerror = null;
      } else {
        socket.close();
      }
    };
    // `subscriptions` is an array literal from the caller; `key` is its stable
    // identity.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  return { quotes, connected };
}
