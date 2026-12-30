import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { tr } from '../services/i18n';

export type WorkspaceEntry = { name: string; path: string; isDirectory: boolean; size: number };
type Page = { entries: WorkspaceEntry[]; previous: boolean; next: boolean; skipped: number };
type Pages = Record<string, Page>;
type Direction = 'next' | 'previous' | 'created';
const descendant = (path: string, parent: string) => path.startsWith(parent.endsWith('\\') ? parent : parent + '\\');

function withoutBranch(pages: Pages, parent: string) {
    return Object.fromEntries(Object.entries(pages).filter(([path]) => path !== parent && !descendant(path, parent)));
}

export function useDirectoryPages(root: string, setError: (message: string) => void) {
    const [pages, setPages] = useState<Pages>({});
    const [loadingPaths, setLoading] = useState(new Set<string>());
    const requests = useRef(new Map<string, symbol>());
    const load = useCallback(async (path: string, edge?: WorkspaceEntry, direction?: Direction) => {
        if (!path || !window.veraDesktop) return;
        const token = Symbol();
        const active = requests.current;
        active.set(path, token);
        setError('');
        setLoading(new Set(active.keys()));
        const fetchPage = (boundary?: WorkspaceEntry) => window.veraDesktop!.invoke<Page>('workspace-directory-page', {
            path, boundary: boundary && [boundary.isDirectory, boundary.name],
            previous: direction === 'previous' && !!boundary, inclusive: direction === 'created',
        });
        try {
            let page = await fetchPage(direction === 'created' ? undefined : edge);
            if (active.get(path) !== token) return;
            if (edge && direction === 'created' && !page.entries.some(item => item.path === edge.path)) {
                page = await fetchPage(edge);
            } else if (edge && !page.entries.length) page = await fetchPage();
            if (active.get(path) !== token) return;
            for (const key of active.keys()) if (descendant(key, path)) active.delete(key);
            setPages(current => {
                let next = withoutBranch(current, path);
                // Keep ancestors navigable while limiting cached sibling branches.
                while (Object.keys(next).length >= 9) {
                    const oldest = Object.keys(next).find(key => !descendant(path, key) && key !== root);
                    if (!oldest) break;
                    next = withoutBranch(next, oldest);
                }
                return { ...next, [path]: page };
            });
        } catch (error) {
            if (active.get(path) !== token) return;
            if (direction === 'created' && edge) {
                setPages(current => ({ ...current, [path]: { entries: [edge], previous: false, next: false, skipped: 0 } }));
                setError(tr("Файл создан. Не удалось обновить содержимое папки."));
            } else setError(error instanceof Error ? error.message : tr("Не удалось прочитать папку"));
        } finally {
            if (active.get(path) === token) {
                active.delete(path);
                setLoading(new Set(active.keys()));
            }
        }
    }, [root, setError]);

    useLayoutEffect(() => {
        const active = requests.current;
        setPages({});
        setLoading(new Set());
        const refresh = () => { if (root) void load(root); };
        refresh();
        window.addEventListener('vera-workspace-files-changed', refresh);
        return () => {
            active.clear();
            window.removeEventListener('vera-workspace-files-changed', refresh);
        };
    }, [root, load]);

    const toggleDirectory = ({ path }: WorkspaceEntry) => {
        if (!pages[path] && !loadingPaths.has(path)) {
            void load(path);
            return;
        }
        for (const key of requests.current.keys()) {
            if (key === path || descendant(key, path)) requests.current.delete(key);
        }
        setLoading(new Set(requests.current.keys()));
        setPages(current => withoutBranch(current, path));
    };
    const pager = (path: string) => {
        const page = pages[path];
        if (!page || !(page.previous || page.next || page.skipped)) return null;
        return <div className="flex items-center gap-2 px-3 py-1 text-xs">
            {page.previous && <button className="workspace-page-prev underline" disabled={loadingPaths.has(path)}
                onClick={() => void load(path, page.entries[0], 'previous')}>{tr("Назад", "Previous")}</button>}
            {page.next && <button className="workspace-page-next underline" disabled={loadingPaths.has(path)}
                onClick={() => void load(path, page.entries[page.entries.length - 1], 'next')}>{tr("Далее", "Next")}</button>}
            {!!page.skipped && <span role="status">{tr("Пропущено", "Skipped")} {page.skipped}</span>}
        </div>;
    };
    return { pages, loadingPaths, toggleDirectory, pager, load };
}
