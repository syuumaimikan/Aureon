import React, { useState } from "react";

import { Logo } from "../Logo";

interface AuthPanelProps {
  labels: {
    signIn: string;
    signUp: string;
    email: string;
    displayName: string;
    password: string;
    submitSignIn: string;
    submitSignUp: string;
    working: string;
    switchToSignUp: string;
    switchToSignIn: string;
    passwordHint: string;
    intro: string;
    skip: string;
    skipHint: string;
  };
  error: string | null;
  onSignIn: (email: string, password: string) => Promise<void>;
  onSignUp: (email: string, name: string, password: string) => Promise<void>;
  onSkip: () => void;
}

/**
 * Sign-in and registration.
 *
 * An account is optional: the chart, forecasts, and demo trading all work
 * without one. What an account adds is favourites, the AI watchlist, alerts,
 * and having those follow you to another device — so the panel offers a way
 * past rather than blocking the product behind a form.
 */
export const AuthPanel: React.FC<AuthPanelProps> = ({
  labels,
  error,
  onSignIn,
  onSignUp,
  onSkip,
}) => {
  const [mode, setMode] = useState<"in" | "up">("in");
  const [email, setEmail] = useState("");
  const [name, setName] = useState("");
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);

  const submit = async (event: React.FormEvent) => {
    event.preventDefault();
    if (busy) return;

    setBusy(true);
    try {
      if (mode === "in") {
        await onSignIn(email, password);
      } else {
        await onSignUp(email, name, password);
      }
    } catch {
      // The hook surfaces the message through `error`.
    } finally {
      setBusy(false);
    }
  };

  const canSubmit =
    email.trim() !== "" &&
    password !== "" &&
    (mode === "in" || name.trim() !== "");

  return (
    <div className="auth-panel">
      <form className="auth-panel__card" onSubmit={submit}>
        <Logo size={48} />
        <h1>{mode === "in" ? labels.signIn : labels.signUp}</h1>
        <p className="muted small">{labels.intro}</p>

        <label className="field">
          <span>{labels.email}</span>
          <input
            type="email"
            value={email}
            onChange={(event) => setEmail(event.target.value)}
            autoComplete="email"
            autoCapitalize="none"
            spellCheck={false}
            required
          />
        </label>

        {mode === "up" && (
          <label className="field">
            <span>{labels.displayName}</span>
            <input
              value={name}
              onChange={(event) => setName(event.target.value)}
              autoComplete="name"
              required
            />
          </label>
        )}

        <label className="field">
          <span>{labels.password}</span>
          <input
            type="password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            autoComplete={
              mode === "in" ? "current-password" : "new-password"
            }
            required
          />
        </label>

        {mode === "up" && <p className="muted small">{labels.passwordHint}</p>}

        <button
          type="submit"
          className="primary-button primary-button--buy"
          disabled={!canSubmit || busy}
        >
          {busy
            ? labels.working
            : mode === "in"
              ? labels.submitSignIn
              : labels.submitSignUp}
        </button>

        {error && <p className="feedback feedback--error">{error}</p>}

        <button
          type="button"
          className="link-button"
          onClick={() => setMode(mode === "in" ? "up" : "in")}
        >
          {mode === "in" ? labels.switchToSignUp : labels.switchToSignIn}
        </button>

        <hr className="auth-panel__divider" />

        <button type="button" className="secondary-button" onClick={onSkip}>
          {labels.skip}
        </button>
        <p className="muted small">{labels.skipHint}</p>
      </form>
    </div>
  );
};
