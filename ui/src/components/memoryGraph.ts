import { tr } from "../services/i18n";
import { getCategoryLabel, type MemoryFact, type MemoryPayload } from '../services/memory';

export type Point = { x: number; y: number };
export type GraphNode = Point & {
    id: string;
    label: string;
    kind: 'root' | 'branch' | 'entry';
    group: string;
    text?: string;
    fact?: MemoryFact;
    degree: number;
};
export type Edge = { from: GraphNode; to: GraphNode; word?: string };
type Entry = Pick<GraphNode, 'id' | 'label' | 'group' | 'text' | 'fact'>;
export const colors = ['#9c84e8', '#5e9fdb', '#eb9378', '#48b599', '#d897bf', '#daa545', '#8eba65'];
export const limit = 400;
const stop = new Set('очень когда будет также меня есть нужно всегда люблю нравится можно только пользователь который которые чтобы запомни проект часто использую this with that from'.split(' '));
const normalize = (s: string) => s.toLowerCase().replace(/ё/g, 'е');

export function indexMemory(memory: MemoryPayload) {
    const groups = new Map<string, { label: string; color: string; count: number }>();
    const entries: Entry[] = [];
    function add(entry: Entry, label: string) {
        const group = groups.get(entry.group) ?? { label, color: colors[groups.size % colors.length], count: 0 };
        group.count++;
        groups.set(entry.group, group);
        entries.push(entry);
    }
    // The profile is one card on the root, never a set of satellite nodes.
    const profile = Object.entries(memory.profile);
    for (const fact of memory.facts) {
        add({ id: 'fact:' + fact.id, label: fact.text, text: fact.text, fact, group: 'category:' + fact.category }, getCategoryLabel(fact.category));
    }

    // Only keep small buckets. Common words shouldn't create huge cliques.
    const words = new Map<string, Entry[]>();
    for (const entry of entries) {
        const terms = normalize(entry.text || '').match(/#?[\p{L}\d][\p{L}\d-]*/gu) ?? [];
        for (const term of new Set(terms)) {
            if (term.length < (term.startsWith('#') ? 3 : 4) || stop.has(term) || /^\d+$/.test(term)) continue;
            const bucket = words.get(term) ?? [];
            if (bucket.length <= 10) bucket.push(entry);
            words.set(term, bucket);
        }
    }
    const related = new Map<string, Map<string, string>>();
    for (const [term, bucket] of words) {
        if (bucket.length < 2 || bucket.length > 10) continue;
        for (let i = 0; i < bucket.length; i++) {
            for (const b of bucket.slice(i + 1)) {
                const a = bucket[i];
                const left = related.get(a.id) ?? new Map<string, string>();
                const right = related.get(b.id) ?? new Map<string, string>();
                if (left.has(b.id) || left.size >= 3 || right.size >= 3) continue;
                left.set(b.id, term);
                right.set(a.id, term);
                related.set(a.id, left);
                related.set(b.id, right);
            }
        }
    }
    return { entries, groups, related, profile, total: entries.length + profile.length, name: memory.profile['имя']?.trim() || tr("Обо мне") };
}

export function layoutGraph(index: ReturnType<typeof indexMemory>, query: string, hidden: Set<string>, pinned: boolean, linked: boolean, distance: number) {
    const { entries, groups, related, name } = index;
    const search = normalize(query.trim());
    const filtered = entries.filter(e => !hidden.has(e.group) && (!pinned || e.fact?.pinned) &&
        (!linked || related.has(e.id)) && (!search || normalize([e.label, e.text, groups.get(e.group)?.label].join(' ')).includes(search)));
    const visible = filtered.slice(0, limit);
    const profile = !pinned && !linked ? index.profile.filter(([key, text]) =>
        !search || normalize([key, text, tr("Профиль"), tr("Обо мне"), name].join(' ')).includes(search)) : [];
    const root: GraphNode = { id: 'root', kind: 'root', group: '', label: name, degree: 0, x: 0, y: 0 };
    const nodes = [root];
    const edges: Edge[] = [];
    const byId = new Map<string, GraphNode>();
    function connect(from: GraphNode, to: GraphNode, word?: string) {
        edges.push({ from, to, word });
        from.degree++;
        to.degree++;
    }
    const active = [...new Set(visible.map(e => e.group))];
    const radius = Math.max(130, Math.sqrt(visible.length) * 36) * distance;
    active.forEach((group, i) => {
        const angle = (i / active.length) * Math.PI * 2 - 0.46;
        const hub: GraphNode = {
            id: group, kind: 'branch', group, label: groups.get(group)!.label, degree: 0,
            x: Math.cos(angle) * radius * 1.24, y: Math.sin(angle) * radius * .86,
        };
        nodes.push(hub);
        connect(root, hub);
        const items = visible.filter(e => e.group === group);
        items.forEach((item, j) => {
            const direction = angle + (j % 2 ? -1 : 1) * (0.32 + j * 2.4);
            const length = (95 + 32 * Math.sqrt(j)) * distance;
            const node: GraphNode = { ...item, degree: 0, kind: 'entry',
                x: hub.x + length * Math.cos(direction), y: hub.y + length * Math.sin(direction) * .8 };
            nodes.push(node);
            byId.set(node.id, node);
            connect(hub, node);
            related.get(item.id)?.forEach((word, other) => {
                const neighbor = byId.get(other);
                if (neighbor) connect(neighbor, node, word);
            });
        });
    });

    // A bounded spring layout. Resolve collisions locally and stop before drawing.
    const anchors = nodes.map(({ x, y }) => ({ x, y }));
    for (let step = 0; step < 42; step++) {
        const cooling = 1 - step / 42;
        for (const { from, to, word } of edges) {
            const dx = to.x - from.x, dy = to.y - from.y;
            const d = Math.max(1, Math.hypot(dx, dy));
            const force = (1 - 104 * distance / d) * cooling * (word ? .045 : .095);
            for (const n of [from, to]) {
                if (n === root) continue;
                const f = (n === from ? 1 : -1) * force / Math.sqrt(n.degree);
                n.x += dx * f;
                n.y += dy * f;
            }
        }
        const grid = new Map<number, GraphNode[]>();
        nodes.forEach((n, i) => {
            n.x += (anchors[i].x - n.x) * .085 * cooling;
            n.y += (anchors[i].y - n.y) * .085 * cooling;
            const w = visible.length > 65 ? 78 : 142, h = visible.length > 65 ? 48 : 68;
            const cell = Math.floor(n.x / w) + 4096 * Math.floor(n.y / h);
            for (let row = -1; row <= 1; row++) for (let col = -1; col <= 1; col++) {
                const nearby = grid.get(cell + row * 4096 + col);
                if (!nearby) continue;
                for (const m of nearby) {
                    const dx = (n.x - m.x) / w, dy = (n.y - m.y) / h;
                    const d = Math.hypot(dx, dy) || .001;
                    if (d >= 1) continue;
                    const push = (1 - d) / d * (m === root ? 1 : .5);
                    const x = (dx || .001) * push * w, y = dy * push * h;
                    n.x += x;
                    n.y += y;
                    if (m !== root) { m.x -= x; m.y -= y; }
                }
            }
            const list = grid.get(cell) ?? [];
            list.push(n);
            grid.set(cell, list);
        });
    }
    // Symmetric bounds keep the root exactly at the center even when all
    // other nodes occupy one side or the user filters most entries out.
    const halfWidth = Math.max(...nodes.map(n => Math.abs(n.x))) + 88;
    const halfHeight = Math.max(...nodes.map(n => Math.abs(n.y))) + 53;
    for (const n of nodes) { n.x += halfWidth; n.y += halfHeight; }
    const width = halfWidth * 2;
    const height = halfHeight * 2;
    return { nodes, edges, width, height, profile, count: filtered.length + profile.length, visible: visible.length + profile.length };
}

