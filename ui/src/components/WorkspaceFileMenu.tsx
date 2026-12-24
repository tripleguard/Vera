import { tr } from "../services/i18n";
import { useEffect, useId, useLayoutEffect, useRef, useState, type FormEvent } from 'react';
import { FilePlus2 } from 'lucide-react';

export type WorkspaceFileTarget = {
    root: string;
    directory: string;
};

export type WorkspaceFileMenuPosition = WorkspaceFileTarget & {
    x: number;
    y: number;
    anchor: HTMLElement;
};

export function WorkspaceFileMenu({ position, onCreate, onClose }: {
    position: WorkspaceFileMenuPosition;
    onCreate: () => void;
    onClose: () => void;
}) {
    const menu = useRef<HTMLDivElement>(null);

    useLayoutEffect(() => {
        const element = menu.current;
        if (!element) return;
        const { width, height } = element.getBoundingClientRect();
        element.style.left = `${Math.max(8, Math.min(position.x, window.innerWidth - width - 8))}px`;
        element.style.top = `${Math.max(8, Math.min(position.y, window.innerHeight - height - 8))}px`;
        element.querySelector('button')?.focus({ preventScroll: true });
    }, [position]);

    useEffect(() => {
        const dismissOutside = (event: PointerEvent) => {
            if (event.target instanceof Node && !menu.current?.contains(event.target)) onClose();
        };
        document.addEventListener('pointerdown', dismissOutside, true);
        window.addEventListener('resize', onClose);
        return () => {
            document.removeEventListener('pointerdown', dismissOutside, true);
            window.removeEventListener('resize', onClose);
        };
    }, [onClose]);

    return (
        <div ref={menu} className="workspace-file-context-menu" role="menu" aria-label={tr("Действия с файлами")}
            onContextMenu={event => { event.preventDefault(); event.stopPropagation(); }}
            onKeyDown={event => {
                if (event.key === 'Escape') {
                    event.preventDefault();
                    event.stopPropagation();
                    onClose();
                    position.anchor.focus({ preventScroll: true });
                } else if (event.key === 'Tab') {
                    onClose();
                }
            }}>
            <button type="button" role="menuitem" onClick={onCreate}>
                <FilePlus2 size={15} />
                {tr("Создать файл")}
            </button>
        </div>
    );
}

export function WorkspaceFileNameDialog({ target, onCreate, onClose }: {
    target: WorkspaceFileTarget;
    onCreate: (name: string) => Promise<void>;
    onClose: () => void;
}) {
    const dialog = useRef<HTMLDialogElement>(null);
    const input = useRef<HTMLInputElement>(null);
    const titleId = useId();
    const inputId = useId();
    const [name, setName] = useState(tr("Новый файл.txt"));
    const [error, setError] = useState('');
    const [busy, setBusy] = useState(false);
    const submitting = useRef(false);

    useLayoutEffect(() => {
        const element = dialog.current;
        element?.showModal();
        input.current?.select();
        return () => element?.close();
    }, []);

    const submit = async (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        if (submitting.current) return;
        submitting.current = true;
        setBusy(true);
        setError('');
        try {
            await onCreate(name);
            onClose();
        } catch (reason) {
            setError(typeof reason === 'string' ? reason : reason instanceof Error ? reason.message : tr("Не удалось создать файл."));
        } finally {
            submitting.current = false;
            setBusy(false);
        }
    };

    return (
        <dialog ref={dialog} className="workspace-file-name-dialog" aria-labelledby={titleId}
            onCancel={event => { event.preventDefault(); if (!submitting.current) onClose(); }}
            onKeyDown={event => {
                if (event.key === 'Escape') {
                    event.preventDefault();
                    event.stopPropagation();
                    if (!submitting.current) onClose();
                }
            }}>
            <form onSubmit={submit}>
                <h2 id={titleId}>{tr("Новый файл")}</h2>
                <p className="workspace-file-target" title={target.directory}>{target.directory}</p>
                <label htmlFor={inputId}>{tr("Имя файла")}</label>
                <input ref={input} id={inputId} value={name} onChange={event => { setName(event.target.value); setError(''); }}
                    required maxLength={255} readOnly={busy} aria-invalid={!!error} autoFocus />
                {error && <p className="workspace-file-error" role="alert">{error}</p>}
                <div className="workspace-file-dialog-actions">
                    <button type="button" onClick={onClose} disabled={busy}>{tr("Отмена")}</button>
                    <button type="submit" disabled={busy}>{tr("Создать")}</button>
                </div>
            </form>
        </dialog>
    );
}
