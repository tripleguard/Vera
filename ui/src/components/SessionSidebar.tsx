import { tr, fmt } from "../services/i18n";
import { useMemo, useState } from 'react';
import { VeraWordmark } from './VeraWordmark';
import { Clock, Archive, Settings, PanelLeft, Plus, BookOpen, FileStack, MoreHorizontal, Pin, Search, StickyNote, Trash2 } from 'lucide-react';
import type { SessionRecord } from '../services/sessionService';

interface SessionSidebarProps {
  onHide: () => void;
  onSchedule: () => void;
  onSettings: () => void;
  settingsDisabled: boolean;
  sessions: SessionRecord[];
  query: string;
  setQuery: (text: string) => void;
  status: 'loading' | 'ready' | 'error';
  previous?: () => void;
  next?: () => void;
  activeSessionId: string | null;
  workingSessionIds: Set<string>;
  onSelect: (sessionId: string) => void;
  onNew: () => void;
  onRename: (session: SessionRecord) => void;
  onPin: (session: SessionRecord) => void;
  onArchive: (session: SessionRecord) => void;
  onDelete: (session: SessionRecord) => void;
  archiveMode: boolean;
  onArchiveModeChange: (archiveMode: boolean) => void;
  onSkills?: () => void;
  onProjects: () => void;
  onNotes: () => void;
  activeSection: 'skills' | 'projects' | 'notes' | null;
}

function formatAge(timestamp: number): string {
  const seconds = Math.max(0, Math.floor(Date.now() / 1000 - timestamp));
  if (seconds < 60) return tr("сейчас");
  if (seconds < 3600) return fmt("{0}м", [Math.floor(seconds / 60)]);
  if (seconds < 86400) return fmt("{0}ч", [Math.floor(seconds / 3600)]);
  return fmt("{0}д", [Math.floor(seconds / 86400)]);
}

