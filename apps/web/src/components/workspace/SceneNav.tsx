import React from "react";

/**
 * The top-level screens.
 *
 * Demo and live are separate scenes rather than a toggle on one screen. They
 * show the same chart, but they must never show the same balance: a user who
 * glances at a position and cannot tell in a half-second whether it is real
 * money is one misread away from a costly mistake. Separate scenes, separate
 * colour, separate everything below the chart.
 */
export type Scene = "demo" | "live" | "news" | "community" | "mypage";

/** Scenes reachable from the top bar. `mypage` is reached from the avatar. */
export const NAV_SCENES: Scene[] = ["demo", "live", "news", "community"];

export interface SceneNavLabels {
  demo: string;
  live: string;
  news: string;
  community: string;
  mypage: string;
}

interface Props {
  scene: Scene;
  labels: SceneNavLabels;
  onChange: (scene: Scene) => void;
}

export const SceneNav: React.FC<Props> = ({ scene, labels, onChange }) => (
  <nav className="scene-nav" aria-label={labels.demo}>
    {NAV_SCENES.map((entry) => (
      <button
        key={entry}
        type="button"
        className={`scene-nav__item scene-nav__item--${entry} ${
          scene === entry ? "is-active" : ""
        }`}
        aria-current={scene === entry ? "page" : undefined}
        onClick={() => onChange(entry)}
      >
        {labels[entry]}
      </button>
    ))}
  </nav>
);
