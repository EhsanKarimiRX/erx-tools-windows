import NotesReveal from "./NotesReveal";

export default function DialogProgress({ children }: { children: string }) {
  return (
    <NotesReveal>
      <div className="nw-dialog-progress">
        <p className="nw-status" role="status">{children}</p>
        <div className="nw-progress" aria-hidden="true">
          <span />
        </div>
      </div>
    </NotesReveal>
  );
}
