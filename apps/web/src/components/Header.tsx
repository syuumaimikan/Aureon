import React from "react";
import { SupportedLanguage } from "../i18n";

interface HeaderProps {
  language: SupportedLanguage;
  onLanguageChange: (lang: SupportedLanguage) => void;
  brand: string;
  tagline: string;
}

export const Header: React.FC<HeaderProps> = ({
  language,
  onLanguageChange,
  brand,
  tagline,
}) => {
  return (
    <header
      className="app-header"
      style={{
        display: "flex",
        justifyContent: "space-between",
        alignItems: "center",
        padding: "1rem 2rem",
        borderBottom: "1px solid #1e293b",
        backgroundColor: "#0b0f19",
      }}
    >
      <div>
        <div style={{ display: "flex", alignItems: "center", gap: "0.75rem" }}>
          <div
            style={{
              width: "12px",
              height: "12px",
              borderRadius: "50%",
              backgroundColor: "#3b82f6",
              boxShadow: "0 0 10px #3b82f6",
            }}
          />
          <h1
            style={{
              fontSize: "1.5rem",
              fontWeight: 700,
              letterSpacing: "-0.025em",
            }}
          >
            {brand}
          </h1>
        </div>
        <p style={{ fontSize: "0.8rem", color: "#94a3b8", marginTop: "2px" }}>
          {tagline}
        </p>
      </div>
      <div>
        <select
          value={language}
          onChange={(e) =>
            onLanguageChange(e.target.value as SupportedLanguage)
          }
          style={{
            background: "#1e293b",
            color: "#f8fafc",
            border: "1px solid #334155",
            padding: "0.4rem 0.8rem",
            borderRadius: "6px",
            cursor: "pointer",
          }}
        >
          <option value="en">English (EN)</option>
          <option value="ja">日本語 (JA)</option>
        </select>
      </div>
    </header>
  );
};
