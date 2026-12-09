import { LEVEL_MEANINGS } from "./api.ts";

/** A concept's level as five segments, filled up to the level. */
export function LevelBar({ level, target }: { level: number; target?: number }) {
  return (
    <span className="level-bar" title={`Level ${level}: ${LEVEL_MEANINGS[level]}`}>
      {[1, 2, 3, 4, 5].map((step) => (
        <span
          key={step}
          className={["segment", step <= level && "filled", step === target && "target"].filter(Boolean).join(" ")}
        />
      ))}
    </span>
  );
}
