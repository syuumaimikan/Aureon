import React from "react";

interface NavigationProps {
  navItems: Record<string, string>;
  activeTab: string;
  onTabSelect: (key: string) => void;
}

export const Navigation: React.FC<NavigationProps> = ({
  navItems,
  activeTab,
  onTabSelect,
}) => {
  return (
    <nav
      className="app-nav"
      style={{
        display: "flex",
        gap: "0.5rem",
        padding: "0.75rem 2rem",
        borderBottom: "1px solid #1e293b",
        overflowX: "auto",
        backgroundColor: "#090d16",
      }}
    >
      {Object.entries(navItems).map(([key, label]) => {
        const isActive = activeTab === key;
        return (
          <button
            key={key}
            onClick={() => onTabSelect(key)}
            style={{
              background: isActive ? "#1e293b" : "transparent",
              color: isActive ? "#60a5fa" : "#94a3b8",
              border: "none",
              padding: "0.5rem 1rem",
              borderRadius: "6px",
              fontWeight: isActive ? 600 : 400,
              cursor: "pointer",
              whiteSpace: "nowrap",
              transition: "all 0.2s",
            }}
          >
            {label}
          </button>
        );
      })}
    </nav>
  );
};
