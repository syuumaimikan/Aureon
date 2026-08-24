import React from "react";

interface LogoProps {
  /** Rendered height in pixels; the mark is square. */
  size?: number;
  /** Show the "AUREON" wordmark beside the mark. */
  withWordmark?: boolean;
  className?: string;
}

/**
 * The Aureon mark.
 *
 * Inline rather than an `<img>` so it inherits the page's colour tokens and
 * stays crisp at any size. The shape is the product in miniature: the solid
 * path is realised price, the dot is now, and the translucent wedge is the
 * forecast widening with uncertainty.
 *
 * The gradient id is suffixed per instance because two inlined SVGs sharing an
 * id would make the second one reference the first one's gradient.
 */
export const Logo: React.FC<LogoProps> = ({
  size = 28,
  withWordmark = false,
  className,
}) => {
  const gradientId = React.useId();

  return (
    <span
      className={`logo ${className ?? ""}`}
      style={{ display: "inline-flex", alignItems: "center", gap: 10 }}
    >
      <svg
        width={size}
        height={size}
        viewBox="0 0 64 64"
        role="img"
        aria-label="Aureon"
        style={{ display: "block", flexShrink: 0 }}
      >
        <defs>
          <linearGradient id={gradientId} x1="0" y1="1" x2="1" y2="0">
            <stop offset="0%" stopColor="#c88a06" />
            <stop offset="55%" stopColor="#f0b90b" />
            <stop offset="100%" stopColor="#ffd75e" />
          </linearGradient>
        </defs>

        <rect width="64" height="64" rx="14" fill="#0b1017" />
        <path
          d="M45 20 L57 7 L57 35 Z"
          fill={`url(#${gradientId})`}
          opacity="0.26"
        />
        <path
          d="M45 20 L57 21"
          stroke={`url(#${gradientId})`}
          strokeWidth="2"
          strokeLinecap="round"
          strokeDasharray="3 4"
          opacity="0.85"
        />
        <path
          d="M12 45 L25 31 L33 38 L45 20"
          fill="none"
          stroke={`url(#${gradientId})`}
          strokeWidth="5"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <circle cx="45" cy="20" r="4.2" fill="#0b1017" />
        <circle cx="45" cy="20" r="3" fill={`url(#${gradientId})`} />
      </svg>

      {withWordmark && <span className="logo__wordmark">AUREON</span>}
    </span>
  );
};
