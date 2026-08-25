import React, { useMemo, useState } from "react";

import {
  ApiError,
  closePosition,
  placeOrder,
  type PaperAccount,
  type PaperPosition,
  type TradeSide,
  type TradingMode,
  type TradingModeInfo,
} from "../../services/trading";
import type { SelectedInstrument } from "./SymbolSearch";

interface OrderTicketProps {
  instrument: SelectedInstrument;
  lastPrice: number | null;
  account: PaperAccount | null;
  modeInfo: TradingModeInfo | null;
  mode: TradingMode;
  labels: {
    title: string;
    buy: string;
    sell: string;
    amount: string;
    quantity: string;
    notional: string;
    estimatedUnits: string;
    buyingPower: string;
    submit: string;
    submitting: string;
    close: string;
    demoBanner: string;
    liveLocked: string;
    noPrice: string;
    filled: string;
    position: string;
    flat: string;
    percentOfBuyingPower: string;
    percentOfPosition: string;
  };
  onAccountChange: (account: PaperAccount) => void;
}

type SizingMode = "notional" | "quantity";

/** Quick-size buttons, as a fraction of the maximum. */
const QUICK_FRACTIONS = [0.1, 0.25, 0.5, 1];

/**
 * The most the slider can commit, as a fraction.
 *
 * 100% means the whole of buying power on a buy, or the whole position on a
 * sell — the two maxima are different quantities, so the slider's label says
 * which one it is currently measuring.
 */
const SLIDER_MAX_PERCENT = 100;

