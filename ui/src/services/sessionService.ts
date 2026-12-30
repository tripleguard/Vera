export interface SessionRecord {
  id: string;
  title: string;
  preview: string;
  created_at: number;
  updated_at: number;
  archived: boolean;
  pinned: boolean;
  source: string;
  active_task_id?: string | null;
  last_error?: string | null;
}

export interface StoredMessage {
  id: number;
  session_id: string;
  role: string;
  content: string;
  created_at: number;
  kind: string;
  metadata?: Record<string, unknown>;
}

type AuthFetch = (url: RequestInfo, options?: RequestInit) => Promise<Response>;

async function expectJson<T>(request: Promise<Response>): Promise<T> {
  const response = await request;
  const data = await response.json();
  if (!response.ok) {
    throw new Error(data?.error || `HTTP ${response.status}`);
  }
  return data as T;
}

export async function listSessions(fetcher: AuthFetch, archived = false, query = ''): Promise<SessionRecord[]> {
  return (await listSessionPage(fetcher, archived, query)).sessions;
}

export type SessionCursor = [boolean, string, string];

export async function listSessionPage(fetcher: AuthFetch, archived: boolean, query: string, cursor?: SessionCursor) {
  const params = new URLSearchParams({
    archived: String(archived),
    limit: '200',
  });
  if (query.trim()) params.set('q', query.trim());
  if (cursor) params.set('cursor', JSON.stringify(cursor));
  const data = await expectJson<{ sessions: SessionRecord[]; next_cursor?: SessionCursor }>(
    fetcher(`/api/sessions?${params.toString()}`),
  );
  return { sessions: data.sessions || [], next: data.next_cursor };
}

export async function getSession(fetcher: AuthFetch, sessionId: string): Promise<SessionRecord | null> {
  try {
    const data = await expectJson<{ session: SessionRecord }>(
      fetcher(`/api/sessions/${encodeURIComponent(sessionId)}`),
    );
    return data.session || null;
  } catch {
    return null;
  }
}

export async function createSession(fetcher: AuthFetch): Promise<SessionRecord> {
  const data = await expectJson<{ session: SessionRecord }>(
    fetcher('/api/sessions', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ source: 'chat' }),
    }),
  );
  return data.session;
}

export interface TaskPlanView {
  goal: string;
  steps: { title: string; done: boolean }[];
  resume: boolean;
  actions: number;
}

export interface MessagePage {
  plan?: TaskPlanView | null;
  messages: StoredMessage[];
  has_more: boolean;
  next_before_id: number | null;
}

export async function loadSessionMessages(fetcher: AuthFetch, sessionId: string, beforeId?: number): Promise<MessagePage> {
  const params = new URLSearchParams({ limit: '120' });
  if (beforeId != null) params.set('before_id', String(beforeId));
  const data = await expectJson<MessagePage>(
    fetcher(`/api/sessions/${encodeURIComponent(sessionId)}/messages?${params.toString()}`),
  );
  return {
    ...(data.plan ? { plan: data.plan } : {}),
    messages: data.messages || [],
    has_more: Boolean(data.has_more),
    next_before_id: data.next_before_id ?? null,
  };
}

export async function updateSession(
  fetcher: AuthFetch,
  sessionId: string,
  patch: Partial<Pick<SessionRecord, 'title' | 'archived' | 'pinned'>>,
): Promise<SessionRecord> {
  const data = await expectJson<{ session: SessionRecord }>(
    fetcher(`/api/sessions/${encodeURIComponent(sessionId)}`, {
      method: 'PATCH',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(patch),
    }),
  );
  return data.session;
}

export async function deleteSession(fetcher: AuthFetch, sessionId: string): Promise<void> {
  await expectJson(
    fetcher(`/api/sessions/${encodeURIComponent(sessionId)}`, {
      method: 'DELETE',
    }),
  );
}
