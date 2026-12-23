import { useMemo, useState } from 'react';
import { VeraWordmark } from './VeraWordmark';
import { Archive, Settings, PanelLeft, Plus, BookOpen, FileStack, MoreHorizontal, Pin, Search, StickyNote, Trash2 } from 'lucide-react';
import type { SessionRecord } from '../services/sessionService';

interface SessionSidebarProps {
  onHide: () => void;
  onSettings: () => void;
  settingsDisabled: boolean;
  sessions: SessionRecord[];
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
  if (seconds < 60) return 'сейчас';
  if (seconds < 3600) return `${Math.floor(seconds / 60)}м`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)}ч`;
  return `${Math.floor(seconds / 86400)}д`;
}

export function SessionSidebar({
  onHide, onSettings, settingsDisabled,
  sessions,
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
  const [query, setQuery] = useState('');
  const [searchOpen, setSearchOpen] = useState(false);
  const [menuId, setMenuId] = useState<string | null>(null);
  const visibleSessions = useMemo(() => {
    const normalized = query.trim().toLowerCase();
    if (!normalized) return sessions;
    return sessions.filter(session =>
      session.title.toLowerCase().includes(normalized)
      || session.preview.toLowerCase().includes(normalized)
    );
  }, [query, sessions]);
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
            <span className="session-row-preview">{session.preview || 'Пустая сессия'}</span>
          </span>
          <span className="session-row-age">{formatAge(session.updated_at)}</span>
        </button>
        <button
          className="session-row-menu"
          onClick={() => setMenuId(current => current === session.id ? null : session.id)}
          title="Действия с сессией"
        >
          <MoreHorizontal size={15} />
        </button>
        {menuId === session.id && (
          <div className="session-context-menu">
            <button onClick={() => { setMenuId(null); onRename(session); }}>Переименовать</button>
            <button onClick={() => { setMenuId(null); onPin(session); }}>
              <Pin size={13} /> {session.pinned ? 'Открепить' : 'Закрепить'}
            </button>
            <button onClick={() => { setMenuId(null); onArchive(session); }}>
              <Archive size={13} /> {archiveMode ? 'Вернуть' : 'В архив'}
            </button>
            <button className="danger" onClick={() => { setMenuId(null); onDelete(session); }}>
              <Trash2 size={13} /> Удалить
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
        <button className="session-icon-button no-drag-region" onClick={onHide} title="Скрыть сессии" aria-label="Скрыть сессии">
          <PanelLeft size={15} />
        </button>
      </div>
      <button className={`session-nav-item session-new-button ${!activeSessionId && !archiveMode && !activeSection ? 'active' : ''}`} onClick={onNew}>
        <Plus size={16} /> Новая сессия
      </button>
      <button className="session-nav-item" onClick={() => {setSearchOpen(!searchOpen); setQuery('');}}
        aria-expanded={searchOpen} title="Поиск сессий">
        <Search size={15} /> Поиск
      </button>
      {searchOpen && (
        <label className="session-search">
          <input autoFocus value={query} onChange={event => setQuery(event.target.value)} placeholder="Поиск сессий"
            onKeyDown={event => { if (event.key === 'Escape') {event.stopPropagation(); setSearchOpen(false); setQuery('');} }} />
        </label>
      )}
      <button
        className={`session-nav-item ${archiveMode ? 'active' : ''}`}
        type="button"
        onClick={() => onArchiveModeChange(!archiveMode)}
      >
        <Archive size={17} /> {archiveMode ? 'Активные' : 'Архив'}
      </button>

      {onSkills && <button
        className={`session-nav-item ${activeSection === 'skills' ? 'active' : ''}`}
        type="button"
        onClick={onSkills}
      >
        <BookOpen size={17} /> Навыки
      </button>}
      <button
        className={`session-nav-item ${activeSection === 'projects' ? 'active' : ''}`}
        type="button"
        onClick={onProjects}
      >
        <FileStack size={17} /> Проекты
      </button>
      <button
        className={`session-nav-item ${activeSection === 'notes' ? 'active' : ''}`}
        type="button"
        onClick={onNotes}
      >
        <StickyNote size={17} /> Заметки
      </button>

      <div className="session-list">
        {!archiveMode && pinnedSessions.length > 0 && (
          <>
            <div className="session-section-label">Закреплённые</div>
            {renderRows(pinnedSessions)}
          </>
        )}
        <div className="session-section-label">
          {archiveMode ? 'Архив' : 'Сессии'} <span>{archiveMode ? visibleSessions.length : regularSessions.length}</span>
        </div>
        {renderRows(archiveMode ? visibleSessions : regularSessions)}
        {visibleSessions.length === 0 && (
          <div className="session-empty">{query ? 'Сессии не найдены' : archiveMode ? 'Архив пуст' : 'Здесь появятся ваши диалоги'}</div>
        )}
      </div>
      <button className="session-nav-item sidebar-settings" onClick={onSettings} disabled={settingsDisabled}
        title="Настройки" aria-label="Настройки">
        <Settings size={16} /> Настройки
      </button>
    </aside>
  );
}