export const OrderTicket: React.FC<OrderTicketProps> = ({
  instrument,
  lastPrice,
  account,
  modeInfo,
  mode,
  labels,
  onAccountChange,
}) => {
  const [side, setSide] = useState<TradeSide>("buy");
  const [sizing, setSizing] = useState<SizingMode>("notional");
  const [amount, setAmount] = useState("1000");
  // The slider's own value. Kept alongside `amount` rather than derived from
  // it: dividing the typed amount back into a percentage would make the
  // handle jump around while someone is typing a figure directly.
  const [percent, setPercent] = useState(0);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const position: PaperPosition | undefined = useMemo(
    () =>
      account?.positions.find(
        (item) =>
          item.instrument.symbol.toUpperCase() ===
          instrument.symbol.toUpperCase(),
      ),
    [account, instrument.symbol],
  );

  // What 100% means depends on the side. Buying spends cash; selling
  // disposes of a position, and those are different quantities entirely.
  const sliderBasis =
    side === "buy"
      ? (account?.cash ?? 0)
      : sizing === "quantity"
        ? (position?.quantity ?? 0)
        : (position?.market_value ?? 0);

  const applyPercent = (next: number) => {
    setPercent(next);
    if (sliderBasis <= 0) return;
    const value = (sliderBasis * next) / 100;
    // Quantities can be fractional; cash amounts are rounded to the minor
    // unit so the field does not fill with meaningless precision.
    setAmount(sizing === "quantity" ? String(value) : value.toFixed(2));
  };

  const numericAmount = Number(amount);
  const amountIsValid = Number.isFinite(numericAmount) && numericAmount > 0;
  const estimatedUnits =
    sizing === "notional" && lastPrice && lastPrice > 0 && amountIsValid
      ? numericAmount / lastPrice
      : null;

  const canSubmit =
    amountIsValid && lastPrice !== null && lastPrice > 0 && !busy;

  const submit = async () => {
    if (!canSubmit) {
      return;
    }
    setBusy(true);
    setError(null);
    setMessage(null);

    try {
      const result = await placeOrder({
        symbol: instrument.symbol,
        assetClass: instrument.assetClass,
        exchange: instrument.exchange,
        side,
        quantity: sizing === "quantity" ? numericAmount : undefined,
        notional: sizing === "notional" ? numericAmount : undefined,
        mode,
      });
      onAccountChange(result.account);
      // When the instrument is quoted in another currency, the balance moves
      // by an amount that never appeared on screen. Saying which rate was
      // used turns an unexplained figure into an explained one -- without it
      // a correct conversion is indistinguishable from a bug.
      const converted = result.quote_currency !== result.account_currency;
      setMessage(
        `${labels.filled} ${result.order.quantity.toFixed(4)} @ ` +
          `${result.order.price.toFixed(2)} ${result.account_currency}` +
          (converted
            ? ` (${result.quote_price.toFixed(2)} ${result.quote_currency}` +
              ` × ${result.fx_rate.toFixed(4)})`
            : ""),
      );
    } catch (caught) {
      setError(
        caught instanceof ApiError ? caught.message : String(caught),
      );
    } finally {
      setBusy(false);
    }
  };

  const flatten = async () => {
    setBusy(true);
    setError(null);
    setMessage(null);
    try {
      const result = await closePosition({
        symbol: instrument.symbol,
        assetClass: instrument.assetClass,
        exchange: instrument.exchange,
        mode,
      });
      onAccountChange(result.account);
      setMessage(
        `${labels.flat} · P&L ${result.order.realized_pnl.toFixed(2)}`,
      );
    } catch (caught) {
      setError(caught instanceof ApiError ? caught.message : String(caught));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="panel order-ticket">
      <header className="panel__header">
        <h3>{labels.title}</h3>
        <span className={`mode-badge mode-badge--${mode}`}>
          {mode.toUpperCase()}
        </span>
      </header>

      <p className="order-ticket__banner">
        {mode === "demo" ? labels.demoBanner : labels.liveLocked}
      </p>
      {modeInfo?.live_unavailable_reason && mode === "demo" && (
        <p className="muted small">{modeInfo.live_unavailable_reason}</p>
      )}

      <div className="order-ticket__sides">
        <button
          type="button"
          className={`side-button side-button--buy ${side === "buy" ? "is-active" : ""}`}
          onClick={() => setSide("buy")}
        >
          {labels.buy}
        </button>
        <button
          type="button"
          className={`side-button side-button--sell ${side === "sell" ? "is-active" : ""}`}
          onClick={() => setSide("sell")}
        >
          {labels.sell}
        </button>
      </div>

      <div className="order-ticket__sizing">
        <button
          type="button"
          className={`chip ${sizing === "notional" ? "chip--active" : ""}`}
          onClick={() => setSizing("notional")}
        >
          {labels.notional}
        </button>
        <button
          type="button"
          className={`chip ${sizing === "quantity" ? "chip--active" : ""}`}
          onClick={() => setSizing("quantity")}
        >
          {labels.quantity}
        </button>
      </div>

      <label className="field">
        <span>{labels.amount}</span>
        <input
          type="number"
          min="0"
          step="any"
          value={amount}
          onChange={(event) => {
            setAmount(event.target.value);
            // The slider no longer describes what is in the field, so it
            // returns to zero rather than showing a stale percentage.
            setPercent(0);
          }}
        />
      </label>

      {account && sliderBasis > 0 && (
        <div className="order-ticket__sizing">
          <label className="order-ticket__slider">
            <span className="muted small">
              {side === "buy"
                ? labels.percentOfBuyingPower
                : labels.percentOfPosition}
              <strong className="mono"> {percent}%</strong>
            </span>
            <input
              type="range"
              min={0}
              max={SLIDER_MAX_PERCENT}
              step={1}
              value={percent}
              onChange={(event) => applyPercent(Number(event.target.value))}
              aria-valuetext={`${percent}%`}
            />
          </label>

          <div className="order-ticket__quick">
            {QUICK_FRACTIONS.map((fraction) => {
              const value = Math.round(fraction * 100);
              return (
                <button
                  key={fraction}
                  type="button"
                  className={`chip ${percent === value ? "chip--active" : ""}`}
                  onClick={() => applyPercent(value)}
                >
                  {value}%
                </button>
              );
            })}
          </div>
        </div>
      )}

      <dl className="stat-list">
        {account && (
          <div>
            <dt>{labels.buyingPower}</dt>
            <dd>
              {account.cash.toLocaleString(undefined, {
                maximumFractionDigits: 2,
              })}
            </dd>
          </div>
        )}
        {estimatedUnits !== null && (
          <div>
            <dt>{labels.estimatedUnits}</dt>
            <dd>{estimatedUnits.toFixed(6)}</dd>
          </div>
        )}
        <div>
          <dt>{labels.position}</dt>
          <dd className={position ? (position.quantity > 0 ? "up" : "down") : ""}>
            {position
              ? `${position.quantity.toFixed(4)} @ ${position.average_price.toFixed(2)} (${position.unrealized_pnl >= 0 ? "+" : ""}${position.unrealized_pnl.toFixed(2)})`
              : "—"}
          </dd>
        </div>
      </dl>

      <button
        type="button"
        className={`primary-button primary-button--${side}`}
        disabled={!canSubmit}
        onClick={submit}
      >
        {busy ? labels.submitting : `${side === "buy" ? labels.buy : labels.sell} ${instrument.symbol}`}
      </button>

      {position && (
        <button
          type="button"
          className="secondary-button"
          disabled={busy}
          onClick={flatten}
        >
          {labels.close}
        </button>
      )}

      {lastPrice === null && <p className="muted small">{labels.noPrice}</p>}
      {message && <p className="feedback feedback--ok">{message}</p>}
      {error && <p className="feedback feedback--error">{error}</p>}
    </section>
  );
};
