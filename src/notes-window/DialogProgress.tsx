export default function DialogProgress({ children }: { children: string }) {
  return (
    <>
      <p className="nw-status" role="status">{children}</p>
      <div className="nw-progress" aria-hidden="true">
        <span />
      </div>
    </>
  );
}
