import type { ReactNode } from 'react';

export function PreferenceGroup({ title, description, id, children }: { title: string; description?: string; id?: string; children: ReactNode }) {
    return <section className="settings-page-section" id={id}>
        <div className="settings-group-heading"><h3>{title}</h3>{description && <p>{description}</p>}</div>
        <div className="settings-page-card">{children}</div>
    </section>;
}

export function PreferenceRow({ label, description, children, id, stack = false }: {
    label: string; description?: string; children: ReactNode; id?: string; stack?: boolean;
}) {
    return <div id={id} className={`settings-row${stack ? ' settings-row-stack' : ''}`}>
        <div className="settings-row-copy"><strong>{label}</strong>{description && <small>{description}</small>}</div>
        <div className="settings-row-control">{children}</div>
    </div>;
}
