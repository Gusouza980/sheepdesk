import { ReactNode } from "react";

/** Uma tela que ainda não tem nada: para que ela serve e por onde começar. */
export default function Empty({ icon, title, text, children }: { icon: ReactNode; title: string; text: ReactNode; children?: ReactNode }) {
  return (
    <div className="empty">
      <span className="empty-icon" aria-hidden="true">{icon}</span>
      <h2>{title}</h2>
      <p className="muted">{text}</p>
      {children && <div className="row center">{children}</div>}
    </div>
  );
}
