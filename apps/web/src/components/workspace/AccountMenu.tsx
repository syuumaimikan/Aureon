import React, { useEffect, useRef, useState } from "react";

export interface AccountMenuLabels {
  myPage: string;
  settings: string;
  signOut: string;
  signIn: string;
  signedInAs: string;
  menu: string;
}

interface Props {
  email: string | null;
  labels: AccountMenuLabels;
  onMyPage: () => void;
  onSettings: () => void;
  onSignOut: () => void;
  onSignIn: () => void;
}

/**
 * The initial shown in the avatar.
 *
 * An email is the only name this has, so the character before the `@` is the
 * best available. Uppercased because a lowercase glyph in a circle reads as a
 * rendering bug rather than a deliberate initial.
 */
function initial(email: string | null): string {
  const first = email?.trim()?.[0];
  return first ? first.toUpperCase() : "?";
}

export const AccountMenu: React.FC<Props> = ({
  email,
  labels,
  onMyPage,
  onSettings,
  onSignOut,
  onSignIn,
}) => {
  const [open, setOpen] = useState(false);
  const container = useRef<HTMLDivElement>(null);

  // A menu that stays open after a click elsewhere covers the price it is
  // sitting next to, which on this screen is the thing being watched.
  useEffect(() => {
    if (!open) return;

    const onPointerDown = (event: PointerEvent) => {
      if (!container.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };

    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const choose = (action: () => void) => () => {
    setOpen(false);
    action();
  };

  return (
    <div className="account-menu" ref={container}>
      <button
        type="button"
        className="account-menu__avatar"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={labels.menu}
        title={email ? `${labels.signedInAs} ${email}` : labels.signIn}
        onClick={() => setOpen((value) => !value)}
      >
        {initial(email)}
      </button>

      {open && (
        <div className="account-menu__sheet" role="menu">
          {email && <p className="account-menu__email">{email}</p>}

          {email ? (
            <>
              <button
                type="button"
                role="menuitem"
                className="account-menu__item"
                onClick={choose(onMyPage)}
              >
                {labels.myPage}
              </button>
              <button
                type="button"
                role="menuitem"
                className="account-menu__item"
                onClick={choose(onSettings)}
              >
                {labels.settings}
              </button>
              <button
                type="button"
                role="menuitem"
                className="account-menu__item account-menu__item--danger"
                onClick={choose(onSignOut)}
              >
                {labels.signOut}
              </button>
            </>
          ) : (
            <button
              type="button"
              role="menuitem"
              className="account-menu__item"
              onClick={choose(onSignIn)}
            >
              {labels.signIn}
            </button>
          )}
        </div>
      )}
    </div>
  );
};
