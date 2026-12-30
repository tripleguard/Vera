import { tr } from "../services/i18n";
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { SessionSidebar } from './SessionSidebar';
import {
  deleteSession,
  listSessions, listSessionPage, type SessionCursor,
  updateSession,
  type SessionRecord,
} from '../services/sessionService';
import {
  ACTIVE_SESSION_EVENT,
  SESSIONS_REV_EVENT,
  SESSION_DELETED_EVENT,
  bumpSessionsRevision,
  readActiveSessionId,
  writeActiveSessionId,
} from '../services/sessionSync';

type AuthFetch = (url: RequestInfo, options?: RequestInit) => Promise<Response>;

const EMPTY_WORKING_SESSION_IDS = new Set<string>();

interface SessionPanelWindowProps {
  visible: boolean;
  onHide: () => void;
  navigate?: (action: () => void) => void;
  onSchedule: () => void;
  onSettings: () => void;
  settingsDisabled: boolean;
  onTitle: (value: { id: string; title: string }) => void;
  veraFetch: AuthFetch;
  onSkills?: () => void;
  onProjects: () => void;
  onNotes: () => void;
  onSessionOpen: () => void;
  activeSection: 'skills' | 'projects' | 'notes' | null;
}

export function SessionPanelWindow({
  visible, veraFetch,
  navigate = action => action(), onHide, onSchedule, onSettings, settingsDisabled, onTitle,
  onSkills,
  onProjects,
  onNotes,
  onSessionOpen,
  activeSection,
}: SessionPanelWindowProps) {
  const [sessions, setSessions] = useState<SessionRecord[]>([]);
  const [activeSessionId, setActiveSessionId] = useState<string | null>(() => readActiveSessionId());
  const [archiveMode, setArchiveMode] = useState(false);
  const [query, setQuery] = useState('');
  const [pages, setPages] = useState<SessionCursor[]>([]);
  const [nextPage, setNextPage] = useState<SessionCursor>();
  const [status, setStatus] = useState<'loading' | 'ready' | 'error'>('loading');
  const cursor = pages[pages.length - 1];
  const [deleteCandidate, setDeleteCandidate] = useState<SessionRecord | null>(null);
  const [deletePending, setDeletePending] = useState(false);
  const shell = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => { if (shell.current) shell.current.inert = !visible; }, [visible]);
  useLayoutEffect(() => {
    if (!visible) return;
    let disposed = false;
    let running = false;
    let dirty = false;
    let timer: number | undefined;
    const schedule = (delay: number) => {
      window.clearTimeout(timer);
      if (!disposed && !running && document.visibilityState !== 'hidden')
        timer = window.setTimeout(refresh, delay);
    };
    const refresh = async () => {
      if (disposed || running || document.visibilityState === 'hidden') return;
      running = true;
      dirty = false;
      try {
        const next = await listSessionPage(veraFetch, archiveMode, query, cursor);
        if (!disposed && !dirty) {
          if (cursor && !next.sessions.length) {
            setPages(current => current.slice(0, -1));
            return;
          }
          setSessions(next.sessions);
          setNextPage(next.next);
          setStatus('ready');
        }
      } catch (error) {
        if (!disposed && !dirty) setStatus('error');
      } finally {
        running = false;
        if (!disposed) schedule(dirty ? 120 : 60000);
      }
    };
    const scheduleRefresh = () => {
      dirty = true;
      schedule(120);
    };

    setSessions([]);
    setNextPage(undefined);
    setStatus('loading');
    setActiveSessionId(readActiveSessionId());
    if (query.trim() && !cursor) schedule(180);
    else void refresh();
    window.addEventListener('focus', scheduleRefresh);
    document.addEventListener('visibilitychange', scheduleRefresh);

    const onStorage = (event: StorageEvent) => {
      if (event.key === 'vera_active_session_id') {
        setActiveSessionId(readActiveSessionId());
      }
      if (event.key === 'vera_sessions_revision') {
        scheduleRefresh();
      }
    };
    const onActiveSession = () => setActiveSessionId(readActiveSessionId());

    window.addEventListener('storage', onStorage);
    window.addEventListener(ACTIVE_SESSION_EVENT, onActiveSession);
    window.addEventListener(SESSIONS_REV_EVENT, scheduleRefresh);
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      window.removeEventListener('focus', scheduleRefresh);
      document.removeEventListener('visibilitychange', scheduleRefresh);
      window.removeEventListener('storage', onStorage);
      window.removeEventListener(ACTIVE_SESSION_EVENT, onActiveSession);
      window.removeEventListener(SESSIONS_REV_EVENT, scheduleRefresh);
    };
  }, [visible, veraFetch, archiveMode, query, cursor]);

  useEffect(() => {
    const current = sessions.find(item => item.id === activeSessionId);
    if (!archiveMode && current) onTitle({ id: current.id, title: current.title });
  }, [activeSessionId, archiveMode, sessions, onTitle]);

  const replaceActive = async (id: string) => {
    if (readActiveSessionId() !== id) return;
    const remaining = await listSessions(veraFetch, false);
    if (readActiveSessionId() === id) writeActiveSessionId(remaining[0]?.id || null);
  };

  const handleSelect = async (sessionId: string) => {
    const selected = sessions.find(item => item.id === sessionId);
    if (selected) onTitle({ id: sessionId, title: selected.title });
    onSessionOpen();
    setActiveSessionId(sessionId);
    writeActiveSessionId(sessionId);
    bumpSessionsRevision();
  };

  const handleNew = () => {
    onSessionOpen();
    setArchiveMode(false);
    setQuery('');
    setPages([]);
    setActiveSessionId(null);
    writeActiveSessionId(null);
  };

  const handlePatch = async (
    session: SessionRecord,
    patch: Partial<Pick<SessionRecord, 'title' | 'archived' | 'pinned'>>,
  ) => {
    await updateSession(veraFetch, session.id, patch);
    bumpSessionsRevision();
  };

  const handleArchive = async (session: SessionRecord) => {
    await handlePatch(session, { archived: !archiveMode });
    if (!archiveMode) await replaceActive(session.id);
  };

  const handleDelete = async (session: SessionRecord) => {
    setDeletePending(true);
    try {
      await deleteSession(veraFetch, session.id);
      window.dispatchEvent(new CustomEvent(SESSION_DELETED_EVENT, { detail: session.id }));
      bumpSessionsRevision();
      setDeleteCandidate(null);
      await replaceActive(session.id);
    } finally {
      setDeletePending(false);
    }
  };

  return (
    <div ref={shell} id="sessions-drawer" className="session-window-shell" data-open={visible} aria-hidden={!visible} onKeyDown={event => {
      if (event.key === 'Escape' && window.innerWidth <= 820 && !event.defaultPrevented) onHide();
    }}>
      <SessionSidebar
        onHide={onHide} onSchedule={onSchedule} onSettings={onSettings} settingsDisabled={settingsDisabled}
        sessions={sessions}
        activeSessionId={activeSessionId}
        workingSessionIds={EMPTY_WORKING_SESSION_IDS}
        onSelect={sessionId => navigate(() => { void handleSelect(sessionId); })}
        onNew={() => navigate(handleNew)}
        onRename={session => {
          const next = window.prompt(tr("Название сессии"), session.title)?.trim();
          if (next && next !== session.title) {
            void handlePatch(session, { title: next });
          }
        }}
        onPin={session => { void handlePatch(session, { pinned: !session.pinned }); }}
        onArchive={session => { void handleArchive(session); }}
        onDelete={setDeleteCandidate}
        archiveMode={archiveMode}
        onArchiveModeChange={mode => { setPages([]); setArchiveMode(mode); }}
        query={query}
        setQuery={text => { setPages([]); setQuery(text); }}
        status={status}
        previous={cursor && (() => setPages(current => current.slice(0,-1)))}
        next={nextPage && (() => setPages(current => [...current, nextPage]))}
        onSkills={onSkills && (() => navigate(onSkills))}
        onProjects={() => navigate(onProjects)}
        onNotes={() => navigate(onNotes)}
        activeSection={activeSection}
      />
      {deleteCandidate && (
        <div
          className="session-delete-confirm-overlay no-drag-region"
          role="presentation"
          onMouseDown={event => {
            if (event.target === event.currentTarget && !deletePending) {
              setDeleteCandidate(null);
            }
          }}
        >
          <div
            className="session-delete-confirm"
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="session-delete-confirm-title"
            aria-describedby="session-delete-confirm-description"
          >
            <strong id="session-delete-confirm-title">{tr("Удалить сессию?")}</strong>
            <p id="session-delete-confirm-description">
              «{deleteCandidate.title}{tr("» будет удалена без возможности восстановления.")}
            </p>
            <div className="session-delete-confirm-actions">
              <button
                type="button"
                autoFocus
                disabled={deletePending}
                onClick={() => setDeleteCandidate(null)}
              >
                {tr("Отмена")}
              </button>
              <button
                type="button"
                className="danger"
                disabled={deletePending}
                onClick={() => { void handleDelete(deleteCandidate); }}
              >
                {deletePending ? tr("Удаление...") : tr("Удалить")}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
