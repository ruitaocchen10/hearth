import type { ReactNode } from "react";

export function ComingSoon({ title, children }: { title: string; children: ReactNode }) {
  return (
    <main className="page">
      <header className="topbar">
        <span>{title}</span>
      </header>
      <article className="doc">
        <h1 className="doc__title">{title}</h1>
        <p className="muted">{children}</p>
      </article>
    </main>
  );
}
