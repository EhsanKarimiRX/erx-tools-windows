import type { ReactNode } from "react";

interface CollapsibleProps {
  open: boolean;
  children: ReactNode;
  id?: string;
  notice?: boolean;
}

/** Keep the content in place during collapse so it can animate out. */
export default function Collapsible({ open, children, id, notice }: CollapsibleProps) {
  return (
    <div
      id={id}
      className={notice ? "sm-collapse sm-collapse-notice" : "sm-collapse"}
      data-open={open}
      inert={!open}
    >
      <div>{children}</div>
    </div>
  );
}
