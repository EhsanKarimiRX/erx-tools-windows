import type { ReactNode } from "react";

export default function NotesReveal({ children, open }: {
  children: ReactNode;
  open?: boolean;
}) {
  return (
    <div className="nw-reveal" data-open={open} inert={open === false}>
      <div>{children}</div>
    </div>
  );
}