export function SessionSidebar({
  onHide, onSchedule, onSettings, settingsDisabled,
  sessions, query, setQuery, status, previous, next,
  activeSessionId,
  workingSessionIds,
  onSelect,
  onNew,
  onRename,
  onPin,
  onArchive,
  onDelete,
  archiveMode,
  onArchiveModeChange,
  onSkills,
  onProjects,
  onNotes,
  activeSection,
}: SessionSidebarProps) {
  const [searchOpen, setSearchOpen] = useState(false);
  const [menuId, setMenuId] = useState<string | null>(null);
  const visibleSessions = sessions;
  const pinnedSessions = useMemo(
    () => visibleSessions.filter(session => session.pinned),
    [visibleSessions],
  );
  const regularSessions = useMemo(
    () => visibleSessions.filter(session => !session.pinned),
    [visibleSessions],
  );

  const renderRows = (items: SessionRecord[]) => items.map(session => {
    const active = !activeSection && session.id === activeSessionId;
    const working = workingSessionIds.has(session.id) || Boolean(session.active_task_id);
    return (
      <div
        key={session.id}
        className={`session-row ${active ? 'active' : ''}`}
      >
        <button className="session-row-main" onClick={() => onSelect(session.id)}>
          <span className={`session-status-dot ${working ? 'working' : session.last_error ? 'error' : ''}`} />
          <span className="session-row-copy">
            <span className="session-row-title">
              {session.pinned && <Pin size={11} />}
              <span title={session.title}>{session.title}</span>
            </span>
            <span className="session-row-preview">{session.preview || tr("Пустая сессия")}</span>
          </span>
          <span className="session-row-age">{formatAge(session.updated_at)}</span>
        </button>
        <button
          className="session-row-menu"
          onClick={() => setMenuId(current => current === session.id ? null : session.id)}
          title={tr("Действия с сессией")}
        >
          <MoreHorizontal size={15} />
        </button>
        {menuId === session.id && (
          <div className="session-context-menu">
            <button onClick={() => { setMenuId(null); onRename(session); }}>{tr("Переименовать")}</button>
            <button onClick={() => { setMenuId(null); onPin(session); }}>
              <Pin size={13} /> {session.pinned ? tr("Открепить") : tr("Закрепить")}
            </button>
            <button onClick={() => { setMenuId(null); onArchive(session); }}>
              <Archive size={13} /> {archiveMode ? tr("Вернуть") : tr("В архив")}
            </button>
            <button className="danger" onClick={() => { setMenuId(null); onDelete(session); }}>
              <Trash2 size={13} /> {tr("Удалить")}
            </button>
          </div>
        )}
      </div>
    );
  });

  return (
    <aside className="session-sidebar no-drag-region">
      <div className="session-sidebar-top drag-region">
        <VeraWordmark />
        <button className="session-icon-button no-drag-region sidebar-search-button" onClick={() => {setSearchOpen(!searchOpen); setQuery('');}}
          aria-expanded={searchOpen} title={tr("Поиск сессий")} aria-label={tr("Поиск сессий")}>
          <Search size={17} />
        </button>
        <button className="session-icon-button no-drag-region" onClick={onHide} id="hide-sessions-drawer" aria-controls="sessions-drawer" aria-expanded="true" title={tr("Скрыть сессии")} aria-label={tr("Скрыть сессии")}>
          <PanelLeft size={17} />
        </button>
      </div>
      <button className={`session-nav-item session-new-button ${!activeSessionId && !archiveMode && !activeSection ? 'active' : ''}`} onClick={onNew}>
        <Plus size={16} /> {tr("Новая сессия")}
      </button>
      {searchOpen && (
        <label className="session-search">
          <input autoFocus value={query} onChange={event => setQuery(event.target.value)} placeholder={tr("Поиск сессий")}
            onKeyDown={event => { if (event.key === 'Escape') {event.stopPropagation(); setSearchOpen(false); setQuery('');} }} />
        </label>
      )}
      {onSkills && <button
        className={`session-nav-item ${activeSection === 'skills' ? 'active' : ''}`}
        type="button"
        onClick={onSkills}
      >
        <BookOpen size={17} /> {tr("Навыки")}
      </button>}
      <button
        className={`session-nav-item ${activeSection === 'projects' ? 'active' : ''}`}
        type="button"
        onClick={onProjects}
      >
        <FileStack size={17} /> {tr("Проекты")}
      </button>
      <button
        className={`session-nav-item ${activeSection === 'notes' ? 'active' : ''}`}
        type="button"
        onClick={onNotes}
      >
        <StickyNote size={17} /> {tr("Заметки")}
      </button>

      <button type="button" className="session-nav-item sidebar-schedule" disabled={settingsDisabled} onClick={onSchedule}>
        <Clock size={17} /> {tr("Регулярные задачи", "Scheduled tasks")}
      </button>
      <div className="session-list" aria-busy={status === 'loading'}>
        {!archiveMode && pinnedSessions.length > 0 && (
          <>
            <div className="session-section-label">{tr("Закреплённые")}</div>
            {renderRows(pinnedSessions)}
          </>
        )}
        <div className="session-section-label">
          {archiveMode ? tr("Архив") : tr("Сессии")} <span>{archiveMode ? visibleSessions.length : regularSessions.length}</span>
        </div>
        {renderRows(archiveMode ? visibleSessions : regularSessions)}
        {status === 'error' && <div role="alert" className="session-empty">{tr("Не удалось загрузить сессии", "Could not load sessions")}</div>}
        {status === 'loading' && <div role="status" className="session-empty">{tr("Загрузка…", "Loading…")}</div>}
        {status === 'ready' && visibleSessions.length === 0 && (
          <div className="session-empty">{query ? tr("Сессии не найдены") : archiveMode ? tr("Архив пуст") : tr("Здесь появятся ваши диалоги")}</div>
        )}
      </div>
      {(previous || next) && <div className="flex gap-2 px-2">
        {previous && <button className="session-nav-item session-prev" onClick={previous}>{tr("Назад", "Previous")}</button>}
        {next && <button className="session-nav-item session-next" onClick={next}>{tr("Далее", "Next")}</button>}
      </div>}
      <button
        className={`session-nav-item ${archiveMode ? 'active' : ''}`}
        type="button"
        onClick={() => onArchiveModeChange(!archiveMode)}
      >
        <Archive size={17} /> {archiveMode ? tr("Активные") : tr("Архив")}
      </button>

      <button className="session-nav-item sidebar-settings" onClick={onSettings} disabled={settingsDisabled}
        title={tr("Настройки")} aria-label={tr("Настройки")}>
        <Settings size={16} /> {tr("Настройки")}
      </button>
    </aside>
  );
}
