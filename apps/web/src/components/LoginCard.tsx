import React, { useState } from 'react';
import { useAuth } from './AuthContext';
import { LoadingSpinner } from './LoadingSpinner';

export const LoginCard: React.FC = () => {
  const { login } = useAuth();
  const [apiKey, setApiKey] = useState('');
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setLoading(true);

    try {
      if (!apiKey.trim()) {
        throw new Error('API Key is required');
      }

      // Optional: Validate API key by making a health check
      const response = await fetch('/api/health', {
        headers: {
          'Authorization': `Bearer ${apiKey}`,
        },
      });

      if (!response.ok) {
        throw new Error('Invalid API Key');
      }

      login(apiKey);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Authentication failed');
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="flex h-screen items-center justify-center bg-gradient-to-br from-slate-950 to-slate-900">
      <div className="w-full max-w-md rounded-lg border border-slate-700 bg-slate-900 p-8 shadow-2xl">
        <div className="mb-6 text-center">
          <h1 className="text-3xl font-bold text-slate-100">Aureon</h1>
          <p className="mt-2 text-sm text-slate-400">
            Financial Intelligence Platform
          </p>
        </div>

        <form onSubmit={handleSubmit} className="space-y-4">
          <div>
            <label className="block text-sm font-medium text-slate-300">
              API Key
            </label>
            <input
              type="password"
              value={apiKey}
              onChange={(e) => setApiKey(e.target.value)}
              placeholder="Enter your API key"
              disabled={loading}
              className="input mt-1"
            />
            <p className="mt-1 text-xs text-slate-500">
              Get your API key from environment variable or server config
            </p>
          </div>

          {error && (
            <div className="rounded bg-red-900/20 p-3 text-sm text-red-200">
              {error}
            </div>
          )}

          <button
            type="submit"
            disabled={loading || !apiKey.trim()}
            className="btn btn-primary btn-medium w-full"
          >
            {loading ? (
              <>
                <span className="mr-2">
                  <LoadingSpinner size="small" />
                </span>
                Authenticating...
              </>
            ) : (
              'Sign In'
            )}
          </button>
        </form>

        <div className="mt-6 border-t border-slate-700 pt-4">
          <p className="text-center text-xs text-slate-400">
            This is a secure financial analysis platform.
            <br />
            Always use HTTPS in production.
          </p>
        </div>
      </div>
    </div>
  );
};