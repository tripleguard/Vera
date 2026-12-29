import { tr } from "../services/i18n";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { SessionSidebar } from './SessionSidebar';
import {
  deleteSession,
  listSessions,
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
  const [deleteCandidate, setDeleteCandidate] = useState<SessionRecord | null>(null);
  const [deletePending, setDeletePending] = useState(false);
  const shell = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => { if (shell.current) shell.current.inert = !visible; }, [visible]);
  const mountedRef = useRef(true);
  const refreshTimerRef = useRef<number | null>(null);

  const refresh = useCallback(async () => {
    try {
      const next = await listSessions(veraFetch, archiveMode);
      if (!mountedRef.current) return;
      setSessions(next);
    } catch (error) {
      console.error('Failed to refresh sessions panel', error);
    }
  }, [archiveMode, veraFetch]);

  const scheduleRefresh = useCallback(() => {
    if (refreshTimerRef.current != null) return;
    refreshTimerRef.current = window.setTimeout(() => {
      refreshTimerRef.current = null;
      void refresh();
    }, 120);
  }, [refresh]);

  useEffect(() => {
    if (!visible) return;
    mountedRef.current = true;
    setActiveSessionId(readActiveSessionId());
    void refresh();
    const intervalId = window.setInterval(() => {
      if (document.visibilityState !== 'hidden') {
        void refresh();
      }
    }, 10000);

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
      mountedRef.current = false;
      window.clearInterval(intervalId);
      if (refreshTimerRef.current != null) {
        window.clearTimeout(refreshTimerRef.current);
        refreshTimerRef.current = null;
      }
      window.removeEventListener('storage', onStorage);
      window.removeEventListener(ACTIVE_SESSION_EVENT, onActiveSession);
      window.removeEventListener(SESSIONS_REV_EVENT, scheduleRefresh);
    };
  }, [visible, refresh, scheduleRefresh]);

  useEffect(() => {
    const current = sessions.find(item => item.id === activeSessionId);
    if (!archiveMode && current) onTitle({ id: current.id, title: current.title });
  }, [activeSessionId, archiveMode, sessions, onTitle]);

  const syncSessions = async () => {
    const next = await listSessions(veraFetch, archiveMode);
    setSessions(next);
    bumpSessionsRevision();
    return next;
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
    setActiveSessionId(null);
    writeActiveSessionId(null);
  };

  const handlePatch = async (
    session: SessionRecord,
    patch: Partial<Pick<SessionRecord, 'title' | 'archived' | 'pinned'>>,
  ) => {
    await updateSession(veraFetch, session.id, patch);
    await syncSessions();
  };

  const handleArchive = async (session: SessionRecord) => {
    await handlePatch(session, { archived: !archiveMode });
    if (!archiveMode && activeSessionId === session.id) {
      const remaining = (await listSessions(veraFetch, false))[0];
      const nextId = remaining?.id || null;
      setActiveSessionId(nextId);
      writeActiveSessionId(nextId);
      bumpSessionsRevision();
    }
  };

  const handleDelete = async (session: SessionRecord) => {
    setDeletePending(true);
    try {
      await deleteSession(veraFetch, session.id);
      window.dispatchEvent(new CustomEvent(SESSION_DELETED_EVENT, { detail: session.id }));
      const next = await syncSessions();
      if (activeSessionId === session.id) {
        const nextId = next[0]?.id || null;
        setActiveSessionId(nextId);
        writeActiveSessionId(nextId);
        bumpSessionsRevision();
      }
      setDeleteCandidate(null);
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
        onArchiveModeChange={setArchiveMode}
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
