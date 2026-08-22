import React, { createContext, useContext, useState, ReactNode, useEffect } from 'react';

interface AuthContextType {
  apiKey: string | null;
  isAuthenticated: boolean;
  login: (apiKey: string) => void;
  logout: () => void;
  loading: boolean;
}

const AuthContext = createContext<AuthContextType | null>(null);

export const AuthProvider: React.FC<{ children: ReactNode }> = ({ children }) => {
  const [apiKey, setApiKey] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  // Load API key from localStorage on mount
  useEffect(() => {
    const stored = localStorage.getItem('aureon_api_key');
    if (stored) {
      setApiKey(stored);
    }
    setLoading(false);
  }, []);

  const login = (key: string) => {
    setApiKey(key);
    localStorage.setItem('aureon_api_key', key);
  };

  const logout = () => {
    setApiKey(null);
    localStorage.removeItem('aureon_api_key');
  };

  return (
    <AuthContext.Provider
      value={{
        apiKey,
        isAuthenticated: !!apiKey,
        login,
        logout,
        loading,
      }}
    >
      {children}
    </AuthContext.Provider>
  );
};

export const useAuth = (): AuthContextType => {
  const context = useContext(AuthContext);
  if (!context) {
    throw new Error('useAuth must be used within AuthProvider');
  }
  return context;
};