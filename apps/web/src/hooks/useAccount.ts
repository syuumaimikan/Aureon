import { useCallback, useEffect, useState } from "react";

import {
  Account,
  AccountApiError,
  InstrumentRef,
  addFavorite as apiAddFavorite,
  addToWatchlist as apiAddToWatchlist,
  login as apiLogin,
  logout as apiLogout,
  me as apiMe,
  register as apiRegister,
  removeFavorite as apiRemoveFavorite,
  removeFromWatchlist as apiRemoveFromWatchlist,
  storedToken,
} from "../services/account";

export interface AccountState {
  account: Account | null;
  /** True until the stored token has been checked. */
  loading: boolean;
  error: string | null;
  signIn: (email: string, password: string) => Promise<void>;
  signUp: (email: string, name: string, password: string) => Promise<void>;
  signOut: () => Promise<void>;
  refresh: () => Promise<void>;
  toggleFavorite: (instrument: InstrumentRef) => Promise<void>;
  toggleWatchlist: (instrument: InstrumentRef) => Promise<void>;
  isFavorite: (instrument: InstrumentRef) => boolean;
  isWatched: (instrument: InstrumentRef) => boolean;
}

/**
 * Two references point at the same instrument when the symbol and asset class
 * match. A reference without an exchange matches one with it, mirroring the
 * server's rule, so a symbol starred from search does not appear unstarred
 * when opened from the catalog.
 */
function sameInstrument(left: InstrumentRef, right: InstrumentRef): boolean {
  if (left.symbol.toUpperCase() !== right.symbol.toUpperCase()) return false;
  if (left.asset_class.toLowerCase() !== right.asset_class.toLowerCase()) {
    return false;
  }
  if (!left.exchange || !right.exchange) return true;
  return left.exchange.toUpperCase() === right.exchange.toUpperCase();
}

/** Signed-in account, and the operations that change it. */
export function useAccount(): AccountState {
  const [account, setAccount] = useState<Account | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  // Restore a stored session on load, so a refresh does not sign the user out.
  useEffect(() => {
    let cancelled = false;

    if (!storedToken()) {
      setLoading(false);
      return;
    }

    apiMe()
      .then((value) => {
        if (!cancelled) setAccount(value);
      })
      .catch(() => {
        // A stale token is not an error worth showing: the request layer has
        // already cleared it, and the sign-in screen is the right outcome.
        if (!cancelled) setAccount(null);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, []);

  const describe = (caught: unknown): string =>
    caught instanceof AccountApiError ? caught.message : String(caught);

  const signIn = useCallback(async (email: string, password: string) => {
    setError(null);
    try {
      setAccount((await apiLogin(email, password)).account);
    } catch (caught) {
      setError(describe(caught));
      throw caught;
    }
  }, []);

  const signUp = useCallback(
    async (email: string, name: string, password: string) => {
      setError(null);
      try {
        setAccount((await apiRegister(email, name, password)).account);
      } catch (caught) {
        setError(describe(caught));
        throw caught;
      }
    },
    [],
  );

  const signOut = useCallback(async () => {
    await apiLogout();
    setAccount(null);
  }, []);

  const refresh = useCallback(async () => {
    if (!storedToken()) {
      setAccount(null);
      return;
    }
    try {
      setAccount(await apiMe());
    } catch {
      setAccount(null);
    }
  }, []);

  const isFavorite = useCallback(
    (instrument: InstrumentRef) =>
      (account?.favorites ?? []).some((entry) =>
        sameInstrument(entry, instrument),
      ),
    [account],
  );

  const isWatched = useCallback(
    (instrument: InstrumentRef) =>
      (account?.ai_watchlist ?? []).some((entry) =>
        sameInstrument(entry, instrument),
      ),
    [account],
  );

  const toggleFavorite = useCallback(
    async (instrument: InstrumentRef) => {
      if (!account) return;
      setError(null);
      try {
        const lists = isFavorite(instrument)
          ? await apiRemoveFavorite(instrument)
          : await apiAddFavorite(instrument);
        setAccount({ ...account, favorites: lists.favorites });
      } catch (caught) {
        setError(describe(caught));
      }
    },
    [account, isFavorite],
  );

  const toggleWatchlist = useCallback(
    async (instrument: InstrumentRef) => {
      if (!account) return;
      setError(null);
      try {
        const lists = isWatched(instrument)
          ? await apiRemoveFromWatchlist(instrument)
          : await apiAddToWatchlist(instrument);
        setAccount({ ...account, ai_watchlist: lists.ai_watchlist });
      } catch (caught) {
        // The watchlist limit surfaces here, and the message explains how to
        // raise it — worth showing rather than swallowing.
        setError(describe(caught));
      }
    },
    [account, isWatched],
  );

  return {
    account,
    loading,
    error,
    signIn,
    signUp,
    signOut,
    refresh,
    toggleFavorite,
    toggleWatchlist,
    isFavorite,
    isWatched,
  };
}
