import type { ReactNode } from "react";

export default function Reveal({ children }: { children: ReactNode }) {
  return (
    <div className="vt-reveal">
      <div>{children}</div>
    </div>
  );
}
